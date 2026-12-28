//! Which window a project opens in, and where a new window lies.

use std::path::Path;

use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, Global, MenuItem, Pixels, Point, Size,
    WeakEntity, Window, WindowId, point, px,
};
use tokio::sync::mpsc;
use uncut_model::is_same_folder;
use uncut_protocol::RecentProject;

use crate::app::{is_driven, open_in_new_window, open_window, open_window_then};
use crate::shell::menus::{NewProject, NewWindow, OpenProject, OpenRecent, with_folders};
use crate::shell::{Shell, choose_project, window_tabs};

/// How far a new window lies from the one in front.
const STEP: f32 = 28.0;

#[derive(Default)]
struct Shells(Vec<(AnyWindowHandle, WeakEntity<Shell>)>);

impl Global for Shells {}

/// What the app is asked for from outside its windows.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// A project, by its folder.
    Open(String),
    /// A window without a project.
    Window,
}

/// Takes wishes from any thread.
#[derive(Clone)]
pub struct Wishes(mpsc::UnboundedSender<Wish>);

impl Wishes {
    pub fn send(&self, wish: Wish) {
        self.0.send(wish).ok();
    }
}

/// What was asked for before there was a window.
struct Asked(Option<mpsc::UnboundedReceiver<Wish>>);

impl Global for Asked {}

pub fn add(shell: &Entity<Shell>, window: &Window, cx: &mut App) {
    let known = (window.window_handle(), shell.downgrade());
    cx.default_global::<Shells>().0.push(known);
    if let Some(asked) = cx.global_mut::<Asked>().0.take() {
        follow(asked, cx);
    }
}

/// The windows for projects that are open, the oldest first.
pub fn shells(cx: &App) -> Vec<(AnyWindowHandle, Entity<Shell>)> {
    let Some(shells) = cx.try_global::<Shells>() else {
        return Vec::new();
    };
    let shells = shells.0.iter();
    let shells = shells.filter_map(|(window, shell)| Some((*window, shell.upgrade()?)));
    shells.collect()
}

fn has(shell: &Entity<Shell>, dir: &str, cx: &App) -> bool {
    let session = shell.read(cx).models.session.read(cx);
    let known = [
        session.open().map(|open| open.snapshot.dir.as_str()),
        session.opening(),
    ];
    let mut known = known.into_iter().flatten();
    known.any(|known| is_same_folder(Path::new(known), Path::new(dir)))
}

fn is_empty(shell: &Entity<Shell>, cx: &App) -> bool {
    let session = shell.read(cx).models.session.read(cx);
    session.open().is_none() && !session.is_opening_any()
}

/// The windows without a project.
pub fn empty_windows(cx: &App) -> Vec<AnyWindowHandle> {
    let shells = shells(cx).into_iter();
    let empty = shells.filter(|(_, shell)| is_empty(shell, cx));
    empty.map(|(window, _)| window).collect()
}

/// A window that shows Welcome of the same computer as this one, beside it.
pub fn other_welcome(window: &Window, cx: &App) -> Option<(AnyWindowHandle, Entity<Shell>)> {
    let own = window.window_handle();
    let shells = shells(cx);
    let (_, this) = shells.iter().find(|(window, _)| *window == own)?;
    let computer = this.read(cx).computer(cx);
    let mut others = shells.iter().filter(|(window, _)| *window != own);
    let other =
        others.find(|(_, shell)| is_empty(shell, cx) && shell.read(cx).computer(cx) == computer);
    other.cloned()
}

/// Takes the window away. Where it was no tab, Welcome comes forward.
pub fn leave_to_welcome(window: &mut Window, cx: &mut App) {
    let is_tab = window_tabs::count(window) > 1;
    let welcome = other_welcome(window, cx);
    window.remove_window();
    let Some((window, shell)) = welcome else {
        return;
    };
    cx.defer(move |cx| {
        window
            .update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| shell.read_recents(window, cx));
            })
            .ok();
        if !is_tab {
            bring_forward(window, cx);
        }
    });
}

pub fn is_open_somewhere(dir: &str, cx: &App) -> bool {
    shells(cx).iter().any(|(_, shell)| has(shell, dir, cx))
}

/// Opens a project in the window that has it, else in an empty one, else in a new one. An empty
/// window that asks for it comes before the others.
pub fn open(dir: String, asks: Option<WindowId>, cx: &mut App) {
    cx.defer(move |cx| {
        let dir = folder_of(&dir);
        let shells = shells(cx);
        if let Some((window, _)) = shells.iter().find(|(_, shell)| has(shell, &dir, cx)) {
            bring_forward(*window, cx);
            return;
        }
        let first = asks.or_else(|| Some(cx.active_window()?.window_id()));
        let mut empty: Vec<_> = shells
            .iter()
            .filter(|(_, shell)| is_empty(shell, cx))
            .collect();
        empty.sort_by_key(|(window, _)| Some(window.window_id()) != first);
        let Some((window, shell)) = empty.first() else {
            open_in_new_window(dir, cx);
            return;
        };
        let session = shell.read(cx).models.session.clone();
        window
            .update(cx, |_, window, cx| {
                session.update(cx, |session, cx| session.open_at(dir, window, cx));
            })
            .ok();
        bring_forward(*window, cx);
    });
}

fn bring_forward(window: AnyWindowHandle, cx: &mut App) {
    if is_driven(cx) {
        return;
    }
    window
        .update(cx, |_, window, _| window.activate_window())
        .ok();
    cx.activate(true);
}

/// The project's folder, also when a file in it was chosen.
fn folder_of(path: &str) -> String {
    let path = path.strip_suffix('/').unwrap_or(path);
    let whole = Path::new(path);
    let folder = match whole.is_file() {
        true => whole.parent().unwrap_or(whole),
        false => whole,
    };
    let real = folder.canonicalize();
    let folder = real.as_deref().unwrap_or(folder);
    folder.display().to_string()
}

/// "file:///Users/me/Film%20one.uncut/" is "/Users/me/Film one.uncut".
fn path_of(address: &str) -> Option<String> {
    let path = address.strip_prefix("file://")?;
    let path = &path[path.find('/')?..];
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [first, after @ ..] = rest {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| u8::from_str_radix(str::from_utf8(code).ok()?, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(bytes).ok()
}

/// Listens to what Finder and the Dock ask to open. This can come before the app has started.
pub fn listen(app: &gpui::Application) -> (Wishes, mpsc::UnboundedReceiver<Wish>) {
    let (send, receive) = mpsc::unbounded_channel();
    let wishes = Wishes(send);
    let finder = wishes.clone();
    app.on_open_urls(move |addresses| {
        for path in addresses.iter().filter_map(|address| path_of(address)) {
            finder.send(Wish::Open(path));
        }
    });
    app.on_reopen(come_back);
    (wishes, receive)
}

/// After a click in the Dock while no window shows. macOS brings the ones in the Dock back itself.
pub fn come_back(cx: &mut App) {
    if shells(cx).is_empty() {
        open_window(cx);
    }
}

pub fn install(asked: mpsc::UnboundedReceiver<Wish>, cx: &mut App) {
    cx.set_global(Asked(Some(asked)));
    cx.on_action(|recent: &OpenRecent, cx| open(recent.dir.clone(), None, cx));
    cx.on_action(|_: &NewProject, cx| {
        in_a_window(cx, |shell, window, cx| shell.new_project(window, cx));
    });
    cx.on_action(|_: &OpenProject, cx| {
        in_a_window(cx, |_, window, cx| choose_project(window, cx));
    });
}

/// For the menu bar while none of the windows for projects is in front.
fn in_a_window(cx: &mut App, run: fn(&mut Shell, &mut Window, &mut Context<Shell>)) {
    let run_in_last = move |cx: &mut App| {
        let Some((window, shell)) = shells(cx).pop() else {
            return;
        };
        bring_forward(window, cx);
        window
            .update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| run(shell, window, cx));
            })
            .ok();
    };
    cx.defer(move |cx| match shells(cx).is_empty() {
        true => open_window_then(run_in_last, cx),
        false => run_in_last(cx),
    });
}

fn follow(mut asked: mpsc::UnboundedReceiver<Wish>, cx: &App) {
    cx.spawn(async move |cx| {
        while let Some(wish) = asked.recv().await {
            cx.update(|cx| match wish {
                Wish::Open(dir) => open(dir, None, cx),
                Wish::Window => open_window(cx),
            });
        }
    })
    .detach();
}

pub fn show_in_dock(recents: &[RecentProject], cx: &App) {
    const MOST: usize = 10;
    let recents = recents.iter().filter(|project| !project.missing).take(MOST);
    let mut items: Vec<MenuItem> = with_folders(recents.collect())
        .into_iter()
        .map(|(name, dir)| MenuItem::action(name, OpenRecent { dir }))
        .collect();
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::action("New Window", NewWindow));
    cx.set_dock_menu(items);
}

/// Where the next window lies: a step down and to the right of the one in front, or back at the
/// corner of the screen when it wouldn't fit there.
pub fn beside_front(size: Size<Pixels>, cx: &mut App) -> Option<Bounds<Pixels>> {
    let front = cx.active_window()?;
    let (front, screen) = front
        .update(cx, |_, window, cx| {
            Some((window.bounds(), window.display(cx)?.visible_bounds()))
        })
        .ok()??;
    Some(Bounds::new(stepped(front.origin, size, screen), size))
}

fn stepped(front: Point<Pixels>, size: Size<Pixels>, screen: Bounds<Pixels>) -> Point<Pixels> {
    let next = front + point(px(STEP), px(STEP));
    let end = next + point(size.width, size.height);
    let across = match end.x <= screen.right() {
        true => next.x,
        false => screen.left(),
    };
    let down = match end.y <= screen.bottom() {
        true => next.y,
        false => screen.top(),
    };
    point(across, down)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn a_folder_from_finder_is_a_path() {
        let path = path_of("file:///Users/me/Film%20one%C5%82.uncut/");
        assert_eq!(path.as_deref(), Some("/Users/me/Film oneł.uncut/"));
        assert_eq!(path_of("https://uncut.example/film"), None);
        assert_eq!(folder_of("/nowhere/Film.uncut/"), "/nowhere/Film.uncut");
    }

    #[test]
    fn new_windows_step_down_until_the_screen_ends() {
        let screen = Bounds::new(point(px(0.0), px(30.0)), size(px(1000.0), px(800.0)));
        let window = size(px(600.0), px(500.0));
        let next = stepped(point(px(100.0), px(100.0)), window, screen);
        assert_eq!(next, point(px(128.0), px(128.0)));
        let next = stepped(point(px(380.0), px(310.0)), window, screen);
        assert_eq!(next, point(px(0.0), px(30.0)));
    }
}
