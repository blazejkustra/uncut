//! How loud the preview plays: as the mix is, or with the gain that an export would give it for the
//! project's target.

use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Context, Entity, SharedString, Task};
use uncut_model::{JsonField as _, Project, TrackKind};
use uncut_protocol::{
    Client, ExportLoudnessGain, MeasureLoudness, MeasuredLoudness, Refusal, call,
};

use crate::analyses::Analyses;
use crate::number::{decibels, lufs};
use crate::preferences::{on_preferences, prefer, preferences};
use crate::session::{Edited, Session, Switched};
use crate::timeline::plan::target_of;
use crate::transport::Transport;

/// The mix is measured when it hasn't changed for this long.
const SETTLES: Duration = Duration::from_millis(1500);

/// What the loudness of an export depends on.
#[derive(Clone, PartialEq)]
struct Mix {
    target: f64,
    tracks: String,
    results: u64,
}

impl Mix {
    fn of(project: &Project, results: u64) -> Self {
        let sounding = project.tracks.iter();
        let sounding = sounding.filter(|track| track.kind != TrackKind::Text);
        let master = project.master.as_ref().map(|master| master.to_value());
        let tracks: Vec<_> = sounding.map(|track| track.to_value().to_string()).collect();
        Self {
            target: target_of(project),
            tracks: format!("{master:?}{}", tracks.join("\n")),
            results,
        }
    }
}

struct Measured {
    target: f64,
    gain_db: Option<f64>,
    lufs: Option<f64>,
}

pub struct Loudness {
    client: Arc<dyn Client>,
    session: Entity<Session>,
    analyses: Entity<Analyses>,
    transport: Entity<Transport>,
    /// What was measured last, or is being measured.
    mix: Option<Mix>,
    measured: Option<Measured>,
    is_measuring: bool,
    problem: Option<SharedString>,
    measuring: Option<Task<()>>,
    gain_db: f64,
}

impl Loudness {
    pub fn new(
        session: &Entity<Session>,
        analyses: &Entity<Analyses>,
        transport: &Entity<Transport>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(session, |this, _, _: &Edited, cx| this.follow(cx))
            .detach();
        cx.subscribe(session, |this, _, _: &Switched, cx| {
            this.forget();
            this.follow(cx);
        })
        .detach();
        let mut seen = 0;
        cx.observe(analyses, move |this, analyses, cx| {
            let version = analyses.read(cx).version;
            if seen != version {
                seen = version;
                this.follow(cx);
            }
        })
        .detach();
        on_preferences(cx, |this, cx| this.follow(cx));
        Self {
            client: session.read(cx).client.clone(),
            session: session.clone(),
            analyses: analyses.clone(),
            transport: transport.clone(),
            mix: None,
            measured: None,
            is_measuring: false,
            problem: None,
            measuring: None,
            gain_db: 0.0,
        }
    }

    fn forget(&mut self) {
        self.mix = None;
        self.measured = None;
        self.is_measuring = false;
        self.problem = None;
        self.measuring = None;
    }

    /// Measures the mix again once it rests, when the preview plays at the target.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let is_wanted = preferences(cx).plays_at_target;
        let board = self.session.read(cx).kept_board();
        match board.filter(|_| is_wanted) {
            None => {
                self.mix = None;
                self.measuring = None;
                self.is_measuring = false;
            }
            Some(board) => {
                let mix = Mix::of(&board.project, self.analyses.read(cx).version);
                if self.mix.as_ref() != Some(&mix) {
                    self.mix = Some(mix);
                    self.measure(cx);
                }
            }
        }
        self.play(cx);
        cx.notify();
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(target_lufs) = self.mix.as_ref().map(|mix| mix.target) else {
            return;
        };
        self.is_measuring = true;
        self.problem = None;
        let client = Arc::clone(&self.client);
        self.measuring = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLES).await;
            let answer = call::<ExportLoudnessGain>(&client, MeasureLoudness { target_lufs }).await;
            this.update(cx, |this, cx| this.take(target_lufs, answer, cx))
                .ok();
        }));
        cx.notify();
    }

    fn take(
        &mut self,
        target: f64,
        answer: Result<MeasuredLoudness, Refusal>,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(answer) if answer.cancelled == Some(true) => return self.measure(cx),
            Ok(answer) => {
                self.measured = Some(Measured {
                    target,
                    gain_db: answer.gain_db,
                    lufs: answer.lufs,
                });
            }
            Err(refusal) => self.problem = Some(refusal.message.into()),
        }
        self.is_measuring = false;
        self.play(cx);
        cx.notify();
    }

    /// Until a new mix is measured the last gain stays, so that an edit isn't heard as a jump.
    fn play(&mut self, cx: &mut Context<Self>) {
        let is_wanted = preferences(cx).plays_at_target;
        let measured = self.measured.as_ref().filter(|_| is_wanted);
        let gain_db = measured.and_then(|it| it.gain_db).unwrap_or(0.0);
        if self.gain_db != gain_db {
            self.gain_db = gain_db;
            self.transport
                .update(cx, |transport, _| transport.set_loudness_gain(gain_db));
        }
    }

    pub fn measure_again(&mut self, cx: &mut Context<Self>) {
        self.measure(cx);
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    fn is_fresh(&self) -> bool {
        let target = self.mix.as_ref().map(|mix| mix.target);
        let measured = self.measured.as_ref().map(|it| it.target);
        !self.is_measuring && measured.is_some() && measured == target
    }

    /// A few words, and all of it in a sentence.
    pub fn in_words(&self, cx: &App) -> (String, String) {
        if !preferences(cx).plays_at_target {
            let whole = "The preview plays the mix as it is. The export brings it to the target.";
            return ("Not at the target".to_string(), whole.to_string());
        }
        if let Some(problem) = &self.problem {
            return ("Not measured".to_string(), problem.to_string());
        }
        let measured = self.measured.as_ref().filter(|_| self.is_fresh());
        let Some(measured) = measured else {
            let whole = "Measuring the mix like the export does.";
            return ("Measuring…".to_string(), whole.to_string());
        };
        let Some(gain) = measured.gain_db else {
            let whole = "The mix is silent, so there is nothing to bring to the target.";
            return ("Silent".to_string(), whole.to_string());
        };
        let now = lufs(measured.lufs.unwrap_or(0.0));
        let gain = match gain > 0.0 {
            true => format!("+{}", decibels(gain)),
            false => decibels(gain),
        };
        let whole = format!("The mix is {now}. The preview plays it {gain}, as the export will.");
        (format!("{now}, {gain}"), whole)
    }

    #[cfg(feature = "driver")]
    pub fn gain_db(&self) -> f64 {
        self.gain_db
    }

    #[cfg(feature = "driver")]
    pub fn is_measuring(&self) -> bool {
        self.is_measuring
    }
}

pub fn play_at_target(is_on: bool, cx: &mut App) {
    prefer(cx, |it| it.plays_at_target = is_on);
}
