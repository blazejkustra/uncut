//! A project that starts from the box on Welcome: its name comes from the words, its footage is
//! brought in, and then the words go to the agent.

use gpui::{Context, Window};
use uncut_protocol::{
    CanvasSize, Import, MediaImport, NewProject, ProjectCreate, ProjectSnapshot, Refusal, call,
};

use crate::desk::{Models, Section};
use crate::menus::open_library;
use crate::parts::{Popups, Toast};
use crate::preferences::AgentChoice;

const LONGEST_NAME: usize = 40;
/// Folders with the same name are counted up to here.
const MOST_ALIKE: usize = 99;

pub struct Wish {
    pub text: String,
    pub files: Vec<String>,
    pub folder: String,
    pub size: CanvasSize,
    pub matches_first_clip: bool,
}

#[derive(Default)]
enum Step {
    #[default]
    Rest,
    Making,
    /// The words wait in the chat until these files are read.
    Reading(String),
}

pub struct Beginning {
    models: Models,
    step: Step,
}

/// The project is there, so the box can be emptied.
pub struct Begun;

impl gpui::EventEmitter<Begun> for Beginning {}

impl Beginning {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.imports, |this, _, cx| this.go_on(cx))
            .detach();
        Self {
            models,
            step: Step::Rest,
        }
    }

    pub fn is_making(&self) -> bool {
        matches!(self.step, Step::Making)
    }

    pub fn start(&mut self, wish: Wish, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_making() {
            return;
        }
        self.step = Step::Making;
        cx.notify();
        let client = self.models.session.read(cx).client.clone();
        let choice = self.models.talk.read(cx).choice();
        cx.spawn_in(window, async move |this, cx| {
            let made = make(&client, &wish).await;
            this.update_in(cx, |this, window, cx| {
                this.step = Step::Rest;
                match made {
                    Ok(snapshot) => this.fill(snapshot, wish, choice, window, cx),
                    Err(refusal) => complain(refusal, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn fill(
        &mut self,
        snapshot: ProjectSnapshot,
        wish: Wish,
        choice: AgentChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = AgentChoice {
            project: snapshot.dir.clone(),
            ..choice
        };
        self.models
            .session
            .update(cx, |session, cx| session.take(Some(snapshot), cx));
        cx.emit(Begun);
        let waits = !wish.files.is_empty();
        self.models.talk.update(cx, |talk, cx| {
            talk.begin(wish.text, choice, waits, cx);
        });
        if waits {
            open_library(Section::Media, &self.models, window, cx);
            self.bring_in(wish.files, window, cx);
        }
    }

    fn bring_in(&mut self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let asked = call::<MediaImport>(&client, Import { paths, drop: None });
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(started) => this.step = Step::Reading(started.job_id),
                    Err(refusal) => {
                        complain(refusal, window, cx);
                        this.say_it(cx);
                    }
                }
                this.go_on(cx);
            })
            .ok();
        })
        .detach();
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Step::Reading(job) = &self.step else {
            return;
        };
        if self.models.imports.read(cx).is_over(job) {
            self.step = Step::Rest;
            self.say_it(cx);
        }
    }

    fn say_it(&self, cx: &mut Context<Self>) {
        self.models.talk.update(cx, |talk, cx| talk.send_first(cx));
    }
}

fn complain(refusal: Refusal, window: &mut Window, cx: &mut Context<Beginning>) {
    window.defer(cx, move |window, cx| {
        Popups::toast(Toast::error(refusal.message), window, cx);
    });
}

/// Makes the project under the first name that is free.
async fn make(
    client: &std::sync::Arc<dyn uncut_protocol::Client>,
    wish: &Wish,
) -> Result<ProjectSnapshot, Refusal> {
    let name = name_from(&wish.text);
    let mut count = 1;
    loop {
        let project = NewProject {
            parent_dir: wish.folder.clone(),
            name: match count {
                1 => name.clone(),
                count => format!("{name} {count}"),
            },
            title: None,
            canvas: Some(wish.size.clone()),
            match_first_clip: Some(wish.matches_first_clip),
        };
        match call::<ProjectCreate>(client, project).await {
            Err(refusal) if refusal.reason == "exists" && count < MOST_ALIKE => count += 1,
            answer => return answer,
        }
    }
}

/// The first words of a description, as a name for a folder.
fn name_from(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    let sentence = line.split(['.', '!', '?', ';', ':']).next();
    let mut name = String::new();
    for word in sentence.unwrap_or_default().split_whitespace() {
        let word: String = word.chars().filter(|it| is_plain(*it)).collect();
        let length = name.chars().count() + word.chars().count();
        if length >= LONGEST_NAME {
            break;
        }
        if word.is_empty() {
            continue;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(&word);
    }
    match name.trim_matches(['-', ' ']) {
        "" => "Untitled".to_string(),
        name => name.to_string(),
    }
}

fn is_plain(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '-' | '\'' | '’' | '&' | '+')
}

#[cfg(test)]
mod tests {
    use super::name_from;

    #[test]
    fn a_project_is_named_after_its_description() {
        let cases = [
            ("Launch teaser", "Launch teaser"),
            (
                "  \nTeaser for v2/beta: fast cuts. Then more",
                "Teaser for v2beta",
            ),
            ("", "Untitled"),
            ("../..", "Untitled"),
            ("🎬", "Untitled"),
            ("Film o Łodzi, 30 s", "Film o Łodzi 30 s"),
        ];
        for (text, name) in cases {
            assert_eq!(name_from(text), name, "{text}");
        }
    }

    #[test]
    fn a_long_description_gives_a_short_name() {
        let name = name_from("Make a fast vertical teaser with the drone shots of the old harbour");
        assert_eq!(name, "Make a fast vertical teaser with the");
        assert_eq!(name_from(&"a".repeat(80)), "Untitled");
    }
}
