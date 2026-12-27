//! A project can bring skills of its own. They load after a yes to exactly these files.

use gpui::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use uncut_protocol::{AskedSkill, BrandTrustProjectSkills, ProjectSkillsAsk, TrustSkills};

use crate::desk::Models;
use crate::parts::{Button, Popups, Scrollbar, bottom_fade, sheet, words};
use crate::theme;

const WIDTH: f32 = 560.0;
const MOST: f32 = 400.0;
const MOST_FILES: usize = 40;

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{} MB", bytes / 1_048_576),
    }
}

fn count(asked: &ProjectSkillsAsk) -> String {
    match asked.names.len() {
        1 => "a skill".to_string(),
        many => format!("{many} skills"),
    }
}

/// Shows while nobody answered.
pub fn strip(models: &Models, cx: &App) -> Option<impl IntoElement + use<>> {
    let asked = models.kits.read(cx).state()?.project_skills_ask.clone()?;
    let text = format!(
        "This project brings {} for the agent: {}. Nothing of it loads until you allow it.",
        count(&asked),
        asked.names.join(", ")
    );
    let models = models.clone();
    let look = Button::secondary("look-at-skills", "Look at it")
        .size(theme::SMALL)
        .height(theme::DENSE)
        .on_press(move |_, window, cx| open(&models, window, cx));
    Some(
        div()
            .id("project-skills")
            .role(Role::Note)
            .aria_label(text.clone())
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(theme::RADIUS_BLOCK)
            .bg(theme::RAISED)
            .child(words(text, theme::SMALL, theme::TEXT_2).whitespace_normal())
            .child(look),
    )
}

struct Trust {
    models: Models,
    /// As it was when the sheet opened. The answer is about this alone.
    shown: ProjectSkillsAsk,
    is_asked: bool,
    refused: Option<SharedString>,
    scroll: ScrollHandle,
}

pub fn open(models: &Models, window: &mut Window, cx: &mut App) {
    let state = models.kits.read(cx).state();
    let Some(shown) = state.and_then(|state| state.project_skills_ask.clone()) else {
        return;
    };
    let models = models.clone();
    let view = cx.new(|cx| {
        cx.observe(&models.kits, |_, _, cx| cx.notify()).detach();
        Trust {
            models,
            shown,
            is_asked: false,
            refused: None,
            scroll: ScrollHandle::new(),
        }
    });
    Popups::open_sheet(view.into(), window, cx);
}

fn part(name: &'static str, content: AnyElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(words(name, theme::SMALL, theme::TEXT_3))
        .child(content)
        .into_any_element()
}

fn code(lines: impl IntoIterator<Item = String>) -> AnyElement {
    let lines = lines.into_iter().map(|line| {
        let line = if line.is_empty() {
            " ".to_string()
        } else {
            line
        };
        words(line, theme::SMALL, theme::TEXT_2).whitespace_normal()
    });
    div()
        .font_family(theme::MONO)
        .px(px(10.0))
        .py(px(8.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::LANE)
        .children(lines)
        .into_any_element()
}

fn files(skill: &AskedSkill) -> AnyElement {
    let shown = skill.files.iter().take(MOST_FILES);
    let shown = shown.map(|file| format!("{}  {}", file.path, size(file.bytes)));
    let rest = skill.files.len().saturating_sub(MOST_FILES);
    let rest = (rest > 0).then(|| format!("and {rest} more"));
    code(shown.chain(rest))
}

fn skill(skill: &AskedSkill) -> AnyElement {
    let line = |text: String, ink| {
        words(text, theme::SMALL, ink)
            .whitespace_normal()
            .into_any_element()
    };
    let left_out = (!skill.left_out.is_empty()).then(|| {
        let links = skill.left_out.join(", ");
        line(
            format!("Links that Uncut doesn't follow: {links}"),
            theme::WARNING,
        )
    });
    let problem = skill
        .problem
        .as_ref()
        .map(|problem| line(format!("It can't load: {problem}"), theme::WARNING));
    let instructions = skill.instructions.lines().map(str::to_string);
    div()
        .id(SharedString::from(skill.name.clone()))
        .role(Role::Group)
        .aria_label(format!("Skill {}", skill.name))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .child(
                    words(skill.name.clone(), theme::BODY, theme::TEXT).font_weight(theme::MEDIUM),
                )
                .child(line(skill.description.clone(), theme::TEXT_2)),
        )
        .children(problem)
        .child(part("What it tells the agent", code(instructions)))
        .child(part("Its files", files(skill)))
        .children(left_out)
        .child(line(skill.folder.clone(), theme::TEXT_3))
        .into_any_element()
}

impl Trust {
    fn now(&self, cx: &App) -> Option<ProjectSkillsAsk> {
        let state = self.models.kits.read(cx).state()?;
        state.project_skills_ask.clone()
    }

    fn allow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_asked = true;
        self.refused = None;
        let answer = TrustSkills {
            key: self.shown.key.clone(),
            load: true,
        };
        let this = cx.entity();
        self.models.kits.update(cx, |kits, cx| {
            kits.ask_or::<BrandTrustProjectSkills>(
                answer,
                move |kits, answer, window, cx| match answer {
                    Ok(state) => {
                        kits.take(state, cx);
                        window.defer(cx, Popups::close_sheet);
                    }
                    Err(refusal) => {
                        kits.read(cx);
                        this.update(cx, |this, cx| {
                            this.is_asked = false;
                            this.refused = Some(refusal.message.into());
                            cx.notify();
                        });
                    }
                },
                window,
                cx,
            );
        });
        cx.notify();
    }

    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.now(cx) {
            Some(now) => {
                self.shown = now;
                self.refused = None;
                self.scroll = ScrollHandle::new();
                cx.notify();
            }
            None => window.defer(cx, Popups::close_sheet),
        }
    }

    fn changed(&self, cx: &Context<Self>) -> AnyElement {
        let text = "The skills changed while this was open.";
        let again = Button::secondary("read-again", "Show them as they are now")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(cx.listener(|this, _, window, cx| this.read_again(window, cx)));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(words(text, theme::SMALL, theme::WARNING).whitespace_normal())
            .child(again)
            .into_any_element()
    }
}

impl Render for Trust {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_changed =
            !self.is_asked && self.now(cx).is_none_or(|now| now.key != self.shown.key);
        let refused = self.refused.clone().filter(|_| !has_changed);
        let intro = "A skill tells the agent what to do, and can have programs that the agent runs on your Mac. Allow it if you trust whoever made this project. Uncut asks again when a file changes.";
        let list = div()
            .id("skills")
            .max_h(px(MOST))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(24.0))
            .children(self.shown.skills.iter().map(skill));
        let list = div()
            .relative()
            .child(list)
            .child(bottom_fade(&self.scroll, theme::SHEET))
            .child(Scrollbar::new("skills-scrollbar", &self.scroll));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(words(intro, theme::BODY, theme::TEXT_2).whitespace_normal())
            .children(has_changed.then(|| self.changed(cx)))
            .children(refused.map(|it| words(it, theme::SMALL, theme::WARNING).whitespace_normal()))
            .child(list);
        let why_not = match (has_changed, self.is_asked) {
            (true, _) => Some("They changed. Look at them again first"),
            (false, true) => Some("Keeping your answer"),
            (false, false) => None,
        };
        let not_now =
            Button::secondary("not-now", "Not now").on_press(cx.listener(|this, _, window, cx| {
                let key = this.shown.key.clone();
                this.models
                    .kits
                    .update(cx, |kits, cx| kits.put_off(key, cx));
                window.defer(cx, Popups::close_sheet);
            }));
        let allow = Button::primary("allow-skills", "Allow")
            .disabled(why_not)
            .on_press(cx.listener(|this, _, window, cx| this.allow(window, cx)));
        let title = match self.shown.names.len() {
            1 => format!("Allow the skill {}?", self.shown.names[0]),
            many => format!("Allow {many} skills of this project?"),
        };
        let buttons = vec![not_now.into_any_element(), allow.into_any_element()];
        sheet(title, WIDTH, content, buttons)
    }
}
