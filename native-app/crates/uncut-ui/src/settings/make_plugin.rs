//! How to make a plugin, and a first one to change.

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::Settings;
use super::plugins::problem_of;
use super::programs::to_run;
use super::rows::{Group, Row, free, row, strip};
use crate::assets::Icon;
use crate::parts::{Button, Popups, Segments, TextField, sheet, words};
use crate::setup::{SetupOrder, machine, order};
use crate::theme;

const WIDTH: f32 = 460.0;
const NAMES: f32 = 104.0;

/// A name, and what it is.
type Fact = (&'static str, &'static str);

const ADDS: [Fact; 7] = [
    (
        "looks",
        "How a text looks: size, weight, font, colour, place, background and how it comes in. In the Text tab and for the agent.",
    ),
    (
        "components",
        "Something drawn that moves, with values to set. A script beside the manifest draws it, named after the component's id.",
    ),
    (
        "filters",
        "A colour look for clips, as numbers: temperature, contrast, curves, split toning, fade.",
    ),
    (
        "shaders",
        "An effect on the graphics processor, written in WGSL in the manifest, with values to set.",
    ),
    (
        "rules",
        "A check of the film: too many words, words you never use, text that is too small, a missing ending.",
    ),
    (
        "skills",
        "Instructions that the agent follows when they fit. You can also call one with / in the chat.",
    ),
    (
        "agentTools",
        "Tools for the agent. This kind of plugin runs a program of its own.",
    ),
];

const MANIFEST: [Fact; 6] = [
    (
        "id",
        "You and the plugin, like acme.titles. The ids of everything in it start with it.",
    ),
    (
        "version",
        "Three numbers, like 1.0.0. Uncut shows it beside the name.",
    ),
    (
        "description",
        "One sentence that people read before they add it.",
    ),
    (
        "runtime",
        "data runs nothing. process starts a command in the plugin's folder when one of its tools is called.",
    ),
    (
        "capabilities",
        "What it may touch, like project:read or network. People see it before they say yes, so ask only for what you use.",
    ),
    ("contributes", "What it adds. At most 50 of each kind."),
];

const TOOL: &str = "serve({\n  manifest: new URL(\"./uncut.module.json\", import.meta.url),\n  \
                    tools: {\n    acme_titles_count: async (args, { projectDir, signal, progress }) => {\n      \
                    return text(\"12 words\", { words: 12 });\n    },\n  },\n});";

struct MakePlugin {
    name: Entity<InputState>,
    author: Entity<InputState>,
    folder: Entity<InputState>,
    has_tool: bool,
}

fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let field = |example: &'static str, window: &mut Window, cx: &mut Context<MakePlugin>| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(example));
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.make(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            })
            .detach();
            field
        };
        MakePlugin {
            name: field("Titles", window, cx),
            author: field("You or your company", window, cx),
            folder: field("Where its folder goes", window, cx),
            has_tool: false,
        }
    });
    let name = view.read(cx).name.clone();
    Popups::open_sheet(view.into(), window, cx);
    name.update(cx, |name, cx| name.focus(window, cx));
}

impl MakePlugin {
    fn text(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_string()
    }

    fn lack(&self, cx: &App) -> Option<&'static str> {
        let lacks = [
            (&self.name, "Give it a name first"),
            (&self.author, "Say who makes it first"),
            (&self.folder, "Choose a folder first"),
        ];
        let mut lacks = lacks.into_iter();
        lacks
            .find(|(field, _)| Self::text(field, cx).is_empty())
            .map(|(_, lack)| lack)
    }

    fn make(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lack(cx).is_some() {
            return;
        }
        let wanted = SetupOrder::MakePlugin {
            name: Self::text(&self.name, cx),
            author: Self::text(&self.author, cx),
            has_tool: self.has_tool,
            into: PathBuf::from(Self::text(&self.folder, cx)),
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
                this.folder
                    .update(cx, |folder, cx| folder.set_value(path, window, cx));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn line(name: &'static str, control: impl IntoElement) -> gpui::Div {
    let name = words(name, theme::BODY, theme::TEXT_2)
        .w(px(72.0))
        .flex_none();
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(name)
        .child(control)
}

impl Render for MakePlugin {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = |name: &'static str, field: &Entity<InputState>| {
            div().flex_1().min_w_0().child(TextField::new(name, field))
        };
        let view = cx.entity();
        let kinds = ["Looks and effects", "A tool for the agent"].map(|it| (it.into(), "".into()));
        let kind = Segments::new(
            "plugin-kind",
            "What it starts with",
            kinds,
            usize::from(self.has_tool),
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.has_tool = index == 1;
                    cx.notify();
                });
            },
        );
        let choose = Button::secondary("choose-place", "Choose folder")
            .on_press(cx.listener(|this, _, window, cx| this.choose(window, cx)));
        let note = match self.has_tool {
            true => {
                "A manifest and a small TypeScript program with one tool. It runs with your own \
                 Node 22.18 or newer, or Bun."
            }
            false => {
                "A manifest with one of each: a text look, a component, a colour look, an effect, \
                 a check and a skill. It runs no program."
            }
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(line("Name", field("Name of the plugin", &self.name)))
            .child(line("By", field("Who makes it", &self.author)))
            .child(line("With", kind))
            .child(line("In", field("Folder for the plugin", &self.folder)).child(choose))
            .child(words(note, theme::SMALL, theme::TEXT_3).whitespace_normal());
        let make = Button::primary("make-it", "Make")
            .disabled(self.lack(cx))
            .on_press(cx.listener(|this, _, window, cx| this.make(window, cx)));
        let cancel = Button::secondary("cancel", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let buttons = vec![cancel.into_any_element(), make.into_any_element()];
        sheet("Make a plugin", WIDTH, content, buttons)
    }
}

fn told(text: &'static str) -> Row {
    let shown = words(text, theme::BODY, theme::TEXT_2)
        .id(text)
        .role(Role::Note)
        .aria_label(text)
        .whitespace_normal()
        .pb(px(8.0));
    free(text, "", shown.into_any_element())
}

fn fact((name, about): &Fact) -> Row {
    let view = div()
        .id(*name)
        .role(Role::ListItem)
        .aria_label(format!("{name}: {about}"))
        .flex()
        .gap(px(12.0))
        .py(px(4.0))
        .child(
            words(*name, theme::SMALL, theme::TEXT)
                .font_family(theme::MONO)
                .w(px(NAMES))
                .flex_none(),
        )
        .child(
            words(*about, theme::SMALL, theme::TEXT_2)
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
        );
    free(*name, *about, view.into_any_element())
}

/// How a terminal starts this program to check a plugin.
fn check_command() -> SharedString {
    let program = std::env::current_exe().unwrap_or_default();
    format!("\"{}\" check-plugin FOLDER", program.display()).into()
}

fn code(text: &'static str) -> Row {
    let lines = text
        .lines()
        .map(|line| words(line.replace(' ', "\u{a0}"), theme::SMALL, theme::TEXT));
    let block = div()
        .id(text)
        .role(Role::Label)
        .aria_label(text)
        .font_family(theme::MONO)
        .my(px(4.0))
        .px(px(10.0))
        .py(px(7.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::LANE)
        .overflow_hidden()
        .children(lines);
    free("Code", text, block.into_any_element())
}

/// The plugin that was just made, and what to do with it.
fn made(folder: &Path, view: &Entity<Settings>) -> Group {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let (shown, source) = (folder.to_path_buf(), folder.display().to_string());
    let show = Button::quiet("show-made", "Show in Finder")
        .size(theme::SMALL)
        .on_press(move |_, _, cx| cx.reveal_path(&shown));
    let view = view.clone();
    let add = Button::secondary("add-made", "Add to Uncut")
        .size(theme::SMALL)
        .on_press(move |_, _, cx| {
            view.update(cx, |settings, cx| settings.await_new_plugin(cx));
            let wanted = SetupOrder::InstallPlugin {
                source: source.clone(),
                branch: None,
                replaces: false,
            };
            order(wanted, cx);
        });
    let answers = vec![show.into_any_element(), add.into_any_element()];
    let text = SharedString::from(format!("{name} is ready to change."));
    Group::untitled(vec![free("Made", name, strip("made", text, answers))])
}

pub fn guide(cx: &Context<Settings>) -> Vec<Group> {
    let state = machine(cx).read(cx).state().clone();
    let back = Button::quiet("all-plugins", "All plugins")
        .with_icon(Icon::ChevronLeft)
        .on_press(cx.listener(|this, _, _, cx| this.show_guide(false, cx)));
    let back = div().ml(px(-8.0)).flex().child(back).into_any_element();
    let make = Button::secondary("make-plugin", "Make one")
        .with_icon(Icon::Plus)
        .on_press(|_, window, cx| open(window, cx));
    let mut groups = vec![Group::untitled(vec![free("All plugins", "", back)])];
    groups.extend(problem_of(&state));
    if let Some(folder) = &state.made_plugin {
        groups.push(made(folder, &cx.entity()));
    }
    groups.extend([
        Group::new(
            "Make a plugin",
            vec![
                told(
                    "A plugin is a folder with a file named uncut.module.json, its manifest. It \
                     says what the plugin is and what it adds. Nothing of it shows or runs before \
                     the user allows it.",
                ),
                row(
                    "Start from one that works",
                    "Uncut writes its files into a new folder, for you to change.",
                    make,
                ),
            ],
        ),
        Group::new("What it can add", ADDS.iter().map(fact).collect()),
        Group::new("The manifest", MANIFEST.iter().map(fact).collect()),
        Group::new(
            "A tool for the agent",
            vec![
                told(
                    "The program speaks MCP over its input and output. With @uncut/plugin-sdk, \
                     which Uncut puts beside it, a tool is one function:",
                ),
                code(TOOL),
                told(
                    "It gets the project's folder when it asks for project:read, and never writes \
                     into project.json. What it prints for you goes to stderr.",
                ),
            ],
        ),
        Group::new(
            "Check it",
            vec![
                told(
                    "In a terminal, this command says what is wrong with a plugin: its manifest, \
                     the scripts of its components, the WGSL of its effects and missing files.",
                ),
                free(
                    "Check a plugin",
                    "",
                    to_run("checking a plugin", check_command()),
                ),
            ],
        ),
        Group::new(
            "Try it",
            vec![told(
                "Add its folder to Uncut and allow it. Uncut names the line of the manifest that \
                 it can't read. After a change, add the folder again: what an approval was for \
                 counts only as long as the plugin stays the same.",
            )],
        ),
        Group::new(
            "Share it",
            vec![told(
                "Put the folder in a git repository, and anybody can add it by its address. A pull \
                 request to Uncut on GitHub brings it into the catalog.",
            )],
        ),
    ]);
    groups
}
