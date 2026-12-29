//! The menu bar and the keys that belong to it. What is in it comes from the table of `crate::menus`.

use std::collections::BTreeSet;
use std::path::Path;

use gpui::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Menu, MenuItem, OsAction,
    SharedString, SystemMenuType, Window, WindowId, actions,
};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use uncut_protocol::RecentProject;

use super::naming::short_path;
use crate::desk::Models;
use crate::keymap::Choice;
use crate::layout::{Panel, ViewKind};
use crate::leaving::{self, close_project};
use crate::menus::{Act, Key, key_text};
use crate::parts::{Entry, Item};
use crate::preferences::preferences;
use crate::settings::{Page, open_settings};
use crate::updates;

actions!(
    uncut,
    [
        About,
        CheckForUpdates,
        Settings,
        AgentsAndSetup,
        SetUp,
        Environments,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
        NewProject,
        NewWindow,
        OpenProject,
        CloseProject,
        Minimise,
        Zoom,
        BringAllToFront,
        Find,
    ]
);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = uncut, no_json)]
pub struct OpenRecent {
    pub dir: String,
}

/// One act of the table. It carries its key, because the menu bar finds the key of an action by
/// its value and keeps the first it was given.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = uncut, no_json)]
pub struct Do {
    pub act: Act,
    key: SharedString,
}

/// What the menu bar depends on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    pub is_open: bool,
    pub view: ViewKind,
    pub library: bool,
    pub inspector: bool,
    pub chat: bool,
    pub timeline: bool,
}

#[derive(Default)]
struct Shown {
    recents: Vec<RecentProject>,
    front: Bar,
    /// In the order they opened.
    windows: Vec<u64>,
    active: Option<u64>,
    keymap: Choice,
    has_environments: bool,
    /// Keys the menu bar knows, though the window runs them.
    taught: BTreeSet<SharedString>,
}

impl Global for Shown {}

/// Every window's outermost element has this context.
pub const CONTEXT: &str = "Uncut";
/// No element has it, so that a key only shows in the menu bar.
const SHOWN_ONLY: &str = "InTheMenuBar";

/// A key as GPUI names it: "⇧⌘K" is "shift-cmd-k".
fn stroke(key: &str) -> String {
    let named = |sign: char| match sign {
        '⌃' => "ctrl-".to_string(),
        '⌥' => "alt-".to_string(),
        '⇧' => "shift-".to_string(),
        '⌘' => "cmd-".to_string(),
        '⌫' => "backspace".to_string(),
        '−' => "-".to_string(),
        sign => sign.to_lowercase().to_string(),
    };
    key.chars().map(named).collect()
}

fn doing(act: Act, cx: &App) -> Do {
    let key = Some(key_text(act, cx)).filter(|key| key.contains('⌘'));
    Do {
        act,
        key: key.unwrap_or_default(),
    }
}

fn binding(key: &str, does: Do, context: &str, cx: &App) -> Option<KeyBinding> {
    let context = KeyBindingContextPredicate::parse(context).ok()?;
    let context = Some(context.into());
    KeyBinding::load(&stroke(key), Box::new(does), context, false, None, cx).ok()
}

/// The menu's own keys of the table. The kit has actions of its own for the clipboard.
fn bind_acts(cx: &mut App) {
    let is_of_the_kit = |act: &Act| {
        matches!(
            act,
            Act::Cut | Act::Copy | Act::Paste | Act::SelectAll | Act::Close
        )
    };
    let acts = Act::ALL.iter().filter(|act| !is_of_the_kit(act));
    let keys = acts.filter_map(|act| match act.row().key {
        Key::Menu(key) => binding(key, doing(*act, cx), CONTEXT, cx),
        _ => None,
    });
    let keys: Vec<_> = keys.collect();
    cx.bind_keys(keys);
}

pub fn install(cx: &mut App) {
    const OUTSIDE_FIELDS: Option<&str> = Some("Uncut && !Input");
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-n", NewProject, None),
        KeyBinding::new("shift-cmd-n", NewWindow, None),
        KeyBinding::new("cmd-o", OpenProject, None),
        KeyBinding::new("cmd-w", CloseProject, None),
        KeyBinding::new("cmd-m", Minimise, None),
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-f", Find, Some("Settings")),
        KeyBinding::new("cmd-z", Undo, OUTSIDE_FIELDS),
        KeyBinding::new("shift-cmd-z", Redo, OUTSIDE_FIELDS),
        KeyBinding::new("cmd-x", Cut, OUTSIDE_FIELDS),
        KeyBinding::new("cmd-c", Copy, OUTSIDE_FIELDS),
        KeyBinding::new("cmd-v", Paste, OUTSIDE_FIELDS),
        KeyBinding::new("cmd-a", SelectAll, OUTSIDE_FIELDS),
    ]);
    bind_acts(cx);
    cx.on_action(|_: &Quit, cx| cx.defer(leaving::quit));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &BringAllToFront, cx| cx.activate(true));
    cx.on_action(|_: &NewWindow, cx| cx.defer(crate::app::open_window));
    cx.on_action(|_: &CheckForUpdates, cx| updates::check_now(cx));
    cx.on_action(|_: &Settings, cx| open_settings(Page::General, cx));
    cx.on_action(|_: &AgentsAndSetup, cx| open_settings(Page::Agent, cx));
    cx.on_action(|_: &Environments, cx| open_settings(Page::Environments, cx));
    super::help::install(cx);
    cx.set_global(Shown::default());
    draw(cx);
}

pub fn show_recents(recents: &[RecentProject], cx: &mut App) {
    if cx.global::<Shown>().recents != recents {
        cx.global_mut::<Shown>().recents = recents.to_vec();
        draw(cx);
        crate::routing::show_in_dock(recents, cx);
    }
}

/// Follows the window in front.
pub fn show_front(front: Bar, window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id().as_u64();
    let shown = cx.global_mut::<Shown>();
    if shown.front != front || shown.active != Some(id) {
        shown.front = front;
        shown.active = Some(id);
        draw(cx);
    }
}

/// The test driver's windows are never active. It works in the one that opened last.
pub fn is_newest(window: &Window, cx: &App) -> bool {
    let id = window.window_handle().window_id().as_u64();
    let newest = cx.global::<Shown>().windows.last();
    newest.is_none_or(|newest| *newest == id)
}

pub fn note_window(id: WindowId, is_open: bool, cx: &mut App) {
    let id = id.as_u64();
    let windows = &mut cx.global_mut::<Shown>().windows;
    windows.retain(|it| *it != id || is_open);
    if is_open && !windows.contains(&id) {
        windows.push(id);
    }
}

/// Shows the keys the user chose, and Environments once it is on in Labs.
pub fn show_preferences(cx: &mut App) {
    let preferences = preferences(cx);
    let (keymap, environments) = (preferences.keymap.clone(), preferences.shows_environments);
    let shown = cx.global_mut::<Shown>();
    if shown.keymap != keymap || shown.has_environments != environments {
        shown.keymap = keymap;
        shown.has_environments = environments;
        draw(cx);
    }
}

pub fn draw(cx: &mut App) {
    teach_keys(cx);
    let menus = menus(cx.global::<Shown>(), cx);
    cx.set_menus(menus);
}

/// The keymap runs in the window, which knows what is typed in. The menu bar only shows it.
fn teach_keys(cx: &mut App) {
    for act in Act::ALL {
        let named = doing(*act, cx);
        let is_chosen = matches!(act.row().key, Key::Of(_)) && !named.key.is_empty();
        let known = SharedString::from(format!("{act:?} {}", named.key));
        if is_chosen && cx.global_mut::<Shown>().taught.insert(known) {
            let key = named.key.clone();
            cx.bind_keys(binding(&key, named, SHOWN_ONLY, cx));
        }
    }
}

/// As macOS writes the entries of the menu bar: "Delete and Close the Gap".
fn in_capitals(name: &str) -> String {
    const SMALL: [&str; 10] = [
        "a", "and", "at", "from", "in", "of", "on", "the", "to", "with",
    ];
    let last = name.split(' ').count() - 1;
    let word = |(index, word): (usize, &str)| {
        let mut letters = word.chars();
        match letters.next() {
            Some(first) if index == 0 || index == last || !SMALL.contains(&word) => {
                first.to_uppercase().chain(letters).collect()
            }
            _ => word.to_string(),
        }
    };
    let words: Vec<String> = name.split(' ').enumerate().map(word).collect();
    words.join(" ")
}

/// The name of each project and its folder. Those that share a name say where they are.
pub fn with_folders(projects: Vec<&RecentProject>) -> Vec<(String, String)> {
    let named = projects.iter().map(|project| {
        let is_shared = projects.iter().filter(|it| it.name == project.name).count() > 1;
        let name = match (is_shared, Path::new(&project.dir).parent()) {
            (true, Some(folder)) => {
                let folder = short_path(&folder.display().to_string(), None);
                format!("{}, in {folder}", project.name)
            }
            _ => project.name.clone(),
        };
        (name, project.dir.clone())
    });
    named.collect()
}

fn recent_menu(recents: &[RecentProject]) -> Menu {
    let named = with_folders(recents.iter().collect());
    let open = |(name, dir): (String, String)| MenuItem::action(name, OpenRecent { dir });
    let nothing = || {
        let dir = String::new();
        MenuItem::action("No recent projects", OpenRecent { dir }).disabled(true)
    };
    let items = match recents.is_empty() {
        true => vec![nothing()],
        false => named.into_iter().map(open).collect(),
    };
    Menu {
        name: "Open Recent".into(),
        items,
        disabled: false,
    }
}

fn check_for_updates(locked: Option<SharedString>) -> MenuItem {
    let name = match &locked {
        Some(reason) => format!("Check for Updates ({reason})"),
        None => "Check for Updates…".to_string(),
    };
    MenuItem::action(name, CheckForUpdates).disabled(locked.is_some())
}

fn app_menu(has_environments: bool, no_updates: Option<SharedString>) -> Vec<MenuItem> {
    let line = MenuItem::separator;
    let mut items = vec![
        MenuItem::action("About Uncut", About),
        check_for_updates(no_updates),
        line(),
        MenuItem::action("Settings…", Settings),
        MenuItem::action("Agents and Setup…", AgentsAndSetup),
    ];
    items.extend(has_environments.then(|| MenuItem::action("Environments…", Environments)));
    items.extend([
        line(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        line(),
        MenuItem::action("Hide Uncut", Hide),
        MenuItem::action("Hide Others", HideOthers),
        MenuItem::action("Show All", ShowAll),
        line(),
        MenuItem::action("Quit Uncut", Quit),
    ]);
    items
}

/// macOS adds what it has for tabs, and the list of the windows.
fn window_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::action("Minimise", Minimise),
        MenuItem::action("Zoom", Zoom),
        MenuItem::separator(),
        MenuItem::action("Bring All to Front", BringAllToFront),
    ]
}

fn menus(shown: &Shown, cx: &App) -> Vec<Menu> {
    let front = &shown.front;
    let line = MenuItem::separator;
    let menu = |name: &'static str, items: Vec<MenuItem>| Menu {
        name: name.into(),
        items,
        disabled: false,
    };
    let act = |act: Act| {
        MenuItem::action(in_capitals(act.row().name), doing(act, cx)).disabled(!front.is_open)
    };
    let ticked = |it: Act, is_on: bool| act(it).checked(front.is_open && is_on);
    let close = match front.is_open {
        true => "Close Project",
        false => "Close Window",
    };
    vec![
        menu(
            "Uncut",
            app_menu(
                preferences(cx).shows_environments,
                updates::updates(cx).read(cx).locked(),
            ),
        ),
        menu(
            "File",
            vec![
                MenuItem::action("New Project…", NewProject),
                MenuItem::action("New Window", NewWindow),
                line(),
                MenuItem::action("Open…", OpenProject),
                MenuItem::submenu(recent_menu(&shown.recents)),
                line(),
                act(Act::Import),
                act(Act::ImportLink),
                act(Act::ImportNotes),
                act(Act::Export),
                line(),
                MenuItem::action(close, CloseProject),
            ],
        ),
        menu(
            "Edit",
            vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                line(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                act(Act::Duplicate),
                line(),
                act(Act::Split),
                act(Act::SplitAll),
                act(Act::SplitAtShots),
                act(Act::ZoomToPart),
                act(Act::LineUpBySound),
                act(Act::Delete),
                act(Act::RippleDelete),
                line(),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
                line(),
                act(Act::AddToChat),
            ],
        ),
        menu(
            "View",
            vec![
                ticked(Act::ChatView, front.view == ViewKind::Chat),
                ticked(Act::EditView, front.view == ViewKind::Edit),
                ticked(Act::TimelineView, front.view == ViewKind::Timeline),
                act(Act::ChatViewAndBack),
                line(),
                ticked(Act::Library, front.library),
                ticked(Act::Inspector, front.inspector),
                ticked(Act::Chat, front.chat),
                ticked(Act::Timeline, front.timeline),
                line(),
                act(Act::ZoomIn),
                act(Act::ZoomOut),
                act(Act::Fit),
                line(),
                act(Act::PictureOnly),
                act(Act::FullScreen).disabled(false),
            ],
        ),
        menu("Window", window_menu()),
        menu(
            "Help",
            super::help::items(act(Act::Shortcuts).disabled(false), cx),
        ),
    ]
}

/// The project's own menu in the title bar.
pub fn project_entries(models: &Models, cx: &App) -> Vec<Entry> {
    let session = models.session.read(cx);
    let dir = session
        .open()
        .map(|open| open.snapshot.dir.clone())
        .unwrap_or_default();
    let (shows, closes) = (models.clone(), models.clone());
    vec![
        Item::new("Project settings", move |window, cx| {
            show_project_settings(&shows, window, cx);
        })
        .into(),
        Item::new("Show in Finder", move |window, cx| {
            crate::away::reveal(std::path::Path::new(&dir), window, cx);
        })
        .into(),
        Entry::Line,
        Item::new("Open…", move |window, cx| {
            super::welcome::choose_project(window, cx);
        })
        .key("⌘O")
        .into(),
        Item::new("Close project", move |window, cx| {
            close_project(&closes, window, cx);
        })
        .key("⌘W")
        .into(),
    ]
}

/// They are what the Inspector shows while nothing is selected.
fn show_project_settings(models: &Models, window: &mut Window, cx: &mut App) {
    models
        .session
        .update(cx, |session, cx| session.set_selection(Vec::new(), cx));
    let still = models.is_still(cx);
    models.desk.update(cx, |desk, cx| {
        if desk.view() == ViewKind::Chat {
            desk.show(ViewKind::Edit, still, window, cx);
        }
        if !desk.is_open(Panel::Inspector, window) {
            desk.toggle(Panel::Inspector, still, window, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use uncut_keymap::reserved;

    #[test]
    fn the_keys_of_the_menus_are_those_no_command_can_take() {
        for act in Act::ALL {
            let row = act.row();
            if let Key::Menu(key) = row.key {
                assert_eq!(reserved(key), Some(row.name.trim_end_matches('…')), "{key}");
                assert!(gpui::Keystroke::parse(stroke(key).leak()).is_ok(), "{key}");
            }
        }
    }

    #[test]
    fn names_get_capitals_and_keys_get_names() {
        assert_eq!(
            in_capitals("Delete and close the gap"),
            "Delete and Close the Gap"
        );
        assert_eq!(stroke("⇧⌘K"), "shift-cmd-k");
        assert_eq!(stroke("⌥⌘1"), "alt-cmd-1");
        assert_eq!(stroke("⌘−"), "cmd--");
    }
}
