//! What the agents' tools that edit need of an analysis: the words of a media with the sound under
//! them, and the loudness that ducking follows.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};
use uncut_core::Timeline;
use uncut_core::sound::duck_media;
use uncut_core::transcript::Speech;
use uncut_model::{Media, Project};

use super::arguments::Problem;
use super::{AgentTools, STOPPED, Wanted, cached_loudness, off_the_loop};
use crate::analyzer::Analyzer;
use crate::cache::cached_result;
use crate::queue::{Outcome, Target, Wish};

/// A call waits no longer for the loudness, which only makes a cut finer.
const LOUDNESS_PATIENCE: Duration = Duration::from_secs(20);

#[derive(Clone, Debug)]
pub enum Heard {
    Speech(Box<Speech>),
    /// Nothing is said in it.
    Nothing {
        has_sound: bool,
    },
    /// Still transcribed after so many seconds: how far it is.
    NotYet {
        state: Value,
        waited: u64,
    },
    /// There is no transcript, and why.
    Failed(Value),
}

enum Measured {
    Now(String),
    Silent(String),
    Failed(String, String),
    NotYet(String),
}

impl AgentTools {
    /// What is said in a media. The loudness is measured too when nobody has.
    pub async fn speech(&self, target: Target) -> Result<Heard, Problem> {
        let wanted = Wanted {
            target: target.clone(),
            analyzer: Analyzer::Transcript,
            language: None,
            is_placed: false,
        };
        let answers = self.ask(vec![wanted]).await?;
        let Some(answer) = answers.first() else {
            return Err(STOPPED.to_owned());
        };
        let result = match &answer.outcome {
            None => {
                return Ok(Heard::NotYet {
                    state: self.pending(answer.job.as_deref()),
                    waited: self.waited(),
                });
            }
            Some(Outcome::Failed(why)) => {
                return Ok(Heard::Failed(json!({ "state": "failed", "error": why })));
            }
            Some(Outcome::Cancelled) => {
                return Ok(Heard::Failed(
                    json!({ "state": "cancelled", "note": STOPPED }),
                ));
            }
            Some(Outcome::Done { result, .. }) => result,
        };
        let has_sound = result["hasAudio"] == true;
        if !has_sound || result["words"].as_array().is_none_or(Vec::is_empty) {
            return Ok(Heard::Nothing { has_sound });
        }
        let loudness = self.loudness(target).await?;
        let speech = Speech::from_analyses(result, loudness.as_ref());
        Ok(speech.map_or(Heard::Nothing { has_sound }, |speech| {
            Heard::Speech(Box::new(speech))
        }))
    }

    async fn loudness(&self, target: Target) -> Result<Option<Value>, Problem> {
        if let Some(cached) = cached_loudness(target.clone()).await? {
            return Ok(Some(cached));
        }
        let queue = self.queue.clone();
        let requested =
            off_the_loop(move || queue.request(&target, Analyzer::Loudness, Wish::default()));
        let requested = requested.await?;
        let outcome = timeout_at(self.loudness_deadline(), requested.outcome()).await;
        Ok(match outcome {
            Ok(Outcome::Done { result, .. }) => Some(Value::clone(&result)),
            _ => None,
        })
    }

    fn loudness_deadline(&self) -> Instant {
        Instant::now() + self.patience.min(LOUDNESS_PATIENCE)
    }

    /// Measures what the project ducks under and nobody has measured yet. The sentences about it, or
    /// none when everything was known.
    pub async fn measure_ducking(
        &self,
        folder: PathBuf,
        project: Arc<Project>,
    ) -> Result<Option<String>, Problem> {
        let queue = self.queue.clone();
        let requested = off_the_loop(move || {
            let unmeasured = unmeasured_keys(&folder, &project).into_iter();
            let requested = unmeasured.map(|(name, target)| {
                (
                    name,
                    queue.request(&target, Analyzer::Loudness, Wish::default()),
                )
            });
            requested.collect::<Vec<_>>()
        });
        let requested = requested.await?;
        if requested.is_empty() {
            return Ok(None);
        }
        let deadline = self.loudness_deadline();
        let mut measured = Vec::new();
        for (name, requested) in requested {
            let outcome = timeout_at(deadline, requested.outcome()).await;
            measured.push(match outcome {
                Err(_) => Measured::NotYet(name),
                Ok(Outcome::Done { result, .. }) if result["hasAudio"] == true => {
                    Measured::Now(name)
                }
                Ok(Outcome::Done { .. }) => Measured::Silent(name),
                Ok(Outcome::Failed(why)) => Measured::Failed(name, why),
                Ok(Outcome::Cancelled) => Measured::Failed(name, "it was stopped".to_owned()),
            });
        }
        Ok(Some(in_words(&measured)))
    }
}

fn unmeasured_keys(folder: &Path, project: &Arc<Project>) -> Vec<(String, Target)> {
    let keys = duck_media(&Timeline::new(project));
    let media = |id: &String| project.media.iter().find(|media| media.id == *id);
    let targets = keys.iter().filter_map(media);
    let targets = targets.map(|media: &Arc<Media>| {
        let target = Target::of(folder, project, media);
        (media.name.clone(), target)
    });
    let is_unmeasured = |(_, target): &(String, Target)| {
        cached_result(&target.project, &target.path, Analyzer::Loudness).is_none()
    };
    targets.filter(is_unmeasured).collect()
}

fn in_words(measured: &[Measured]) -> String {
    let mut now = Vec::new();
    let mut silent = Vec::new();
    let mut not_yet = Vec::new();
    let mut failed = Vec::new();
    for one in measured {
        match one {
            Measured::Now(name) => now.push(name.as_str()),
            Measured::Silent(name) => silent.push(name.as_str()),
            Measured::NotYet(name) => not_yet.push(name.as_str()),
            Measured::Failed(name, why) => failed.push(format!(
                "The loudness of {name} couldn't be measured ({why}), so nothing ducks under it; media_analyze loudness tries again."
            )),
        }
    }
    let mut sentences = Vec::new();
    if !now.is_empty() {
        let names = now.join(", ");
        sentences.push(format!(
            "Measured the loudness of {names} for ducking: it's heard now."
        ));
    }
    if !silent.is_empty() {
        let names = silent.join(", ");
        sentences.push(format!("{names} has no sound, so nothing ducks under it."));
    }
    sentences.extend(failed);
    if !not_yet.is_empty() {
        let names = not_yet.join(", ");
        sentences.push(format!(
            "Still measuring the loudness of {names} for ducking; nothing ducks under it until that's done (media_analyze loudness follows it)."
        ));
    }
    sentences.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_measured_is_said_by_how_it_went() {
        let measured = [
            Measured::NotYet("c".into()),
            Measured::Now("a".into()),
            Measured::Now("b".into()),
            Measured::Failed("d".into(), "it was stopped".into()),
        ];
        assert_eq!(
            in_words(&measured),
            "Measured the loudness of a, b for ducking: it's heard now. The loudness of d couldn't be measured (it was stopped), so nothing ducks under it; media_analyze loudness tries again. Still measuring the loudness of c for ducking; nothing ducks under it until that's done (media_analyze loudness follows it)."
        );
    }
}
