//! The menus of macOS and the keys they own.

use gpui::{
    Action, App, Global, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, Window, actions,
};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use uncut_protocol::RecentProject;

use crate::desk::Models;
use crate::layout::{Panel, ViewKind};
use crate::parts::{Entry, Item};
use crate::settings::{Page, open_settings};

actions!(
    uncut,
    [
        About,
        CheckForUpdates,
        Settings,
        AgentsAndSetup,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
        NewProject,
        NewWindow,
        OpenProject,
        ExportProject,
        CloseProject,
        Minimise,
        ToggleLibrary,
        ToggleInspector,
        ToggleChat,
        ToggleTimeline,
        ToggleChatView,
        ShowChat,
        ShowEdit,
        ShowTimeline,
        Duplicate,
        DeleteSelected,
        AddToChat,
        Find,
    ]
);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = uncut, no_json)]
pub struct OpenRecent {
    pub dir: String,
}

/// What the File menu depends on.
#[derive(Clone, Default, PartialEq)]
struct FileMenu {
    recents: Vec<RecentProject>,
    is_open: bool,
}

impl Global for FileMenu {}

/// Every window's outermost element has this context.
pub const CONTEXT: &str = "Uncut";

pub fn install(cx: &mut App) {
    let here = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-n", NewProject, None),
        KeyBinding::new("shift-cmd-n", NewWindow, None),
        KeyBinding::new("cmd-o", OpenProject, None),
        KeyBinding::new("cmd-e", ExportProject, here),
        KeyBinding::new("cmd-w", CloseProject, None),
        KeyBinding::new("cmd-m", Minimise, None),
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-f", Find, Some("Settings")),
        KeyBinding::new("shift-cmd-l", ToggleLibrary, here),
        KeyBinding::new("shift-cmd-i", ToggleInspector, here),
        KeyBinding::new("cmd-l", AddToChat, here),
        KeyBinding::new("alt-cmd-l", ToggleChat, here),
        KeyBinding::new("shift-cmd-t", ToggleTimeline, here),
        KeyBinding::new("shift-cmd-f", ToggleChatView, here),
        KeyBinding::new("alt-cmd-1", ShowChat, here),
        KeyBinding::new("alt-cmd-2", ShowEdit, here),
        KeyBinding::new("alt-cmd-3", ShowTimeline, here),
        KeyBinding::new("cmd-z", Undo, Some("Uncut && !Input")),
        KeyBinding::new("shift-cmd-z", Redo, Some("Uncut && !Input")),
        KeyBinding::new("cmd-x", Cut, Some("Uncut && !Input")),
        KeyBinding::new("cmd-c", Copy, Some("Uncut && !Input")),
        KeyBinding::new("cmd-v", Paste, Some("Uncut && !Input")),
        KeyBinding::new("cmd-a", SelectAll, Some("Uncut && !Input")),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &NewWindow, cx| crate::app::open_window(cx));
    cx.on_action(|_: &Settings, cx| open_settings(Page::General, cx));
    cx.on_action(|_: &AgentsAndSetup, cx| open_settings(Page::Agent, cx));
    cx.set_menus(menus(&FileMenu::default()));
}

pub fn show_recents(recents: &[RecentProject], cx: &mut App) {
    let recents = recents.to_vec();
    change(cx, |menu| menu.recents = recents);
}

pub fn show_open(is_open: bool, cx: &mut App) {
    change(cx, |menu| menu.is_open = is_open);
}

fn change(cx: &mut App, change: impl FnOnce(&mut FileMenu)) {
    let menu = cx.default_global::<FileMenu>();
    let before = menu.clone();
    change(menu);
    if *menu != before {
        let menus = menus(&menu.clone());
        cx.set_menus(menus);
    }
}

fn recent_menu(recents: &[RecentProject]) -> Menu {
    let open = |project: &RecentProject| {
        let dir = project.dir.clone();
        MenuItem::action(project.name.clone(), OpenRecent { dir })
    };
    let nothing = || {
        let dir = String::new();
        MenuItem::action("No recent projects", OpenRecent { dir }).disabled(true)
    };
    let items = match recents.is_empty() {
        true => vec![nothing()],
        false => recents.iter().map(open).collect(),
    };
    Menu {
        name: "Open Recent".into(),
        items,
        disabled: false,
    }
}

fn menus(file: &FileMenu) -> Vec<Menu> {
    let close = if file.is_open {
        "Close Project"
    } else {
        "Close Window"
    };
    let line = MenuItem::separator;
    let menu = |name: &'static str, items: Vec<MenuItem>| Menu {
        name: name.into(),
        items,
        disabled: false,
    };
    vec![
        menu(
            "Uncut",
            vec![
                MenuItem::action("About Uncut", About),
                MenuItem::action(
                    "Check for Updates… (not in this build yet)",
                    CheckForUpdates,
                )
                .disabled(true),
                line(),
                MenuItem::action("Settings…", Settings),
                MenuItem::action("Agents and Setup…", AgentsAndSetup),
                line(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                line(),
                MenuItem::action("Hide Uncut", Hide),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                line(),
                MenuItem::action("Quit Uncut", Quit),
            ],
        ),
        menu(
            "File",
            vec![
                MenuItem::action("New Project…", NewProject),
                MenuItem::action("New Window", NewWindow),
                line(),
                MenuItem::action("Open…", OpenProject),
                MenuItem::submenu(recent_menu(&file.recents)),
                line(),
                MenuItem::action("Export…", ExportProject),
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
                MenuItem::action("Duplicate", Duplicate),
                MenuItem::action("Delete", DeleteSelected),
                line(),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
                line(),
                MenuItem::action("Add to Chat", AddToChat),
            ],
        ),
        menu(
            "View",
            vec![
                MenuItem::action("Chat", ShowChat),
                MenuItem::action("Edit", ShowEdit),
                MenuItem::action("Timeline", ShowTimeline),
                line(),
                MenuItem::action("Library", ToggleLibrary),
                MenuItem::action("Inspector", ToggleInspector),
                MenuItem::action("Chat Panel", ToggleChat),
                MenuItem::action("Timeline Panel", ToggleTimeline),
                line(),
                MenuItem::action("Chat View and Back", ToggleChatView),
            ],
        ),
        menu("Window", vec![MenuItem::action("Minimise", Minimise)]),
    ]
}

/// The project's own menu in the title bar.
pub fn project_entries(models: &Models, cx: &App) -> Vec<Entry> {
    let session = models.session.read(cx);
    let dir = session
        .open()
        .map(|open| open.snapshot.dir.clone())
        .unwrap_or_default();
    let (shows, opens, closes) = (models.clone(), models.clone(), models.session.clone());
    vec![
        Item::new("Project settings", move |window, cx| {
            show_project_settings(&shows, window, cx);
        })
        .into(),
        Item::new("Show in Finder", move |_, cx| {
            cx.reveal_path(std::path::Path::new(&dir));
        })
        .into(),
        Entry::Line,
        Item::new("Open…", move |window, cx| {
            super::welcome::choose_project(&opens, window, cx);
        })
        .key("⌘O")
        .into(),
        Item::new("Close project", move |window, cx| {
            closes.update(cx, |session, cx| session.close(window, cx));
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
