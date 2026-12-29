//! The user's own folders and the songs of the Music app.

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use uncut_protocol::{LibraryKind, SoundFolder};

use super::{SIDE, SoundLibrary, notice, remark, with_button};
use crate::assets::Icon;
use crate::parts::{Button, Look as _, icon, nothing, words};
use crate::sounds::Source;
use crate::theme;

const MUSIC_MISSING: &str = "No Music library was found. Uncut looks in ~/Music/Music/Media, and \
    for the library's XML copy (in Music: Settings, Advanced, Share Library XML with other \
    applications).";

impl SoundLibrary {
    /// The folders that are listed, above their sounds.
    pub(super) fn folders(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sounds = self.models.sounds.read(cx);
        let is_music = match sounds.source() {
            Source::Folders => false,
            Source::MusicApp => true,
            _ => return None,
        };
        let problem = sounds.folders_problem.clone();
        let problem = problem.map(|problem| notice(problem, None));
        let folders = sounds.folders().unwrap_or_default();
        let has_folders = !folders.is_empty();
        let rows: Vec<_> = folders
            .iter()
            .map(|folder| self.folder(folder, cx))
            .collect();
        let is_missing = is_music && folders.iter().any(|folder| folder.missing == Some(true));
        let missing = is_missing.then(|| remark(MUSIC_MISSING, theme::TEXT_2));
        let bar = (!is_music && has_folders).then(|| self.folder_bar(cx));
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .children(problem)
                .children(rows)
                .children(missing)
                .children(bar)
                .pb(px(6.0))
                .into_any_element(),
        )
    }

    fn folder_bar(&self, cx: &App) -> impl IntoElement + use<> {
        div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(SIDE - 8.0))
            .child(self.choose_folder(false))
            .child(self.rescan("Look for new files in your folders", cx))
    }

    fn choose_folder(&self, is_main: bool) -> Button {
        let models = self.models.clone();
        let button = match is_main {
            true => Button::secondary("add-folder", "Add a folder"),
            false => Button::quiet("add-folder", "Add a folder").size(theme::SMALL),
        };
        button.on_press(move |_, window, cx| choose(&models.sounds, window, cx))
    }

    fn rescan(&self, name: &'static str, cx: &App) -> Button {
        let sounds = self.models.sounds.clone();
        let is_reading = sounds.read(cx).is_reading_folders;
        Button::icon("rescan", Icon::Reset, name)
            .icon_size(14.0)
            .disabled(is_reading.then_some("The folders are being read"))
            .on_press(move |_, _, cx| {
                sounds.update(cx, |sounds, cx| sounds.read_folders(true, cx));
            })
    }

    fn folder(&self, folder: &SoundFolder, cx: &App) -> AnyElement {
        let is_music = folder.system.is_some();
        let is_missing = folder.missing == Some(true);
        let more = if folder.truncated == Some(true) {
            "+"
        } else {
            ""
        };
        let count = folder.sounds.len();
        let (name, facts) = match (is_music, is_missing) {
            (true, true) => ("Music library".to_string(), "missing".to_string()),
            (true, false) => (songs(count, more), left_out(folder)),
            (false, true) => (folder.name.clone(), "missing".to_string()),
            (false, false) => (folder.name.clone(), format!("{count}{more}")),
        };
        let (sounds, id) = (self.models.sounds.clone(), folder.id.clone());
        let label = match is_music {
            true => "Stop listing the Music library".to_string(),
            false => format!("Take {} off the list (its files stay)", folder.name),
        };
        let remove = Button::icon(
            SharedString::from(format!("remove-{id}")),
            Icon::Close,
            label,
        )
        .height(theme::DENSE)
        .icon_size(12.0)
        .on_press(move |_, _, cx| {
            sounds.update(cx, |sounds, cx| sounds.remove_folder(id.clone(), cx));
        });
        let rescan = is_music.then(|| self.rescan("Read the Music library again", cx));
        let mark = if is_music { Icon::Sound } else { Icon::Folder };
        div()
            .id(SharedString::from(folder.id.clone()))
            .role(Role::Group)
            .aria_label(format!("{name}, {facts}"))
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .pl(px(SIDE))
            .pr(px(10.0))
            .child(icon(mark, 14.0, theme::TEXT_3))
            .child(
                words(name, theme::BODY, theme::TEXT)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                words(
                    facts,
                    theme::SMALL,
                    match is_missing {
                        true => theme::WARNING,
                        false => theme::TEXT_3,
                    },
                )
                .figures(),
            )
            .children(rescan)
            .child(remove)
            .into_any_element()
    }

    /// Nothing is listed: there is no folder yet, nothing in them, or nothing that matches.
    pub(super) fn no_files(&self, typed: &str, cx: &App) -> AnyElement {
        let sounds = self.models.sounds.read(cx);
        let Some(folders) = sounds.folders() else {
            return match sounds.is_reading_folders {
                true => nothing("Reading the folders…", "A large one takes a moment.")
                    .into_any_element(),
                false => with_button(
                    nothing("The folders weren't read", "Something went wrong with it."),
                    self.read_again(),
                ),
            };
        };
        let is_music = sounds.source() == Source::MusicApp;
        if folders.is_empty() && is_music {
            let models = self.models.clone();
            let show = Button::secondary("show-music", "Show my Music library")
                .disabled(sounds.is_reading_folders.then_some("It is being read"))
                .on_press(move |_, _, cx| {
                    models
                        .sounds
                        .update(cx, |sounds, cx| sounds.add_music_library(cx));
                });
            let text = nothing(
                "Songs of your Music app",
                "Those you bought or imported can be used. Apple Music songs can't be in a video, \
                 so they are left out.",
            );
            return with_button(text, show);
        }
        if folders.is_empty() {
            let what = match sounds.kind {
                LibraryKind::Music => "Your own music",
                LibraryKind::Sfx => "Your own sounds",
            };
            let text = nothing(
                what,
                "Add a folder. A file is copied into the project only when you use it.",
            );
            return with_button(text, self.choose_folder(true));
        }
        if folders.iter().all(|folder| folder.missing == Some(true)) {
            return div().flex_1().into_any_element();
        }
        let typed = typed.trim();
        match typed.is_empty() {
            true => nothing(
                "No sound files here yet",
                "Put some in, then read it again.",
            ),
            false => nothing(
                format!("Nothing matches \"{typed}\""),
                "Try a part of the name, or of its folder.",
            ),
        }
        .into_any_element()
    }

    fn read_again(&self) -> Button {
        let sounds = self.models.sounds.clone();
        Button::secondary("read-folders", "Try again").on_press(move |_, _, cx| {
            sounds.update(cx, |sounds, cx| sounds.read_folders(false, cx));
        })
    }
}

fn songs(count: usize, more: &str) -> String {
    let noun = if count == 1 { "song" } else { "songs" };
    format!("{count}{more} {noun}")
}

fn left_out(folder: &SoundFolder) -> String {
    let skipped = folder.skipped.unwrap_or(0);
    match skipped {
        0 => String::new(),
        count => format!("{count} protected left out"),
    }
}

fn choose(sounds: &gpui::Entity<crate::sounds::Sounds>, window: &mut Window, cx: &mut App) {
    let chosen = crate::away::choose(
        PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add".into()),
        },
        window,
        cx,
    );
    let sounds = sounds.clone();
    window
        .spawn(cx, async move |cx| {
            let Some(paths) = chosen.await else {
                return;
            };
            let Some(folder) = paths.first() else { return };
            cx.update(|_, cx| sounds.update(cx, |it, cx| it.add_folder(folder, cx)))
                .ok();
        })
        .detach();
}
