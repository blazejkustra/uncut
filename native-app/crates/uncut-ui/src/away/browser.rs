//! The folders of the other computer, in place of the Mac's own dialog.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, Window, div, px,
    uniform_list,
};
use tokio::sync::oneshot;
use uncut_protocol::{EntryKind, FilesList, FolderAsked, FolderEntry, FolderListing, call};

use super::Away;
use crate::assets::Icon;
use crate::parts::{Button, Look as _, Popups, icon, nothing, sheet_with, words};
use crate::theme;

const WIDTH: f32 = 560.0;
const LIST: f32 = 320.0;
const ROW: f32 = 28.0;

pub struct Browser {
    away: Entity<Away>,
    options: PathPromptOptions,
    answer: Option<oneshot::Sender<Vec<PathBuf>>>,
    listing: Option<Rc<FolderListing>>,
    problem: Option<SharedString>,
    chosen: Vec<String>,
    scroll: UniformListScrollHandle,
}

pub fn open(
    away: &Entity<Away>,
    options: PathPromptOptions,
    answer: oneshot::Sender<Vec<PathBuf>>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| {
        let mut browser = Browser {
            away: away.clone(),
            options,
            answer: Some(answer),
            listing: None,
            problem: None,
            chosen: Vec::new(),
            scroll: UniformListScrollHandle::new(),
        };
        browser.go(None, cx);
        browser
    });
    Popups::open_over(view.into(), window, cx);
}

impl Browser {
    fn go(&mut self, dir: Option<String>, cx: &mut Context<Self>) {
        let client = self.away.read(cx).client.clone();
        let listed = call::<FilesList>(&client, FolderAsked { dir });
        cx.spawn(async move |this, cx| {
            let listed = listed.await;
            this.update(cx, |this, cx| {
                match listed {
                    Ok(listing) => {
                        this.listing = Some(Rc::new(listing));
                        this.problem = None;
                        this.chosen.clear();
                        this.scroll = UniformListScrollHandle::new();
                    }
                    Err(refusal) => this.problem = Some(refusal.message.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn can_take(&self, entry: &FolderEntry) -> bool {
        match entry.kind {
            EntryKind::Folder => self.options.directories,
            EntryKind::File => self.options.files,
        }
    }

    fn press(&mut self, entry: &FolderEntry, twice: bool, adds: bool, cx: &mut Context<Self>) {
        if twice && entry.kind == EntryKind::Folder {
            let dir = self.path_of(&entry.name);
            self.go(dir.map(|dir| dir.display().to_string()), cx);
            return;
        }
        if !self.can_take(entry) {
            return;
        }
        if self.options.multiple && adds {
            match self.chosen.iter().position(|it| *it == entry.name) {
                Some(index) => drop(self.chosen.remove(index)),
                None => self.chosen.push(entry.name.clone()),
            }
        } else {
            self.chosen = vec![entry.name.clone()];
        }
        cx.notify();
    }

    fn path_of(&self, name: &str) -> Option<PathBuf> {
        Some(Path::new(&self.listing.as_ref()?.dir).join(name))
    }

    /// The chosen ones, else the folder that shows when a folder is wanted.
    fn taken(&self) -> Vec<PathBuf> {
        if self.chosen.is_empty() && self.options.directories && !self.options.files {
            let folder = self.listing.as_ref().map(|it| PathBuf::from(&it.dir));
            return folder.into_iter().collect();
        }
        let chosen = self.chosen.iter();
        chosen.filter_map(|name| self.path_of(name)).collect()
    }

    fn finish(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(answer) = self.answer.take() {
            answer.send(paths).ok();
        }
        window.defer(cx, Popups::close_sheet);
    }

    /// Files of this Mac go into the project there first.
    fn upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: self.options.multiple,
            prompt: Some("Upload".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = asked.await else {
                return;
            };
            let Ok(Some((away, answer))) = this.update_in(cx, |this, window, cx| {
                window.defer(cx, Popups::close_sheet);
                Some((this.away.clone(), this.answer.take()?))
            }) else {
                return;
            };
            let there =
                cx.update(|window, cx| away.update(cx, |away, cx| away.upload(files, window, cx)));
            if let Ok(there) = there {
                let there = there.await;
                if !there.is_empty() {
                    answer.send(there).ok();
                }
            }
        })
        .detach();
    }

    fn row(&self, index: usize, entry: &FolderEntry, cx: &Context<Self>) -> AnyElement {
        let is_chosen = self.chosen.contains(&entry.name);
        let is_folder = entry.kind == EntryKind::Folder;
        let (picture, kind) = match (is_folder, entry.project) {
            (true, Some(true)) => (Icon::Media, "project"),
            (true, _) => (Icon::Folder, "folder"),
            (false, _) => (Icon::File, "file"),
        };
        let ink = match is_folder || self.can_take(entry) {
            true => theme::TEXT,
            false => theme::TEXT_3,
        };
        let size = entry
            .size
            .map(|size| words(size_words(size), theme::SMALL, theme::TEXT_3).figures());
        let pressed = entry.clone();
        div()
            .id(("entry", index))
            .role(Role::ListItem)
            .aria_label(format!("{}, {kind}", entry.name))
            .aria_selected(is_chosen)
            .tab_index(0)
            .h(px(ROW))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .bg(if is_chosen {
                theme::ACTIVE
            } else {
                theme::CLEAR
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let held = event.modifiers();
                let twice = event.click_count() == 2;
                this.press(&pressed, twice, held.platform || held.shift, cx);
            }))
            .child(icon(picture, 14.0, theme::TEXT_2))
            .child(
                words(entry.name.clone(), theme::BODY, ink)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            )
            .children(size)
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(problem) = &self.problem {
            return nothing("This folder can't be shown", problem.clone()).into_any_element();
        }
        let Some(listing) = self.listing.clone() else {
            return nothing("Looking…", "").into_any_element();
        };
        if listing.entries.is_empty() {
            return nothing("Nothing is in this folder", "").into_any_element();
        }
        let rows = uniform_list(
            "folder",
            listing.entries.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let row = |index: usize| this.row(index, &listing.entries[index], cx);
                range.map(row).collect::<Vec<_>>()
            }),
        );
        rows.track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let parent = self.listing.as_ref().and_then(|it| it.parent.clone());
        let shown = self.listing.as_ref().map(|it| it.dir.clone());
        let up = Button::quiet("folder-up", "Up")
            .disabled(parent.is_none().then_some("This is the top"))
            .on_press(cx.listener(move |this, _, _, cx| this.go(parent.clone(), cx)));
        let home = Button::quiet("folder-home", "Home")
            .on_press(cx.listener(|this, _, _, cx| this.go(None, cx)));
        let path = words(shown.unwrap_or_default(), theme::SMALL, theme::TEXT_2)
            .truncate()
            .text_ellipsis_middle();
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .pb(px(8.0))
            .child(up)
            .child(home)
            .child(div().flex_1().min_w_0().pl(px(8.0)).child(path))
    }
}

fn size_words(bytes: u64) -> String {
    const MEGA: f64 = 1_000_000.0;
    let mega = bytes as f64 / MEGA;
    match mega {
        mega if mega >= 1000.0 => format!("{:.1} GB", mega / 1000.0),
        mega if mega >= 1.0 => format!("{mega:.0} MB"),
        mega => format!("{:.0} KB", (mega * 1000.0).max(1.0)),
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.away.read(cx);
        let note = format!("These folders are on {}.", away.name());
        let has_project = away.has_project;
        let taken = self.taken();
        let prompt = self.options.prompt.clone().unwrap_or("Choose".into());
        let list = div()
            .id("folder-list")
            .role(Role::List)
            .aria_label("Folder")
            .h(px(LIST))
            .p(px(4.0))
            .rounded(theme::RADIUS_ROW)
            .bg(theme::LANE)
            .child(self.list(cx));
        let content = div().flex().flex_col().child(self.bar(cx)).child(list);
        let upload = (self.options.files && has_project).then(|| {
            Button::secondary("upload", "Upload from this Mac…")
                .on_press(cx.listener(|this, _, window, cx| this.upload(window, cx)))
                .into_any_element()
        });
        let cancel = Button::secondary("cancel", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx))
            .into_any_element();
        let is_empty = taken.is_empty();
        let take = Button::primary("take", prompt.clone())
            .disabled(is_empty.then_some("Choose something first"))
            .on_press(cx.listener(move |this, _, window, cx| {
                this.finish(taken.clone(), window, cx);
            }))
            .into_any_element();
        let buttons = upload.into_iter().chain([cancel, take]).collect();
        sheet_with(prompt, WIDTH, Some(note.into()), content, buttons)
    }
}
