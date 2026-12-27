//! The library's Generate section: what to make, with what, and what it costs.

mod options;
mod work;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};
use gpui_kit::component::input::{Enter, InputEvent, InputState, Textarea, TextareaState};
use uncut_protocol::{GenerateKind, GenerateOptions, GenerateRequest, GeneratorInfo, KeyProvider};

use crate::assets::Icon;
use crate::desk::Models;
use crate::making::{
    Making, about, cost, first_length, is_same, is_voiceover, name_of, options_of, runs,
    service_name,
};
use crate::parts::{
    Button, Look as _, Scrollbar, Segments, TextField, bottom_fade, icon, nothing, ring, words,
};
use crate::settings::{Page, open_settings};
use crate::setup::{Secret, SetupOrder, machine, order};
use crate::theme;

const SIDE: f32 = 16.0;
const KINDS: [(GenerateKind, &str); 3] = [
    (GenerateKind::Image, "Picture"),
    (GenerateKind::Video, "Video"),
    (GenerateKind::Audio, "Sound"),
];

pub struct Generate {
    models: Models,
    making: Entity<Making>,
    kind: GenerateKind,
    /// The generator the user chose, if any.
    chosen: Option<String>,
    prompt: Entity<TextareaState>,
    size: Option<String>,
    seconds: Option<f64>,
    options: GenerateOptions,
    /// A voiceover goes on the timeline at the playhead.
    places_voice: bool,
    key: Entity<InputState>,
    scroll: ScrollHandle,
    clock: Option<Task<()>>,
    /// The newest job, and whether it still runs.
    newest: Option<(String, bool)>,
}

impl Generate {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let making = cx.new(|cx| Making::new(&models.session, window, cx));
        cx.observe(&making, |this, _, cx| {
            this.show_news(cx);
            this.tick(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&machine(cx), |_, _, cx| cx.notify()).detach();
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder(example(GenerateKind::Image))
        });
        cx.subscribe(&prompt, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste the key")
                .masked(true)
        });
        cx.subscribe_in(&key, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.store_key(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        Self {
            models,
            making,
            kind: GenerateKind::Image,
            chosen: None,
            prompt,
            size: None,
            seconds: None,
            options: GenerateOptions::new(),
            places_voice: true,
            key,
            scroll: ScrollHandle::new(),
            clock: None,
            newest: None,
        }
    }

    /// A job that begins comes into sight, and so does its end when its beginning was in sight.
    fn show_news(&mut self, cx: &mut Context<Self>) {
        let jobs = self.making.read(cx).jobs(cx);
        let newest = jobs.last().map(|job| (job.id.clone(), runs(job)));
        if newest == self.newest {
            return;
        }
        let begins = newest.as_ref().is_some_and(|(_, is_running)| *is_running);
        let rest = self.scroll.max_offset().y + self.scroll.offset().y;
        if begins || rest < px(theme::MAIN) {
            self.scroll.scroll_to_bottom();
        }
        self.newest = newest;
    }

    /// Counts the seconds of what is being made, and rests when nothing is.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let is_working = self.making.read(cx).jobs(cx).into_iter().any(runs);
        self.clock = is_working.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                this.update(cx, |this, cx| {
                    this.tick(cx);
                    cx.notify();
                })
                .ok();
            })
        });
    }

    fn start_over(&mut self) {
        self.size = None;
        self.seconds = None;
        self.options.clear();
    }

    fn choose_kind(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = KINDS[index].0;
        self.chosen = None;
        self.start_over();
        self.show_example(window, cx);
        cx.notify();
    }

    fn choose(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(id);
        self.start_over();
        self.key.update(cx, |key, cx| key.set_value("", window, cx));
        self.show_example(window, cx);
        cx.notify();
    }

    fn show_example(&self, window: &mut Window, cx: &mut Context<Self>) {
        let generator = self.generator(cx);
        let own = generator.and_then(|it| it.placeholder);
        let text = own.unwrap_or_else(|| example(self.kind).to_string());
        self.prompt
            .update(cx, |prompt, cx| prompt.set_placeholder(text, window, cx));
    }

    /// The chosen generator, else the first that can work.
    fn generator(&self, cx: &gpui::App) -> Option<GeneratorInfo> {
        let all = self.making.read(cx).of_kind(self.kind);
        let chosen = all.iter().find(|it| Some(&it.id) == self.chosen.as_ref());
        let ready = || all.iter().find(|it| it.ready);
        chosen
            .or_else(ready)
            .or(all.first())
            .map(|it| (*it).clone())
    }

    fn size_of(&self, generator: &GeneratorInfo) -> Option<String> {
        let sizes = &generator.sizes;
        let chosen = self.size.clone().filter(|size| sizes.contains(size));
        chosen.or(sizes.first().cloned())
    }

    fn length_of(&self, generator: &GeneratorInfo) -> Option<f64> {
        if self.kind == GenerateKind::Image {
            return None;
        }
        let lengths = generator.seconds.as_ref()?;
        let chosen = self.seconds.filter(|it| lengths.contains(it));
        chosen.or_else(|| first_length(generator))
    }

    fn request(&self, generator: &GeneratorInfo, cx: &gpui::App) -> GenerateRequest {
        let options = options_of(generator, &self.options);
        let places = self.places_voice && is_voiceover(&generator.id);
        let playhead = self.models.transport.read(cx).frame();
        GenerateRequest {
            generator: generator.id.clone(),
            prompt: self.prompt.read(cx).value().trim().to_string(),
            kind: Some(self.kind),
            size: self.size_of(generator),
            seconds: self.length_of(generator),
            name: None,
            options: (!options.is_empty()).then_some(options),
            place_at: places.then_some(playhead),
        }
    }

    /// Why the button does nothing now.
    fn obstacle(
        &self,
        generator: &GeneratorInfo,
        request: &GenerateRequest,
        cx: &gpui::App,
    ) -> Option<String> {
        if !generator.ready {
            let needs = generator.needs.clone();
            return Some(needs.unwrap_or_else(|| "It isn't ready yet".to_string()));
        }
        if request.prompt.is_empty() {
            return Some("Describe what to make first".to_string());
        }
        let most = generator.max_prompt.unwrap_or(4000) as usize;
        let length = request.prompt.encode_utf16().count();
        if length > most {
            return Some(format!("The text is {} characters too long", length - most));
        }
        let jobs = self.making.read(cx).jobs(cx);
        let mut jobs = jobs.into_iter().filter(|job| runs(job));
        let is_made = jobs.any(|job| is_same(job, request));
        is_made.then(|| "This one is being made now".to_string())
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        let Some(generator) = self.generator(cx) else {
            return;
        };
        let request = self.request(&generator, cx);
        if self.obstacle(&generator, &request, cx).is_none() {
            self.making
                .update(cx, |making, cx| making.start(request, cx));
        }
    }

    fn store_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let provider = self.generator(cx).and_then(|it| it.provider);
        let key = self.key.read(cx).value().trim().to_string();
        self.key.update(cx, |key, cx| key.set_value("", window, cx));
        if let Some(service) = provider.map(service_id).filter(|_| !key.is_empty()) {
            let key = Secret(key);
            order(SetupOrder::StoreKey { service, key }, cx);
        }
        cx.notify();
    }

    fn kinds(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let names = KINDS.map(|(_, name)| (name.into(), SharedString::default()));
        let chosen = KINDS.iter().position(|(kind, _)| *kind == self.kind);
        Segments::new(
            "kinds",
            "What to make",
            names,
            chosen.unwrap_or_default(),
            move |index, window, cx| {
                view.update(cx, |this, cx| this.choose_kind(index, window, cx));
            },
        )
    }

    fn generators(&self, current: &str, cx: &mut Context<Self>) -> AnyElement {
        let all: Vec<GeneratorInfo> = {
            let making = self.making.read(cx);
            making.of_kind(self.kind).into_iter().cloned().collect()
        };
        let rows = all.into_iter().map(|generator| {
            let is_chosen = generator.id == current;
            let (name, about) = (name_of(&generator, self.kind), about(&generator));
            let id = generator.id.clone();
            let check = is_chosen.then(|| icon(Icon::Check, 14.0, theme::TEXT));
            div()
                .id(SharedString::from(generator.id.clone()))
                .role(Role::RadioButton)
                .aria_label(format!("{name}, {about}"))
                .aria_toggled(is_chosen.into())
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(theme::RADIUS_ROW)
                .cursor_pointer()
                .focus_visible(ring)
                .when(is_chosen, |it| it.bg(theme::ACTIVE))
                .when(!is_chosen, |it| it.hover(|style| style.bg(theme::HOVER)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(id.clone(), window, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(words(name, theme::BODY, theme::TEXT).truncate())
                        .child(words(about, theme::SMALL, theme::TEXT_3).truncate()),
                )
                .children(check)
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id("generators")
            .role(Role::RadioGroup)
            .aria_label("Made with")
            .mx(px(-10.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(rows)
            .into_any_element()
    }

    /// The key of the service, pasted where it is missing.
    fn missing_key(
        &self,
        provider: KeyProvider,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let service = service_name(provider);
        let is_empty = self.key.read(cx).value().trim().is_empty();
        let save = Button::secondary("save-key", "Save")
            .disabled(is_empty.then_some("Paste the key first"))
            .on_press(cx.listener(|this, _, window, cx| this.store_key(window, cx)));
        let row = div()
            .flex()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextField::new(format!("Key for {service}"), &self.key)),
            )
            .child(save);
        let state = machine(cx).read(cx).state().clone();
        let problem = state.problem.as_ref().map(|problem| {
            words(problem.text.clone(), theme::SMALL, theme::ERROR).whitespace_normal()
        });
        let text = format!("Uses your own {service} key. It goes to {service} alone.");
        let all = Button::quiet("all-keys", "All keys")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(|_, _, cx| open_settings(Page::Agent, cx));
        div()
            .id("missing-key")
            .role(Role::Group)
            .aria_label(format!("{service} key"))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(row)
            .children(problem)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(4.0))
                    .child(
                        words(text, theme::SMALL, theme::TEXT_3)
                            .whitespace_normal()
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(all),
            )
    }

    fn field(
        &self,
        generator: &GeneratorInfo,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_focused = self.prompt.read(cx).focus_handle(cx).is_focused(window);
        let label = generator.prompt_label.clone();
        let label = label.unwrap_or_else(|| "What to make".to_string());
        let field = Textarea::new(&self.prompt)
            .appearance(false)
            .bordered(false)
            .aria_label(label);
        div()
            .rounded(theme::RADIUS_BLOCK)
            .bg(theme::RAISED)
            .border_1()
            .border_color(match is_focused {
                true => theme::CONTROL_OUTLINE,
                false => theme::BORDER_STRONG,
            })
            .p(px(6.0))
            .min_h(px(76.0))
            .type_size(theme::BODY)
            .capture_action(cx.listener(|this, enter: &Enter, _, cx| {
                if enter.secondary {
                    cx.stop_propagation();
                    this.make(cx);
                }
            }))
            .child(field)
            .into_any_element()
    }

    fn button(&self, generator: &GeneratorInfo, cx: &mut Context<Self>) -> AnyElement {
        let request = self.request(generator, cx);
        let obstacle = self.obstacle(generator, &request, cx);
        let label = match self.kind {
            GenerateKind::Image => "Make the picture",
            GenerateKind::Video => "Make the video",
            GenerateKind::Audio => "Make the sound",
        };
        let price = cost(generator, &request);
        let is_news = price != about(generator);
        let button = Button::primary("make", label)
            .key("⌘↩")
            .height(theme::MAIN)
            .padding(14.0)
            .disabled(obstacle)
            .on_press(cx.listener(|this, _, _, cx| this.make(cx)));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .child(button)
            .children(is_news.then(|| {
                words(price.clone(), theme::SMALL, theme::TEXT_3)
                    .id("price")
                    .role(Role::Status)
                    .aria_label(price)
                    .figures()
                    .whitespace_normal()
            }))
            .into_any_element()
    }

    fn form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let is_read = self.making.read(cx).is_read();
        let Some(generator) = self.generator(cx) else {
            return match is_read {
                true => self.nothing_here(cx),
                false => div().into_any_element(),
            };
        };
        let missing = generator.provider.filter(|_| !generator.ready);
        let missing = missing.map(|provider| self.missing_key(provider, cx).into_any_element());
        let options = self.options(&generator, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.generators(&generator.id, cx))
            .children(missing)
            .child(self.field(&generator, window, cx))
            .children(options)
            .child(self.button(&generator, cx))
            .into_any_element()
    }

    fn nothing_here(&self, cx: &mut Context<Self>) -> AnyElement {
        let why = self.making.read(cx).refused().cloned();
        let why = why.unwrap_or_else(|| "Nothing here can make this yet".to_string());
        let making = self.making.clone();
        let again = Button::secondary("try-again", "Try again").on_press(move |_, _, cx| {
            making.update(cx, |making, cx| making.read(cx));
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.0))
            .py(px(32.0))
            .child(nothing(why, "A plugin can add more, in Settings."))
            .child(again)
            .into_any_element()
    }
}

fn service_id(provider: KeyProvider) -> &'static str {
    match provider {
        KeyProvider::OpenAi => "openai",
        KeyProvider::Google => "google",
        KeyProvider::ElevenLabs => "elevenlabs",
        KeyProvider::Freesound => "freesound",
    }
}

fn example(kind: GenerateKind) -> &'static str {
    match kind {
        GenerateKind::Image => "A phone on a desk, soft light",
        GenerateKind::Video => "A logo drawing itself on a dark background",
        GenerateKind::Audio => "A short whoosh as a card slides in",
    }
}

impl Render for Generate {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.making.update(cx, Making::read_once);
        let form = self.form(window, cx);
        let work = self.work(cx);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("generate")
                    .role(Role::Form)
                    .aria_label("Generate")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(SIDE))
                    .pt(px(4.0))
                    .pb(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(div().flex().child(self.kinds(cx)))
                    .child(form)
                    .children(work),
            )
            .child(bottom_fade(&self.scroll, theme::PANEL))
            .child(Scrollbar::new("generate-scrollbar", &self.scroll))
    }
}
