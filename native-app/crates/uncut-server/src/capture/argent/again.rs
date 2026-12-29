//! A flow recorded again, on the device and with the flow that a media came from.

use std::path::Path;

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use uncut_model::Project;

use crate::capture::TOUCHES;

use super::{Argent, Asked, DeviceTake, MODULE, Manner, Prepare, flow, source_of};

pub(crate) struct Again {
    /// Of the media.
    pub name: String,
    pub device: String,
    pub flow: String,
    pub shows_touches: bool,
}

impl Again {
    /// `flow` in place of the one it was recorded with.
    pub fn of(folder: &Path, id: &str, flow: Option<&str>) -> Result<Self, String> {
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
            format!(
                "{id} wasn't recorded with Argent. Record a new take with argent_record instead."
            )
        })?;
        let of_source = |key: &str| source.extra.get(key).and_then(Value::as_str);
        let device = of_source("device");
        let device = device.ok_or_else(|| format!("{id} doesn't say which device it shows."))?;
        let flow = flow.or_else(|| of_source("flow"));
        let flow = flow.ok_or_else(|| {
            format!(
                "{id} was recorded without a flow. Pass flow (a saved flow) to record it from one."
            )
        })?;
        Ok(Self {
            name: media.name.clone(),
            device: device.to_owned(),
            flow: flow.to_owned(),
            shows_touches: source.extra.get(TOUCHES) == Some(&Value::Bool(true)),
        })
    }
}

impl Argent {
    /// The new take, and what the project says of where it comes from.
    pub async fn record_again(
        &self,
        folder: &Path,
        again: Again,
        cancel: &CancellationToken,
    ) -> Result<(DeviceTake, Value), String> {
        let (length, kept) = flow(folder, &again.flow, None)?;
        let asked = Asked {
            device: &again.device,
            project: folder,
            prepare: Prepare::default(),
            manner: Manner {
                shows_touches: again.shows_touches,
                name: Some(format!("{} reshoot", again.name.trim_end_matches(".mp4"))),
                ..Manner::default()
            },
        };
        let take = self.record(asked, &length, cancel).await?;
        let mut source = source_of(&again.device, Some(&kept));
        if again.shows_touches {
            source[TOUCHES] = true.into();
        }
        Ok((take, source))
    }
}
