//! The New project sheet: a shape, a name and a place.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_core::edit::name_problem;
use uncut_protocol::{self as protocol, CanvasSize, Refusal};

use crate::assets::Icon;
use crate::desk::Models;
use crate::exports::file_name;
use crate::parts::{
    Button, Change, ColourField, Item, Look as _, Named, NumberField, Paint, Popups, TextField,
    parse_hex, ring, sheet, words,
};
use crate::theme;

pub struct Preset {
    pub name: &'static str,
    pub width: f64,
    pub height: f64,
    pub fps: f64,
}

const fn preset(name: &'static str, width: f64, height: f64, fps: f64) -> Preset {
    Preset {
        name,
        width,
        height,
        fps,
    }
}

/// As the reference app offers them.
pub const PRESETS: [Preset; 8] = [
    preset("Landscape", 1920.0, 1080.0, 30.0),
    preset("Landscape 60", 1920.0, 1080.0, 60.0),
    preset("4K", 3840.0, 2160.0, 60.0),
    preset("Cinema", 2560.0, 1080.0, 24.0),
    preset("Vertical", 1080.0, 1920.0, 30.0),
    preset("Vertical 4K", 2160.0, 3840.0, 30.0),
    preset("Social", 1080.0, 1350.0, 30.0),
    preset("Square", 1080.0, 1080.0, 30.0),
];

pub const RATES: [f64; 8] = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0];
const LEAST_SIDE: f64 = 16.0;
const MOST_SIDE: f64 = 8192.0;

pub struct NewProject {
    models: Models,
    name: Entity<InputState>,
    folder: SharedString,
    home: Option<String>,
    size: CanvasSize,
    /// Width by height, which stays when one of them changes. None when both are free.
    ratio: Option<f64>,
    /// `None` is a size of one's own.
    preset: Option<usize>,
    /// Only until a format is chosen.
    matches_first_clip: bool,
    problem: Option<SharedString>,
    is_asking: bool,
}

pub fn open(
    models: &Models,
    folder: SharedString,
    home: Option<String>,
    preset: usize,
    is_chosen: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let models = models.clone();
    let view = cx.new(|cx| {
        let mut sheet = NewProject::new(models, folder, home, preset, window, cx);
        sheet.matches_first_clip = !is_chosen;
        sheet
    });
    let name = view.read(cx).name.clone();
    Popups::open_sheet(view.into(), window, cx);
    name.update(cx, |name, cx| {
        name.focus(window, cx);
        name.select_all(window, cx);
    });
}

fn size_of(shape: &Preset) -> CanvasSize {
    CanvasSize {
        width: shape.width,
        height: shape.height,
        fps: shape.fps,
        background: None,
    }
}

/// A picture of video has even sides.
fn whole_side(side: f64) -> f64 {
    let even = (side / 2.0).round() * 2.0;
    even.clamp(LEAST_SIDE, MOST_SIDE)
}

impl NewProject {
    fn new(
        models: Models,
        folder: SharedString,
        home: Option<String>,
        preset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value("Untitled"));
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.create(window, cx),
            InputEvent::Change => {
                this.problem = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let shape = &PRESETS[preset];
        Self {
            models,
            name,
            folder,
            home,
            size: size_of(shape),
            ratio: Some(shape.width / shape.height),
            preset: Some(preset),
            matches_first_clip: true,
            problem: None,
            is_asking: false,
        }
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asking {
            return;
        }
        let title = self.title(cx);
        self.problem = name_problem(&title).map(|problem| problem.message.into());
        cx.notify();
        if self.problem.is_some() {
            self.name.update(cx, |name, cx| name.focus(window, cx));
            return;
        }
        let project = protocol::NewProject {
            parent_dir: self.folder.to_string(),
            name: folder_name(&title),
            title: Some(title),
            canvas: Some(self.size.clone()),
            match_first_clip: Some(self.matches_first_clip),
        };
        self.is_asking = true;
        let this = cx.weak_entity();
        self.models.session.update(cx, |session, cx| {
            let answered = move |made: Result<(), Refusal>, window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.take(made, window, cx)).ok();
            };
            session.create(project, answered, window, cx);
        });
    }

    /// The sheet stays as it was filled in until the project is there.
    fn take(&mut self, made: Result<(), Refusal>, window: &mut Window, cx: &mut Context<Self>) {
        self.is_asking = false;
        cx.notify();
        match made {
            Ok(()) => window.defer(cx, Popups::close_sheet),
            Err(refusal) if refusal.reason == "exists" => {
                self.name.update(cx, |name, cx| name.focus(window, cx));
                let name = folder_name(&self.title(cx));
                let place = file_name(&self.folder);
                self.problem =
                    Some(format!("There is already a project called {name} in {place}.").into());
            }
            Err(refusal) => self.problem = Some(refusal.message.into()),
        }
    }

    fn title(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_string()
    }

    /// What the folder is called when it can't have the name of the project.
    fn other_folder(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let title = self.title(cx);
        let name = folder_name(&title);
        let is_other = self.problem.is_none() && !title.is_empty() && name != title;
        let text = SharedString::from(format!("Its folder is called {name}.uncut"));
        is_other.then(|| {
            words(text.clone(), theme::SMALL, theme::TEXT_2)
                .id("other-folder")
                .role(Role::Status)
                .aria_label(text)
                .truncate()
        })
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
                    this.folder = path.display().to_string().into();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn shape(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let shape = &PRESETS[index];
        let is_chosen = self.preset == Some(index) && !self.matches_first_clip;
        let longest = shape.width.max(shape.height);
        let (w, h) = (shape.width / longest * 34.0, shape.height / longest * 34.0);
        let ink = match is_chosen {
            true => theme::ACCENT,
            false => theme::TEXT_3,
        };
        let size = format!("{} × {}", shape.width, shape.height);
        div()
            .id(("shape", index))
            .role(Role::RadioButton)
            .aria_label(format!("{}, {size}, {} fps", shape.name, shape.fps))
            .aria_toggled(is_chosen.into())
            .tab_index(0)
            .flex_none()
            .w(px(113.0))
            .h(px(96.0))
            .flex()
            .flex_col()
            .items_center()
            .rounded(theme::RADIUS_ROW)
            .border_1()
            .border_color(match is_chosen {
                true => theme::ACCENT,
                false => theme::CLEAR,
            })
            .bg(match is_chosen {
                true => theme::ACTIVE,
                false => theme::RAISED,
            })
            .cursor_pointer()
            .hover(|style| style.bg(theme::ACTIVE))
            .focus_visible(ring)
            .on_click(cx.listener(move |this, _, _, cx| {
                let shape = &PRESETS[index];
                this.preset = Some(index);
                this.matches_first_clip = false;
                this.ratio = this.ratio.map(|_| shape.width / shape.height);
                this.size = CanvasSize {
                    background: this.size.background.take(),
                    ..size_of(shape)
                };
                cx.notify();
            }))
            .child(
                div().h(px(52.0)).flex().items_center().child(
                    div()
                        .w(px(w as f32))
                        .h(px(h as f32))
                        .rounded(px(2.0))
                        .border_1()
                        .border_color(ink),
                ),
            )
            .child(words(shape.name, theme::SMALL, theme::TEXT).font_weight(theme::MEDIUM))
            .child(words(size, theme::TINY, theme::TEXT_2).figures())
    }

    fn set_side(&mut self, value: f64, is_width: bool) {
        let (size, value) = (&mut self.size, whole_side(value));
        match is_width {
            true => {
                size.width = value;
                size.height = self.ratio.map_or(size.height, |it| whole_side(value / it));
            }
            false => {
                size.height = value;
                size.width = self.ratio.map_or(size.width, |it| whole_side(value * it));
            }
        }
        self.preset = None;
        self.matches_first_clip = false;
    }

    fn lock(&self, cx: &Context<Self>) -> Button {
        let says = match self.ratio {
            Some(_) => "The height follows the width",
            None => "Width and height are free",
        };
        Button::icon("keep-shape", Icon::Link, says)
            .named("Keep the shape")
            .selected(self.ratio.is_some())
            .icon_size(14.0)
            .on_press(cx.listener(|this, _, _, cx| {
                let now = this.size.width / this.size.height;
                this.ratio = this.ratio.is_none().then_some(now);
                cx.notify();
            }))
    }

    fn background(&self, cx: &Context<Self>) -> ColourField {
        let now = self.size.background.as_deref().unwrap_or("#000000");
        let now = Named {
            name: now.to_uppercase().into(),
            value: now.to_string(),
            colour: parse_hex(now).unwrap_or(theme::DISABLED),
        };
        let this = cx.entity();
        ColourField::new(
            "background",
            "Background",
            now,
            Vec::new(),
            move |paint, _, cx| {
                let (Paint::Drag(colour) | Paint::Set(colour)) = paint else {
                    return;
                };
                this.update(cx, |this, cx| {
                    this.size.background = Some(colour.to_lowercase());
                    cx.notify();
                });
            },
        )
    }

    fn side(&self, name: &'static str, is_width: bool, cx: &Context<Self>) -> NumberField {
        let value = match is_width {
            true => self.size.width,
            false => self.size.height,
        };
        let this = cx.entity().downgrade();
        NumberField::new(
            name,
            name,
            value,
            format!("{value}"),
            move |change, _, cx| {
                let (Change::Drag(value) | Change::Set(value)) = change else {
                    return;
                };
                this.update(cx, |this, cx| {
                    this.set_side(value, is_width);
                    cx.notify();
                })
                .ok();
            },
        )
        .step(2.0)
        .range(LEAST_SIDE, MOST_SIDE)
    }

    fn rate(&self, cx: &Context<Self>) -> Button {
        let (this, now) = (cx.entity(), self.size.fps);
        Button::secondary("frame-rate", format!("{now} fps"))
            .named("Frame rate")
            .height(theme::DENSE)
            .padding(8.0)
            .size(theme::SMALL)
            .chevron()
            .on_press(move |press, window, cx| {
                let entries = RATES.map(|rate| {
                    let this = this.clone();
                    Item::new(format!("{rate} fps"), move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.size.fps = rate;
                            this.matches_first_clip = false;
                            cx.notify();
                        });
                    })
                    .checked(rate == now)
                    .into()
                });
                Popups::menu_under(press, entries.into(), window, cx);
            })
    }

    fn matching(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.matches_first_clip;
        let mark = on.then(|| crate::parts::icon(Icon::Check, 12.0, theme::ON_PRIMARY));
        div()
            .id("match-first-clip")
            .role(Role::CheckBox)
            .aria_label("Match the first clip")
            .aria_toggled(match on {
                true => gpui::accesskit::Toggled::True,
                false => gpui::accesskit::Toggled::False,
            })
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .focus_visible(ring)
            .on_click(cx.listener(|this, _, _, cx| {
                this.matches_first_clip = !this.matches_first_clip;
                cx.notify();
            }))
            .child(
                div()
                    .size(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(match on {
                        true => theme::TEXT,
                        false => theme::CONTROL_OUTLINE,
                    })
                    .bg(match on {
                        true => theme::TEXT,
                        false => theme::CLEAR,
                    })
                    .children(mark),
            )
            .child(words("Match the first clip", theme::BODY, theme::TEXT))
    }
}

/// The nearest name that a folder can have.
fn folder_name(title: &str) -> String {
    let is_refused = |it: char| it.is_control() || matches!(it, '/' | '\\' | ':');
    let name = title.replace(is_refused, "-");
    match name.trim_matches(|it: char| it == '.' || it.is_whitespace()) {
        "" => "Untitled".to_string(),
        name => name.to_string(),
    }
}

fn labelled(name: &'static str, content: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(words(name, theme::SMALL, theme::TEXT_2))
        .child(content)
        .into_any_element()
}

impl Render for NewProject {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shapes: Vec<_> = (0..PRESETS.len())
            .map(|index| self.shape(index, cx).into_any_element())
            .collect();
        let grid = div()
            .id("shapes")
            .role(Role::RadioGroup)
            .aria_label("Shape")
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .children(shapes);
        let numbers = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(self.side("Width", true, cx))
            .child(self.lock(cx))
            .child(self.side("Height", false, cx))
            .child(div().flex_1())
            .child(self.rate(cx));
        let more = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(words("Background", theme::BODY, theme::TEXT_2))
            .child(self.background(cx))
            .child(div().flex_1())
            .child(self.matching(cx));
        let folder = Button::secondary(
            "folder",
            super::welcome::short_path(&self.folder, self.home.as_deref()),
        )
        .named("Folder")
        .with_icon(Icon::Folder)
        .on_press({
            let this = cx.entity();
            move |_, window, cx| {
                this.update(cx, |this, cx| this.choose_folder(window, cx));
            }
        });
        let name = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(TextField::new("Name", &self.name).error(self.problem.clone()))
            .children(self.other_folder(cx));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(grid)
            .child(numbers)
            .child(more)
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(div().flex_1().min_w_0().child(labelled("Name", name)))
                    .child(labelled("Folder", folder)),
            );
        let cancel = Button::secondary("cancel", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let this = cx.entity();
        let create = Button::primary("create", "Create project")
            .key("↩")
            .disabled(self.is_asking.then_some("Making it"))
            .on_press(move |_, window, cx| {
                this.update(cx, |this, cx| this.create(window, cx));
            });
        sheet(
            "New project",
            528.0,
            content,
            vec![cancel.into_any_element(), create.into_any_element()],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::folder_name;

    #[test]
    fn a_folder_gets_the_nearest_name_it_can_have() {
        let cases = [
            ("Trip 3/4: Oslo", "Trip 3-4- Oslo"),
            (".hidden.", "hidden"),
            ("a\\b\tc", "a-b-c"),
            ("...", "Untitled"),
            ("Żółw 🎬", "Żółw 🎬"),
        ];
        for (title, name) in cases {
            assert_eq!(folder_name(title), name, "{title:?}");
        }
    }
}
