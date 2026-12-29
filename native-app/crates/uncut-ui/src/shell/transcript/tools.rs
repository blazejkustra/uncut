//! What can be done with all the words, and with those that are picked.

use gpui::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use uncut_model::ItemType;
use uncut_protocol::AnalyzerName;

use super::captions::MakeCaptions;
use super::{SIDE, SpeechModels, Transcript, has_words};
use crate::analyses::{in_words, wanted_model};
use crate::assets::Icon;
use crate::commands::run;
use crate::keymap::Command;
use crate::menus::{Act, key_text};
use crate::parts::{Button, Look as _, Popups, Select, words};
use crate::shell::translate::TranslateCaptions;
use crate::theme;
use crate::words::{Find, PAUSES, Sweep};

const NAMES: f32 = 58.0;

fn row(name: &'static str, middle: impl IntoElement, end: impl IntoElement) -> AnyElement {
    div()
        .h(px(32.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            words(name, theme::SMALL, theme::TEXT_2)
                .flex_none()
                .w(px(NAMES)),
        )
        .child(div().flex_1().min_w_0().flex().items_center().child(middle))
        .child(end)
        .into_any_element()
}

/// "12, 3.4 s", or "12, 1 too close to cut", and nothing until they are counted. The first number is
/// that of the words marked in the text.
fn found(find: Option<Find>) -> SharedString {
    match find {
        None => SharedString::default(),
        Some(find) if find.count + find.stuck == 0 => "None found".into(),
        Some(find) if find.count == 0 => format!("{}, too close to cut", find.stuck).into(),
        Some(find) if find.stuck > 0 => {
            let all = find.count + find.stuck;
            format!("{all}, {} too close to cut", find.stuck).into()
        }
        Some(find) => format!("{}, {:.1} s", find.count, find.seconds).into(),
    }
}

/// "12 over 0.5 s", the choice being the length.
fn pauses_label(find: Option<Find>, least: f64) -> String {
    let least = seconds_label(least);
    match find {
        Some(find) if find.count > 0 => format!("{} over {least}", find.count),
        Some(_) => format!("None over {least}"),
        None => format!("Over {least}"),
    }
}

pub fn seconds_label(seconds: f64) -> String {
    format!("{seconds} s")
}

/// "1 word" or "5 words".
fn count_label(count: usize) -> String {
    match count {
        1 => "1 word".to_string(),
        _ => format!("{count} words"),
    }
}

impl Transcript {
    fn remove(
        &self,
        what: Sweep,
        name: &'static str,
        find: Option<Find>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let model = self.models.words.clone();
        let nothing = match find.unwrap_or_default() {
            Find {
                count: 0, stuck: 0, ..
            } => Some("There are none in this edit"),
            Find { count: 0, .. } => {
                Some("They touch the words around them. Select one in the text to cut it anyway")
            }
            _ => None,
        };
        let is_inexact = what == Sweep::Fillers && !model.read(cx).with_old_times(cx).is_empty();
        let old_times =
            is_inexact.then_some("Read the speech again first: these times are inexact");
        let model_now = model.read(cx);
        let unfinished = model_now
            .is_transcribing(cx)
            .then_some("Wait until everything is transcribed");
        let obstacle = model_now.obstacle(cx).or(unfinished);
        let why = obstacle.or(old_times).or(nothing);
        Button::secondary(name, "Remove")
            .named(name)
            .height(theme::DENSE)
            .size(theme::SMALL)
            .disabled(why)
            .on_press(move |_, window, cx| {
                model.update(cx, |model, cx| model.sweep(what, window, cx));
            })
    }

    pub(super) fn tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page(cx);
        let is_ready = has_words(&self.models, &page, cx);
        let sweeps = is_ready.then(|| self.sweeps(cx)).into_iter().flatten();
        let captions = is_ready.then(|| self.captions_row(cx));
        let old_times = is_ready.then(|| self.old_times_row(cx)).flatten();
        div()
            .id("transcript-tools")
            .role(Role::Toolbar)
            .aria_label("Transcript tools")
            .flex()
            .flex_none()
            .flex_col()
            .pl(px(SIDE))
            .pr(px(12.0))
            .pb(px(8.0))
            .children(old_times)
            .children(sweeps)
            .children(captions)
            .child(self.model_row(cx))
            .into_any_element()
    }

    /// Words with the times an older Uncut gave them can be read again.
    fn old_times_row(&self, cx: &App) -> Option<AnyElement> {
        let old = self.models.words.read(cx).with_old_times(cx);
        if old.is_empty() {
            return None;
        }
        let analyses = self.models.analyses.clone();
        let job = old.iter().find_map(|media| {
            let mut active = analyses.read(cx).active(media, cx);
            active.find(|job| job.analyzer == AnalyzerName::Transcript)
        });
        let state = job.map_or_else(|| "Old and inexact".to_string(), in_words);
        let again = Button::secondary("read-speech-again", "Read again")
            .named("Read the speech again for exact word times")
            .height(theme::DENSE)
            .size(theme::SMALL)
            .disabled(job.map(|_| "The speech is being read"))
            .on_press(move |_, _, cx| {
                analyses.update(cx, |it, cx| it.transcribe(old.clone(), cx));
            });
        let state = SharedString::from(state);
        let state = words(state.clone(), theme::SMALL, theme::TEXT_2)
            .id("old-times")
            .role(Role::Status)
            .aria_label(state)
            .truncate();
        Some(row("Times", state, again))
    }

    fn sweeps(&self, cx: &App) -> [AnyElement; 2] {
        let model = self.models.words.read(cx);
        let (fillers, pauses, least) = (model.fillers, model.pauses, model.least_pause);
        let is_transcribing = model.is_transcribing(cx);
        let of_fillers = match is_transcribing {
            true => "After transcribing".into(),
            false => found(fillers),
        };
        let fillers_found = words(of_fillers.clone(), theme::SMALL, theme::TEXT_3)
            .id("fillers-found")
            .role(Role::Status)
            .aria_label(of_fillers)
            .figures()
            .truncate();
        let of_fillers = self.remove(Sweep::Fillers, "Remove fillers", fillers, cx);
        let of_pauses = self.remove(Sweep::Pauses, "Remove pauses", pauses, cx);
        let chosen = PAUSES.iter().position(|seconds| *seconds == least);
        let words_model = self.models.words.clone();
        let select = Select::new(
            "least-pause",
            "Pauses longer than",
            PAUSES.map(seconds_label),
            chosen,
            move |index, _, cx| {
                words_model.update(cx, |it, cx| it.set_least_pause(PAUSES[index], cx));
            },
        )
        .shown(pauses_label(pauses.filter(|_| !is_transcribing), least))
        .plain();
        let middle = div().ml(px(-8.0)).min_w_0().child(select);
        [
            row("Fillers", fillers_found, of_fillers),
            row("Pauses", middle, of_pauses),
        ]
    }

    /// Whether captions of these words are on the timeline.
    fn has_captions(&self, cx: &App) -> bool {
        let board = self.models.session.read(cx).kept_board();
        board.is_some_and(|board| {
            let mut clips = board.clips();
            clips.any(|(_, clip)| clip.item.item_type == ItemType::Captions)
        })
    }

    fn captions_row(&self, cx: &App) -> AnyElement {
        let has_some = self.has_captions(cx);
        let state = match has_some {
            true => "",
            false => "Not made yet",
        };
        let label = if has_some { "Remake…" } else { "Make…" };
        let name = match has_some {
            true => "Remake captions",
            false => "Make captions",
        };
        let models = self.models.clone();
        let make = Button::secondary("make-captions", label)
            .named(name)
            .height(theme::DENSE)
            .size(theme::SMALL)
            .disabled(self.models.words.read(cx).obstacle(cx))
            .on_press(move |press, window, cx| {
                let panel = cx.new(|cx| MakeCaptions::new(models.clone(), has_some, cx));
                Popups::panel_under(press, panel.into(), window, cx);
            });
        let models = self.models.clone();
        let translate = has_some.then(|| {
            Button::secondary("translate-captions", "Translate…")
                .named("Translate the captions")
                .height(theme::DENSE)
                .size(theme::SMALL)
                .on_press(move |press, window, cx| {
                    let panel = cx.new(|cx| TranslateCaptions::new(models.clone(), None, cx));
                    Popups::panel_under(press, panel.into(), window, cx);
                })
        });
        let state = words(state, theme::SMALL, theme::TEXT_3).truncate();
        let actions = div().flex().gap(px(4.0)).children(translate).child(make);
        row("Captions", state, actions)
    }

    fn model_row(&self, cx: &App) -> AnyElement {
        let analyses = self.models.analyses.read(cx);
        let state = analyses.speech_models();
        let name = state
            .and_then(wanted_model)
            .map_or_else(|| "Loading…".to_string(), |model| model.name.clone());
        let models = self.models.clone();
        let change = Button::secondary("speech-model", "Change…")
            .named("Change the speech model")
            .height(theme::DENSE)
            .size(theme::SMALL)
            .on_press(move |press, window, cx| {
                let panel = cx.new(|cx| SpeechModels::in_a_panel(&models.analyses, cx));
                Popups::panel_under(press, panel.into(), window, cx);
            });
        let name = words(name, theme::SMALL, theme::TEXT_3).truncate();
        row("Speech", name, change)
    }

    /// What can be done with the picked words, at the bottom.
    pub(super) fn bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let model = self.models.words.read(cx);
        let count = model.picked().len();
        let obstacle = model.obstacle(cx);
        if count == 0 && obstacle.is_none() {
            return None;
        }
        let says: SharedString = match (model.is_measuring, count) {
            (true, _) => "Measuring the sound before cutting…".into(),
            (false, 0) => "The main track is locked: unlock it to cut by text.".into(),
            (false, count) => count_label(count).into(),
        };
        let state = words(says.clone(), theme::SMALL, theme::TEXT_2)
            .id("words-state")
            .role(Role::Status)
            .aria_label(says)
            .whitespace_normal()
            .flex_1()
            .min_w_0();
        let actions = (count > 0).then(|| self.bar_actions(obstacle, cx));
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.0))
                .min_h(px(44.0))
                .pl(px(SIDE))
                .pr(px(10.0))
                .py(px(8.0))
                .border_t_1()
                .border_color(theme::HAIRLINE)
                .bg(theme::RAISED)
                .child(state)
                .children(actions.into_iter().flatten())
                .into_any_element(),
        )
    }

    fn bar_actions(&self, obstacle: Option<&'static str>, cx: &App) -> [AnyElement; 3] {
        let (cut, clear) = (self.models.words.clone(), self.models.words.clone());
        let models = self.models.clone();
        let cut = Button::primary("cut-words", "Cut")
            .named("Cut the selected words")
            .key(key_text(Act::Delete, cx))
            .height(theme::CONTROL)
            .disabled(obstacle)
            .on_press(move |_, window, cx| {
                cut.update(cx, |model, cx| model.cut_picked(window, cx));
            });
        let chat = Button::icon("words-to-chat", Icon::Chat, "Add the words to chat")
            .key(key_text(Act::AddToChat, cx))
            .on_press(move |_, window, cx| run(Command::AddToChat, &models, window, cx));
        let clear = Button::icon("clear-words", Icon::Close, "Clear the selection")
            .key("Esc")
            .icon_size(12.0)
            .on_press(move |_, _, cx| clear.update(cx, |model, cx| model.clear(cx)));
        [
            chat.into_any_element(),
            clear.into_any_element(),
            cut.into_any_element(),
        ]
    }
}
