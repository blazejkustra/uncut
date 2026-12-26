//! What a window shows before a project is open.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, PathPromptOptions, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img, px,
};
use gpui_kit::component::input::TextareaState;
use jiff::ZonedDateTime;
use uncut_protocol::{Nothing, RecentProject, RecentsList, ServerHello, call};

use super::chat::{composer, send_button};
use super::new_project::{self, PRESETS};
use super::title_bar::drag_area;
use crate::assets::Icon;
use crate::commands::LATER;
use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Item, Look as _, Popups, Toasts, icon, ring, scrollbar, words};
use crate::pictures::Card;
use crate::theme;
use crate::when::{ago, on_day};

const COLUMN: f32 = 680.0;

pub struct Welcome {
    models: Models,
    toasts: Entity<Toasts>,
    draft: Entity<TextareaState>,
    recents: Rc<Vec<RecentProject>>,
    home: Option<String>,
    folder: SharedString,
    preset: usize,
    scroll: ScrollHandle,
}

impl Welcome {
    pub fn new(
        models: Models,
        toasts: Entity<Toasts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder("Describe the video, or drop footage here")
        });
        let mut this = Self {
            models,
            toasts,
            draft,
            recents: Rc::default(),
            home: None,
            folder: SharedString::default(),
            preset: 0,
            scroll: ScrollHandle::new(),
        };
        this.refresh(window, cx);
        this
    }

    pub fn take_focus(&self, window: &mut Window, cx: &mut App) {
        self.draft.update(cx, |draft, cx| draft.focus(window, cx));
    }

    /// Reads the recent projects again, as one was just closed.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                this.recents = Rc::new(recents.unwrap_or_default());
                super::menus::show_recents(&this.recents, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn new_project(&self, window: &mut Window, cx: &mut App) {
        let home = self.home.clone();
        new_project::open(
            &self.models,
            self.folder.clone(),
            home,
            self.preset,
            window,
            cx,
        );
    }

    fn open(&self, dir: &str, window: &mut Window, cx: &mut App) {
        let dir = dir.to_string();
        self.models
            .session
            .update(cx, |session, cx| session.open_at(dir, window, cx));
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
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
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
        let models = self.models.clone();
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
                    .on_press(move |_, window, cx| choose_project(&models, window, cx)),
            )
            .child(action("record", "Record", Icon::Record, "").disabled(Some(LATER)))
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
        let facts: Vec<String> = length.into_iter().chain(when).collect();
        let (this, dir) = (cx.entity(), project.dir.clone());
        div()
            .flex()
            .gap(px(24.0))
            .child(thumbnail(card.as_ref(), 320.0, 180.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .pt(px(6.0))
                    .child(
                        words(project.name.clone(), theme::DISPLAY, theme::TEXT)
                            .font_weight(theme::SEMIBOLD)
                            .truncate(),
                    )
                    .child(
                        words(facts.join(", "), theme::BODY, theme::TEXT_2)
                            .figures()
                            .pt(px(4.0)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.0))
                            .child(
                                Button::primary("continue", "Continue")
                                    .height(theme::MAIN)
                                    .padding(14.0)
                                    .on_press(move |_, window, cx| {
                                        this.update(cx, |this, cx| this.open(&dir, window, cx));
                                    }),
                            )
                            .child(words(self.place(project), theme::SMALL, theme::TEXT_3)),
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

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let project = &self.recents[index];
        let card = self.card(&project.dir, 72, cx);
        let length = card.as_ref().map(|card| clock(card.seconds));
        let when = on_day(&project.opened_at, &ZonedDateTime::now()).unwrap_or_default();
        let dir = project.dir.clone();
        let opened = project.dir.clone();
        let is_last = index + 1 == self.recents.len();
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
            .on_click(cx.listener(move |this, _, window, cx| this.open(&dir, window, cx)))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |_, event: &gpui::MouseDownEvent, window, cx| {
                    let (this, dir) = (cx.entity(), opened.clone());
                    let shown = dir.clone();
                    let entries = vec![
                        Item::new("Open", move |window, cx| {
                            this.update(cx, |this, cx| this.open(&dir, window, cx));
                        })
                        .into(),
                        Item::new("Show in Finder", move |_, cx| {
                            cx.reveal_path(std::path::Path::new(&shown));
                        })
                        .into(),
                    ];
                    Popups::menu_at(event.position, entries, window, cx);
                }),
            )
            .child(thumbnail(card.as_ref(), 64.0, 36.0))
            .child(
                words(project.name.clone(), theme::BODY, theme::TEXT)
                    .font_weight(theme::MEDIUM)
                    .flex_1()
                    .truncate(),
            )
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
        let add = Button::icon("attach", Icon::Plus, "Add footage").disabled(Some(LATER));
        let left = vec![
            add.into_any_element(),
            self.shape_menu(cx).into_any_element(),
            self.folder_menu(cx).into_any_element(),
        ];
        let right = vec![send_button().height(theme::MAIN).into_any_element()];
        let field = composer("Describe the video", &self.draft, 72.0, left, right);
        let recents = self.recents.clone();
        let last = recents
            .first()
            .map(|last| self.last(last, cx).into_any_element());
        let rows: Vec<_> = (1..recents.len())
            .map(|index| self.row(index, cx))
            .collect();
        div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .child(field)
            .child(div().mt(px(18.0)).ml(px(-2.0)).child(self.actions(cx)))
            .children(last.map(|last| div().mt(px(50.0)).child(last)))
            .child(
                div()
                    .id("recents")
                    .role(Role::List)
                    .aria_label("Recent projects")
                    .mt(px(36.0))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
    }
}

fn thumbnail(card: Option<&Card>, width: f32, height: f32) -> impl IntoElement + use<> {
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
        .bg(theme::RAISED)
        .children(picture.map(|picture| {
            img(picture)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .rounded(radius)
        }))
}

/// "~/Movies" for a folder in the user's own.
pub fn short_path(path: &str, home: Option<&str>) -> String {
    let own = std::env::var("HOME").ok();
    let home = home.map(str::to_string).or(own);
    match home.and_then(|home| path.strip_prefix(home.as_str()).map(str::to_string)) {
        Some(inside) => format!("~{inside}"),
        None => path.to_string(),
    }
}

fn ratio(width: f64, height: f64) -> String {
    let known = [
        (16.0, 9.0),
        (9.0, 16.0),
        (1.0, 1.0),
        (4.0, 5.0),
        (21.0, 9.0),
    ];
    let near = known
        .into_iter()
        .min_by(|a, b| {
            let off = |it: &(f64, f64)| (it.0 / it.1 - width / height).abs();
            off(a).total_cmp(&off(b))
        })
        .unwrap_or((16.0, 9.0));
    format!("{}:{}", near.0, near.1)
}

fn size_name(width: f64, height: f64) -> String {
    match width.min(height) as u32 {
        2160 => "4K".to_string(),
        side => format!("{side}p"),
    }
}

pub fn choose_project(models: &Models, window: &mut Window, cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: true,
        multiple: false,
        prompt: Some("Open".into()),
    });
    let session = models.session.clone();
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.first().map(|path| path.display().to_string()) else {
                return;
            };
            cx.update(|window, cx| {
                session.update(cx, |session, cx| session.open_at(path, window, cx));
            })
            .ok();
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
            .justify_between()
            .child(Button::icon("settings", Icon::Settings, "Settings").disabled(Some(LATER)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .pr(px(10.0))
                    .child(icon(Icon::Info, 14.0, theme::TEXT_3))
                    .child(words(
                        "No agent in this build yet",
                        theme::SMALL,
                        theme::TEXT_2,
                    )),
            );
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
                    .child(scrollbar(&self.scroll))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_have_their_common_names() {
        assert_eq!(ratio(1920.0, 1080.0), "16:9");
        assert_eq!(ratio(2560.0, 1080.0), "21:9");
        assert_eq!(ratio(1080.0, 1350.0), "4:5");
        assert_eq!(size_name(3840.0, 2160.0), "4K");
        assert_eq!(size_name(1080.0, 1920.0), "1080p");
    }

    #[test]
    fn the_own_folder_is_short() {
        assert_eq!(short_path("/Users/a/Movies", Some("/Users/a")), "~/Movies");
        assert_eq!(short_path("/Volumes/T7", Some("/Users/a")), "/Volumes/T7");
    }
}
