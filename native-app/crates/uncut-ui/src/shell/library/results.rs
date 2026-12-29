//! What a search in the media finds: files by name, moments by what is said or seen in them, and
//! the media of other projects.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext as _, Context, FontWeight, HighlightStyle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ListAlignment, ListState, ParentElement as _, RenderImage, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledText, div, list, px,
};
use uncut_model::Media;
use uncut_protocol::{FootageHit, FootageKind, FootageSource, MediaOrigin, RecentMedia};

use super::{GAP, Library, SIDE, Sort, UNDER, add_part_to_timeline};
use crate::assets::Icon;
use crate::finder::stretch_of;
use crate::number::clock;
use crate::parts::{Button, Look as _, Notice, Scrollbar, icon, nothing, ring, thumbnail, words};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::incoming::{Carried, MediaDrag};

const PICTURE: (f32, f32) = (80.0, 45.0);

enum Line {
    Heading(&'static str),
    Tiles(Vec<Arc<Media>>),
    Moment(FootageHit),
    Recent(RecentMedia),
}

/// What the lines were made of.
#[derive(PartialEq)]
struct Basis {
    version: u64,
    words: String,
    is_everywhere: bool,
    sort: Sort,
    columns: usize,
    revision: u64,
}

pub(super) struct Results {
    made_of: Option<Basis>,
    lines: Rc<Vec<Line>>,
    list: ListState,
}

impl Results {
    pub fn new() -> Self {
        Self {
            made_of: None,
            lines: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(300.0)),
        }
    }
}

/// A row with a picture, for something that isn't a tile of the project.
struct Row {
    id: SharedString,
    named: String,
    picture: Option<Arc<RenderImage>>,
    instead: Icon,
    time: Option<String>,
    title: SharedString,
    under: AnyElement,
    add: Button,
}

impl Row {
    fn draw(self) -> gpui::Stateful<gpui::Div> {
        let picture = match self.picture {
            Some(picture) => thumbnail(picture, PICTURE.0, PICTURE.1),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(self.instead, 18.0, theme::TEXT_3))
                .into_any_element(),
        };
        let time = self.time.map(|time| {
            words(time, theme::TINY, theme::TEXT)
                .font_weight(theme::MEDIUM)
                .figures()
                .absolute()
                .right(px(3.0))
                .bottom(px(3.0))
                .px(px(4.0))
                .rounded(theme::RADIUS_CLIP)
                .bg(theme::faded(0x000000, 0.65))
        });
        let frame = div()
            .relative()
            .flex_none()
            .w(px(PICTURE.0))
            .h(px(PICTURE.1))
            .flex()
            .rounded(theme::RADIUS_CLIP)
            .overflow_hidden()
            .bg(theme::RAISED)
            .child(picture)
            .children(time);
        let text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(words(self.title, theme::BODY, theme::TEXT).truncate())
            .child(self.under);
        div()
            .id(self.id)
            .role(Role::ListItem)
            .aria_label(self.named)
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(8.0))
            .py(px(6.0))
            .rounded(theme::RADIUS_CONTROL)
            .hover(|style| style.bg(theme::HOVER))
            .child(frame)
            .child(text)
            .child(div().flex_none().child(self.add))
    }
}

fn icon_of(kind: FootageKind) -> Icon {
    match kind {
        FootageKind::Video => Icon::Media,
        FootageKind::Image => Icon::Generate,
        FootageKind::Audio => Icon::Sound,
    }
}

/// "Recording from Harbour, 12 s, iPhone 16 Pro".
fn facts_of(media: &RecentMedia) -> String {
    let what = match media.origin {
        MediaOrigin::Capture => "Recording",
        MediaOrigin::Import => "Import",
        MediaOrigin::Generated => "Generated",
    };
    let from = format!("{what} from {}", media.project.name);
    let length = media.seconds.map(|seconds| match seconds < 60.0 {
        true => format!("{} s", seconds.round()),
        false => clock(seconds),
    });
    let facts = [Some(from), length, media.device.clone(), media.app.clone()];
    let facts: Vec<_> = facts.into_iter().flatten().collect();
    facts.join(", ")
}

/// The words around what matched, with that in bold.
fn quote(moment: &FootageHit) -> (String, Range<usize>) {
    let mut text = String::new();
    for part in [&moment.before, &moment.matched] {
        if !text.is_empty() && !part.is_empty() {
            text.push(' ');
        }
        text.push_str(part);
    }
    let matched = text.len() - moment.matched.len()..text.len();
    if !moment.after.is_empty() {
        text.push(' ');
        text.push_str(&moment.after);
    }
    (text, matched)
}

impl Library {
    fn lines(&self, board: &Board, basis: &Basis, cx: &App) -> Vec<Line> {
        let finder = self.models.finder.read(cx);
        let files = match basis.words.is_empty() {
            true => Vec::new(),
            false => self.shown_media(board, cx),
        };
        let tiles: Vec<_> = files.chunks(basis.columns).map(<[_]>::to_vec).collect();
        let is_only_files = finder.moments.is_empty() && finder.recent.is_empty();
        let groups = [
            ("Files", tiles.into_iter().map(Line::Tiles).collect()),
            (
                "Moments",
                finder.moments.iter().cloned().map(Line::Moment).collect(),
            ),
            (
                "From other projects",
                finder.recent.iter().cloned().map(Line::Recent).collect(),
            ),
        ];
        let mut lines = Vec::new();
        for (name, group) in groups {
            let group: Vec<Line> = group;
            if !group.is_empty() && !is_only_files {
                lines.push(Line::Heading(name));
            }
            lines.extend(group);
        }
        lines
    }

    fn follow_results(&mut self, board: &Board, cx: &App) {
        let finder = self.models.finder.read(cx);
        let open = self.models.session.read(cx).open();
        let basis = Basis {
            version: finder.version,
            words: self.typed(cx),
            is_everywhere: self.is_everywhere,
            sort: self.sort,
            columns: self.columns(),
            revision: open.map_or(0, |open| open.snapshot.revision),
        };
        let before = self.results.made_of.as_ref();
        if before == Some(&basis) {
            return;
        }
        let asks_the_same = before.is_some_and(|before| {
            before.words == basis.words && before.is_everywhere == basis.is_everywhere
        });
        let place = self.results.list.logical_scroll_top();
        let lines = self.lines(board, &basis, cx);
        self.results.list.reset(lines.len());
        if asks_the_same {
            self.results.list.scroll_to(place);
        }
        self.results.lines = Rc::new(lines);
        self.results.made_of = Some(basis);
    }

    pub(super) fn found(&mut self, board: Arc<Board>, cx: &mut Context<Self>) -> AnyElement {
        self.follow_results(&board, cx);
        let lines = self.results.lines.clone();
        if lines.is_empty() {
            return self.nothing_found(cx);
        }
        let rows = list(
            self.results.list.clone(),
            cx.processor(move |this, index: usize, _, cx| match lines.get(index) {
                Some(line) => this.line(&board, line, index, cx),
                None => div().into_any_element(),
            }),
        );
        div()
            .id("media-found")
            .role(Role::List)
            .aria_label("Found")
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows.size_full())
            .child(Scrollbar::of_list("media-found-bar", &self.results.list))
            .into_any_element()
    }

    fn line(
        &self,
        board: &Arc<Board>,
        line: &Line,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match line {
            Line::Heading(name) => words(*name, theme::SMALL, theme::TEXT_2)
                .font_weight(theme::MEDIUM)
                .px(px(SIDE))
                .pt(px(if index == 0 { 0.0 } else { 12.0 }))
                .pb(px(6.0))
                .into_any_element(),
            Line::Tiles(media) => self.tiles(board, media, cx).into_any_element(),
            Line::Moment(moment) => self.moment(board, moment, cx),
            Line::Recent(media) => self.recent(media, cx),
        }
    }

    fn moment(
        &self,
        board: &Arc<Board>,
        moment: &FootageHit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = SharedString::from(format!("moment-{}", moment.id));
        let picture = match moment.kind {
            FootageKind::Audio => None,
            _ => self.models.pictures.update(cx, |pictures, cx| {
                pictures.moment(&moment.fingerprint, moment.start.max(0.0) as u32, cx)
            }),
        };
        let here = moment.media.as_ref();
        let media = here.and_then(|id| board.project.media.iter().find(|media| media.id == *id));
        let media = media.cloned();
        let has_time = moment.kind != FootageKind::Image;
        let at = clock(moment.start);
        let (text, matched) = quote(moment);
        let bold = HighlightStyle {
            color: Some(theme::TEXT.into()),
            font_weight: Some(FontWeight::MEDIUM),
            ..HighlightStyle::default()
        };
        let is_seen = moment.source == FootageSource::Visual;
        let named = [
            moment.name.clone(),
            if has_time { at.clone() } else { String::new() },
            text.clone(),
            match &media {
                Some(_) => String::new(),
                None => format!("from {}", moment.project.name),
            },
        ];
        let named: Vec<_> = named.into_iter().filter(|it| !it.is_empty()).collect();
        let under = div()
            .flex()
            .items_start()
            .gap(px(4.0))
            .children(is_seen.then(|| {
                div()
                    .pt(px(2.0))
                    .child(icon(Icon::Shown, 12.0, theme::TEXT_3))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .type_size(theme::SMALL)
                    .text_color(theme::TEXT_2)
                    .line_clamp(2)
                    .child(StyledText::new(text).with_highlights([(matched, bold)])),
            );
        let row = Row {
            id: id.clone(),
            named: named.join(", "),
            picture: picture.clone(),
            instead: icon_of(moment.kind),
            time: has_time.then_some(at),
            title: moment.name.clone().into(),
            under: under.into_any_element(),
            add: match &media {
                Some(media) => self.add_moment(moment, media, board),
                None => self.add_recent(&moment.recent, &moment.name, &moment.project.name, cx),
            },
        };
        let row = row.draw();
        let row = match media {
            None => row,
            Some(media) => {
                let part = stretch_of(moment, &media, board.fps);
                let (models, typed) = (self.models.clone(), media.clone());
                let carried = MediaDrag {
                    media,
                    part,
                    picture,
                };
                row.cursor_pointer()
                    .tab_index(0)
                    .focus_visible(ring)
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" {
                            cx.stop_propagation();
                            add_part_to_timeline(&models, &typed, part, window, cx);
                        }
                    })
                    .on_drag(carried, |drag, grip, _, cx| {
                        cx.new(|_| Carried::media(drag, grip))
                    })
            }
        };
        div().px(px(SIDE - 8.0)).child(row).into_any_element()
    }

    fn add_moment(&self, moment: &FootageHit, media: &Arc<Media>, board: &Board) -> Button {
        let (models, media) = (self.models.clone(), media.clone());
        let part = stretch_of(moment, &media, board.fps);
        let id = SharedString::from(format!("add-moment-{}", moment.id));
        let name = match part {
            Some(_) => format!("Add {} at {}", moment.name, clock(moment.start)),
            None => format!("Add {}", moment.name),
        };
        Button::icon(id, Icon::Plus, name).on_press(move |_, window, cx| {
            add_part_to_timeline(&models, &media, part, window, cx);
        })
    }

    fn add_recent(&self, id: &str, name: &str, project: &str, cx: &App) -> Button {
        let finder = self.models.finder.clone();
        let adding = finder.read(cx).adding.as_deref();
        let why_not = match adding {
            Some(adding) if adding == id => Some("It is brought into this project"),
            Some(_) => Some("Another one is brought in"),
            None => None,
        };
        let wanted = id.to_string();
        Button::quiet(SharedString::from(format!("bring-{id}")), "Add")
            .named(format!("Add {name} from {project} to this project"))
            .size(theme::SMALL)
            .height(theme::DENSE)
            .padding(8.0)
            .filled()
            .disabled(why_not)
            .on_press(move |_, window, cx| {
                finder.update(cx, |finder, cx| finder.add(&wanted, window, cx));
            })
    }

    fn recent(&self, media: &RecentMedia, cx: &mut Context<Self>) -> AnyElement {
        let picture = match media.thumb {
            Some(true) => self
                .models
                .pictures
                .update(cx, |pictures, cx| pictures.recent(&media.id, cx)),
            _ => None,
        };
        let facts = facts_of(media);
        let row = Row {
            id: SharedString::from(format!("recent-{}", media.id)),
            named: format!("{}, {facts}", media.name),
            picture,
            instead: icon_of(media.kind),
            time: None,
            title: media.name.clone().into(),
            under: words(facts, theme::SMALL, theme::TEXT_2)
                .whitespace_normal()
                .line_clamp(2)
                .into_any_element(),
            add: self.add_recent(&media.id, &media.name, &media.project.name, cx),
        };
        div()
            .px(px(SIDE - 8.0))
            .child(row.draw())
            .into_any_element()
    }

    fn nothing_found(&self, cx: &App) -> AnyElement {
        let finder = self.models.finder.read(cx);
        if finder.is_busy() || finder.problem.is_some() {
            return div().flex_1().into_any_element();
        }
        let status = finder.status.as_ref();
        let is_heard = status.is_none_or(|status| status.indexed >= status.clips);
        let (title, next) = match (self.typed(cx).is_empty(), is_heard) {
            (true, _) => (
                "No other projects yet",
                "What you import, record or generate in them shows up here.",
            ),
            (false, false) => (
                "Nothing matches",
                "Index the footage to search in what is said, too.",
            ),
            (false, true) => (
                "Nothing matches",
                "To search what is on screen, ask the agent to describe your footage.",
            ),
        };
        div()
            .flex_1()
            .min_h_0()
            .child(nothing(title, next))
            .into_any_element()
    }

    /// One line of the grid.
    pub(super) fn tiles(
        &self,
        board: &Arc<Board>,
        media: &[Arc<Media>],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let tile = self.tile_width();
        let tiles: Vec<_> = media
            .iter()
            .map(|media| self.tile(board, media, tile, cx))
            .collect();
        div()
            .flex()
            .gap(px(GAP))
            .px(px(SIDE))
            .h(px(tile * 9.0 / 16.0 + UNDER))
            .children(tiles)
    }

    pub(super) fn tile_width(&self) -> f32 {
        let room = self.width - 2.0 * SIDE + GAP;
        room / self.columns() as f32 - GAP
    }
}

/// Above what was found: why it may be less than there is.
impl Library {
    pub(super) fn index_state(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let finder = self.models.finder.read(cx);
        if let Some(problem) = finder.problem.clone() {
            return Some(notice(problem, None));
        }
        let status = finder.status.clone()?;
        if status.phase == uncut_protocol::FootagePhase::Running {
            return Some(self.indexing(&status));
        }
        let finder = self.models.finder.clone();
        let index = |button: Button| {
            button
                .named("Index footage, so that what is said in it can be searched")
                .on_press(move |_, window, cx| {
                    finder.update(cx, |finder, cx| finder.index(window, cx));
                })
        };
        if let Some(error) = status.error {
            let clips = match status.failed {
                1 => "1 clip".to_string(),
                failed => format!("{failed} clips"),
            };
            let text = format!("{clips} couldn't be indexed. {error}");
            return Some(notice(
                text,
                Some(index(Button::secondary("index-footage", "Try again"))),
            ));
        }
        if status.indexed >= status.clips {
            return None;
        }
        let (indexed, clips) = (status.indexed, status.clips);
        let text = format!("{indexed} of {clips} clips searchable by what is said");
        Some(state_line(
            text,
            theme::TEXT_2,
            Some(index(small_button("index-footage", "Index footage"))),
        ))
    }

    fn indexing(&self, status: &uncut_protocol::FootageStatus) -> AnyElement {
        use uncut_protocol::FootageWait;
        let text = match status.waiting {
            Some(FootageWait::Export) => "Indexing waits for the export to finish".to_string(),
            Some(FootageWait::Model) => "Downloading the speech model".to_string(),
            None => {
                let current = status.current.as_deref().unwrap_or("footage");
                let (indexed, clips) = (status.indexed, status.clips);
                format!("Indexing {current}, {indexed} of {clips} done")
            }
        };
        let finder = self.models.finder.clone();
        let stop = small_button("stop-indexing", "Cancel")
            .named("Stop indexing")
            .on_press(move |_, window, cx| {
                finder.update(cx, |finder, cx| finder.stop_indexing(window, cx));
            });
        progress_line(text, status.progress, stop)
    }

    /// The downloads from links that go on.
    pub(super) fn downloads(&self, cx: &App) -> Vec<AnyElement> {
        let links = self.models.links.clone();
        let jobs = links.read(cx).active(cx).into_iter();
        jobs.map(|job| {
            let status = job.status.clone().unwrap_or("Starting…".into());
            let title = crate::finder::title_of(&job).to_string();
            let (links, id) = (links.clone(), job.id.clone());
            let why_not = (job.phase == uncut_protocol::LinkPhase::Importing)
                .then_some("It is added to the project now");
            let stop = small_button(SharedString::from(format!("stop-{id}")), "Cancel")
                .named(format!("Cancel the import of {title}"))
                .disabled(why_not)
                .on_press(move |_, window, cx| {
                    let id = id.clone();
                    links.update(cx, |links, cx| links.cancel(id, window, cx));
                });
            progress_line(
                format!("{title}: {status}"),
                job.progress.unwrap_or(0.0),
                stop,
            )
        })
        .collect()
    }
}

fn small_button(id: impl Into<gpui::ElementId>, label: &'static str) -> Button {
    Button::quiet(id, label)
        .size(theme::SMALL)
        .height(theme::DENSE)
        .padding(6.0)
}

fn notice(text: impl Into<SharedString>, help: Option<Button>) -> AnyElement {
    let notice = Notice::new("media-state", text).help(help);
    div()
        .flex_none()
        .px(px(SIDE))
        .pb(px(8.0))
        .child(notice)
        .into_any_element()
}

fn state_line(
    text: impl Into<SharedString>,
    colour: gpui::Rgba,
    button: Option<Button>,
) -> AnyElement {
    let text = text.into();
    div()
        .id("media-state")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .pl(px(SIDE))
        .pr(px(SIDE - 6.0))
        .pb(px(8.0))
        .child(
            words(text, theme::SMALL, colour)
                .figures()
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
        )
        .children(button)
        .into_any_element()
}

fn progress_line(text: String, part: f64, stop: Button) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .flex_col()
        .child(state_line(text, theme::TEXT_2, Some(stop)))
        .child(
            div()
                .px(px(SIDE))
                .pb(px(10.0))
                .child(super::super::link::bar(part)),
        )
        .into_any_element()
}
