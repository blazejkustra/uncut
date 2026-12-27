//! The library's Transcript: the words of the timeline or of one item, to go to and to cut.

mod captions;
mod document;
mod models;
mod notes;
mod paint;
mod rows;
mod tools;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};

use self::rows::Rows;
use crate::analyses::Spoken;
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Select, nothing, words};
use crate::theme;
use crate::words::Page;

pub use self::models::SpeechModels;
pub use self::notes::progress;

const SIDE: f32 = 16.0;
/// A lower window starts without the tools, so that the words have room.
const TOOLS_FIT_FROM: Pixels = px(720.0);
/// After a turn of the wheel the page stays where it is this long, also while it plays.
const RESTS_AFTER_SCROLL: Duration = Duration::from_secs(3);

pub struct Transcript {
    models: Models,
    width: f32,
    broken: Broken,
    /// The width of every word that was measured.
    widths: HashMap<SharedString, f32>,
    scroll: ScrollHandle,
    /// Where the document is in the window.
    area: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    is_dragging: bool,
    /// The word that is heard now.
    spoken: Option<usize>,
    clock: Option<Task<()>>,
    /// Whether the tools are put away, once that was chosen.
    is_folded: Option<bool>,
    scrolled: Option<Instant>,
    #[cfg(feature = "driver")]
    pub draws: u64,
}

/// The page in rows, and what they were made of.
#[derive(Default)]
struct Broken {
    page: Option<Arc<Page>>,
    width: f32,
    notes: Vec<f32>,
    rows: Rc<Rows>,
}

impl Transcript {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.words, |this, _, cx| {
            this.follow(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&models.analyses, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.transport, |this, _, cx| this.follow(cx))
            .detach();
        let focus = cx.focus_handle().tab_stop(true);
        cx.on_focus(&focus, window, |_, _, cx| cx.notify()).detach();
        cx.on_blur(&focus, window, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            width: 0.0,
            broken: Broken::default(),
            widths: HashMap::new(),
            scroll: ScrollHandle::new(),
            area: Rc::default(),
            focus,
            is_dragging: false,
            spoken: None,
            clock: None,
            is_folded: None,
            scrolled: None,
            #[cfg(feature = "driver")]
            draws: 0,
        }
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            cx.notify();
        }
    }

    fn is_folded(&self, window: &Window) -> bool {
        let is_low = window.viewport_size().height < TOOLS_FIT_FROM;
        self.is_folded.unwrap_or(is_low)
    }

    /// Puts the tools away or shows them, beside the name of the section.
    pub fn fold(&self, this: &Entity<Self>, window: &Window, cx: &App) -> Option<AnyElement> {
        if self.page(cx).blocks.is_empty() {
            return None;
        }
        let is_folded = self.is_folded(window);
        let (icon, name) = match is_folded {
            true => (Icon::ChevronRight, "Show the transcript tools"),
            false => (Icon::ChevronDown, "Hide the transcript tools"),
        };
        let this = this.clone();
        let button = Button::icon("fold-tools", icon, name)
            .icon_size(14.0)
            .on_press(move |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.is_folded = Some(!is_folded);
                    cx.notify();
                });
                window.refresh();
            });
        Some(button.into_any_element())
    }

    fn page(&self, cx: &App) -> Arc<Page> {
        self.models.words.read(cx).page().clone()
    }

    /// Lights up the word that is heard, and wakes again when the next one begins. Nothing is drawn
    /// in between.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let page = self.page(cx);
        let transport = self.models.transport.read(cx);
        let position = transport.player().position();
        let spoken = page.heard_at(position.frame.floor());
        self.clock = None;
        if position.rate > 0.0
            && let Some(next) = page.next_change(position.frame.floor())
        {
            let seconds = (next - position.frame) / transport.fps() / position.rate;
            let wait = Duration::from_secs_f64(seconds.max(0.004));
            self.clock = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, Self::follow).ok();
            }));
        }
        if spoken == self.spoken {
            return;
        }
        self.spoken = spoken;
        let rests = self
            .scrolled
            .is_some_and(|at| at.elapsed() < RESTS_AFTER_SCROLL);
        if let Some(place) = spoken.filter(|_| position.rate != 0.0 && !rests) {
            self.reveal(place);
        }
        cx.notify();
    }

    /// Scrolls until a word shows, and not at all when it does.
    fn reveal(&self, place: usize) {
        let rows = &self.broken.rows;
        let Some(row) = rows.row_of(place).map(|row| &rows.rows[row]) else {
            return;
        };
        let height = f32::from(self.scroll.bounds().size.height);
        let offset = self.scroll.offset();
        let top = -f32::from(offset.y);
        let is_seen = row.top >= top && row.top + row.height <= top + height;
        if is_seen || height <= 0.0 {
            return;
        }
        let target = (row.top - height / 3.0).clamp(0.0, (rows.height - height).max(0.0));
        self.scroll.set_offset(gpui::point(offset.x, px(-target)));
    }

    fn source(&self, cx: &App) -> Option<AnyElement> {
        let model = self.models.words.read(cx);
        if model.choices.is_empty() {
            return None;
        }
        let main = SharedString::from("Main track");
        let others = model.choices.iter().map(|it| it.label.clone().into());
        let names: Vec<SharedString> = std::iter::once(main).chain(others).collect();
        let chosen = model.chosen_source().map_or(0, |index| index + 1);
        let words_model = self.models.words.clone();
        let select = Select::new(
            "source",
            "What to read",
            names,
            Some(chosen),
            move |index, _, cx| {
                words_model.update(cx, |it, cx| it.choose_source(index.checked_sub(1), cx));
            },
        );
        Some(
            div()
                .flex()
                .flex_none()
                .px(px(SIDE))
                .pb(px(8.0))
                .child(select)
                .into_any_element(),
        )
    }

    /// What went wrong with the last request.
    fn problem(&self, cx: &App) -> Option<AnyElement> {
        let why = self.models.analyses.read(cx).problem.clone()?;
        let analyses = self.models.analyses.clone();
        let close = Button::icon("dismiss-problem", Icon::Close, "Dismiss")
            .height(theme::DENSE)
            .icon_size(12.0)
            .on_press(move |_, _, cx| analyses.update(cx, |it, cx| it.dismiss_problem(cx)));
        Some(
            div()
                .id("problem")
                .role(Role::Alert)
                .aria_label(why.clone())
                .flex()
                .flex_none()
                .items_start()
                .gap(px(4.0))
                .pl(px(SIDE))
                .pr(px(10.0))
                .pb(px(8.0))
                .child(
                    words(why, theme::SMALL, theme::ERROR)
                        .whitespace_normal()
                        .flex_1()
                        .min_w_0(),
                )
                .child(close)
                .into_any_element(),
        )
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.page(cx).blocks.is_empty() {
            return self.document(window, cx);
        }
        let has_source = self.models.words.read(cx).chosen_source().is_some();
        let next = match has_source {
            true => "Nothing is said in this one.",
            false => "Speech on the main track shows here as words you can cut.",
        };
        nothing("No transcript yet", next).into_any_element()
    }
}

impl Render for Transcript {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "driver")]
        {
            self.draws += 1;
        }
        let has_page = !self.page(cx).blocks.is_empty();
        let has_tools = has_page && !self.is_folded(window);
        let tools = has_tools.then(|| self.tools(cx));
        let source = self.source(cx);
        let problem = self.problem(cx);
        let body = self.body(window, cx);
        let bar = self.bar(cx);
        div()
            .id("transcript")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(source)
            .children(tools)
            .children(problem)
            .child(div().relative().flex_1().min_h_0().child(body))
            .children(bar)
    }
}

/// Whether words of a media are here to work with.
fn has_words(models: &Models, page: &Page, cx: &App) -> bool {
    let analyses = models.analyses.read(cx);
    let is_here = |media: &str| matches!(analyses.spoken(media), Some(Spoken::Here(_)));
    page.blocks.iter().any(|block| is_here(&block.media))
}
