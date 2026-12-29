//! Anonymous counts and timings, and reports of crashes for those who said yes. Without somewhere to
//! send them, off by the user or by the environment, nothing is kept and nothing leaves.

mod crashes;
mod events;
mod sending;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use crossbeam_channel::Sender;
use uncut_protocol::{ClientCrash, SetTelemetry, TelemetrySource, TelemetryState};
use uncut_store::{Settings, SettingsError};

use self::crashes::Crashes;
use self::events::{Event, started};
pub(crate) use self::events::{exported, turned};
pub use self::sending::Destination;

const DO_NOT_TRACK: &str = "DO_NOT_TRACK";
const SWITCH: &str = "UNCUT_TELEMETRY";

/// What of the environment decides over the settings.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wishes {
    pub do_not_track: bool,
    pub is_off: bool,
}

impl Wishes {
    fn of_this_process() -> Self {
        Self::of(|name| std::env::var(name).ok())
    }

    fn of(read: impl Fn(&str) -> Option<String>) -> Self {
        let is_no = |value: &str| {
            ["0", "false", "no", "off"].contains(&value.trim().to_lowercase().as_str())
        };
        let set = |name| read(name).filter(|value| !value.trim().is_empty());
        Self {
            do_not_track: set(DO_NOT_TRACK).is_some_and(|value| !is_no(&value)),
            is_off: set(SWITCH).is_some_and(|value| is_no(&value)),
        }
    }
}

/// One for the whole app. Clones share it.
#[derive(Clone)]
pub struct Telemetry(Arc<Shared>);

impl std::fmt::Debug for Telemetry {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(to, "Telemetry({:?})", self.state())
    }
}

struct Shared {
    settings: Settings,
    wishes: Wishes,
    is_headless: bool,
    crashes: Crashes,
    line: Option<sending::Line>,
    /// Gone once the app ends.
    queue: Mutex<Option<Sender<Event>>>,
}

impl Telemetry {
    /// Tells that the app has started, and what crashed before.
    pub fn start(data_folder: &Path, is_headless: bool) -> Self {
        let destination = Destination::of_this_build();
        let wishes = Wishes::of_this_process();
        Self::start_with(data_folder, is_headless, destination, wishes)
    }

    pub fn start_with(
        data_folder: &Path,
        is_headless: bool,
        destination: Option<Destination>,
        wishes: Wishes,
    ) -> Self {
        let (line, queue) = destination.and_then(sending::start).unzip();
        let this = Self(Arc::new(Shared {
            settings: Settings::in_folder(data_folder),
            wishes,
            is_headless,
            crashes: Crashes::in_folder(data_folder),
            line,
            queue: Mutex::new(queue),
        }));
        this.tell(started(is_headless));
        this.look_at_crashes();
        this
    }

    /// For a service that has nobody to tell.
    pub(crate) fn nowhere(data_folder: &Path) -> Self {
        Self::start_with(data_folder, true, None, Wishes::default())
    }

    pub fn state(&self) -> TelemetryState {
        let shared = &self.0;
        let chosen = shared.settings.telemetry_enabled();
        let (enabled, source) = match (shared.wishes, chosen) {
            (wishes, _) if wishes.do_not_track => (false, TelemetrySource::DoNotTrack),
            (wishes, _) if wishes.is_off => (false, TelemetrySource::Env),
            (_, Some(chosen)) => (chosen, TelemetrySource::Settings),
            (_, None) => (true, TelemetrySource::Default),
        };
        let may_ask = !shared.wishes.do_not_track && !shared.wishes.is_off;
        TelemetryState {
            enabled,
            crashes: may_ask && shared.settings.sends_crashes(),
            source,
            configured: shared.line.is_some(),
        }
    }

    pub fn set(&self, asked: SetTelemetry) -> Result<TelemetryState, SettingsError> {
        let before = self.state();
        self.0
            .settings
            .set_telemetry(asked.enabled, asked.crashes)?;
        self.look_at_crashes();
        let now = self.state();
        if now.enabled && !before.enabled {
            self.tell(started(self.0.is_headless));
        }
        Ok(now)
    }

    /// Reports wait on the disk only while the user wants them sent.
    fn look_at_crashes(&self) {
        let now = self.state();
        let is_wanted = now.crashes && now.configured;
        self.0.crashes.keep(is_wanted);
        let waiting = self.0.crashes.take();
        if is_wanted {
            waiting.into_iter().for_each(|crash| self.send(crash));
        }
    }

    pub(crate) fn tell(&self, event: Event) {
        if self.state().enabled {
            self.send(event);
        }
    }

    fn send(&self, event: Event) {
        let queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(queue) = &*queue {
            queue.try_send(event).ok();
        }
    }

    /// A crash of a client that works with this service.
    pub(crate) fn client_crashed(&self, crash: &ClientCrash) {
        if let (true, Some(event)) = (self.state().crashes, crashes::of_client(crash)) {
            self.send(event);
        }
    }

    /// Notes what a crash of this program was, for the next start.
    pub fn watch_for_crashes(&self) {
        if self.0.line.is_some() {
            let process = if self.0.is_headless { "server" } else { "main" };
            self.0.crashes.watch(process);
        }
    }

    /// Sends what waits, and gives up soon.
    pub fn finish(&self) {
        let mut queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        drop(queue.take());
        if let Some(line) = &self.0.line {
            line.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_says_no_before_the_settings() {
        let with = |name: &'static str, value: &'static str| {
            Wishes::of(move |asked| (asked == name).then(|| value.to_string()))
        };
        assert!(with(DO_NOT_TRACK, "1").do_not_track);
        assert!(!with(DO_NOT_TRACK, "0").do_not_track);
        assert!(with(SWITCH, "off").is_off);
        assert!(!with(SWITCH, "").is_off && !with(SWITCH, "on").is_off);

        let folder = tempfile::tempdir().unwrap();
        let wishes = with(DO_NOT_TRACK, "1");
        let telemetry = Telemetry::start_with(folder.path(), false, None, wishes);
        let yes = SetTelemetry {
            enabled: Some(true),
            crashes: Some(true),
        };
        let state = telemetry.set(yes).unwrap();
        assert!(!state.enabled && !state.crashes);
        assert_eq!(state.source, TelemetrySource::DoNotTrack);
    }
}
