//! The Export sheet: what will be written, how, and where. The exports that run show in it too,
//! and go on when it is closed.

mod choices;
mod gone;
mod kept;
mod queue;
mod settings;
mod sizes;
mod still;
mod strip;
mod subtitles;
mod timeline;

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ObjectFit, ParentElement as _,
    PathPromptOptions, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, img, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_core::captions::Cards;
use uncut_core::edit::FrameRange;
use uncut_core::ended::{EndedGraphic, ended_graphics, ended_sentence};
use uncut_model::{ItemType, Project, TrackKind};
use uncut_protocol::MissingMedia;

use self::choices::{
    Captions, Choices, DEFAULT_LUFS, Film, QUALITIES, RangeKind, Span, clean_name, has_captions,
};
pub use self::kept::KeptExport;
use self::sizes::{Size, Sizes};
use self::still::{Parts, Still};
use self::strip::Held;
use self::subtitles::Asked;
use self::timeline::Lossy;
use crate::assets::Icon;
use crate::desk::Models;
use crate::number::{clock, timecode_text};
use crate::parts::{Button, Entry, Item, Look as _, Notice, Popups, bare_input, sheet_with, words};
use crate::preferences::{ProjectExport, prefer, preferences};
use crate::shell::ended;
use crate::theme;
use crate::timeline::board::Board;

const PICTURE: (f32, f32) = (464.0, 261.0);
const SIDE: f32 = 336.0;
/// Under the sheet's title and over its buttons.
const CONTENT: f32 = 416.0;
/// The sheet without its content, and a little of the window around it.
const FRAME: f32 = 148.0;
/// The line over the buttons.
const NOTE: f32 = 40.0;

struct ExportSheet {
    models: Models,
    film: Film,
    choices: Choices,
    name: Entity<InputState>,
    folder: String,
    /// The frame of the picture.
    shown: f64,
    still: Entity<Still>,
    sizes: Entity<Sizes>,
    /// Graphics in the chosen part that nothing draws.
    ended: Vec<EndedGraphic>,
    /// Files that the chosen part needs.
    gone: Vec<MissingMedia>,
    /// What the sizes were measured of.
    project: Option<Arc<Project>>,
    held: Option<Held>,
    shows_settings: bool,
    is_asking: bool,
    problem: Option<Problem>,
    lossy: Option<Lossy>,
    focus: FocusHandle,
}

struct Problem {
    words: SharedString,
    /// The file is there already and may be replaced.
    can_replace: bool,
    of: Asked,
}

pub fn open(models: &Models, window: &mut Window, cx: &mut App) {
    open_with(RangeKind::All, models, window, cx);
}

/// From In to Out.
pub fn open_marked(models: &Models, window: &mut Window, cx: &mut App) {
    open_with(RangeKind::Marks, models, window, cx);
}

fn open_with(range: RangeKind, models: &Models, window: &mut Window, cx: &mut App) {
    let marked_in_sequence = models
        .session
        .update(cx, |session, cx| session.back_to_film(0.0, cx));
    let range = match marked_in_sequence {
        true => RangeKind::All,
        false => range,
    };
    let Some(film) = film_of(models, cx) else {
        return;
    };
    let models = models.clone();
    let view = cx.new(|cx| ExportSheet::new(models, film, window, cx));
    view.update(cx, |sheet, cx| {
        sheet.choices.range = range;
        sheet.refresh(cx);
    });
    let focus = view.read(cx).focus.clone();
    Popups::open_sheet(view.into(), window, cx);
    window.focus(&focus, cx);
}

fn project_folder(models: &Models, cx: &App) -> Option<String> {
    let open = models.session.read(cx).open()?;
    Some(open.snapshot.dir.clone())
}

fn film_of(models: &Models, cx: &App) -> Option<Film> {
    let session = models.session.read(cx);
    let board = session.kept_board()?;
    let (project, stage) = (&board.project, models.stage.read(cx));
    let loudness = project
        .master
        .as_ref()
        .and_then(|it| it.loudness.as_ref())
        .map(|it| it.target_lufs);
    let has_marks = stage.mark_in.is_some() || stage.mark_out.is_some();
    let spoken = |item: &uncut_model::Item| !Cards::new(project, item).as_slice().is_empty();
    Some(Film {
        name: project.name.clone(),
        size: (project.canvas.width, project.canvas.height),
        fps: board.fps,
        end: board.end,
        has_captions: has_captions(project, spoken),
        has_graphics: board.clips().any(|(lane, clip)| {
            lane.track.hidden != Some(true) && clip.item.item_type == ItemType::Graphic
        }),
        has_pictures: board.clips().any(|(lane, _)| {
            lane.track.hidden != Some(true) && lane.track.kind != TrackKind::Audio
        }),
        target_lufs: loudness.unwrap_or(DEFAULT_LUFS),
        motion_blur: project.motion_blur.as_ref().and_then(|it| it.on),
        marks: has_marks.then(|| {
            (
                stage.mark_in.unwrap_or(0.0),
                stage.mark_out.unwrap_or(board.end),
            )
        }),
        selection: selected_span(&board, &session.selected),
        notes: notes_of(&board),
    })
}

fn selected_span(board: &Board, selected: &[String]) -> Option<Span> {
    let clips = selected.iter().filter_map(|id| board.clip(id));
    let clips = clips.filter(|clip| clip.item.item_type != ItemType::Captions);
    clips.fold(None, |span: Option<Span>, clip| {
        let (from, to) = span.unwrap_or((clip.start, clip.end()));
        Some((from.min(clip.start), to.max(clip.end())))
    })
}

fn notes_of(board: &Board) -> Vec<String> {
    let solo: Vec<&str> = board
        .lanes
        .iter()
        .filter(|lane| lane.is_solo())
        .map(|lane| lane.track.name.as_str())
        .collect();
    let mut notes = Vec::new();
    match solo.as_slice() {
        [] => {}
        [one] => notes.push(format!("Only {one} is heard, because it is on solo.")),
        many => notes.push(format!(
            "Only {} are heard, because they are on solo.",
            many.join(" and ")
        )),
    }
    let open = board.project.review_notes.iter().flatten();
    match open.filter(|note| note.resolved != Some(true)).count() {
        0 => {}
        1 => notes.push("One review note is still open.".to_string()),
        count => notes.push(format!("{count} review notes are still open.")),
    }
    notes
}

/// "Movies / Exports": the last two folders, without the home folder.
fn folder_words(path: &str, home: Option<&str>) -> String {
    let inside = home.and_then(|home| path.strip_prefix(home));
    let parts: Vec<&str> = inside
        .unwrap_or(path)
        .split('/')
        .filter(|it| !it.is_empty())
        .collect();
    match parts.as_slice() {
        [] if inside.is_some() => "Home".to_string(),
        [] => "/".to_string(),
        parts => parts[parts.len().saturating_sub(2)..].join(" / "),
    }
}

impl ExportSheet {
    fn new(models: Models, film: Film, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let written = clean_name(&film.name);
        let name = cx.new(|cx| InputState::new(window, cx).default_value(written));
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.write(false, window, cx),
            InputEvent::Change => {
                this.problem = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.exports, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.missing, |this, _, cx| {
            this.refresh(cx);
            cx.notify();
        })
        .detach();
        cx.observe_in(&models.session, window, |this, _, window, cx| {
            this.follow(window, cx);
        })
        .detach();
        let artwork = models.pictures.read(cx).artwork();
        // Two pixels to a point.
        let still = cx.new(|cx| Still::new(artwork, PICTURE.1 as u32 * 2, cx));
        let sizes = cx.new(|cx| Sizes::new(models.exports.clone(), cx));
        cx.observe(&still, |_, _, cx| cx.notify()).detach();
        cx.observe(&sizes, |_, _, cx| cx.notify()).detach();
        let folder = models.exports.read(cx).folder(cx);
        let last = (film.end - 1.0).max(0.0);
        let shown = models.transport.read(cx).frame().clamp(0.0, last);
        let project = project_folder(&models, cx);
        let kept = project.and_then(|folder| preferences(cx).export_of(&folder));
        Self {
            choices: kept.map_or_else(|| Choices::new(&film), |kept| kept.for_film(&film)),
            film,
            name,
            folder,
            shown,
            still,
            sizes,
            ended: Vec::new(),
            gone: Vec::new(),
            project: None,
            held: None,
            shows_settings: false,
            is_asking: false,
            problem: None,
            lossy: None,
            focus: cx.focus_handle(),
            models,
        }
    }

    /// Someone else, an agent for one, changed the project under the sheet.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match film_of(&self.models, cx) {
            Some(film) => {
                if film != self.film {
                    self.film = film;
                    cx.notify();
                }
                self.refresh(cx);
            }
            None => window.defer(cx, Popups::close_sheet),
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Choices), cx: &mut Context<Self>) {
        change(&mut self.choices);
        self.problem = None;
        self.lossy = None;
        self.refresh(cx);
        cx.notify();
    }

    /// The picture and the sizes, for what is chosen now.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(board) = self.models.session.read(cx).kept_board() else {
            return;
        };
        let project = &board.project;
        let is_same = |known: &Arc<Project>| Arc::ptr_eq(known, project);
        if !self.project.as_ref().is_some_and(is_same) {
            self.project = Some(project.clone());
            self.sizes.update(cx, |sizes, _| sizes.forget());
        }
        let (from, to) = self.choices.span(&self.film).1;
        self.ended = ended_graphics(project, Some(FrameRange { from, to }));
        self.gone = gone::gone_in(project, (from, to), self.models.missing.read(cx).gone());
        if self.film.end <= 0.0 {
            return;
        }
        let parts = Parts {
            has_captions: self.choices.captions == Captions::BurnedIn,
            is_transparent: self.choices.is_transparent(),
        };
        let shown = self.shown.min(self.film.end - 1.0).max(0.0);
        self.still.update(cx, |still, cx| {
            still.show(project, parts, shown, cx);
        });
        let presets = QUALITIES.map(|(quality, ..)| self.choices.preset(quality));
        let wanted = [&self.choices].into_iter().chain(&presets);
        let wanted = wanted.filter_map(|it| it.sample(&self.film)).collect();
        self.sizes.update(cx, |sizes, cx| sizes.want(wanted, cx));
    }

    /// None until something like it is measured: a guess knows nothing of what is in the picture.
    fn megabytes(&self, choices: &Choices, cx: &App) -> Option<f64> {
        let (sizes, film) = (self.sizes.read(cx), &self.film);
        let guessed = choices.guessed_megabytes(film);
        let size = |choices: &Choices| {
            let sample = choices.sample(film);
            sample.map_or(Size::Untold, |sample| sizes.of(&sample))
        };
        let like_another = || {
            let presets = QUALITIES.map(|(quality, ..)| self.choices.preset(quality));
            let others = [&self.choices].into_iter().chain(&presets);
            let mut others = others.filter(|other| other.compares_to(choices));
            others.find_map(|other| match size(other) {
                Size::Megabytes(it) => Some(it / other.guessed_megabytes(film) * guessed),
                _ => None,
            })
        };
        let video = match size(choices) {
            Size::Megabytes(megabytes) => megabytes,
            Size::Untold => guessed,
            Size::Unknown => like_another()?,
        };
        Some(choices.with_page(video))
    }

    fn file(&self, cx: &App) -> String {
        clean_name(&self.name.read(cx).value())
    }

    /// Why nothing can be written, if so.
    fn obstacle(&self, cx: &App) -> Option<&'static str> {
        let (from, to) = self.choices.span(&self.film).1;
        if self.film.end <= 0.0 {
            return Some("There is nothing on the timeline yet");
        }
        if to <= from {
            return Some("The end has to come after the start");
        }
        if self.file(cx).is_empty() {
            return Some("Give the file a name");
        }
        if !self.gone.is_empty() {
            return Some("Files are missing");
        }
        self.is_asking.then_some("Starting")
    }

    fn write(&mut self, replaces: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.obstacle(cx).is_some() {
            return;
        }
        let ending = self.choices.ending();
        let folder = self.folder.trim_end_matches('/');
        let output = format!("{folder}/{}.{ending}", self.file(cx));
        let request = self.choices.request(&self.film, output, replaces);
        self.is_asking = true;
        self.problem = None;
        self.lossy = None;
        self.keep_choices(cx);
        let exports = self.models.exports.clone();
        exports.update(cx, |exports, cx| exports.remember(&self.folder, cx));
        let started = self
            .models
            .exports
            .update(cx, |exports, cx| exports.start(request, cx));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let started = started.await;
            this.update(cx, |this, cx| {
                this.is_asking = false;
                this.problem = started.err().map(|refusal| Problem {
                    can_replace: refusal.reason == "exists",
                    words: refusal.message.into(),
                    of: Asked::Film,
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn keep_choices(&self, cx: &mut Context<Self>) {
        let Some(project) = project_folder(&self.models, cx) else {
            return;
        };
        let choices = KeptExport::of(&self.choices, &self.film);
        prefer(cx, |it| it.keep_export(ProjectExport { project, choices }));
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = crate::away::choose(
            PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Choose".into()),
            },
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = chosen.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if let Some(path) = paths.first() {
                    this.set_folder(path.display().to_string(), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn set_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        self.folder = folder;
        self.problem = None;
        cx.notify();
    }

    fn picture(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let drawn = self.still.read(cx).image();
        let picture = drawn.or_else(|| self.frame_at(self.shown, PICTURE.1, cx));
        let (width, height) = self.film.size;
        let part = (f64::from(PICTURE.0) / width).min(f64::from(PICTURE.1) / height) as f32;
        let sized = (width as f32 * part, height as f32 * part);
        div()
            .id("export-picture")
            .role(Role::Image)
            .aria_label("Picture")
            .aria_value(timecode_text(self.shown, self.film.fps))
            .w(px(PICTURE.0))
            .h(px(PICTURE.1))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::STAGE)
            .when_some(picture, |it, picture| {
                it.child(
                    img(picture)
                        .w(px(sized.0))
                        .h(px(sized.1))
                        .object_fit(ObjectFit::Cover)
                        .rounded(theme::RADIUS_CLIP),
                )
            })
    }

    fn range(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (kind, span) = self.choices.span(&self.film);
        let kinds = [
            (RangeKind::All, "Whole timeline", None),
            (
                RangeKind::Marks,
                "In to Out",
                (self.film.marks.is_none()).then_some("Set In or Out on the timeline first"),
            ),
            (
                RangeKind::Selection,
                "Selected clips",
                (self.film.selection.is_none()).then_some("Select clips on the timeline first"),
            ),
            (RangeKind::Custom, "Custom", None),
        ];
        let named = kinds.iter().find(|(it, ..)| *it == kind);
        let name = named.map_or("", |(_, name, _)| name);
        let this = cx.entity();
        let menu = Button::quiet("range", name)
            .named(format!("Range, {name}"))
            .chevron()
            .on_press(move |press, window, cx| {
                let entries = kinds.map(|(it, name, reason)| {
                    let this = this.clone();
                    let item = Item::new(name, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.change(
                                |choices| {
                                    choices.range = it;
                                    choices.custom = span;
                                },
                                cx,
                            );
                        });
                    });
                    Entry::from(item.checked(it == kind).disabled(reason))
                });
                Popups::menu_under(press, entries.into(), window, cx);
            });
        let length = clock(self.film.seconds(span));
        div()
            .ml(px(-8.0))
            .flex()
            .items_center()
            .justify_between()
            .child(menu)
            .child(words(length, theme::BODY, theme::TEXT_2).figures())
    }

    fn folders(&self, cx: &App) -> Vec<String> {
        let exports = self.models.exports.read(cx);
        let open = self.models.session.read(cx).open();
        let beside = open.and_then(|open| {
            let (parent, _) = open.snapshot.dir.trim_end_matches('/').rsplit_once('/')?;
            Some(parent.to_string())
        });
        let usual = exports.usual_folder().map(str::to_string);
        let known = [
            Some(self.folder.clone()),
            Some(exports.folder(cx)),
            usual,
            beside,
        ];
        let mut folders: Vec<String> = Vec::new();
        for folder in known.into_iter().flatten() {
            if !folder.is_empty() && !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    fn file_row(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let exports = self.models.exports.read(cx);
        let home = exports.home().map(str::to_string);
        let shown = folder_words(&self.folder, home.as_deref());
        let (this, now, folders) = (cx.entity(), self.folder.clone(), self.folders(cx));
        let place = Button::quiet("folder", shown.clone())
            .named(format!("Folder, {shown}"))
            .with_icon(Icon::Folder)
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .on_press(move |press, window, cx| {
                let known = folders.iter().map(|folder| {
                    let (this, to) = (this.clone(), folder.clone());
                    let item = Item::new(folder_words(folder, home.as_deref()), move |_, cx| {
                        this.update(cx, |this, cx| this.set_folder(to.clone(), cx));
                    });
                    Entry::from(item.checked(*folder == now))
                });
                let this = this.clone();
                let other = Item::new("Choose another…", move |window, cx| {
                    this.update(cx, |this, cx| this.choose_folder(window, cx));
                });
                let entries = known.chain([Entry::Line, other.into()]);
                Popups::menu_under_right(press, entries.collect(), window, cx);
            });
        let ending = format!(".{}", self.choices.ending());
        let is_typing = gpui::Focusable::focus_handle(self.name.read(cx), cx).is_focused(window);
        div()
            .h(px(theme::MAIN))
            .pr(px(4.0))
            .flex()
            .items_center()
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .border_1()
            .border_color(match is_typing {
                true => theme::ACCENT,
                false => theme::CLEAR,
            })
            .cursor_text()
            .child(bare_input("File name".into(), &self.name, theme::BODY).flex_1())
            .child(words(ending, theme::BODY, theme::TEXT_2).pr(px(8.0)))
            .child(place)
    }

    /// One line over the buttons: why it can't be written, or what to know before.
    fn line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(problem) = &self.problem {
            let (this, of) = (cx.entity(), problem.of);
            let replace = problem.can_replace.then(|| {
                Button::secondary("replace", "Replace it").on_press(move |_, window, cx| {
                    this.update(cx, |this, cx| match of {
                        Asked::Film => this.write(true, window, cx),
                        Asked::Subtitles => this.save_subtitles(true, window, cx),
                        Asked::Timeline => this.save_timeline(true, window, cx),
                    });
                })
            });
            return Some(note(problem.words.clone(), replace));
        }
        if !self.gone.is_empty() {
            let find = gone::find_button(self.gone.len(), &self.models);
            return Some(note(gone::words_of(&self.gone), Some(find)));
        }
        if let Some(lossy) = &self.lossy {
            return Some(note(lossy.words(), Some(lossy.see_all())));
        }
        let ended = ended_sentence(&self.ended, self.film.fps);
        let notes: Vec<String> = { ended.into_iter() }
            .chain(self.choices.notes(&self.film))
            .collect();
        let show = self.ended.first();
        let show = show.map(|graphic| self.show_ended("show-ended", graphic));
        (!notes.is_empty()).then(|| note(notes.join(" "), show))
    }

    /// Leaves the sheet for the timeline.
    fn show_ended(&self, id: impl Into<ElementId>, graphic: &EndedGraphic) -> Button {
        let (models, graphic) = (self.models.clone(), graphic.clone());
        let at = clock(graphic.from / self.film.fps);
        Button::secondary(id, "Show it")
            .named(format!("Show the graphic at {at}"))
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_, window, cx| {
                Popups::close_sheet(window, cx);
                ended::show(&graphic, &models, cx);
            })
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.key == "enter" && keys.modifiers.platform {
            cx.stop_propagation();
            self.write(false, window, cx);
        }
    }
}

fn note(text: impl Into<SharedString>, help: Option<Button>) -> AnyElement {
    let notice = Notice::new("export-note", text).help(help).beside();
    let row = div().mt(px(12.0)).min_h(px(28.0)).flex().items_center();
    row.child(notice).into_any_element()
}

impl Render for ExportSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let left = div()
            .w(px(PICTURE.0))
            .flex()
            .flex_col()
            .child(self.picture(cx))
            .child(div().mt(px(16.0)).child(self.strip(cx)))
            .child(div().mt(px(8.0)).child(self.range(cx)))
            .child(div().mt(px(16.0)).child(self.file_row(window, cx)));
        let right = match self.shows_settings {
            true => self.settings(cx),
            false => self.presets(cx),
        };
        let columns = div()
            .min_h(px(CONTENT))
            .flex()
            .justify_between()
            .child(left)
            .child(div().w(px(SIDE)).child(right));
        let (queue, line) = (self.queue(window, cx), self.line(cx));
        let under = if line.is_some() { NOTE } else { 0.0 };
        let under = under + if queue.is_some() { queue::ROW } else { 0.0 };
        let room = f32::from(window.viewport_size().height) - FRAME - under;
        let columns = div()
            .id("export-columns")
            .mx(px(-24.0))
            .px(px(24.0))
            .mt(px(-4.0))
            .pt(px(4.0))
            .max_h(px(room + 4.0))
            .overflow_y_scroll()
            .child(columns);
        let content = div()
            .flex()
            .flex_col()
            .child(columns)
            .children(queue)
            .children(line);
        let exports = self.models.exports.read(cx);
        let has_exported = exports.shown(cx).next().is_some();
        let leave = if has_exported { "Close" } else { "Cancel" };
        let cancel = Button::secondary("cancel", leave)
            .key("Esc")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let megabytes = self.megabytes(&self.choices, cx);
        let this = cx.entity();
        let export = Button::primary("write", "Export")
            .key("⌘↩")
            .disabled(self.obstacle(cx))
            .on_press(move |_, window, cx| {
                this.update(cx, |this, cx| this.write(false, window, cx));
            });
        div()
            .id("export-sheet")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(sheet_with(
                "Export",
                880.0,
                Some(self.choices.sentence(&self.film, megabytes).into()),
                content,
                vec![cancel.into_any_element(), export.into_any_element()],
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::board::tests::sample;

    #[test]
    fn a_folder_is_named_by_its_last_two_parts() {
        let home = Some("/Users/me");
        assert_eq!(folder_words("/Users/me/Movies", home), "Movies");
        assert_eq!(
            folder_words("/Users/me/Movies/Trips/Day 4", home),
            "Trips / Day 4"
        );
        assert_eq!(folder_words("/Users/me", home), "Home");
        assert_eq!(folder_words("/Volumes/Card", home), "Volumes / Card");
    }

    #[test]
    fn the_selection_spans_all_that_is_selected() {
        let board = sample();
        let clips = &board.lanes[board.main().unwrap()].clips;
        let ids = [clips[0].item.id.clone(), clips[1].item.id.clone()];
        let span = selected_span(&board, &ids).unwrap();
        assert_eq!(span, (clips[0].start, clips[1].end()));
        assert_eq!(selected_span(&board, &[]), None);
    }
}
