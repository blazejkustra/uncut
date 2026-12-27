//! What a window of the app works with: a service of its own with the open project, the engine's
//! player and pictures of the media.

mod agents;
mod artwork;
mod boxes;
mod captions;
mod ear;
mod playback;
pub mod recording;
mod setup;
mod stills;
pub mod updates;
mod vector;

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use uncut_mac::sound::SystemOutput;
use uncut_media::tools::{Tools, end_all_tools};
use uncut_model::Modules;
use uncut_protocol::Client;
use uncut_server::{KeyPlace, Service, Telemetry};
use uncut_ui::host::{Outside, Playback, PlayerEvent, TellPlayer};

use crate::host::MacHost;

pub use setup::Mac;

/// Where Homebrew and MacPorts put programs. An app that Finder starts isn't told of them.
const PROGRAM_FOLDERS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];
/// The same, in the home folder.
const OWN_FOLDERS: [&str; 3] = [".local/bin", "bin", ".nix-profile/bin"];

/// Makes what new windows work with, and ends it all when the app quits.
pub struct Windows {
    pub data_folder: PathBuf,
    /// Plays in time without a sound.
    pub is_muted: bool,
    pub is_driven: bool,
    pub telemetry: Telemetry,
    modules: Arc<Modules>,
    keys: KeyPlace,
    services: Mutex<Vec<Weak<Running>>>,
    connected: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// The service of a window. It ends once, with the window or with the app.
struct Running(Mutex<Option<Service>>);

impl Running {
    fn end(&self) {
        let service = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        drop(service);
    }

    fn client(&self) -> Option<Arc<dyn Client>> {
        let service = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        service.as_ref().map(Service::client)
    }

    fn measure_for_the_mix(&self, tell: impl Fn() + Send + Sync + 'static) {
        let service = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(service) = &*service {
            service.measure_for_the_mix(tell);
        }
    }

    fn hold_analyses(&self, is_held: bool) {
        let service = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(service) = &*service {
            service.hold_analyses(is_held);
        }
    }
}

/// What the player tells, with the analyses of the service standing still while it plays.
fn with_room_to_play(running: Weak<Running>, tell: TellPlayer) -> TellPlayer {
    Arc::new(move |event| {
        if let PlayerEvent::Moved(position) = &event
            && let Some(running) = running.upgrade()
        {
            running.hold_analyses(position.rate != 0.0);
        }
        tell(event);
    })
}

struct EndsWithWindow(Arc<Running>);

impl Drop for EndsWithWindow {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// Those that come with the packaged app.
pub fn shipped_programs() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let contents = program.parent()?.parent()?;
    let folder = contents.join("Resources/tools/bin");
    folder.is_dir().then_some(folder)
}

/// The shipped programs come first. What only an installed ffmpeg can do finds that one by itself.
fn program_path() -> OsString {
    let own = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<PathBuf> = shipped_programs().into_iter().collect();
    let home = std::env::home_dir().unwrap_or_default();
    let usual = PROGRAM_FOLDERS.iter().map(PathBuf::from);
    let usual = usual.chain(OWN_FOLDERS.iter().map(|folder| home.join(folder)));
    for folder in std::env::split_paths(&own).chain(usual) {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    std::env::join_paths(all).unwrap_or(own)
}

impl Windows {
    pub fn new(data_folder: PathBuf, is_muted: bool, is_driven: bool) -> Self {
        let modules = uncut_server::modules(None).unwrap_or_else(|error| {
            tracing::error!("the built-in modules didn't load: {error}");
            Modules::default()
        });
        let telemetry = Telemetry::start(&data_folder, false);
        telemetry.watch_for_crashes();
        Self {
            data_folder,
            telemetry,
            is_muted,
            is_driven,
            modules: Arc::new(modules),
            keys: KeyPlace::of_this_process().shared(),
            services: Mutex::default(),
            connected: Mutex::default(),
        }
    }

    pub fn connect(&self) -> io::Result<Outside> {
        let tools_path = program_path();
        let options = uncut_server::Options {
            tools_path: tools_path.clone(),
            key_place: self.keys.clone(),
            telemetry: Some(self.telemetry.clone()),
            ..uncut_server::Options::new(&self.data_folder, self.modules.clone())
        };
        let service = Service::start(options)?;
        let (client, footage) = (service.client(), service.footage());
        let heard_sounds = service.heard_sounds();
        let library = service.library_pictures();
        let running = Arc::new(Running(Mutex::new(Some(service))));
        self.keep(&running);
        let agents = agents::Team::new(client.clone())?;
        let ear = ear::Speaker::new(heard_sounds, Tools::find_in(&tools_path), self.is_muted);
        let (played, is_muted) = (footage.clone(), self.is_muted);
        let told_of_copies = client.clone();
        let ours = Arc::downgrade(&running);
        let platform = move || {
            let mut platform = uncut_mac::platform(Tools::find_in(&tools_path))?;
            if is_muted {
                platform.sound = Some(Arc::new(|| Ok(Box::new(SystemOutput::muted()))));
            }
            Ok(platform)
        };
        Ok(Outside {
            client,
            modules: self.modules.clone(),
            agents: Arc::new(agents),
            artwork: Arc::new(artwork::Footages::new(footage, library)),
            host: Rc::new(MacHost::new(self.is_driven)),
            ear: Arc::new(ear),
            studio: recording::studio(&self.data_folder),
            player: Box::new(move |tell| -> Arc<dyn Playback> {
                let heard = ours.clone();
                let told = with_room_to_play(ours, tell);
                playback::start(platform(), &told_of_copies, played, told, |tell_player| {
                    if let Some(running) = heard.upgrade() {
                        running.measure_for_the_mix(tell_player);
                    }
                })
            }),
            kept: Box::new(EndsWithWindow(running)),
        })
    }

    fn keep(&self, running: &Arc<Running>) {
        let mut services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
        services.retain(|service| service.strong_count() > 0);
        services.push(Arc::downgrade(running));
        drop(services);
        let connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = connected.as_ref() {
            tell();
        }
    }

    /// Calls `tell` after each window that gets its service.
    pub fn when_connected(&self, tell: impl Fn() + Send + Sync + 'static) {
        let mut connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *connected = Some(Box::new(tell));
    }

    /// Of the open windows, the newest last.
    pub fn clients(&self) -> Vec<Arc<dyn Client>> {
        let services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
        let running = services.iter().filter_map(Weak::upgrade);
        running.filter_map(|it| it.client()).collect()
    }

    /// Closes the projects of all windows, and ends the programs that work for them.
    pub fn end(&self) {
        let services =
            std::mem::take(&mut *self.services.lock().unwrap_or_else(PoisonError::into_inner));
        for service in services.iter().filter_map(Weak::upgrade) {
            service.end();
        }
        end_all_tools();
        self.telemetry.finish();
    }
}
