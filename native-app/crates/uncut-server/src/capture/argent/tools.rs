//! What agents ask of Argent.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_model::Project;
use uncut_plugins::{Call, Content, PluginResult, Provider};
use uncut_protocol::Orientation;

use super::{Argent, Asked, DeviceTake, Length, MODULE, MOST_SECONDS, Manner, Prepare, flow};

pub(crate) struct ArgentTools(pub Arc<Argent>);

const NO_PROJECT: &str = "Open a project first: recordings go into its media folder.";

impl Provider for ArgentTools {
    fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = PluginResult> + Send>> {
        let argent = Arc::clone(&self.0);
        Box::pin(async move {
            let answered = match call.tool.as_str() {
                "argent_list_devices" => list(&argent).await,
                "argent_record" => record(&argent, &call).await,
                "argent_reshoot" => reshoot(&argent, &call).await,
                other => Err(format!("Argent has no tool {other}.")),
            };
            answered.unwrap_or_else(PluginResult::error)
        })
    }
}

async fn list(argent: &Argent) -> Result<PluginResult, String> {
    let state = argent.state(None, Vec::new()).await?;
    if let Some(problem) = state.problem {
        return Err(format!(
            "{problem} The command that installs it: {}",
            state.install
        ));
    }
    let note = if state.devices.iter().any(|device| device.recordable) {
        "Record a device whose recordable is true with argent_record."
    } else {
        "Nothing can be recorded right now. The user has to start a simulator or an emulator first."
    };
    Ok(said(&json!({ "devices": state.devices, "note": note })))
}

async fn record(argent: &Argent, call: &Call) -> Result<PluginResult, String> {
    let project = project_of(call)?;
    let device = text(call, "device").ok_or("Pass device: an id from argent_list_devices.")?;
    let seconds = call.arguments["seconds"].as_f64();
    let save_as = text(call, "saveFlow");
    let (length, flow) = match (text(call, "flow"), seconds) {
        (Some(_), Some(_)) => return Err("Pass flow or seconds, and only one of them.".to_owned()),
        (None, None) => return Err("Pass flow (a saved flow) or seconds.".to_owned()),
        (Some(name), None) => {
            let (length, flow) = flow(&project, name, save_as)?;
            (length, Some(flow))
        }
        (None, Some(seconds)) if seconds > 0.0 && seconds <= MOST_SECONDS => {
            (Length::Seconds(seconds), None)
        }
        (None, Some(_)) => {
            return Err(format!(
                "seconds must be more than 0 and at most {MOST_SECONDS}."
            ));
        }
    };
    let name = text(call, "name");
    let asked = Asked {
        device,
        project: &project,
        prepare: Prepare::new(orientation(call)?, text(call, "bundleId"))?,
        manner: Manner {
            shows_touches: call.arguments["showTouches"] == true,
            name: name.map(str::to_owned),
            ..Manner::default()
        },
    };
    let take = argent.record(asked, &length, &call.cancel).await?;
    let source = source_of(device, flow.as_deref());
    let mut media = json!({ "path": take.path, "source": source });
    if let Some(name) = name {
        media["name"] = name.into();
    }
    Ok(recorded(&take, &source, &json!({ "media": media })))
}

async fn reshoot(argent: &Argent, call: &Call) -> Result<PluginResult, String> {
    let folder = project_of(call)?;
    let id = text(call, "mediaId").ok_or("Pass mediaId: the media to record again.")?;
    let file = std::fs::read_to_string(folder.join("project.json"));
    let file = file.map_err(|error| format!("The project can't be read: {error}"))?;
    let project = Project::from_file_text(&file).map_err(|error| error.to_string())?;
    let media = project.media.iter().find(|media| media.id == id);
    let media = media.ok_or_else(|| format!("There's no media {id} in the project."))?;
    let source = media
        .source
        .as_ref()
        .filter(|source| source.module == MODULE);
    let source = source.ok_or_else(|| {
        format!("{id} wasn't recorded with Argent. Record a new take with argent_record instead.")
    })?;
    let of_source = |key: &str| source.extra.get(key).and_then(Value::as_str);
    let device = of_source("device");
    let device = device.ok_or_else(|| format!("{id} doesn't say which device it shows."))?;
    let name = text(call, "flow").or_else(|| of_source("flow"));
    let name = name.ok_or_else(|| {
        format!("{id} was recorded without a flow. Pass flow (a saved flow) to record it from one.")
    })?;
    let (length, flow) = flow(&folder, name, None)?;
    let asked = Asked {
        device,
        project: &folder,
        prepare: Prepare::default(),
        manner: Manner {
            shows_touches: call.arguments["showTouches"] == true,
            name: Some(format!("{} reshoot", media.name.trim_end_matches(".mp4"))),
            ..Manner::default()
        },
    };
    let take = argent.record(asked, &length, &call.cancel).await?;
    let source = source_of(device, Some(&flow));
    let overrun = text(call, "overrun").unwrap_or("trim");
    let replace = json!({ "media": id, "path": take.path, "overrun": overrun, "source": source });
    Ok(recorded(&take, &source, &json!({ "replace": replace })))
}

fn recorded(take: &DeviceTake, source: &Value, declared: &Value) -> PluginResult {
    let mut info = json!({
        "path": take.path,
        "seconds": take.seconds,
        "device": source["device"],
    });
    for (key, value) in [
        ("flow", source.get("flow").cloned()),
        ("warning", take.warning.clone().map(Value::from)),
    ] {
        if let Some(value) = value {
            info[key] = value;
        }
    }
    PluginResult {
        declared: declared.as_object().cloned(),
        ..said(&info)
    }
}

fn said(answer: &Value) -> PluginResult {
    PluginResult {
        content: vec![Content::Text(answer.to_string())],
        structured: Some(answer.clone()),
        ..PluginResult::default()
    }
}

pub(crate) fn source_of(device: &str, flow: Option<&str>) -> Value {
    let mut source = json!({ "module": MODULE, "device": device });
    if let Some(flow) = flow {
        source["flow"] = flow.into();
    }
    source
}

fn project_of(call: &Call) -> Result<PathBuf, String> {
    let folder = call.context.get("uncut/projectDir").and_then(Value::as_str);
    folder
        .map(|folder| Path::new(folder).to_path_buf())
        .ok_or_else(|| NO_PROJECT.to_owned())
}

fn orientation(call: &Call) -> Result<Option<Orientation>, String> {
    let Some(name) = text(call, "orientation") else {
        return Ok(None);
    };
    let read = serde_json::from_value(name.into());
    read.map(Some)
        .map_err(|_| "orientation must be one that the tool lists.".to_owned())
}

fn text<'a>(call: &'a Call, key: &str) -> Option<&'a str> {
    let text = call.arguments[key].as_str()?.trim();
    (!text.is_empty()).then_some(text)
}
