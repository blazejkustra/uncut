//! A plugin from a folder or a git repository. It is copied here and runs nothing until the user
//! allows it.

use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions,
    Render, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::Settings;
use crate::parts::{Button, Popups, TextField, sheet, words};
use crate::setup::{SetupOrder, order};
use crate::theme;

const WIDTH: f32 = 460.0;

struct AddPlugin {
    settings: Entity<Settings>,
    source: Entity<InputState>,
    branch: Entity<InputState>,
}

pub fn open(settings: &Entity<Settings>, window: &mut Window, cx: &mut App) {
    let settings = settings.clone();
    let view = cx.new(|cx| {
        let field = |example: &'static str, window: &mut Window, cx: &mut Context<AddPlugin>| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(example));
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            })
            .detach();
            field
        };
        AddPlugin {
            settings,
            source: field("https://github.com/someone/plugin", window, cx),
            branch: field("Main branch", window, cx),
        }
    });
    let source = view.read(cx).source.clone();
    Popups::open_sheet(view.into(), window, cx);
    source.update(cx, |source, cx| source.focus(window, cx));
}

impl AddPlugin {
    fn text(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_string()
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = Self::text(&self.source, cx);
        if source.is_empty() {
            return;
        }
        let branch = Some(Self::text(&self.branch, cx)).filter(|it| !it.is_empty());
        self.settings
            .update(cx, |settings, cx| settings.await_new_plugin(cx));
        let wanted = SetupOrder::InstallPlugin {
            source,
            branch,
            replaces: false,
        };
        order(wanted, cx);
        window.defer(cx, Popups::close_sheet);
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.first().map(|path| path.display().to_string()) else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.source
                    .update(cx, |source, cx| source.set_value(path, window, cx));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for AddPlugin {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = Self::text(&self.source, cx).is_empty();
        let named = |name: &'static str| {
            words(name, theme::BODY, theme::TEXT_2)
                .w(px(96.0))
                .flex_none()
        };
        let choose = Button::secondary("choose-plugin", "Choose folder")
            .on_press(cx.listener(|this, _, window, cx| this.choose(window, cx)));
        let source = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(named("From"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextField::new("Folder or git address", &self.source)),
            )
            .child(choose);
        let branch = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(named("Branch"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextField::new("Branch", &self.branch)),
            );
        let note = "Uncut copies it. You see what it asks for next, and nothing of it runs before \
                    you allow it.";
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(source)
            .child(branch)
            .child(words(note, theme::SMALL, theme::TEXT_3).whitespace_normal());
        let add = Button::primary("add-it", "Add")
            .disabled(is_empty.then_some("Choose a folder or paste an address first"))
            .on_press(cx.listener(|this, _, window, cx| this.add(window, cx)));
        let cancel = Button::secondary("cancel", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let buttons = vec![cancel.into_any_element(), add.into_any_element()];
        sheet("Add a plugin", WIDTH, content, buttons)
    }
}
