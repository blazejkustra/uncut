//! Analyses one file and prints the result as JSON, for `judge/ts/analysis-check.ts`:
//! `analyse <analyzer> <file> [<whisper program> <model file> <language> <name>...]`
//! `analyse model <folder>` downloads the usual speech model into the folder instead.

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};
use uncut_analysis::models::{Models, Source, models, usual_model};
use uncut_analysis::transcript::{Listening, Whisper, transcribe};
use uncut_analysis::{
    AnalysisError, Analyzer, Job, bars_of, find_beats, measure_loudness, study_picture,
};
use uncut_media::Cancel;
use uncut_media::tools::{Hold, Reins, Tools};

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let [analyzer, file, rest @ ..] = arguments.as_slice() else {
        eprintln!("analyse <analyzer> <file> [<whisper> <model> <language> <name>...]");
        return ExitCode::from(2);
    };
    let tools = Tools::from_environment();
    let mut job = Job {
        tools: &tools,
        reins: Reins {
            cancel: Cancel::default(),
            hold: Hold::default(),
            limit: Duration::MAX,
        },
        seconds: None,
        on_progress: &mut |_| {},
    };
    let path = PathBuf::from(file);
    if analyzer == "model" {
        return print(download(&path));
    }
    if analyzer == "bars" {
        return print(find_beats(&path, &mut job).map(|beats| bars(&beats)));
    }
    let result = match (Analyzer::named(analyzer), rest) {
        (Some(Analyzer::Loudness), _) => measure_loudness(&path, &mut job),
        (Some(Analyzer::Video), _) => study_picture(&path, &mut job),
        (Some(Analyzer::Beats), _) => find_beats(&path, &mut job),
        (Some(Analyzer::Transcript), [program, model, language, names @ ..]) => {
            let listening = Listening {
                whisper: Whisper {
                    program: program.into(),
                    model: model.into(),
                    model_id: model_in(Path::new(model)).to_owned(),
                },
                language: language.clone(),
                names: names.to_vec(),
            };
            transcribe(&path, &listening, &mut job)
        }
        _ => Err(AnalysisError::Failed("no such analysis".to_owned())),
    };
    print(result)
}

fn download(folder: &Path) -> Result<Value, AnalysisError> {
    let models = Models::new(folder.to_owned(), None, Source::Usual, |state| {
        for download in state.downloads {
            eprintln!("{} of {:?}", download.received, download.total);
        }
    });
    let model = usual_model();
    models.ensure(model, &Cancel::default(), &mut |_| {})?;
    Ok(json!({ "model": model.id, "file": model.file }))
}

/// The id of the model in a file. Programs that only answer like one have none.
fn model_in(file: &Path) -> &'static str {
    let known = models().iter().find(|model| file.ends_with(model.file));
    known.map_or("tiny.en", |model| model.id)
}

/// As `downbeatsOf` of the TypeScript app gives them.
fn bars(beats: &Value) -> Value {
    let bars = bars_of(beats);
    let mut result = json!({ "phase": bars.first });
    if let Some(drop) = bars.drop {
        result["drop"] = json!({ "seconds": drop.seconds, "rise": drop.rise, "beat": drop.beat });
    }
    result
}

fn print(result: Result<Value, AnalysisError>) -> ExitCode {
    match result {
        Ok(result) => {
            println!("{result}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
