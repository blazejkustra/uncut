//! The agents' tools that look into media: `media_analyze`, `media_rank`, `beat_grid` and
//! `transcript_read`. An answer has the shape and the words of the TypeScript app's.

mod arguments;
mod beats;
mod picture;
mod rank;
mod shape;
mod shots;
mod sound;
mod speech;
mod words;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::time::{Instant, timeout_at};
use uncut_model::{Media, Project};

use self::arguments::{Problem, given, whole_range};
use self::shape::{Fields, Frames, Range};
pub use self::shots::Shots;
pub use self::speech::Heard;
use crate::analyzer::Analyzer;
use crate::cache::cached_result;
use crate::queue::{JobPhase, Outcome, Queue, Stage, Target, Wish};
use crate::transcript::has_old_times;

const STOPPED: &str = "The analysis was stopped (by the user, or the project closed) before it finished. Ask again to run it.";
const NO_BEAT: &str = "No steady beat in this sound (speech, ambience or silence): cut on the picture and the words instead.";

/// A call of a tool.
#[derive(Clone, Debug)]
pub struct Asked {
    pub folder: PathBuf,
    pub project: Arc<Project>,
    pub arguments: Map<String, Value>,
}

/// What the agent gets. An error is a sentence, or the answer as JSON when nothing in it came out.
pub type Told = Result<Value, String>;

#[derive(Clone, Debug)]
pub struct AgentTools {
    queue: Queue,
    /// How long a call waits for jobs. They go on without it.
    patience: Duration,
}

struct Wanted {
    target: Target,
    analyzer: Analyzer,
    language: Option<String>,
    is_placed: bool,
}

struct Answered {
    job: Option<String>,
    /// None while the job goes on.
    outcome: Option<Outcome>,
}

/// A call that is ended while it waits gives its jobs up.
struct Waiting<'a> {
    queue: &'a Queue,
    jobs: Vec<String>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.jobs.iter().for_each(|job| self.queue.give_up(job));
    }
}

impl Asked {
    fn target(&self, media: &Media) -> Target {
        Target::of(&self.folder, &self.project, media)
    }

    fn frames(&self, media: &Media) -> Frames {
        Frames {
            fps: self.project.canvas.fps,
            length: media.probe.as_ref().and_then(|probe| probe.frames),
        }
    }

    fn wants(&self, media: &Media, analyzer: Analyzer) -> Wanted {
        Wanted {
            target: self.target(media),
            analyzer,
            language: None,
            is_placed: false,
        }
    }
}

impl AgentTools {
    pub fn new(queue: Queue, patience: Duration) -> Self {
        Self { queue, patience }
    }

    /// How loud a media is, how good its picture, its beats and its words in short.
    pub async fn media_analyze(&self, asked: Asked) -> Told {
        let id = given(&asked, "media").and_then(Value::as_str);
        let media = arguments::media(
            &asked,
            id.ok_or("Pass media: a media id from project_read.")?,
        )?;
        let analyzers = arguments::analyzers(&asked)?;
        let range = whole_range(&asked)?;
        let range = range.as_ref().map(|(range, value)| (*range, value));
        let wanted = analyzers.iter().map(|it| asked.wants(media, *it));
        let answers = self.ask(wanted.collect()).await?;
        let mut told = Fields::new().with("media", media.id.as_str());
        let mut notes = Vec::new();
        if answers.iter().any(|answer| answer.outcome.is_none()) {
            notes.push(format!(
                "Still analysing after {} s. Call media_analyze again with the same arguments to get the rest; it joins the running job (finished results come from the cache).",
                self.waited()
            ));
        }
        for (analyzer, answer) in analyzers.iter().zip(&answers) {
            let value = match &answer.outcome {
                None => self.pending(answer.job.as_deref()),
                Some(Outcome::Failed(why)) => json!({ "state": "failed", "error": why }),
                Some(Outcome::Cancelled) => json!({ "state": "cancelled", "note": STOPPED }),
                Some(Outcome::Done { result, is_cached }) => {
                    let frames = asked.frames(media);
                    match analyzer {
                        Analyzer::Loudness => sound::loudness(result, *is_cached, frames, range),
                        Analyzer::Beats => beats::beats(result, *is_cached, frames, range),
                        Analyzer::Video => {
                            let range = range.map(|(range, _)| range);
                            picture::picture(result, *is_cached, frames, range)
                        }
                        Analyzer::Transcript => {
                            let loudness = cached_loudness(asked.target(media)).await?;
                            words::summary(result, *is_cached, loudness.as_ref())
                        }
                    }
                }
            };
            told = told.with(analyzer.name(), value);
        }
        let is_done = |wanted: Analyzer| {
            let mut answers = analyzers.iter().zip(&answers);
            answers.any(|(analyzer, answer)| {
                *analyzer == wanted && matches!(answer.outcome, Some(Outcome::Done { .. }))
            })
        };
        let explained = [
            (Analyzer::Loudness, sound::NOTE.to_owned()),
            (Analyzer::Video, format!("video: {}", picture::NOTE)),
            (Analyzer::Beats, format!("beats: {}", beats::NOTE)),
            (Analyzer::Transcript, words::SUMMARY_NOTE.to_owned()),
        ];
        let explained = explained.into_iter();
        notes.extend(
            explained
                .filter(|(it, _)| is_done(*it))
                .map(|(_, note)| note),
        );
        Ok(told
            .maybe("note", (!notes.is_empty()).then(|| notes.join(" ")))
            .into())
    }

    /// The beats of a music in frames of the timeline.
    pub async fn beat_grid(&self, asked: Asked) -> Told {
        let (played, media) = arguments::music(&asked)?;
        let range = arguments::timeline_range(&asked)?;
        let snap = arguments::snap(&asked);
        let answers = self.ask(vec![asked.wants(media, Analyzer::Beats)]).await?;
        let Some(answer) = answers.first() else {
            return Err(STOPPED.to_owned());
        };
        let failed = |why: &str| format!("Couldn't find the beats of {}: {why}", media.name);
        let result = match &answer.outcome {
            None => {
                return Ok(json!({
                    "item": played.item,
                    "beats": self.pending(answer.job.as_deref()),
                    "note": "Finding the beats is still running: call beat_grid again with the same arguments.",
                }));
            }
            Some(Outcome::Failed(why)) => return Err(failed(why)),
            Some(Outcome::Cancelled) => return Err(failed(STOPPED)),
            Some(Outcome::Done { result, .. }) => result,
        };
        let has_beat = result["bpm"].as_f64().is_some_and(|bpm| bpm != 0.0);
        if result["hasAudio"] != true || !has_beat {
            return Ok(json!({ "item": played.item, "bpm": null, "note": NO_BEAT }));
        }
        let fps = asked.project.canvas.fps;
        Ok(beats::grid(result, &played, fps, range, &snap))
    }

    /// The words of a media, page by page.
    pub async fn transcript_read(&self, asked: Asked) -> Told {
        let (media, item) = arguments::spoken(&asked)?;
        let reading = arguments::reading(&asked)?;
        let language = arguments::language(&asked)?;
        if media.kind == uncut_model::MediaKind::Image {
            let id = &media.id;
            return Err(format!(
                "{id} is a still image: there's no sound to transcribe."
            ));
        }
        let wanted = Wanted {
            language,
            is_placed: arguments::again(&asked)?,
            ..asked.wants(media, Analyzer::Transcript)
        };
        let answers = self.ask(vec![wanted]).await?;
        let Some(answer) = answers.first() else {
            return Err(STOPPED.to_owned());
        };
        let ended = |how: Value| {
            let told = json!({ "media": media.id, "transcript": how });
            uncut_compat::json::stringify(&told)
        };
        let (result, is_cached) = match &answer.outcome {
            None => return Ok(self.still_transcribing(media, answer)),
            Some(Outcome::Failed(why)) => {
                return Err(ended(json!({ "state": "failed", "error": why })));
            }
            Some(Outcome::Cancelled) => {
                return Err(ended(json!({ "state": "cancelled", "note": STOPPED })));
            }
            Some(Outcome::Done { result, is_cached }) => (result, *is_cached),
        };
        let loudness = cached_loudness(asked.target(media)).await?;
        let frames = asked.frames(media);
        let (told, note) = words::read(result, is_cached, loudness.as_ref(), frames, &reading);
        let has_sound = result["hasAudio"] == true;
        let notes = [
            note,
            has_sound.then_some(words::NOTE),
            has_old_times(result).then_some(words::OLD_TIMES_NOTE),
            result.get("phrases").map(|_| words::PHRASES_NOTE),
        ];
        let notes: Vec<_> = notes.into_iter().flatten().collect();
        Ok(Fields::new()
            .with("media", media.id.as_str())
            .maybe("item", item)
            .and(told)
            .with("note", notes.join(" "))
            .into())
    }

    fn still_transcribing(&self, media: &Media, answer: &Answered) -> Value {
        let state = self.pending(answer.job.as_deref());
        let what = if state.get("stage").is_some() {
            "is downloading the speech model (once, then it's kept)"
        } else if state["state"] == "queued" {
            "is waiting its turn"
        } else {
            "is still transcribing"
        };
        let note = format!(
            "The transcript {what} after {} s. Call transcript_read again with the same arguments; it joins the running job.",
            self.waited()
        );
        json!({ "media": media.id, "transcript": state, "note": note })
    }

    /// Starts jobs, or joins them, and waits for all together.
    async fn ask(&self, wanted: Vec<Wanted>) -> Result<Vec<Answered>, Problem> {
        let queue = self.queue.clone();
        let requested = off_the_loop(move || {
            let wanted = wanted.iter();
            let requested = wanted.map(|it| {
                let wish = Wish {
                    language: it.language.as_deref(),
                    is_placed: it.is_placed,
                };
                queue.request_to_wait_for(&it.target, it.analyzer, wish)
            });
            requested.collect::<Vec<_>>()
        });
        let requested = requested.await?;
        let jobs = requested.iter().filter_map(|it| it.job.as_ref());
        let mut waiting = Waiting {
            queue: &self.queue,
            jobs: jobs.map(|job| job.id.clone()).collect(),
        };
        let deadline = Instant::now() + self.patience;
        let mut answers = Vec::new();
        for requested in requested {
            answers.push(Answered {
                job: requested.job.as_ref().map(|job| job.id.clone()),
                outcome: timeout_at(deadline, requested.outcome()).await.ok(),
            });
        }
        waiting.jobs.clear();
        Ok(answers)
    }

    /// In whole seconds.
    fn waited(&self) -> u64 {
        (self.patience.as_secs_f64() + 0.5) as u64
    }

    /// A job that isn't over, as the agent sees it.
    fn pending(&self, id: Option<&str>) -> Value {
        let mut jobs = self.queue.jobs().into_iter();
        let Some(job) = jobs.find(|job| Some(job.id.as_str()) == id) else {
            return json!({ "state": "running", "progress": 0 });
        };
        if job.phase == JobPhase::Queued {
            let waits_for = match job.analyzer {
                _ if job.waits_for_export => Some("an export to finish"),
                Analyzer::Transcript => Some("another transcript to finish"),
                _ => None,
            };
            let told = Fields::new().with("state", "queued");
            return told.maybe("waitingFor", waits_for).into();
        }
        let stage = job.stage.map(|stage| match stage {
            Stage::Model => "downloading the speech model (first transcript only)",
        });
        Fields::new()
            .with("state", "running")
            .with("progress", job.progress)
            .maybe("stage", stage)
            .into()
    }
}

/// What is known of the sound beside the words. Nothing is analysed for it.
async fn cached_loudness(target: Target) -> Result<Option<Value>, Problem> {
    let read = move || cached_result(&target.project, &target.path, Analyzer::Loudness);
    off_the_loop(read).await
}

async fn off_the_loop<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Problem> {
    let working = tokio::task::spawn_blocking(work);
    working.await.map_err(|_| STOPPED.to_owned())
}
