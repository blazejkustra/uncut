//! Whether this build gets new versions, and from where.

use std::rc::Rc;
use std::time::Duration;

use uncut_mac::updates::{Update, Updates};
use uncut_ui::updates::{StartUpdates, TellUpdate, Updater};
use url::Url;

const SWITCH: &str = "UNCUT_AUTO_UPDATE";
/// A list of releases on this computer, for rehearsals.
const FEED: &str = "UNCUT_UPDATE_FEED";
const FIRST_CHECK: &str = "UNCUT_UPDATE_FIRST_CHECK_MS";

struct Sparkle(Updates);

impl Updater for Sparkle {
    fn check(&self) {
        self.0.check();
    }

    fn install(&self) -> bool {
        self.0.install()
    }
}

fn set(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    Some(value.trim().to_string()).filter(|value| !value.is_empty())
}

pub fn is_off(value: &str) -> bool {
    ["0", "false", "no", "off"].contains(&value.to_lowercase().as_str())
}

/// Another computer could name any list, so only this one may.
pub fn is_here(address: &str) -> bool {
    let Ok(url) = Url::parse(address) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    ["http", "https"].contains(&url.scheme()) && ["127.0.0.1", "localhost", "[::1]"].contains(&host)
}

/// `is_driven`: only with a list of its own.
pub fn start(is_driven: bool) -> StartUpdates {
    Box::new(move |tell| {
        if set(SWITCH).is_some_and(|value| is_off(&value)) {
            return Err(format!("Turned off by {SWITCH}").into());
        }
        let feed = set(FEED);
        if feed.as_deref().is_some_and(|feed| !is_here(feed)) {
            return Err(format!("{FEED} isn't on this Mac").into());
        }
        let unavailable = "Only in released versions";
        if is_driven && feed.is_none() {
            return Err(unavailable.into());
        }
        let updates = Updates::start(feed.as_deref(), told(tell)).ok_or(unavailable)?;
        let updater: Rc<dyn Updater> = Rc::new(Sparkle(updates));
        Ok(updater)
    })
}

fn told(tell: TellUpdate) -> Box<dyn Fn(Update)> {
    use uncut_ui::updates::Update as Shown;
    Box::new(move |update| {
        tell(match update {
            Update::Checking => Shown::Checking,
            Update::None => Shown::None,
            Update::Downloading { version, part } => Shown::Downloading { version, part },
            Update::Ready { version } => Shown::Ready { version },
            Update::Restarting => Shown::Restarting,
            Update::Failed(why) => Shown::Failed(why),
        });
    })
}

pub fn first_check() -> Option<Duration> {
    set(FEED)?;
    set(FIRST_CHECK)?.parse().ok().map(Duration::from_millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_list_on_this_computer_is_followed() {
        assert!(is_here("http://127.0.0.1:8000/appcast.xml"));
        assert!(is_here("http://localhost/a.xml"));
        for other in [
            "https://example.com/a.xml",
            "http://127.0.0.1.example.com",
            "file:///a.xml",
        ] {
            assert!(!is_here(other), "{other}");
        }
    }
}
