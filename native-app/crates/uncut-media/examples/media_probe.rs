//! The Rust side of `judge/ts/media-check.ts`: reads one JSON request per line, answers each with
//! one line.

use std::error::Error;
use std::io::{BufRead, Write, stdin, stdout};
use std::path::Path;

use serde_json::{Value, json};
use uncut_compat::json::{parse, stringify};
use uncut_media::index::VideoIndex;
use uncut_media::probe::{check_path, describe_failure, probe_file, project_probe};
use uncut_media::tools::Tools;
use uncut_media::{
    Cancel, FileBytes, MediaError, MediaTime, Waveform, file_key, make_waveform, probe,
};
use uncut_model::JsonField;

type Answer = Result<Value, Box<dyn Error>>;

fn main() -> Result<(), Box<dyn Error>> {
    let tools = Tools::from_environment();
    for line in stdin().lock().lines() {
        let request = parse(&line?)?;
        let answer =
            answer(&tools, &request).unwrap_or_else(|error| json!({ "crash": error.to_string() }));
        writeln!(stdout(), "{}", stringify(&answer))?;
    }
    Ok(())
}

fn answer(tools: &Tools, request: &Value) -> Answer {
    let path = Path::new(request["path"].as_str().ok_or("no path")?);
    match request["do"].as_str().unwrap_or_default() {
        "headers" => Ok(headers(path)),
        "import" => Ok(import(tools, path, request["fps"].as_f64().unwrap_or(30.0))),
        "index" => index(path, &request["at"]),
        "waveform" => waveform(tools, path),
        "key" => Ok(file_key(path)?.into()),
        other => Err(format!("no such request: {other}").into()),
    }
}

fn headers(path: &Path) -> Value {
    let probe = FileBytes::open(path).and_then(|bytes| probe::probe_headers(&bytes));
    match probe {
        Ok(probe) => json!(probe),
        Err(error) => json!({ "error": { "code": error.code(), "message": error.to_string() } }),
    }
}

fn import(tools: &Tools, path: &Path, fps: f64) -> Value {
    let probed = check_path(path)
        .map_err(str::to_string)
        .and_then(|()| probe_file(tools, path).map_err(|error| describe_failure(&error)));
    match probed {
        Ok(probe) => {
            json!({ "kind": probe.kind.to_value(), "probe": project_probe(&probe, fps).to_value() })
        }
        Err(message) => json!({ "failed": message }),
    }
}

fn index(path: &Path, times: &Value) -> Answer {
    let index = match FileBytes::open(path).and_then(|bytes| VideoIndex::read(&bytes)) {
        Ok(index) => index,
        Err(MediaError::Unsupported(_) | MediaError::Unreadable(_) | MediaError::NotFound(_)) => {
            return Ok(Value::Null);
        }
        Err(error) => return Err(error.into()),
    };
    let samples = index.samples();
    let list = |value: &dyn Fn(usize) -> Value| (0..samples.len()).map(value).collect::<Value>();
    let colour = index.entry.colour;
    let shown = times.as_array().into_iter().flatten().map(|at| {
        let at = MediaTime::from_seconds(at.as_f64().unwrap_or(0.0));
        index.sample_of(index.frame_at(at))
    });
    let description = &index.entry.configuration;
    Ok(json!({
        "codec": index.entry.codec_string(),
        "description": description.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
        "size": [index.entry.size.0, index.entry.size.1],
        "rotation": index.rotation.degrees(),
        "colour": colour.map(|tags| json!({
            "primaries": tags.primaries,
            "transfer": tags.transfer,
            "matrix": tags.matrix,
            "fullRange": tags.is_full_range,
        })),
        "offsets": list(&|sample| samples[sample].offset.into()),
        "sizes": list(&|sample| samples[sample].size.into()),
        "keys": list(&|sample| u8::from(samples[sample].is_sync).into()),
        "order": list(&|rank| index.sample_of(rank).into()),
        "times": list(&|sample| index.start(index.rank_of(sample)).seconds().into()),
        "durations": list(&|sample| index.duration_of(sample).seconds().into()),
        "shown": shown.collect::<Value>(),
    }))
}

fn waveform(tools: &Tools, path: &Path) -> Answer {
    match make_waveform(tools, path, &Cancel::default()) {
        Ok(Waveform::Peaks(peaks)) => Ok(serde_json::from_str(&peaks.to_json())?),
        Ok(Waveform::Silent) => Ok("none".into()),
        Err(_) => Ok("failed".into()),
    }
}
