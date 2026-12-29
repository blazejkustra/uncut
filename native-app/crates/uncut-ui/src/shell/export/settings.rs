//! The right side of the Export sheet: the qualities with what goes with them, or the settings of
//! one's own.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use uncut_protocol::{ExportCodec, ExportEncoder, ExportQuality, SubtitleFormat};

use super::ExportSheet;
use super::choices::{
    CODECS, Captions, Choices, LANGUAGES, QUALITIES, frame_rates, is_prores, loudnesses,
    output_size, preset_bitrate, quality_name, rate_words, short_sides, size_words,
};
use crate::assets::Icon;
use crate::parts::{Button, Change, Look as _, NumberField, Select, Switch, icon, ring, words};
use crate::theme;

const NO_CAPTIONS: &str = "This video has no captions";
const NO_GRAPHICS: &str = "Only graphics blur, and this video has none";
const FOR_REVIEW: &str = "A review page is always H.264";
const FOR_PRORES: &str = "ProRes sets this by itself";

type Pick = std::rc::Rc<dyn Fn(usize, &mut Choices)>;

fn row(name: &'static str, control: impl IntoElement) -> AnyElement {
    div()
        .h(px(33.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .justify_between()
        .child(words(name, theme::BODY, theme::TEXT))
        .child(control)
        .into_any_element()
}

fn radio(is_chosen: bool) -> impl IntoElement {
    let border = match is_chosen {
        true => theme::ACCENT,
        false => theme::CONTROL_OUTLINE,
    };
    div()
        .size(px(16.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(border)
        .children(is_chosen.then(|| div().size(px(8.0)).rounded_full().bg(theme::ACCENT)))
}

fn side_in(id: &'static str, from: f32, content: impl IntoElement) -> AnyElement {
    let entry = Animation::new(theme::PANELS).with_easing(theme::ease);
    div()
        .relative()
        .child(content)
        .with_animation(id, entry, move |it, part| {
            it.opacity(part).left(px(from * (1.0 - part)))
        })
        .into_any_element()
}

impl ExportSheet {
    pub(super) fn select(
        &self,
        id: &'static str,
        name: &'static str,
        choices: Vec<String>,
        chosen: usize,
        cx: &Context<Self>,
        pick: impl Fn(usize, &mut Choices) + 'static,
    ) -> Select {
        let (this, pick): (_, Pick) = (cx.entity(), std::rc::Rc::new(pick));
        Select::new(id, name, choices, Some(chosen), move |index, _, cx| {
            let pick = pick.clone();
            this.update(cx, |this, cx| {
                this.change(|choices| pick(index, choices), cx);
            });
        })
        .plain()
        .at_the_edge()
    }

    fn switch(
        &self,
        id: &'static str,
        name: &'static str,
        is_on: bool,
        cx: &Context<Self>,
        flip: impl Fn(bool, &mut Choices) + 'static,
    ) -> Switch {
        let this = cx.entity();
        Switch::new(id, name, is_on, move |to, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.change(|choices| flip(to, choices), cx);
            });
        })
    }

    fn choice(
        &self,
        name: &'static str,
        suits: &'static str,
        is_chosen: bool,
        facts: Option<(String, Option<String>)>,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let spoken = facts
            .iter()
            .flat_map(|(lines, size)| [Some(lines), size.as_ref()]);
        let spoken: String = spoken.flatten().map(|fact| format!(", {fact}")).collect();
        let end = match facts {
            Some((lines, size)) => div()
                .flex()
                .flex_col()
                .items_end()
                .child(words(lines, theme::SMALL, theme::TEXT).figures())
                .children(size.map(|size| words(size, theme::SMALL, theme::TEXT_2).figures()))
                .into_any_element(),
            None => icon(Icon::ChevronRight, 14.0, theme::TEXT_2).into_any_element(),
        };
        div()
            .id(name)
            .role(Role::RadioButton)
            .aria_label(format!("{name}{spoken}"))
            .aria_toggled(is_chosen.into())
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(46.0))
            .px(px(12.0))
            .rounded(theme::RADIUS_ROW)
            .cursor_pointer()
            .when(is_chosen, |it| it.bg(theme::ACTIVE))
            .when(!is_chosen, |it| it.hover(|style| style.bg(theme::HOVER)))
            .focus_visible(ring)
            .on_click(cx.listener(move |this, _, window, cx| {
                choose(this, window, cx);
            }))
            .child(radio(is_chosen))
            .child(
                div()
                    .flex_1()
                    .child(words(name, theme::BODY, theme::TEXT).font_weight(theme::MEDIUM))
                    .child(words(suits, theme::SMALL, theme::TEXT_2)),
            )
            .child(end)
            .into_any_element()
    }

    fn quality(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let (quality, name, suits) = QUALITIES[index];
        let alone = self.choices.preset(quality);
        let size = alone.size(&self.film);
        let facts = (
            format!("{}p", size.0.min(size.1)),
            self.megabytes(&alone, cx).map(size_words),
        );
        let is_chosen = !self.choices.is_custom && self.choices.quality == quality;
        self.choice(
            name,
            suits,
            is_chosen,
            Some(facts),
            cx,
            move |this, _, cx| {
                this.change(
                    |choices| {
                        choices.quality = quality;
                        choices.is_custom = false;
                    },
                    cx,
                );
            },
        )
    }

    fn captions(&self, cx: &Context<Self>) -> AnyElement {
        const ALL: [(Captions, &str); 3] = [
            (Captions::BurnedIn, "Burned in"),
            (Captions::None, "None"),
            (Captions::Track, "Subtitle track"),
        ];
        let reason = (!self.film.has_captions).then_some(NO_CAPTIONS);
        let now = self.choices.captions;
        let chosen = ALL.iter().position(|(it, _)| *it == now).unwrap_or(0);
        let names = ALL.iter().map(|(_, name)| name.to_string()).collect();
        let how = self
            .select("captions", "Captions", names, chosen, cx, |index, it| {
                it.captions = ALL[index].0;
            })
            .disabled(reason);
        let is_translated = self.film.is_translated();
        let has_plain_track = now == Captions::Track && self.film.has_captions && !is_translated;
        let burned = (now == Captions::BurnedIn && is_translated).then(|| self.burned_language(cx));
        let written = (now == Captions::Track && is_translated)
            .then(|| self.written_languages("track-languages", cx));
        let language = has_plain_track.then(|| {
            let names = LANGUAGES.iter().map(|(_, name)| name.to_string());
            let chosen = self.choices.language;
            self.select(
                "language",
                "Language of the track",
                names.collect(),
                chosen,
                cx,
                |index, it| it.language = index,
            )
        });
        let control = div()
            .flex()
            .min_w_0()
            .children(language)
            .children(burned)
            .children(written)
            .child(how);
        row("Captions", control)
    }

    fn subtitles(&self, cx: &Context<Self>) -> AnyElement {
        const ALL: [(Option<SubtitleFormat>, &str); 3] = [
            (None, "None"),
            (Some(SubtitleFormat::Srt), ".srt"),
            (Some(SubtitleFormat::Vtt), ".vtt"),
        ];
        let now = self.choices.subtitles;
        let chosen = ALL.iter().position(|(it, _)| *it == now).unwrap_or(0);
        let names = ALL.iter().map(|(_, name)| name.to_string()).collect();
        let control = self
            .select(
                "subtitles",
                "Subtitles file",
                names,
                chosen,
                cx,
                |index, it| {
                    it.subtitles = ALL[index].0;
                },
            )
            .disabled((!self.film.has_captions).then_some(NO_CAPTIONS));
        let this = cx.entity();
        let only = (now.is_some() && self.film.has_captions).then(|| {
            let (label, name) = match self.choices.written_languages(&self.film).len() {
                0 | 1 => ("Only this file", "Write only the subtitles file"),
                _ => ("Only these", "Write only the subtitles files"),
            };
            Button::quiet("only-subtitles", label)
                .named(name)
                .size(theme::SMALL)
                .height(theme::DENSE)
                .colour(theme::TEXT_2)
                .on_press(move |_, window, cx| {
                    this.update(cx, |this, cx| this.save_subtitles(false, window, cx));
                })
        });
        let written = (now.is_some() && self.film.is_translated())
            .then(|| self.written_languages("file-languages", cx));
        let control = div()
            .flex()
            .items_center()
            .min_w_0()
            .children(only)
            .children(written)
            .child(control);
        row("Subtitles file", control)
    }

    fn loudness(&self, cx: &Context<Self>) -> AnyElement {
        let all = loudnesses(&self.film);
        let now = self.choices.loudness;
        let chosen = all.iter().position(|(it, _)| *it == now).unwrap_or(0);
        let (kinds, names): (Vec<_>, Vec<_>) = all.into_iter().unzip();
        let control = self.select(
            "loudness",
            "Loudness",
            names,
            chosen,
            cx,
            move |index, it| {
                it.loudness = kinds[index];
            },
        );
        row("Loudness", control)
    }

    pub fn presets(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut choices: Vec<_> = (0..QUALITIES.len())
            .map(|index| self.quality(index, cx))
            .collect();
        choices.push(self.choice(
            "Custom",
            "Your codec, size and bitrate",
            self.choices.is_custom,
            None,
            cx,
            |this, window, cx| {
                this.change(|choices| choices.is_custom = true, cx);
                this.show_settings(true, window, cx);
            },
        ));
        let list = div()
            .id("quality")
            .role(Role::RadioGroup)
            .aria_label("Quality")
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(choices);
        let blurs = self.film.has_graphics && self.choices.has_motion_blur(&self.film);
        let blur = self
            .switch("motion-blur", "Motion blur", blurs, cx, |to, it| {
                it.motion_blur = Some(to);
            })
            .disabled((!self.film.has_graphics).then_some(NO_GRAPHICS));
        let review = self.switch(
            "review-page",
            "Review page",
            self.choices.review,
            cx,
            |to, it| it.review = to,
        );
        let other = self.other_editor(cx);
        let content = div()
            .flex()
            .flex_col()
            .child(list)
            .child(div().mx(px(12.0)).my(px(12.0)).h(px(1.0)).bg(theme::BORDER))
            .child(self.loudness(cx))
            .child(self.captions(cx))
            .child(self.subtitles(cx))
            .child(row("Motion blur", blur))
            .child(row("Review page", review))
            .child(row("For another editor", other));
        side_in("presets-in", -16.0, content)
    }

    fn codec_row(&self, cx: &Context<Self>) -> AnyElement {
        let now = self.choices.codec();
        let chosen = CODECS.iter().position(|(it, _)| *it == now).unwrap_or(0);
        let names = CODECS.iter().map(|(codec, name)| match is_prores(*codec) {
            true => format!("{name}, a master"),
            false => name.to_string(),
        });
        let control = self
            .select(
                "codec",
                "Codec",
                names.collect(),
                chosen,
                cx,
                |index, it| {
                    it.codec = CODECS[index].0;
                },
            )
            .disabled(self.choices.review.then_some(FOR_REVIEW));
        row("Codec", control)
    }

    fn encoder_row(&self, cx: &Context<Self>) -> AnyElement {
        const ALL: [(ExportEncoder, &str); 2] = [
            (ExportEncoder::Hardware, "Hardware, faster"),
            (ExportEncoder::Software, "Software, smaller files"),
        ];
        let now = self.choices.encoder();
        let chosen = ALL.iter().position(|(it, _)| *it == now).unwrap_or(0);
        let names = ALL.iter().map(|(_, name)| name.to_string()).collect();
        let control = self
            .select("encoder", "Encoder", names, chosen, cx, |index, it| {
                it.encoder = Some(ALL[index].0);
            })
            .disabled(self.prores_reason());
        row("Encoder", control)
    }

    fn prores_reason(&self) -> Option<&'static str> {
        is_prores(self.choices.codec()).then_some(FOR_PRORES)
    }

    fn quality_row(&self, cx: &Context<Self>) -> AnyElement {
        let now = self.choices.quality;
        let chosen = QUALITIES
            .iter()
            .position(|(it, ..)| *it == now)
            .unwrap_or(1);
        let names = QUALITIES.iter().map(|(_, name, _)| name.to_string());
        let control = self.select(
            "base-quality",
            "Quality",
            names.collect(),
            chosen,
            cx,
            |index, it| it.quality = QUALITIES[index].0,
        );
        row("Quality", control)
    }

    fn size_row(&self, cx: &Context<Self>) -> AnyElement {
        let canvas = self.film.size;
        let quality = self.choices.quality;
        let named = |size: (f64, f64)| format!("{}×{}", size.0, size.1);
        let sides = short_sides(canvas);
        let usual = named(output_size(canvas, quality, None));
        let mut names = vec![format!("{usual}, as {}", quality_name(quality))];
        let own = sides
            .iter()
            .map(|side| output_size(canvas, quality, Some(*side)));
        names.extend(own.map(named));
        let now = self.choices.short_side;
        let chosen = now.and_then(|now| sides.iter().position(|side| *side == now));
        let chosen = chosen.map_or(0, |index| index + 1);
        let control = self.select("size", "Size", names, chosen, cx, move |index, it| {
            it.short_side = index.checked_sub(1).map(|index| sides[index]);
        });
        row("Size", control)
    }

    fn rate_row(&self, cx: &Context<Self>) -> AnyElement {
        let rates = frame_rates(self.film.fps);
        let now = self.choices.fps.unwrap_or(self.film.fps);
        let chosen = rates.iter().position(|rate| *rate == now).unwrap_or(0);
        let names = rates.iter().map(|rate| rate_words(*rate)).collect();
        let control = self.select(
            "export-rate",
            "Frame rate",
            names,
            chosen,
            cx,
            move |index, it| it.fps = Some(rates[index]),
        );
        row("Frame rate", control)
    }

    fn bitrate_row(&self, cx: &Context<Self>) -> AnyElement {
        let (film, choices) = (&self.film, &self.choices);
        let usual = preset_bitrate(
            choices.quality,
            choices.codec(),
            choices.size(film),
            choices.fps(film),
        );
        let shown = match choices.bitrate {
            Some(own) => format!("{own} Mb/s"),
            None if choices.codec() == ExportCodec::H264 => "Automatic".to_string(),
            None => format!("{usual} Mb/s"),
        };
        let this = cx.entity();
        let field = NumberField::new(
            "bitrate",
            "Bitrate",
            choices.bitrate.unwrap_or(usual),
            shown,
            move |change, _, cx| {
                let (Change::Drag(value) | Change::Set(value)) = change else {
                    return;
                };
                let value = (value * 10.0).round() / 10.0;
                this.update(cx, |this, cx| {
                    this.change(|choices| choices.bitrate = Some(value), cx);
                });
            },
        )
        .range(0.1, 500.0)
        .width(96.0)
        .without_label()
        .disabled(self.prores_reason());
        let this = cx.entity();
        let back = choices.bitrate.is_some().then(|| {
            Button::icon("bitrate-automatic", Icon::Undo, "Back to the usual bitrate")
                .icon_size(14.0)
                .height(theme::DENSE)
                .on_press(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        this.change(|choices| choices.bitrate = None, cx);
                    });
                })
        });
        row(
            "Bitrate",
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .children(back)
                .child(field),
        )
    }

    fn alpha_row(&self, cx: &Context<Self>) -> AnyElement {
        let can = self.choices.codec() == ExportCodec::Prores4444;
        let control = self
            .switch(
                "transparent",
                "Transparent background",
                self.choices.is_transparent(),
                cx,
                |to, it| it.alpha = to,
            )
            .disabled((!can).then_some("Only ProRes 4444 can be transparent"));
        row("Transparent background", control)
    }

    /// The control with the keyboard goes away with its side, so the sheet takes the keyboard.
    fn show_settings(&mut self, shows: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_settings = shows;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Custom: everything about the picture's file.
    pub fn settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let back = Button::icon("presets", Icon::ChevronLeft, "Back to the qualities").on_press(
            move |_, window, cx| {
                this.update(cx, |this, cx| this.show_settings(false, window, cx));
            },
        );
        let head = div()
            .h(px(40.0))
            .pl(px(4.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(back)
            .child(words("Custom", theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD));
        let about = match self.choices.codec() {
            it if is_prores(it) => "A master is very large. Use it to edit further or to archive.",
            ExportCodec::Hevc => "HEVC is smaller than H.264. Older devices may not play it.",
            _ if self.choices.quality == ExportQuality::Draft => "H.264 plays everywhere.",
            _ => "H.264 plays everywhere. The bitrate follows the picture unless you set one.",
        };
        let note = words(SharedString::from(about), theme::SMALL, theme::TEXT_2)
            .whitespace_normal()
            .px(px(12.0))
            .pt(px(8.0));
        let content = div()
            .id("custom")
            .role(Role::Group)
            .aria_label("Custom settings")
            .flex()
            .flex_col()
            .child(head)
            .child(self.codec_row(cx))
            .child(self.encoder_row(cx))
            .child(self.quality_row(cx))
            .child(self.size_row(cx))
            .child(self.rate_row(cx))
            .child(self.bitrate_row(cx))
            .child(self.alpha_row(cx))
            .child(note);
        side_in("custom-in", 16.0, content)
    }
}
