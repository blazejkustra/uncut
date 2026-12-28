//! The test driver: real input, the tree VoiceOver reads, and pictures of the window, over a local
//! socket. It works on a locked Mac whose display sleeps, where macOS asks for no frames.

mod clock;
mod focus;
mod requests;
mod server;
mod state;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AsyncApp, ClipboardEntry, ClipboardItem, Entity, ExternalPaths,
    FileDropEvent, Global, Image, ImageFormat, OwnedMenu, OwnedMenuItem, PlatformInput, Window,
    point, px,
};
use image::RgbaImage;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::host_of_app;
use crate::clipboard::import_copied;
use crate::host::{WindowHost, WindowView};
use crate::settings::Settings;
use crate::shell::record::Bar;
use crate::shell::{Shell, paste_footage};

pub use requests::Watched;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Held {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Pointer {
    Move,
    Down,
    Drag,
    Up,
    RightDown,
    RightUp,
    MiddleDown,
    MiddleDrag,
    MiddleUp,
}

/// Input to one window and what it tells VoiceOver. Main thread only.
pub trait Hands {
    fn pointer(&self, kind: Pointer, at: (f64, f64), clicks: isize, held: Held);
    fn scroll(&self, at: (f64, f64), by: (i32, i32), held: Held);
    /// A physical key, as macOS numbers them.
    fn key(&self, code: u16, held: Held);
    fn text(&self, text: &str);
    fn resize(&self, width: f64, height: f64);
    /// With the windows, which macOS adds.
    fn window_menu(&self) -> Vec<String>;
    /// By another tab.
    fn is_covered(&self) -> bool;
    /// What macOS does itself, as "mergeAllWindows:". False when nothing here takes it.
    fn perform(&self, action: &str) -> bool;
    /// JSON objects with depth, role, name, value and place.
    fn tree(&self) -> Vec<Value>;
    /// The window as Core Animation puts all of its layers together.
    fn picture(&self) -> Option<RgbaImage>;
    fn screen_is_on(&self) -> bool;
    /// The processor time this process has used.
    fn processor_time(&self) -> Duration;
}

/// One line of the socket.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
enum Order {
    Tree,
    State,
    Pointer {
        kind: Pointer,
        x: f64,
        y: f64,
        #[serde(default = "one")]
        clicks: isize,
        #[serde(default)]
        held: Held,
        /// Draws once and answers with the milliseconds that took, for moves in quick succession.
        #[serde(default)]
        at_once: bool,
    },
    Scroll {
        x: f64,
        y: f64,
        #[serde(default)]
        across: i32,
        #[serde(default)]
        down: i32,
        #[serde(default)]
        held: Held,
    },
    Key {
        code: u16,
        #[serde(default)]
        held: Held,
    },
    Type {
        text: String,
    },
    Drop {
        x: f64,
        y: f64,
        paths: Vec<String>,
        /// Leaves the files over the window.
        #[serde(default)]
        hovers: bool,
    },
    /// Pastes into the composer what Finder or a screenshot would leave on the clipboard, which
    /// stays the user's.
    Paste {
        #[serde(default)]
        paths: Vec<String>,
        /// A PNG file whose picture is pasted without its path.
        #[serde(default)]
        picture: Option<String>,
        /// Into the project instead, as when no field has the focus.
        #[serde(default)]
        outside: bool,
    },
    Resize {
        width: f64,
        height: f64,
    },
    /// Whether panels, sheets and toasts move, or are at their end at once.
    Motion {
        on: bool,
    },
    /// Takes the focus from the field that is typed in, and with it the blinking caret.
    LeaveField,
    /// What Finder does after a double click.
    Open {
        path: String,
    },
    Menus,
    Menu {
        menu: String,
        item: String,
    },
    WindowMenu,
    Perform {
        action: String,
    },
    WaitIdle,
    Screenshot {
        path: String,
        /// Takes it with things still on their way.
        #[serde(default)]
        now: bool,
    },
    /// Scrolls there and back again and times each frame.
    Frames {
        count: usize,
        x: f64,
        y: f64,
        #[serde(default)]
        across: i32,
        #[serde(default)]
        down: i32,
        #[serde(default)]
        held: Held,
    },
    /// Leaves the app alone and says what it did meanwhile.
    Rest {
        seconds: f64,
    },
    /// Milliseconds until something a person waits for is painted.
    Time {
        what: clock::Timed,
    },
    /// Follows the playback to its end.
    WatchPlay,
    /// One request to the service, with the milliseconds until its answer.
    Call {
        method: String,
        #[serde(default)]
        payload: Value,
    },
    Windows,
    /// A click on the app's icon while none of its windows shows.
    Dock,
    Quit,
}

fn one() -> isize {
    1
}

#[derive(Clone)]
enum Shown {
    Project(Entity<Shell>),
    Recorder(Entity<Bar>),
    Settings(Entity<Settings>),
}

impl Shown {
    fn state(&self, window: &mut Window, cx: &mut App) -> Value {
        match self {
            Self::Project(shell) => shell.update(cx, |shell, cx| state::of(shell, window, cx)),
            Self::Recorder(bar) => bar.read(cx).state(cx),
            Self::Settings(settings) => state::of_settings(settings.read(cx), cx),
        }
    }

    fn waiting_for(&self, cx: &App) -> Vec<&'static str> {
        match self {
            Self::Project(shell) => state::waiting_for(shell.read(cx), cx),
            Self::Recorder(_) | Self::Settings(_) => Vec::new(),
        }
    }

    /// Until the player has drawn the frame it is at.
    fn wait_for_picture(&self, cx: &App) {
        if let Self::Project(shell) = self {
            shell
                .read(cx)
                .models
                .transport
                .read(cx)
                .player()
                .last_picture();
        }
    }

    fn draws(&self, cx: &App) -> Value {
        match self {
            Self::Project(shell) => state::draws(shell.read(cx), cx),
            Self::Recorder(_) => json!({}),
            Self::Settings(settings) => json!({ "window": settings.read(cx).draws }),
        }
    }
}

struct Driven {
    shown: Shown,
    window: AnyWindowHandle,
    view: WindowView,
    host: Rc<dyn WindowHost>,
    hands: Rc<dyn Hands>,
    has_tree: Cell<bool>,
}

#[derive(Default)]
struct Windows(Rc<RefCell<Vec<Rc<Driven>>>>);

impl Global for Windows {}

pub fn add_window(shell: &Entity<Shell>, view: WindowView, window: &Window, cx: &mut App) {
    let host = shell.read(cx).models.host.clone();
    add(Shown::Project(shell.clone()), host, view, window, cx);
}

pub fn add_settings(settings: &Entity<Settings>, view: WindowView, window: &Window, cx: &mut App) {
    let host = host_of_app(cx);
    add(Shown::Settings(settings.clone()), host, view, window, cx);
}

pub fn add_recorder(bar: &Entity<Bar>, view: WindowView, window: &Window, cx: &mut App) {
    let host = host_of_app(cx);
    add(Shown::Recorder(bar.clone()), host, view, window, cx);
}

fn add(shown: Shown, host: Rc<dyn WindowHost>, view: WindowView, window: &Window, cx: &mut App) {
    let driven = Driven {
        shown,
        window: window.window_handle(),
        view,
        hands: host.hands(view).into(),
        host,
        has_tree: Cell::new(false),
    };
    let windows = cx.default_global::<Windows>().0.clone();
    windows.borrow_mut().push(Rc::new(driven));
}

const FRAME: Duration = Duration::from_micros(16_667);
/// Long enough for what a step started to come back to the main thread.
const TURN: Duration = Duration::from_millis(2);
/// Turns without work after which nothing is on its way.
const QUIET_TURNS: usize = 6;
const LONGEST_WAIT: Duration = Duration::from_secs(30);

pub fn listen(socket: &Path, cx: &mut App) {
    let mut orders = server::open(socket);
    let windows = cx.default_global::<Windows>().0.clone();
    cx.spawn(async move |cx| {
        while let Some((line, answer)) = orders.recv().await {
            let reply = match serde_json::from_str::<Order>(&line) {
                Ok(order) => obey(order, &windows, cx).await,
                Err(error) => Err(error.to_string()),
            };
            let reply = match reply {
                Ok(value) => json!({ "ok": value }),
                Err(error) => json!({ "error": error }),
            };
            answer.send(reply.to_string()).ok();
        }
    })
    .detach();
}

type Reply = Result<Value, String>;

async fn obey(order: Order, windows: &RefCell<Vec<Rc<Driven>>>, cx: &mut AsyncApp) -> Reply {
    windows.borrow_mut().retain(|driven| driven.is_alive(cx));
    let count = windows.borrow().len();
    match order {
        Order::Windows => return Ok(json!(count)),
        Order::Dock => {
            cx.update(crate::routing::come_back);
            return Ok(Value::Null);
        }
        Order::Quit => {
            cx.update(|cx| cx.quit());
            return Ok(Value::Null);
        }
        _ => {}
    }
    let is_in_sight = |driven: &&Rc<Driven>| !driven.hands.is_covered();
    let newest = windows.borrow().iter().rev().find(is_in_sight).cloned();
    let driven = newest.ok_or("No window is open")?;
    driven.obey(order, cx).await
}

impl Driven {
    async fn obey(&self, order: Order, cx: &mut AsyncApp) -> Reply {
        let hands = &self.hands;
        match order {
            Order::Tree => {
                self.turn_tree_on(cx).await;
                self.turn(cx).await;
                let mut tree = self.hands.tree();
                let known = self.see(cx, |_, window, _| window.debug_a11y_tree_json())?;
                if let Some(known) = known {
                    focus::mark(&mut tree, &known);
                }
                return Ok(tree.into());
            }
            Order::State => return self.see(cx, Shown::state),
            Order::Pointer {
                kind,
                x,
                y,
                clicks,
                held,
                at_once,
            } => {
                let start = Instant::now();
                hands.pointer(kind, (x, y), clicks, held);
                if at_once {
                    return Ok(self.draw_at_once(start, cx));
                }
            }
            Order::Scroll {
                x,
                y,
                across,
                down,
                held,
            } => hands.scroll((x, y), (across, down), held),
            Order::Key { code, held } => hands.key(code, held),
            Order::Type { text } => hands.text(&text),
            Order::Drop {
                x,
                y,
                paths,
                hovers,
            } => self.drop_files((x, y), &paths, hovers, cx)?,
            Order::Paste {
                paths,
                picture,
                outside,
            } => self.paste(&paths, picture.as_deref(), outside, cx)?,
            Order::Resize { width, height } => hands.resize(width, height),
            Order::Motion { on } => cx.update(|cx| cx.set_reduce_motion(!on)),
            Order::LeaveField => self.see(cx, |_, window, cx| window.blur(cx))?,
            Order::Open { path } => cx.update(|cx| crate::routing::open(path, None, cx)),
            Order::Menus => return self.menus(cx),
            Order::WindowMenu => return Ok(json!(hands.window_menu())),
            Order::Perform { action } => return Ok(json!(hands.perform(&action))),
            Order::Menu { menu, item } => self.choose(&menu, &item, cx)?,
            Order::WaitIdle => return self.wait_idle(cx).await,
            Order::Screenshot { path, now } => return self.screenshot(&path, now, cx).await,
            Order::Frames {
                count,
                x,
                y,
                across,
                down,
                held,
            } => {
                let step = (across, down);
                return self.time_frames(count, (x, y), step, held, cx).await;
            }
            Order::Rest { seconds } => return self.rest(seconds, cx).await,
            Order::Time { what } => return self.time(what, cx).await,
            Order::WatchPlay => return self.watch_play(cx).await,
            Order::Call { method, payload } => return self.call(&method, payload, cx).await,
            Order::Windows | Order::Dock | Order::Quit => {}
        }
        self.turn(cx).await;
        self.turn(cx).await;
        Ok(Value::Null)
    }

    /// GPUI makes the tree with the first frames after someone asked for it.
    async fn turn_tree_on(&self, cx: &mut AsyncApp) {
        if self.has_tree.replace(true) {
            return;
        }
        self.hands.tree();
        for _ in 0..2 {
            cx.background_executor().timer(FRAME).await;
            self.host.draw_now(self.view);
        }
    }

    fn see<T>(
        &self,
        cx: &mut AsyncApp,
        look: impl FnOnce(&Shown, &mut Window, &mut App) -> T,
    ) -> Result<T, String> {
        self.window
            .update(cx, |_, window, cx| look(&self.shown, window, cx))
            .map_err(|error| error.to_string())
    }

    /// GPUI draws outside of any update of the app, so this never runs inside `see`.
    ///
    /// Draws what the step before changed. False when that was nothing.
    async fn turn(&self, cx: &mut AsyncApp) -> bool {
        cx.background_executor().timer(TURN).await;
        let is_dirty = self.is_dirty(cx);
        if is_dirty {
            self.host.draw_now(self.view);
        }
        is_dirty
    }

    fn draw_at_once(&self, start: Instant, cx: &mut AsyncApp) -> Value {
        if self.is_dirty(cx) {
            self.host.draw_now(self.view);
        }
        json!({ "ms": start.elapsed().as_secs_f64() * 1000.0 })
    }

    fn is_alive(&self, cx: &mut AsyncApp) -> bool {
        self.window.update(cx, |_, _, _| ()).is_ok()
    }

    fn is_dirty(&self, cx: &mut AsyncApp) -> bool {
        let id = self.window.window_id().as_u64();
        let state = cx.update(|cx| cx.debug_state());
        let windows = state["windows"].as_array().cloned().unwrap_or_default();
        let own = windows.iter().find(|window| window["id"] == json!(id));
        own.is_some_and(|window| {
            let frame = &window["frame"];
            frame["dirty"] == json!(true)
                || frame["needs_present"] == json!(true)
                || frame["next_frame_callbacks"] != json!(0)
        })
    }

    async fn wait_idle(&self, cx: &mut AsyncApp) -> Reply {
        let start = Instant::now();
        let mut quiet = 0;
        while quiet < QUIET_TURNS {
            let has_drawn = self.turn(cx).await;
            let mut waits = requests::on_their_way();
            waits.extend(self.see(cx, |shown, _, cx| shown.waiting_for(cx))?);
            if start.elapsed() > LONGEST_WAIT {
                let what = if waits.is_empty() {
                    "it draws again and again".to_string()
                } else {
                    format!("it waits for {}", waits.join(", "))
                };
                return Err(format!("The window never came to rest: {what}"));
            }
            quiet = if has_drawn || !waits.is_empty() {
                0
            } else {
                quiet + 1
            };
            if has_drawn && self.is_dirty(cx) {
                cx.background_executor().timer(FRAME).await;
            }
        }
        Ok(json!({ "after_ms": start.elapsed().as_millis() as u64 }))
    }

    async fn screenshot(&self, path: &str, now: bool, cx: &mut AsyncApp) -> Reply {
        if !now {
            self.wait_idle(cx).await.ok();
        }
        // The layer has it as soon as the player has answered.
        self.see(cx, |shown, _, cx| shown.wait_for_picture(cx))?;
        let picture = self.hands.picture().ok_or("The window has no layers")?;
        picture.save(path).map_err(|error| error.to_string())?;
        let (width, height) = picture.dimensions();
        let screen = if self.hands.screen_is_on() {
            "on"
        } else {
            "off"
        };
        Ok(json!({ "path": path, "width": width, "height": height, "screen": screen }))
    }

    /// Scrolls there and back, and times each frame.
    async fn time_frames(
        &self,
        count: usize,
        at: (f64, f64),
        (across, down): (i32, i32),
        held: Held,
        cx: &mut AsyncApp,
    ) -> Reply {
        let mut times = Vec::with_capacity(count);
        let before = self.see(cx, |shown, _, cx| shown.draws(cx))?;
        for index in 0..count {
            let way = if index < count / 2 { 1 } else { -1 };
            self.hands.scroll(at, (across * way, down * way), held);
            cx.background_executor().timer(FRAME / 2).await;
            let start = Instant::now();
            self.host.draw_now(self.view);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let after = self.see(cx, |shown, _, cx| shown.draws(cx))?;
        times.sort_by(f64::total_cmp);
        let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
        Ok(json!({
            "count": count, "median_ms": at(0.5), "p95_ms": at(0.95), "most_ms": at(1.0),
            "before": before, "after": after,
        }))
    }

    /// Looks once a second, as each look costs time too.
    async fn rest(&self, seconds: f64, cx: &mut AsyncApp) -> Reply {
        let (draws, time) = (
            self.see(cx, |shown, _, cx| shown.draws(cx))?,
            self.hands.processor_time(),
        );
        let start = Instant::now();
        let mut wanted = 0;
        while start.elapsed().as_secs_f64() < seconds {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if self.is_dirty(cx) {
                wanted += 1;
                self.host.draw_now(self.view);
            }
        }
        let used = self.hands.processor_time().saturating_sub(time);
        let whole = start.elapsed();
        Ok(json!({
            "seconds": whole.as_secs_f64(),
            "processor_ms": used.as_secs_f64() * 1000.0,
            "percent_of_a_core": used.as_secs_f64() / whole.as_secs_f64() * 100.0,
            "seconds_with_a_wanted_frame": wanted,
            "before": draws,
            "after": self.see(cx, |shown, _, cx| shown.draws(cx))?,
        }))
    }

    fn drop_files(
        &self,
        at: (f64, f64),
        paths: &[String],
        hovers: bool,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let position = point(px(at.0 as f32), px(at.1 as f32));
        let paths = ExternalPaths(paths.iter().map(Into::into).collect());
        let mut events = vec![
            FileDropEvent::Entered { position, paths },
            FileDropEvent::Pending { position },
        ];
        if !hovers {
            events.push(FileDropEvent::Submit { position });
        }
        for event in events {
            self.see(cx, |_, window, cx| {
                window.dispatch_event(PlatformInput::FileDrop(event), cx);
            })?;
        }
        Ok(())
    }

    fn paste(
        &self,
        paths: &[String],
        picture: Option<&str>,
        outside: bool,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let files = paths.iter().map(Into::into).collect();
        let mut entries = vec![ClipboardEntry::ExternalPaths(ExternalPaths(files))];
        if let Some(picture) = picture {
            let bytes = std::fs::read(picture).map_err(|error| error.to_string())?;
            let picture = Image::from_bytes(ImageFormat::Png, bytes);
            entries = vec![ClipboardEntry::Image(picture)];
        }
        let item = ClipboardItem { entries };
        self.see(cx, |shown, window, cx| {
            if let Shown::Project(shell) = shown {
                if !shell.read(cx).is_open(cx) {
                    let welcome = shell.read(cx).start_page().clone();
                    paste_footage(&item, &welcome, window, cx);
                    return;
                }
                if outside {
                    let models = shell.read(cx).models.clone();
                    import_copied(Some(item), &models, window, cx);
                    return;
                }
                shell.read(cx).composer(cx).update(cx, |composer, cx| {
                    composer.paste(&item, window, cx);
                });
            }
        })
    }

    /// Chooses an item of the menu bar, as long as macOS would let the user.
    fn choose(&self, menu: &str, item: &str, cx: &mut AsyncApp) -> Result<(), String> {
        let menus = cx.update(|cx| cx.get_menus()).unwrap_or_default();
        let items = menus.into_iter().filter(|it| it.name == menu);
        let mut items = items.flat_map(|it| it.items).flat_map(with_submenu);
        let found = items.find_map(|it| match it {
            OwnedMenuItem::Action {
                name,
                action,
                disabled: false,
                ..
            } if name == item => Some(action),
            _ => None,
        });
        let action = found.ok_or(format!("No item {item:?} to choose in {menu:?}"))?;
        self.see(cx, |_, window, cx| window.is_action_available(&*action, cx))?
            .then_some(())
            .ok_or(format!("{item:?} is off"))?;
        self.window
            .update(cx, |_, window, cx| window.dispatch_action(action, cx))
            .map_err(|error| error.to_string())
    }

    fn menus(&self, cx: &mut AsyncApp) -> Reply {
        let menus = cx.update(|cx| cx.get_menus()).unwrap_or_default();
        self.see(cx, |_, window, cx| {
            let menus = menus.iter().map(|menu| describe(menu, window, cx));
            menus.collect()
        })
    }
}

fn with_submenu(item: OwnedMenuItem) -> Vec<OwnedMenuItem> {
    match item {
        OwnedMenuItem::Submenu(menu) => menu.items,
        item => vec![item],
    }
}

fn describe(menu: &OwnedMenu, window: &Window, cx: &App) -> Value {
    let of = |item: &OwnedMenuItem| match item {
        OwnedMenuItem::Separator => Value::Null,
        OwnedMenuItem::Submenu(menu) => describe(menu, window, cx),
        OwnedMenuItem::SystemMenu(menu) => json!({ "name": menu.name.to_string() }),
        OwnedMenuItem::Action {
            name,
            action,
            disabled,
            ..
        } => {
            let is_on = !disabled && window.is_action_available(&**action, cx);
            json!({ "name": name, "on": is_on })
        }
    };
    let items: Vec<Value> = menu.items.iter().map(of).collect();
    json!({ "name": menu.name.to_string(), "items": items })
}
