//! What a window shows before a project is open.

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, PathPromptOptions, Render,
    Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, img, px,
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use jiff::ZonedDateTime;
use uncut_protocol::{
    CanvasSize, Method, Nothing, ProjectAt, ProjectDuplicate, ProjectRename, RecentProject,
    RecentsForget, RecentsList, Rename, ServerHello, call,
};

use super::beginning::{Beginning, Begun, Wish};
use super::chat::{chips_row, composer, file_chip, model_button, send_button};
pub use super::naming::short_path;
use super::naming::{ratio, size_name};
use super::new_project::{self, PRESETS};
use super::title_bar::drag_area;
use crate::agent::{Chip, ChipKind};
use crate::assets::Icon;
use crate::away;
use crate::clipboard::files_of;
use crate::desk::{Models, Section};
use crate::exports::{exporting, status_alone};
use crate::number::clock;
use crate::parts::{
    Button, Entry, Item, Look as _, Notice, Popups, Scrollbar, TextField, Toast, Toasts,
    bare_textarea, bottom_fade, nothing, ring, words,
};
use crate::pictures::Card;
use crate::routing;
use crate::settings::{Page, open_settings, programs};
use crate::setup::{Lack, machine};
use crate::theme::{self, Type};
use crate::when::{ago, on_day};

const COLUMN: f32 = 680.0;

enum Recents {
    /// True once it takes long enough to say so.
    Loading(bool),
    Failed(SharedString),
    Here(Rc<Vec<RecentProject>>),
}

const SAYS_LOADING_AFTER: Duration = Duration::from_millis(300);

pub struct Welcome {
    models: Models,
    toasts: Entity<Toasts>,
    draft: Entity<TextareaState>,
    /// What the new project starts with.
    footage: Vec<Chip>,
    beginning: Entity<Beginning>,
    recents: Recents,
    /// Folders of projects that were moved to the Bin.
    binned: Vec<String>,
    home: Option<String>,
    folder: SharedString,
    preset: usize,
    /// Until a shape is chosen, the footage decides.
    is_shape_chosen: bool,
    /// The folder of a project whose name is being typed.
    renaming: Option<(String, Entity<InputState>)>,
    scroll: ScrollHandle,
}

impl Welcome {
    pub fn new(
        models: Models,
        toasts: Entity<Toasts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.exports, |_, _, cx| cx.notify()).detach();
        cx.observe(&machine(cx), |_, _, cx| cx.notify()).detach();
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder("Describe the video, or drop footage here")
        });
        cx.subscribe_in(&draft, window, |this, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { shift: false, .. } => this.begin(window, cx),
            _ => {}
        })
        .detach();
        cx.observe(&models.talk, |_, _, cx| cx.notify()).detach();
        let beginning = cx.new(|cx| Beginning::new(models.clone(), cx));
        cx.observe(&beginning, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&beginning, window, |this, _, _: &Begun, window, cx| {
            this.footage.clear();
            this.draft
                .update(cx, |draft, cx| draft.set_value("", window, cx));
        })
        .detach();
        let mut this = Self {
            models,
            toasts,
            draft,
            footage: Vec::new(),
            beginning,
            recents: Recents::Loading(false),
            binned: Vec::new(),
            home: None,
            folder: SharedString::default(),
            preset: 0,
            is_shape_chosen: false,
            renaming: None,
            scroll: ScrollHandle::new(),
        };
        this.refresh(window, cx);
        this
    }

    pub fn add_footage(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in paths.paths() {
            let file = file_chip(path);
            if !self.footage.contains(&file) {
                self.footage.push(file);
            }
        }
        self.take_focus(window, cx);
        cx.notify();
    }

    fn choose_footage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = away::choose(
            PathPromptOptions {
                files: true,
                directories: true,
                multiple: true,
                prompt: Some("Add".into()),
            },
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = chosen.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.add_footage(&ExternalPaths(paths.into()), window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Why the box can't start a project now.
    fn obstacle(&self, cx: &App) -> Option<&'static str> {
        let is_empty = self.draft.read(cx).value().trim().is_empty();
        match () {
            () if self.beginning.read(cx).is_making() => Some("Making the project"),
            () if self.folder.is_empty() => Some("Choose a folder for it first"),
            () if is_empty && self.footage.is_empty() => Some("Describe the video first"),
            () => None,
        }
    }

    /// Makes a project from the words and the footage in the box.
    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.obstacle(cx).is_some() {
            return;
        }
        let files = self.footage.iter().filter_map(|chip| match &chip.kind {
            ChipKind::File(path) => Some(path.clone()),
            _ => None,
        });
        let shape = &PRESETS[self.preset];
        let wish = Wish {
            text: self.draft.read(cx).value().trim().to_string(),
            files: files.collect(),
            folder: self.folder.to_string(),
            size: CanvasSize {
                width: shape.width,
                height: shape.height,
                fps: shape.fps,
                background: None,
            },
            matches_first_clip: !self.is_shape_chosen,
        };
        self.beginning
            .update(cx, |beginning, cx| beginning.start(wish, window, cx));
    }

    pub fn take_focus(&self, window: &mut Window, cx: &mut App) {
        self.draft.update(cx, |draft, cx| draft.focus(window, cx));
    }

    /// Reads the recent projects again, as one was just closed.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.recents, Recents::Loading(_)) {
            self.say_loading_later(cx);
        }
        let client = self.models.session.read(cx).client.clone();
        let hello = call::<ServerHello>(&client, Nothing {});
        let recents = call::<RecentsList>(&client, Nothing {});
        cx.spawn_in(window, async move |this, cx| {
            let (hello, recents) = (hello.await, recents.await);
            this.update(cx, |this, cx| {
                if let Ok(hello) = hello {
                    this.home = hello.home;
                    if this.folder.is_empty() {
                        this.folder = hello.default_parent_dir.unwrap_or_default().into();
                    }
                }
                this.recents = match recents {
                    Ok(mut recents) => {
                        recents.retain(|it| !(it.missing && this.binned.contains(&it.dir)));
                        super::menus::show_recents(&recents, cx);
                        Recents::Here(Rc::new(recents))
                    }
                    Err(refusal) => Recents::Failed(refusal.message.into()),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn say_loading_later(&self, cx: &Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAYS_LOADING_AFTER).await;
            this.update(cx, |this, cx| {
                if let Recents::Loading(says) = &mut this.recents {
                    *says = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recents = Recents::Loading(false);
        self.refresh(window, cx);
        cx.notify();
    }

    pub fn new_project(&self, window: &mut Window, cx: &mut App) {
        let home = self.home.clone();
        new_project::open(
            &self.models,
            self.folder.clone(),
            home,
            self.preset,
            self.is_shape_chosen,
            window,
            cx,
        );
    }

    fn open(&self, dir: &str, window: &mut Window, cx: &mut App) {
        let asks = window.window_handle().window_id();
        routing::open(dir.to_string(), Some(asks), cx);
    }

    /// Asks for a change of a recent project, and reads the list again.
    fn change<M: Method>(&self, input: M::Input, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let asked = call::<M>(&client, input);
        cx.spawn_in(window, async move |this, cx| {
            let refused = asked.await.err();
            this.update_in(cx, |this, window, cx| {
                this.refresh(window, cx);
                if let Some(refusal) = refused {
                    window.defer(cx, move |window, cx| {
                        Popups::toast(Toast::error(refusal.message), window, cx);
                    });
                }
            })
            .ok();
        })
        .detach();
    }

    fn rename(&mut self, project: &RecentProject, window: &mut Window, cx: &mut Context<Self>) {
        let name = project.name.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            let is_done = matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur);
            let renamed = if is_done { this.renaming.take() } else { None };
            let Some((dir, _)) = renamed else { return };
            cx.notify();
            let name = input.read(cx).value().trim().to_string();
            if !name.is_empty() {
                this.change::<ProjectRename>(Rename { dir, name }, window, cx);
            }
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.renaming = Some((project.dir.clone(), input));
        cx.notify();
    }

    fn open_menu(
        &self,
        project: &RecentProject,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let missing = project.missing.then_some(LOST);
        let entry =
            |name: &str, run: fn(&mut Self, &RecentProject, &mut Window, &mut Context<Self>)| {
                let (this, project) = (this.clone(), project.clone());
                Item::new(name.to_string(), move |window, cx| {
                    this.update(cx, |this, cx| run(this, &project, window, cx));
                })
            };
        let there = |item: Item| -> Entry { item.disabled(missing).into() };
        let mut entries = vec![
            there(entry("Open", |this, project, window, cx| {
                this.open(&project.dir, window, cx);
            })),
            there(entry("Open in new window", |_, project, _, cx| {
                let dir = project.dir.clone();
                cx.defer(move |cx| crate::app::open_in_new_window(dir, cx));
            })),
            there(entry("Show in Finder", |_, project, window, cx| {
                away::reveal(Path::new(&project.dir), window, cx);
            })),
            Entry::Line,
            there(entry("Duplicate", |this, project, window, cx| {
                let dir = project.dir.clone();
                this.change::<ProjectDuplicate>(ProjectAt { dir }, window, cx);
            })),
            there(entry("Rename", Self::rename)),
            Entry::Line,
            entry("Remove from list", |this, project, window, cx| {
                let dir = project.dir.clone();
                this.change::<RecentsForget>(ProjectAt { dir }, window, cx);
            })
            .into(),
        ];
        if away::of(window, cx).is_none() {
            entries.push(there(entry("Move to Bin", Self::throw_away)));
        }
        Popups::menu_at(event.position, entries, window, cx);
    }

    /// One press on the toast brings it back.
    fn throw_away(&mut self, project: &RecentProject, window: &mut Window, cx: &mut Context<Self>) {
        let (name, dir) = (project.name.clone(), project.dir.clone());
        if crate::routing::is_open_somewhere(&dir, cx) {
            let words = format!("{name} is open in another window. Close it there first.");
            Popups::toast(Toast::error(words), window, cx);
            return;
        }
        let moved = self.models.host.move_to_bin(Path::new(&dir));
        let there = match moved {
            Ok(there) => there,
            Err(why) => {
                let words = format!("{name} couldn't be moved to the Bin: {why}");
                Popups::toast(Toast::error(words), window, cx);
                return;
            }
        };
        self.binned.push(dir.clone());
        self.refresh(window, cx);
        self.forget_after_toast(dir.clone(), window, cx);
        let this = cx.entity();
        let put_back = move |window: &mut Window, cx: &mut App| {
            let back = std::fs::rename(&there, &dir);
            this.update(cx, |this, cx| match back {
                Ok(()) => {
                    this.binned.retain(|it| *it != dir);
                    this.refresh(window, cx);
                }
                Err(why) => {
                    let words = format!("It couldn't be put back: {why}");
                    Popups::toast(Toast::error(words), window, cx);
                }
            });
        };
        let toast = Toast::new(format!("Moved {name} to the Bin"));
        Popups::toast(toast.action("Put back", Rc::new(put_back)), window, cx);
    }

    /// Until then its row only hides, so that it can come back.
    fn forget_after_toast(&self, dir: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(theme::TOAST_FOR * 2).await;
            this.update_in(cx, |this, window, cx| {
                let is_there = Path::new(&dir).exists();
                if !is_there && this.binned.contains(&dir) {
                    this.change::<RecentsForget>(ProjectAt { dir }, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Opens a project that isn't where the list says from where it is now.
    fn locate(&self, dir: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        choose_folder_of_project(window, cx, move |found, window, cx| {
            this.update(cx, |this, cx| {
                this.change::<RecentsForget>(ProjectAt { dir: dir.clone() }, window, cx);
                this.open(&found, window, cx);
            });
        });
    }

    fn shape_menu(&self, cx: &Context<Self>) -> Button {
        let this = cx.entity();
        let now = self.preset;
        let shape = &PRESETS[now];
        let label = format!(
            "{}  {}",
            ratio(shape.width, shape.height),
            size_name(shape.width, shape.height)
        );
        Button::quiet("shape", label)
            .named("Shape of new projects")
            .chevron()
            .on_press(move |press, window, cx| {
                let entries = PRESETS.iter().enumerate().map(|(index, shape)| {
                    let this = this.clone();
                    let size = format!("{} × {}, {} fps", shape.width, shape.height, shape.fps);
                    Item::new(shape.name, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.preset = index;
                            this.is_shape_chosen = true;
                            cx.notify();
                        });
                    })
                    .key(size)
                    .checked(index == now)
                    .into()
                });
                Popups::menu_under(press, entries.collect(), window, cx);
            })
    }

    fn folder_menu(&self, cx: &Context<Self>) -> Button {
        let this = cx.entity();
        let name = self
            .folder
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string();
        let shown = short_path(&self.folder, self.home.as_deref());
        Button::quiet("folder", name)
            .named("Folder of new projects")
            .chevron()
            .on_press(move |press, window, cx| {
                let current = Item::new(shown.clone(), |_, _| {}).checked(true);
                let this = this.clone();
                let other = Item::new("Other folder…", move |window, cx| {
                    this.update(cx, |this, cx| this.choose_folder(window, cx));
                });
                Popups::menu_under(press, vec![current.into(), other.into()], window, cx);
            })
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = away::choose(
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
            if let Some(paths) = chosen.await {
                this.update(cx, |this, cx| {
                    if let Some(path) = paths.first() {
                        this.folder = path.display().to_string().into();
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn actions(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let record = this.clone();
        let action = |id: &'static str, name: &'static str, icon: Icon, key: &'static str| {
            Button::quiet(id, name)
                .with_icon(icon)
                .icon_colour(theme::TEXT_2)
                .key(key)
                .shows_key()
        };
        div()
            .flex()
            .gap(px(8.0))
            .child(
                action("new-project", "New project", Icon::Plus, "⌘N").on_press(
                    move |_, window, cx| {
                        let welcome = this.clone();
                        welcome.update(cx, |this, cx| this.new_project(window, cx));
                    },
                ),
            )
            .child(
                action("open-project", "Open", Icon::FolderOpen, "⌘O")
                    .on_press(|_, window, cx| choose_project(window, cx)),
            )
            .child(
                action("record", "Record", Icon::Record, "").on_press(move |_, window, cx| {
                    let welcome = record.clone();
                    welcome.update(cx, |this, cx| {
                        let desk = this.models.desk.clone();
                        desk.update(cx, |desk, cx| desk.open_section(Section::Record, cx));
                        this.new_project(window, cx);
                    });
                }),
            )
    }

    fn card(&self, dir: &str, height: u32, cx: &mut Context<Self>) -> Option<Card> {
        self.models
            .pictures
            .update(cx, |pictures, cx| pictures.card(dir, height, cx))
    }

    fn last(&self, project: &RecentProject, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let card = self.card(&project.dir, 360, cx);
        let when =
            ago(&project.opened_at, &ZonedDateTime::now()).map(|when| format!("opened {when}"));
        let length = card.as_ref().map(|card| clock(card.seconds));
        let state = self.state_of(project, cx);
        let export = self.models.exports.read(cx).running_in(&project.dir);
        let facts: Vec<String> = match (state, export) {
            (State::Lost, _) => vec![LOST.to_string()],
            (_, Some(job)) => vec![status_alone(job)],
            _ => length.into_iter().chain(when).collect(),
        };
        let facts = SharedString::from(facts.join(", "));
        let (this, dir) = (cx.entity(), project.dir.clone());
        let (located, lost) = (this.clone(), dir.clone());
        let button = match state {
            State::Lost => Button::primary("locate", "Locate").on_press(move |_, window, cx| {
                let dir = lost.clone();
                located.update(cx, |this, cx| this.locate(dir, window, cx));
            }),
            _ => Button::primary("continue", "Continue").on_press(move |_, window, cx| {
                this.update(cx, |this, cx| this.open(&dir, window, cx));
            }),
        };
        let button = match state {
            State::Opening => Button::primary("opening", "Opening").disabled(Some("Opening")),
            _ => button,
        };
        let known = project.clone();
        div()
            .id("last-project")
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, event, window, cx| {
                    this.open_menu(&known, event, window, cx);
                }),
            )
            .flex()
            .gap(px(24.0))
            .child(thumbnail(card.as_ref(), 320.0, 180.0).opacity(state.strength()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .pt(px(6.0))
                    .child(self.name_of(project, theme::DISPLAY, theme::SEMIBOLD))
                    .child(
                        words(facts.clone(), theme::BODY, theme::TEXT_2)
                            .id("facts")
                            .role(Role::Status)
                            .aria_label(facts)
                            .figures()
                            .pt(px(4.0)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.0))
                            .child(button.height(theme::MAIN).padding(14.0))
                            .child(
                                words(self.place(project), theme::SMALL, theme::TEXT_3)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            ),
                    ),
            )
    }

    /// The folder a project is in.
    fn place(&self, project: &RecentProject) -> SharedString {
        let folder = project
            .dir
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder);
        short_path(folder, self.home.as_deref()).into()
    }

    fn is_renaming(&self, project: &RecentProject) -> bool {
        let renaming = self.renaming.as_ref();
        renaming.is_some_and(|(dir, _)| *dir == project.dir)
    }

    fn name_of(&self, project: &RecentProject, size: Type, weight: gpui::FontWeight) -> AnyElement {
        let renaming = self.renaming.as_ref();
        match renaming.filter(|(dir, _)| *dir == project.dir) {
            Some((_, input)) => TextField::new("Project name", input).into_any_element(),
            None => words(project.name.clone(), size, theme::TEXT)
                .font_weight(weight)
                .truncate()
                .into_any_element(),
        }
    }

    fn state_of(&self, project: &RecentProject, cx: &App) -> State {
        let session = self.models.session.read(cx);
        match () {
            () if session.is_opening(&project.dir) => State::Opening,
            () if project.missing || session.is_lost(&project.dir) => State::Lost,
            () => State::There,
        }
    }

    fn row(
        &self,
        index: usize,
        project: &RecentProject,
        is_last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = self.card(&project.dir, 72, cx);
        let length = card.as_ref().map(|card| clock(card.seconds));
        let state = self.state_of(project, cx);
        let export = self.models.exports.read(cx).running_in(&project.dir);
        let when = match (state, export) {
            (State::Opening, _) => "Opening".to_string(),
            (State::Lost, _) => LOST.to_string(),
            (State::There, Some(job)) => exporting(job),
            (State::There, None) => {
                on_day(&project.opened_at, &ZonedDateTime::now()).unwrap_or_default()
            }
        };
        let dir = project.dir.clone();
        let known = project.clone();
        let is_named = self.is_renaming(project);
        let secondary = |text: String, colour| words(text, theme::SMALL, colour).figures();
        div()
            .id(("recent", index))
            .role(Role::ListItem)
            .aria_label(format!("{}, {when}", project.name))
            .tab_index(0)
            .relative()
            .mx(px(-10.0))
            .px(px(10.0))
            .h(px(52.0))
            .flex()
            .items_center()
            .gap(px(16.0))
            .rounded(theme::RADIUS_ROW)
            .cursor_pointer()
            .hover(|style| style.bg(theme::RAISED))
            .focus_visible(ring)
            .opacity(state.strength())
            .on_click(cx.listener(move |this, _, window, cx| match state {
                _ if is_named => {}
                State::Opening => {}
                State::Lost => this.locate(dir.clone(), window, cx),
                State::There => this.open(&dir, window, cx),
            }))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, event, window, cx| {
                    this.open_menu(&known, event, window, cx);
                }),
            )
            .child(thumbnail(card.as_ref(), 64.0, 36.0))
            .child(div().flex_1().min_w_0().child(self.name_of(
                project,
                theme::BODY,
                theme::MEDIUM,
            )))
            .child(
                secondary(self.place(project).to_string(), theme::TEXT_3)
                    .w(px(96.0))
                    .truncate(),
            )
            .child(
                secondary(length.unwrap_or_default(), theme::TEXT_2)
                    .w(px(32.0))
                    .text_right(),
            )
            .child(secondary(when, theme::TEXT_2).w(px(96.0)).text_right())
            .when(!is_last, |it| {
                it.child(
                    div()
                        .absolute()
                        .left(px(90.0))
                        .right(px(10.0))
                        .bottom(px(-1.0))
                        .h(px(1.0))
                        .bg(theme::HAIRLINE),
                )
            })
            .into_any_element()
    }

    fn column(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let add = Button::icon("attach", Icon::Plus, "Add footage")
            .on_press(cx.listener(|this, _, window, cx| this.choose_footage(window, cx)));
        let folder = (!self.folder.is_empty()).then(|| self.folder_menu(cx).into_any_element());
        let left = [
            add.into_any_element(),
            self.shape_menu(cx).into_any_element(),
        ];
        let left = left.into_iter().chain(folder).collect();
        let send = send_button()
            .named("Start the project")
            .key("↩")
            .height(theme::MAIN)
            .disabled(self.obstacle(cx))
            .on_press(cx.listener(|this, _, window, cx| this.begin(window, cx)));
        let model = model_button(&self.models, cx).colour(theme::TEXT_2);
        let right = vec![model.into_any_element(), send.into_any_element()];
        let view = cx.entity();
        let remove = move |index: usize, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.footage.remove(index);
                cx.notify();
            });
        };
        let footage = chips_row(&self.footage, &self.models, remove, cx);
        let this = cx.entity();
        let field = bare_textarea("Describe the video", &self.draft, theme::CHAT)
            .on_paste(move |item, window, cx| paste_footage(item, &this, window, cx));
        let field = composer(field, 72.0, footage, left, right);
        let projects = self.projects(cx);
        div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .child(field)
            .child(div().mt(px(18.0)).ml(px(-8.0)).child(self.actions(cx)))
            .child(div().mt(px(50.0)).child(projects))
    }

    /// The projects, or why there are none.
    fn projects(&self, cx: &mut Context<Self>) -> AnyElement {
        let recents = match &self.recents {
            Recents::Loading(false) => return div().into_any_element(),
            Recents::Loading(true) => {
                return nothing("Looking for your projects", "This takes a moment.")
                    .into_any_element();
            }
            Recents::Failed(why) => return self.failed(why.clone(), cx),
            Recents::Here(recents) => recents.clone(),
        };
        let Some((last, others)) = recents.split_first() else {
            return first_run(cx);
        };
        let last = self.last(last, cx).into_any_element();
        let others = others.iter().enumerate();
        let rows: Vec<_> = others
            .map(|(index, project)| self.row(index, project, index + 2 == recents.len(), cx))
            .collect();
        let rows = div()
            .id("recents")
            .role(Role::List)
            .aria_label("Recent projects")
            .mt(px(36.0))
            .flex()
            .flex_col()
            .children(rows);
        div().child(last).child(rows).into_any_element()
    }

    fn failed(&self, why: SharedString, cx: &Context<Self>) -> AnyElement {
        let again = Button::secondary("try-again", "Try again")
            .on_press(cx.listener(|this, _, window, cx| this.try_again(window, cx)));
        let text = format!("{why} The projects themselves are where they were.");
        Notice::new("no-list", text).help(again).into_any_element()
    }
}

/// Before the first project: what the agent needs and doesn't have, if anything.
fn first_run(cx: &App) -> AnyElement {
    match machine(cx).read(cx).agent() {
        Err(Lack::Program | Lack::SignIn(_)) => programs(cx).draw(),
        Ok(_) | Err(Lack::Unknown) => {
            let next = "Describe one above, or open one from this Mac.";
            nothing("No projects yet", next).into_any_element()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    There,
    Opening,
    /// Its folder was gone when it should have opened.
    Lost,
}

const LOST: &str = "Folder not found";

impl State {
    fn strength(self) -> f32 {
        if self == Self::Lost { 0.5 } else { 1.0 }
    }
}

fn thumbnail(card: Option<&Card>, width: f32, height: f32) -> gpui::Div {
    let picture = card.and_then(|card| card.picture.clone());
    let radius = match width > 100.0 {
        true => theme::RADIUS_CONTROL,
        false => px(3.0),
    };
    div()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded(radius)
        .overflow_hidden()
        .bg(theme::RAISED)
        .children(picture.map(|picture| {
            img(picture)
                .w(px(width))
                .h(px(height))
                .object_fit(ObjectFit::Cover)
                .rounded(radius)
        }))
}

/// Files that were copied in the Finder join the footage. False when there are none.
pub fn paste_footage(
    item: &ClipboardItem,
    welcome: &Entity<Welcome>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let files = files_of(item);
    if files.is_empty() {
        return false;
    }
    let files = ExternalPaths(files.iter().map(Into::into).collect());
    let welcome = welcome.clone();
    window.defer(cx, move |window, cx| {
        add_from_this_mac(&files, &welcome, window, cx)
    });
    true
}

pub fn add_from_this_mac(
    files: &ExternalPaths,
    welcome: &Entity<Welcome>,
    window: &mut Window,
    cx: &mut App,
) {
    away::bring_footage(files, window, cx, |files, window, cx| {
        welcome.update(cx, |welcome, cx| welcome.add_footage(files, window, cx));
    });
}

/// The agent that is ready, or what stands in its way.
fn agent_state(cx: &App) -> Option<AnyElement> {
    let missing = match machine(cx).read(cx).agent() {
        Ok(name) => {
            let ready = format!("{name} is ready");
            let state = words(ready.clone(), theme::SMALL, theme::TEXT_3)
                .id("agent-state")
                .role(Role::Status)
                .aria_label(ready);
            return Some(state.into_any_element());
        }
        Err(Lack::Unknown) => return None,
        Err(Lack::SignIn(name)) => format!("Sign in to {name}"),
        Err(Lack::Program) => "Install Claude Code or Codex".to_string(),
    };
    let button = Button::quiet("agent-setup", missing).with_icon(Icon::Warning);
    let button = button.on_press(|_, _, cx| open_settings(Page::Agent, cx));
    Some(div().mr(px(-8.0)).child(button).into_any_element())
}

pub fn choose_project(window: &mut Window, cx: &mut App) {
    choose_folder_of_project(window, cx, move |dir, window, cx| {
        routing::open(dir, Some(window.window_handle().window_id()), cx);
    });
}

fn choose_folder_of_project(
    window: &mut Window,
    cx: &mut App,
    chosen: impl FnOnce(String, &mut Window, &mut App) + 'static,
) {
    let asked = away::choose(
        PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        },
        window,
        cx,
    );
    window
        .spawn(cx, async move |cx| {
            let Some(paths) = asked.await else {
                return;
            };
            let Some(path) = paths.first().map(|path| path.display().to_string()) else {
                return;
            };
            cx.update(|window, cx| chosen(path, window, cx)).ok();
        })
        .detach();
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = f32::from(window.viewport_size().height);
        let above = (height * 0.14).clamp(48.0, 127.0);
        let foot = div()
            .flex_none()
            .h(px(52.0))
            .px(px(14.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                Button::icon("settings", Icon::Settings, "Settings")
                    .on_press(|_, _, cx| open_settings(Page::General, cx)),
            )
            .children(away::switcher(window, cx))
            .child(div().flex_1())
            .children(agent_state(cx));
        div()
            .id("welcome")
            .role(Role::Main)
            .aria_label("Welcome")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::STAGE)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("welcome-body")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .items_center()
                            .px(px(24.0))
                            .pt(px(above))
                            .pb(px(16.0))
                            .child(self.column(cx)),
                    )
                    .child(bottom_fade(&self.scroll, theme::STAGE))
                    .child(Scrollbar::new("welcome-scrollbar", &self.scroll))
                    .child(
                        drag_area()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(44.0)),
                    ),
            )
            .child(foot)
            .child(self.toasts.clone())
    }
}
