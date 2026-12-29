//! What stands under the choice of an offline voice: cloning one, and removing one's own.

use gpui::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_protocol::{GeneratorInfo, OptionValue};

use super::Generate;
use super::cloning::CloneForm;
use super::work::small;
use crate::assets::Icon;
use crate::making::options_of;
use crate::parts::{Button, Notice, words};
use crate::theme;
use crate::voices::News;

pub(super) const VOICE: &str = "voice";

/// Whether the voices of this generator are those that can be cloned.
pub(super) fn has_own_voices(generator: &GeneratorInfo) -> bool {
    generator.id.ends_with("reverb.voiceover")
}

impl Generate {
    pub(super) fn hear_of_voices(&mut self, news: &News, cx: &mut Context<Self>) {
        self.making
            .update(cx, |making, cx| making.forget_choices(VOICE, cx));
        if let News::Cloned(id) = news {
            self.set(VOICE, OptionValue::Choice(id.clone()), cx);
            self.cloning = None;
        }
    }

    fn open_cloning(
        &mut self,
        generator: &GeneratorInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = generator.options.iter().flatten();
        let mut languages = options.filter(|option| option.id == "language");
        let languages = languages.next().and_then(|option| option.choices.clone());
        let mut languages = languages.unwrap_or_default();
        languages.retain(|language| language.value != "auto");
        let form = cx.new(|cx| CloneForm::new(&self.models, &self.voices, languages, window, cx));
        self.cloning = Some(form);
        self.removing = false;
        cx.notify();
    }

    pub(super) fn own_voices(
        &mut self,
        generator: &GeneratorInfo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let voices = self.voices.read(cx);
        let running = voices.running().map(|job| {
            let status = job.status.clone();
            (
                job.name.clone(),
                status.unwrap_or_else(|| "Working…".into()),
            )
        });
        let why = voices
            .problem()
            .map(|why| Notice::new("voice-problem", why).into_any_element());
        let body = match (running, &self.cloning) {
            (Some((name, status)), _) => self.cloning_now(&name, status, cx),
            (None, Some(form)) => {
                let form = form.clone().into_any_element();
                self.with_a_way_out(form, cx)
            }
            (None, None) => self.voice_buttons(generator, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(body)
            .children(why)
            .into_any_element()
    }

    fn cloning_now(&self, name: &str, status: String, cx: &mut Context<Self>) -> AnyElement {
        let label = format!("Cloning \"{name}\". {status}");
        let cancel = small(Button::secondary("cancel-clone", "Cancel")).on_press(cx.listener(
            |this, _, _, cx| {
                this.voices.update(cx, |voices, cx| voices.cancel(cx));
            },
        ));
        div()
            .id("cloning-now")
            .role(Role::Status)
            .aria_label(label)
            .p(px(10.0))
            .rounded(theme::RADIUS_BLOCK)
            .bg(theme::RAISED)
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        words(format!("Cloning \"{name}\""), theme::BODY, theme::TEXT_2).truncate(),
                    )
                    .child(words(status, theme::SMALL, theme::TEXT_3).whitespace_normal()),
            )
            .child(cancel)
            .into_any_element()
    }

    fn with_a_way_out(&self, form: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let close = Button::icon("close-cloning", Icon::Close, "Close").on_press(cx.listener(
            |this, _, _, cx| {
                this.cloning = None;
                cx.notify();
            },
        ));
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(words("Clone a voice", theme::BODY, theme::TEXT).font_weight(theme::MEDIUM))
            .child(close);
        div()
            .p(px(10.0))
            .rounded(theme::RADIUS_BLOCK)
            .border_1()
            .border_color(theme::BORDER_STRONG)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(head)
            .child(form)
            .into_any_element()
    }

    fn voice_buttons(&self, generator: &GeneratorInfo, cx: &mut Context<Self>) -> AnyElement {
        let now = options_of(generator, &self.options);
        let own = match now.get(VOICE) {
            Some(OptionValue::Choice(id)) => self.voices.read(cx).cloned(id),
            _ => None,
        };
        let own = own.map(|voice| (voice.id.clone(), voice.name.clone()));
        if let (true, Some((id, name))) = (self.removing, &own) {
            return self.really_remove(id.clone(), name, cx);
        }
        let of = generator.clone();
        let clone = small(Button::secondary("open-cloning", "Clone a voice"))
            .on_press(cx.listener(move |this, _, window, cx| this.open_cloning(&of, window, cx)));
        let remove = own.map(|(_, name)| {
            small(Button::secondary("remove-voice", "Remove"))
                .named(format!("Remove {name}"))
                .on_press(cx.listener(|this, _, _, cx| {
                    this.removing = true;
                    cx.notify();
                }))
        });
        div()
            .flex()
            .justify_end()
            .gap(px(6.0))
            .children(remove)
            .child(clone)
            .into_any_element()
    }

    fn really_remove(&self, id: String, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let text = format!(
            "Remove {name} from this Mac? Voiceovers that were made already keep their sound."
        );
        let remove = Button::secondary("really-remove", "Remove")
            .height(theme::DENSE)
            .on_press(cx.listener(move |this, _, _, cx| {
                let id = id.clone();
                this.voices.update(cx, |voices, cx| voices.remove(id, cx));
                this.options.shift_remove(VOICE);
                this.removing = false;
                cx.notify();
            }));
        let keep = Button::secondary("keep-voice", "Keep")
            .height(theme::DENSE)
            .on_press(cx.listener(|this, _, _, cx| {
                this.removing = false;
                cx.notify();
            }));
        div()
            .p(px(10.0))
            .rounded(theme::RADIUS_BLOCK)
            .bg(theme::RAISED)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(words(text, theme::BODY, theme::TEXT_2).whitespace_normal())
            .child(div().flex().gap(px(6.0)).child(remove).child(keep))
            .into_any_element()
    }
}
