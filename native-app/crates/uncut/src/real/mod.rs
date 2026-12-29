//! What a window of the app works with: a service of its own with the open project, the engine's
//! player and pictures of the media.

mod agents;
mod artwork;
mod boxes;
mod captions;
mod ear;
mod elsewhere;
mod material;
mod playback;
pub mod recording;
mod setup;
mod stills;
pub mod updates;
mod vector;

#[cfg(feature = "driver")]
pub use recording::drawn as drawn_devices;
use std::any::Any;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use serde_json::Value;
use uncut_mac::sound::SystemOutput;
use uncut_media::tools::{Tools, end_all_tools};
use uncut_model::Modules;
use uncut_protocol::Client;
use uncut_server::outside::refusal;
use uncut_server::remote::{Environment, Environments, Place};
use uncut_server::{KeyPlace, Service, Telemetry};
use uncut_ui::away::Elsewhere;
use uncut_ui::host::{Outside, Playback, PlayerEvent, Studio, TellPlayer};
use uncut_ui::routing::{Wish, Wishes};

use self::elsewhere::{NoTakes, Server};
use self::material::{Here, Material, There};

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
    pub environments: Environments,
    in_use: Mutex<Option<InUse>>,
    services: Services,
    connected: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// What the windows are asked to open.
    wishes: Mutex<Option<Wishes>>,
}

/// Of the open windows. The one that was in front last comes last.
type Services = Arc<Mutex<Vec<Weak<Running>>>>;

/// What a window works with. It ends once, with the window or with the app.
pub struct Running {
    /// The id of the server. None for this Mac.
    place: Option<String>,
    client: Arc<dyn Client>,
    work: Mutex<Option<Work>>,
}

enum Work {
    Here(Service),
    /// The connection ends with its window.
    There,
}

/// The server that new windows work on.
pub type InUse = (Environment, Place);

/// How a window reaches its project, here or on a server.
struct World {
    front: Weak<Running>,
    client: Arc<dyn Client>,
    /// For what draws beside the player.
    drawn: Arc<dyn Material>,
    played: Arc<dyn Material>,
    kept: Box<dyn Any>,
    told: Box<dyn FnOnce(TellPlayer) -> TellPlayer>,
    /// Gets the player when it is there.
    follow: Box<dyn FnOnce(playback::Notified)>,
}

impl Running {
    fn end(&self) {
        let work = self
            .work
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(work);
    }

    fn with_service(&self, order: impl FnOnce(&Service)) {
        let work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Work::Here(service)) = &*work {
            order(service);
        }
    }

    pub fn open_folder(&self) -> Option<PathBuf> {
        let mut folder = None;
        self.with_service(|service| folder = service.open_folder());
        folder
    }

    pub fn has_room(&self) -> bool {
        let mut has_room = false;
        self.with_service(|service| has_room = service.has_room());
        has_room
    }

    /// Answers a message of an outside agent.
    pub async fn answer_outside(&self, message: Value) -> Option<Value> {
        let id = message["id"].clone();
        let mut answering = None;
        self.with_service(|service| answering = Some(service.answer_outside(message)));
        match answering {
            Some(answering) => answering.await,
            None => Some(refusal(&id, "That window of Uncut is closing.")),
        }
    }

    fn measure_for_the_mix(&self, tell: impl Fn() + Send + Sync + 'static) {
        self.with_service(|service| service.measure_for_the_mix(tell));
    }

    fn hold_analyses(&self, is_held: bool) {
        self.with_service(|service| service.hold_analyses(is_held));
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
        let keys = KeyPlace::of_this_process().shared();
        let environments = Environments::in_folder(&data_folder, keys.clone());
        let in_use = environments.active().and_then(|known| {
            let place = environments.place(&known.id);
            let place =
                place.inspect_err(|why| tracing::error!("{} can't be used: {why}", known.name));
            Some((known, place.ok()?))
        });
        Self {
            data_folder,
            telemetry,
            is_muted,
            is_driven,
            modules: Arc::new(modules),
            keys,
            environments,
            in_use: Mutex::new(in_use),
            services: Services::default(),
            connected: Mutex::default(),
            wishes: Mutex::default(),
        }
    }

    pub fn connect(&self) -> io::Result<Outside> {
        match self.place_in_use() {
            Some((known, place)) => self.connect_to(Server::connect(known.name, place)?, known.id),
            None => self.connect_here(),
        }
    }

    fn connect_here(&self) -> io::Result<Outside> {
        let options = uncut_server::Options {
            tools_path: program_path(),
            key_place: self.keys.clone(),
            telemetry: Some(self.telemetry.clone()),
            ..uncut_server::Options::new(&self.data_folder, self.modules.clone())
        };
        let service = Service::start(options)?;
        let client = service.client();
        let material = Arc::new(Here {
            footage: service.footage(),
            library: service.library_pictures(),
            sounds: service.heard_sounds(),
        });
        let running = self.keep(None, client.clone(), Work::Here(service));
        let (heard, ours) = (Arc::downgrade(&running), Arc::downgrade(&running));
        let front = Arc::downgrade(&running);
        let world = World {
            front,
            client,
            drawn: material.clone(),
            played: material,
            kept: Box::new(EndsWithWindow(running)),
            told: Box::new(move |tell| with_room_to_play(ours, tell)),
            follow: Box::new(move |engine| {
                if let Some(running) = heard.upgrade() {
                    running.measure_for_the_mix(move || engine.levels_changed());
                }
            }),
        };
        self.outside(world, recording::studio(&self.data_folder), None)
    }

    /// The projects, their media and the agents are there. The player and all drawing are here.
    fn connect_to(&self, server: Arc<Server>, id: String) -> io::Result<Outside> {
        let client = server.client.clone();
        let footage = server.footage.clone();
        let running = self.keep(Some(id), client.clone(), Work::There);
        let world = World {
            front: Arc::downgrade(&running),
            client,
            drawn: Arc::new(There::new(footage.waiting())),
            played: Arc::new(There::new(footage.clone())),
            kept: Box::new(EndsWithWindow(running)),
            told: Box::new(|tell| tell),
            follow: Box::new(move |engine| {
                footage.when_changed(Box::new(move || engine.footage_changed()));
            }),
        };
        let studio = Studio {
            folders: Arc::new(NoTakes),
            ..recording::studio(&self.data_folder)
        };
        self.outside(world, studio, Some(server))
    }

    fn outside(
        &self,
        world: World,
        studio: Studio,
        elsewhere: Option<Arc<dyn Elsewhere>>,
    ) -> io::Result<Outside> {
        let (tools_path, is_muted) = (program_path(), self.is_muted);
        let tools = Tools::find_in(&tools_path);
        let ear = ear::Speaker::new(world.drawn.clone(), tools, is_muted);
        let platform = move || {
            let mut platform = uncut_mac::platform(Tools::find_in(&tools_path))?;
            if is_muted {
                platform.sound = Some(Arc::new(|| Ok(Box::new(SystemOutput::muted()))));
            }
            Ok(platform)
        };
        let (client, played) = (world.client.clone(), world.played);
        let (told, follow) = (world.told, world.follow);
        Ok(Outside {
            agents: Arc::new(agents::Team::new(world.client.clone())?),
            client: world.client,
            modules: self.modules.clone(),
            artwork: Arc::new(artwork::Footages::new(world.drawn)),
            host: Rc::new(MacHost::new(self.is_driven)),
            ear: Arc::new(ear),
            studio,
            player: Box::new(move |tell| -> Arc<dyn Playback> {
                playback::start(platform(), &client, played, told(tell), follow)
            }),
            elsewhere,
            came_forward: self.bring_forward(world.front),
            kept: world.kept,
        })
    }

    fn keep(&self, place: Option<String>, client: Arc<dyn Client>, work: Work) -> Arc<Running> {
        let running = Arc::new(Running {
            place,
            client,
            work: Mutex::new(Some(work)),
        });
        let mut services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
        services.retain(|service| service.strong_count() > 0);
        services.push(Arc::downgrade(&running));
        drop(services);
        let connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = connected.as_ref() {
            tell();
        }
        running
    }

    fn bring_forward(&self, running: Weak<Running>) -> Box<dyn Fn()> {
        let services = Arc::clone(&self.services);
        Box::new(move || {
            let mut services = services.lock().unwrap_or_else(PoisonError::into_inner);
            services.retain(|known| !known.ptr_eq(&running));
            services.push(running.clone());
        })
    }

    /// The windows that work on this Mac, the one in front last.
    pub fn here(&self) -> Vec<Arc<Running>> {
        let services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
        let running = services.iter().filter_map(Weak::upgrade);
        running.filter(|it| it.place.is_none()).collect()
    }

    pub fn take_wishes(&self, wishes: Wishes) {
        *self.wishes.lock().unwrap_or_else(PoisonError::into_inner) = Some(wishes);
    }

    pub fn wish(&self, wish: Wish) {
        let wishes = self.wishes.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(wishes) = wishes.as_ref() {
            wishes.send(wish);
        }
    }

    fn place_in_use(&self) -> Option<InUse> {
        let in_use = self.in_use.lock().unwrap_or_else(PoisonError::into_inner);
        in_use.clone()
    }

    /// The id of the server that new windows work on.
    pub fn in_use(&self) -> Option<String> {
        self.place_in_use().map(|(known, _)| known.id)
    }

    pub fn name_in_use(&self) -> Option<String> {
        self.place_in_use().map(|(known, _)| known.name)
    }

    /// Of new windows. Those that are open stay where they are.
    pub fn use_place(&self, place: Option<InUse>) {
        *self.in_use.lock().unwrap_or_else(PoisonError::into_inner) = place;
    }

    /// Calls `tell` after each window that gets its service.
    pub fn when_connected(&self, tell: impl Fn() + Send + Sync + 'static) {
        let mut connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *connected = Some(Box::new(tell));
    }

    /// Of the open windows that work where new ones do, the one in front last.
    pub fn clients(&self) -> Vec<Arc<dyn Client>> {
        let in_use = self.in_use();
        let services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
        let running = services.iter().filter_map(Weak::upgrade);
        let running = running.filter(|it| it.place == in_use);
        running.map(|it| it.client.clone()).collect()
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
