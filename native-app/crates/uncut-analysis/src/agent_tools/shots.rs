use serde_json::Value;

use super::arguments::Problem;
use super::{AgentTools, STOPPED, Wanted};
use crate::analyzer::Analyzer;
use crate::queue::{Outcome, Target};
use crate::scores::shots_in;

/// Where the shots of a video begin and end.
#[derive(Clone, Debug)]
pub enum Shots {
    /// In seconds of the media.
    Found(Vec<(f64, f64)>),
    NoPicture,
    /// Still looked for after so many seconds: how far it is.
    NotYet {
        state: Value,
        waited: u64,
    },
    Failed(String),
}

impl AgentTools {
    pub async fn shots(&self, target: Target) -> Result<Shots, Problem> {
        let wanted = Wanted {
            target,
            analyzer: Analyzer::Video,
            language: None,
            is_placed: false,
        };
        let answers = self.ask(vec![wanted]).await?;
        let Some(answer) = answers.first() else {
            return Ok(Shots::Failed(STOPPED.to_owned()));
        };
        Ok(match &answer.outcome {
            None => Shots::NotYet {
                state: self.pending(answer.job.as_deref()),
                waited: self.waited(),
            },
            Some(Outcome::Failed(why)) => Shots::Failed(why.clone()),
            Some(Outcome::Cancelled) => Shots::Failed(STOPPED.to_owned()),
            Some(Outcome::Done { result, .. }) if result["hasVideo"] == true => {
                Shots::Found(shots_in(result))
            }
            Some(Outcome::Done { .. }) => Shots::NoPicture,
        })
    }
}
