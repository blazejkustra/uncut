//! The words of a sound that is no media of a project.

use std::path::Path;
use std::time::Duration;

use uncut_analysis::transcript::{
    ANY_LANGUAGE, Listening, NO_WHISPER, WHISPER_PROGRAM, Whisper, transcribe,
};
use uncut_analysis::{AnalysisError, Job};
use uncut_media::Cancel;
use uncut_media::tools::{Hold, Reins};

use super::Analyses;

const LONGEST: Duration = Duration::from_secs(5 * 60);

impl Analyses {
    /// The text, empty when nobody speaks, and the language that was heard. The speech model is
    /// downloaded first when it isn't there. Blocks.
    pub fn write_down(
        &self,
        sound: &Path,
        language: Option<&str>,
        cancel: &Cancel,
        on_download: &mut dyn FnMut(f64),
    ) -> Result<(String, Option<String>), AnalysisError> {
        let program = self.tools.find(WHISPER_PROGRAM);
        let program = program.ok_or_else(|| AnalysisError::Failed(NO_WHISPER.to_owned()))?;
        let model = self.models.selected();
        let listening = Listening {
            whisper: Whisper {
                program,
                model: self.models.ensure(model, cancel, on_download)?,
                model_id: model.id.to_owned(),
            },
            language: language.unwrap_or(ANY_LANGUAGE).to_owned(),
            names: Vec::new(),
        };
        let mut job = Job {
            tools: &self.tools,
            reins: Reins {
                cancel: cancel.clone(),
                hold: Hold::default(),
                limit: LONGEST,
            },
            seconds: None,
            on_progress: &mut |_| {},
        };
        let heard = transcribe(sound, &listening, &mut job)?;
        let segments = heard["segments"].as_array().into_iter().flatten();
        let texts = segments.filter_map(|segment| Some(segment["text"].as_str()?.trim()));
        let text = texts.collect::<Vec<_>>().join(" ").trim().to_owned();
        Ok((text, heard["language"].as_str().map(str::to_owned)))
    }
}
