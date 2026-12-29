//! `media_download`: a file from the web into the project.

use serde_json::{Value, json};

use super::arguments::words;
use super::import::{NOT_HERE, bring};
use super::{Call, ToolAnswer, ToolPart};
use crate::hosts::{DownloadAsked, Downloaded};
use crate::js::head;
use crate::permissions::paths::shown;

const LONGEST_NAME: usize = 80;

pub async fn download(call: Call) -> ToolAnswer {
    let Some(url) = words(&call.arguments, "url") else {
        return ToolAnswer::refused("Pass url: the file's https address.");
    };
    let name = words(&call.arguments, "name").map(|name| head(name, LONGEST_NAME));
    let Some(desk) = &call.caller.hosts().media else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let left = match call.caller.take_download().await {
        Ok(left) => left,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let got = desk.download(DownloadAsked {
        url: url.to_string(),
        folder: call.view.folder.clone(),
        name: name.clone(),
        most_bytes: left,
        work: call.caller.work().clone(),
    });
    let got = match got.await {
        Ok(got) => got,
        Err(refusal) => {
            return ToolAnswer::refused(format!("Not downloaded: {}", refusal.message));
        }
    };
    call.caller.add_downloaded(got.bytes).await;
    let folder = call.view.folder.to_string_lossy();
    let file = shown(&got.path.to_string_lossy(), &folder, &call.caller.home());
    if let Some(family) = &got.family {
        return ToolAnswer::value(&font(family, &got, &file));
    }
    let path = got.path.to_string_lossy().into_owned();
    let source = json!({ "url": got.url, "bytes": got.bytes, "type": got.kind, "file": file });
    match bring(&call, vec![path.into()], name).await {
        Ok(mut answer) => {
            answer["source"] = source;
            ToolAnswer::value(&answer)
        }
        Err(problem) => {
            let mut answer = ToolAnswer::refused(problem);
            let downloaded = json!({ "downloaded": source });
            let downloaded = uncut_compat::json::stringify(&downloaded);
            answer.parts.push(ToolPart::Text(downloaded));
            answer
        }
    }
}

fn font(family: &str, got: &Downloaded, file: &str) -> Value {
    json!({
        "font": { "family": family, "file": file, "url": got.url, "bytes": got.bytes },
        "note": format!("Saved in the project's fonts folder: \"{family}\" now works by name in graphics and text styles, in the preview and the export. Use only a font whose licence allows it (an OFL font such as Geist, Archivo or Inter is fine; say which in your reply). The family is the one the file itself names."),
    })
}
