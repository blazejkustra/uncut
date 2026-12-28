//! `export_video`: the export of the dialog, started by the agent.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::{round, to_fixed};
use uncut_compat::text::trim;
use uncut_model::Project;
use uncut_protocol::agent::{ExportSpans, PermissionAsk};
use uncut_protocol::{
    Export, ExportCodec, ExportJob, ExportLoudness, ExportPhase, ExportQuality, ExportRange,
    ExportVideo,
};

use super::arguments::{check_flag, given, is_on, text};
use super::export_place::{Ground, file_name, folder, free_path, is_named_in, wants_export};
use super::timeline_range::{self, TimelineRange};
use super::{Arguments, Call, ToolAnswer};
use crate::hosts::ExportDesk;
use crate::permissions::Access;
use crate::posix;
use crate::team::{Asks, EXPORTS, EXPORTS_OF_A_PART, Patience, ToolCaller, Verdict};

const USUAL_LUFS: f64 = -14.0;
const LOOK_EVERY: Duration = Duration::from_millis(250);
const WENT_AWAY: &str = "The export job went away.";
const LOUDNESS: [&str; 5] = ["normal", "quiet", "broadcast", "target", "off"];
const CODECS: [&str; 5] = ["h264", "hevc", "prores422", "prores422hq", "prores4444"];

/// What the video is, as it was asked for.
#[derive(Debug)]
struct Wanted {
    quality: ExportQuality,
    loudness: ExportLoudness,
    target_lufs: f64,
    codec: ExportCodec,
    is_transparent: bool,
    motion_blur: Option<bool>,
    fps: Option<f64>,
    short_side: Option<f64>,
    part: Option<TimelineRange>,
}

pub async fn export(call: Call) -> ToolAnswer {
    let Some(desk) = call.caller.hosts().exports.clone() else {
        return ToolAnswer::refused("Nothing here can export.");
    };
    let project = &call.view.project;
    let wanted = match wanted(project, &call.arguments, call.caller.ranges()) {
        Ok(wanted) => wanted,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let jobs = desk.jobs();
    if let Some(job) = jobs.iter().find(|job| is_active(job)) {
        return refusal(running_in_words(job, call.caller.is_outside()));
    }
    let part = TimelineRange::key_of(wanted.part.as_ref());
    let (of_part, all) = call.caller.exports_of(part.clone()).await;
    if of_part >= EXPORTS_OF_A_PART {
        return refusal(format!(
            "This turn already exported {EXPORTS_OF_A_PART} videos of this part of the timeline; no more of it in this turn. Tell the user where they are."
        ));
    }
    if all >= EXPORTS {
        return refusal(format!(
            "This turn already exported {EXPORTS} videos; no more in this turn. Tell the user where they are."
        ));
    }
    let (home, project_folder) = (
        call.caller.home(),
        call.view.folder.to_string_lossy().into_owned(),
    );
    let asked = text(&call.arguments, "folder");
    let ground = Ground {
        project: &project_folder,
        data_folder: &call.caller.data_folder().to_string_lossy(),
        home: &home,
    };
    let place = |asked, usual: &str| folder(asked, usual, &ground);
    let folder = match place(asked, &usual_folder(&*desk, &jobs)) {
        Ok(folder) => folder,
        Err(problem) => return refusal(problem),
    };
    let app_folder = place(None, &desk.usual_folder().to_string_lossy());
    let named = text(&call.arguments, "name").map(|name| posix::basename(trim(name)));
    let of_marker = || wanted.part.as_ref()?.marker.as_deref();
    let name = named.or_else(of_marker).unwrap_or(&project.name);
    let file = file_name(name, ending_of(wanted.codec));
    let in_use = jobs.iter().filter(|job| is_active(job));
    let in_use: Vec<_> = in_use.map(|job| job.output.clone()).collect();
    let Some(output) = free_path(&folder, &file, &in_use) else {
        return refusal(format!("{folder} already has too many files named {file}."));
    };
    let is_auto = call.caller.access() == Access::Auto;
    let (said, answers) = (call.caller.said().await, call.caller.answers().await);
    let is_named = || {
        let mut said = said.iter().chain(&answers);
        said.any(|message| is_named_in(message, &folder, &project_folder, &home))
    };
    let is_usual =
        || app_folder.as_ref() == Ok(&folder) && said.last().is_some_and(|now| wants_export(now));
    let is_free = is_auto && (is_named() || is_usual());
    if !is_free && let Some(refusal) = ask(&call, &output, is_auto).await {
        return ToolAnswer::refused(refusal);
    }
    let is_renamed = output != posix::join(&folder, &file);
    let running = Running {
        caller: call.caller.clone(),
        opening: call.view.opening,
        desk,
        output,
        taken: is_renamed.then_some(file),
    };
    let asked = wanted.export(&running.output);
    let done = running.finish(asked, part);
    let closing = || refusal("Uncut is closing.".to_string());
    call.caller.to_the_end(done).await.unwrap_or_else(closing)
}

/// `export_status`: how the newest export of an agent goes. Cancels one that an outside agent began.
pub async fn status(call: Call) -> ToolAnswer {
    let caller = &call.caller;
    let Some(desk) = caller.hosts().exports.clone() else {
        return ToolAnswer::refused("Nothing here can export.");
    };
    let until = Instant::now() + caller.export_wait();
    let mut jobs = desk.jobs().into_iter();
    let Some(newest) = jobs.rfind(|job| job.agent == Some(true)) else {
        return ToolAnswer::refused("No export was started since Uncut runs here.");
    };
    if let Err(problem) = check_flag(&call.arguments, "cancel") {
        return ToolAnswer::refused(problem);
    }
    if is_on(&call.arguments, "cancel") {
        if !caller.began_export(&newest.id).await {
            return refusal("Another agent began this export, so it isn't yours to cancel.".into());
        }
        desk.cancel(&newest.id);
    }
    loop {
        let jobs = desk.jobs();
        let Some(job) = jobs.iter().find(|job| job.id == newest.id) else {
            return ToolAnswer::refused_with(&json!({ "failed": WENT_AWAY }));
        };
        if job.phase == ExportPhase::Cancelled {
            return ToolAnswer::value(&json!({
                "cancelled": job.output,
                "note": "This export was cancelled, and no video was saved.",
            }));
        }
        if !is_active(job) {
            return over(job, None);
        }
        if caller.work().is_cancelled() {
            return ToolAnswer::refused("The turn was stopped.");
        }
        if Instant::now() > until {
            return still_running(job, true);
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// An export that a call waits for.
struct Running {
    caller: ToolCaller,
    opening: u64,
    desk: Arc<dyn ExportDesk>,
    output: String,
    /// The name it was meant to have, when another file has it.
    taken: Option<String>,
}

impl Running {
    /// A stopped turn takes its export along.
    async fn finish(self, asked: Export, part: String) -> ToolAnswer {
        let id = match self.desk.start(self.opening, asked).await {
            Ok(id) => id,
            Err(refusal) => {
                return ToolAnswer::refused_with(&json!({ "failed": refusal.message }));
            }
        };
        self.caller.count_export(part).await;
        self.caller.note_export(id.clone()).await;
        let until = Instant::now() + self.caller.export_wait();
        loop {
            let jobs = self.desk.jobs();
            let Some(job) = jobs.iter().find(|job| job.id == id) else {
                return ToolAnswer::refused_with(&json!({ "failed": WENT_AWAY }));
            };
            if !is_active(job) {
                return over(job, self.taken.as_deref());
            }
            if self.caller.work().is_cancelled() {
                self.desk.cancel(&id);
                return ToolAnswer::refused("The turn was stopped, so the export was cancelled.");
            }
            if Instant::now() > until {
                return still_running(job, self.caller.is_outside());
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }
}

fn still_running(job: &ExportJob, is_outside: bool) -> ToolAnswer {
    let note = match is_outside {
        true => "Still exporting. Call export_status until it says that the video is saved.",
        false => {
            "Still exporting; it goes on in the editor (the Export button shows its progress). Tell the user where it will be saved."
        }
    };
    ToolAnswer::value(&json!({
        "state": job.phase,
        "output": job.output,
        "progress": number(round(job.progress * 100.0)),
        "note": note,
    }))
}

fn refusal(why: String) -> ToolAnswer {
    ToolAnswer::refused_with(&json!({ "refused": why }))
}

fn is_active(job: &ExportJob) -> bool {
    use ExportPhase::{Preparing, Queued, Rendering};
    matches!(job.phase, Queued | Preparing | Rendering)
}

fn running_in_words(job: &ExportJob, is_outside: bool) -> String {
    let how_far = match job.phase {
        ExportPhase::Rendering => format!("{}%", round(job.progress * 100.0)),
        phase => word_of(&phase),
    };
    let next = match is_outside {
        true => "Wait for it with export_status",
        false => "Tell the user",
    };
    format!(
        "An export is already running ({}, {how_far}): one at a time. {next}, and export once it's done.",
        posix::basename(&job.output)
    )
}

fn word_of(phase: &ExportPhase) -> String {
    let word = serde_json::to_value(phase).unwrap_or_default();
    word.as_str().unwrap_or_default().to_string()
}

/// Where the last export went, else where projects go.
fn usual_folder(desk: &dyn ExportDesk, jobs: &[ExportJob]) -> String {
    let mut good = jobs.iter().rev();
    let last = good.find(|job| job.phase == ExportPhase::Done || is_active(job));
    let last = last.map(|job| posix::dirname(&job.output));
    let last = last.filter(|folder| Path::new(folder).exists());
    let usual = || desk.usual_folder().to_string_lossy().into_owned();
    last.map_or_else(usual, str::to_string)
}

/// None when the user lets it.
async fn ask(call: &Call, output: &str, is_auto: bool) -> Option<String> {
    let why = match is_auto {
        true => "You didn't name this folder in this chat, so Uncut asks before writing there.",
        false => "This chat asks before writing files.",
    };
    let permission = PermissionAsk {
        tool: "export".to_string(),
        target: output.to_string(),
        why: Some(why.to_string()),
        always: false,
    };
    let fill = |card: &mut uncut_protocol::agent::Approval| card.permission = Some(permission);
    let what = "Export the video";
    let asked = call
        .caller
        .ask(Asks::Export, what, Patience::Permission, fill);
    let answer = match asked.await {
        Ok(answer) => answer,
        Err(why) => return Some(why),
    };
    let said = match answer.verdict {
        Verdict::Allowed => return None,
        Verdict::Stopped => return Some("The turn was stopped.".to_string()),
        Verdict::TimedOut => "didn't answer",
        Verdict::Refused => "said no",
    };
    Some(format!(
        "Not exported: the user {said}. Don't try again in this turn; they can export from the Export dialog (⌘E)."
    ))
}

fn over(job: &ExportJob, taken: Option<&str>) -> ToolAnswer {
    match job.phase {
        ExportPhase::Cancelled => {
            return ToolAnswer::refused("Not exported: the user cancelled the export.");
        }
        ExportPhase::Failed => {
            let why = job.error.as_deref().unwrap_or("The export didn't finish.");
            return ToolAnswer::refused_with(&json!({ "failed": why }));
        }
        _ => {}
    }
    let rounded = |value: f64, digits| to_fixed(value, digits).parse().unwrap_or(value);
    let mut answer = json!({
        "saved": job.output,
        "seconds": number(rounded(job.seconds, 2)),
    });
    if let Ok(file) = std::fs::metadata(&job.output) {
        answer["size"] = megabytes(file.len()).into();
    }
    let fps = rounded(job.fps, 3);
    answer["picture"] = format!("{}×{} at {fps} fps", job.width, job.height).into();
    answer["preset"] = json!(job.quality);
    if let Some(seconds) = job.elapsed_seconds {
        answer["tookSeconds"] = number(seconds);
    }
    if let Some(warnings) = job
        .warnings
        .as_ref()
        .filter(|warnings| !warnings.is_empty())
    {
        answer["warnings"] = warnings.clone().into();
    }
    if let Some(file) = taken {
        let saved = posix::basename(&job.output);
        answer["note"] = format!("{file} was already there, so it's saved as {saved}.").into();
    }
    ToolAnswer::value(&answer)
}

fn megabytes(bytes: u64) -> String {
    let digits = if bytes < 10_000_000 { 1 } else { 0 };
    format!("{} MB", to_fixed(bytes as f64 / 1e6, digits))
}

fn ending_of(codec: ExportCodec) -> &'static str {
    match codec {
        ExportCodec::H264 | ExportCodec::Hevc => "mp4",
        ExportCodec::Prores422 | ExportCodec::Prores422hq | ExportCodec::Prores4444 => "mov",
    }
}

fn choice<T: DeserializeOwned>(arguments: &Arguments, name: &str) -> Option<Option<T>> {
    match arguments.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(value) => serde_json::from_value(value.clone()).ok().map(Some),
    }
}

fn wanted(project: &Project, arguments: &Arguments, spans: ExportSpans) -> Result<Wanted, String> {
    let quality = choice(arguments, "preset");
    let quality = quality.ok_or("preset must be \"draft\", \"standard\" or \"high\".")?;
    let loudness = choice(arguments, "loudness");
    let loudness =
        loudness.ok_or_else(|| format!("loudness must be one of {}.", LOUDNESS.join(", ")))?;
    let codec = choice(arguments, "codec");
    let codec = codec.ok_or_else(|| format!("codec must be one of {}.", CODECS.join(", ")))?;
    let codec = codec.unwrap_or(ExportCodec::H264);
    check_flag(arguments, "transparent")?;
    let is_transparent = is_on(arguments, "transparent");
    if is_transparent && codec != ExportCodec::Prores4444 {
        return Err("transparent needs codec \"prores4444\".".into());
    }
    check_flag(arguments, "motionBlur")?;
    let size = |name: &str| match arguments.get(name) {
        None => Ok(None),
        Some(value) => {
            let value = value.as_f64().map(Some);
            value.ok_or_else(|| format!("{name} must be a number."))
        }
    };
    let (fps, short_side) = (size("fps")?, size("shortSide")?);
    let is_name = |name: &Value| name.as_str().is_some_and(|name| !trim(name).is_empty());
    if given(arguments, "name").is_some_and(|name| !is_name(name)) {
        return Err("name must be a file name.".into());
    }
    if given(arguments, "folder").is_some_and(|folder| !folder.is_string()) {
        return Err("folder must be a folder name or path.".into());
    }
    let master = project.master.as_ref();
    let loudness_set = master.and_then(|master| master.loudness.as_ref());
    let target_lufs = loudness_set.map_or(USUAL_LUFS, |set| set.target_lufs);
    Ok(Wanted {
        quality: quality.unwrap_or(ExportQuality::Standard),
        loudness: loudness.unwrap_or_else(|| loudness_of(target_lufs)),
        target_lufs,
        codec,
        is_transparent,
        motion_blur: arguments.get("motionBlur").and_then(Value::as_bool),
        fps,
        short_side,
        part: part(project, arguments, spans)?,
    })
}

fn loudness_of(lufs: f64) -> ExportLoudness {
    match lufs {
        -14.0 => ExportLoudness::Normal,
        -16.0 => ExportLoudness::Quiet,
        -23.0 => ExportLoudness::Broadcast,
        _ => ExportLoudness::Target,
    }
}

/// The marks and the selection count as they were when the message was sent.
fn part(
    project: &Project,
    arguments: &Arguments,
    spans: ExportSpans,
) -> Result<Option<TimelineRange>, String> {
    let kind = match arguments.get("range") {
        None | Some(Value::Null) => "all",
        Some(kind) => kind.as_str().unwrap_or_default(),
    };
    if !["all", "marks", "selection"].contains(&kind) {
        return Err("range must be \"all\", \"marks\" or \"selection\".".into());
    }
    let named = timeline_range::asked(project, arguments)?;
    if kind == "all" {
        return Ok(named);
    }
    if named.is_some() {
        return Err(format!(
            "Pass range \"{kind}\" or a marker or frames, not both."
        ));
    }
    let (span, missing) = match kind {
        "marks" => (
            spans.marks,
            "No In/Out marks were set when the user sent this message. Export the whole timeline, or ask them to set In and Out (I, O) first.",
        ),
        _ => (
            spans.selection,
            "Nothing was selected on the timeline when the user sent this message. Export the whole timeline, or ask them to select the clips first.",
        ),
    };
    let span = span.ok_or(missing)?;
    let range = TimelineRange {
        from: round(span.from),
        to: round(span.to),
        marker: None,
    };
    if range.to <= range.from {
        return Err("That range is empty.".into());
    }
    Ok(Some(range))
}

impl Wanted {
    fn export(&self, output: &str) -> Export {
        let video = ExportVideo {
            codec: (self.codec != ExportCodec::H264).then_some(self.codec),
            alpha: self.is_transparent.then_some(true),
            fps: self.fps,
            short_side: self.short_side,
            ..ExportVideo::default()
        };
        let is_own_target = self.loudness == ExportLoudness::Target;
        Export {
            output: output.to_string(),
            quality: self.quality,
            loudness: self.loudness,
            target_lufs: is_own_target.then_some(self.target_lufs),
            overwrite: None,
            subtitles: None,
            burn_captions: None,
            caption_languages: None,
            range: self.part.as_ref().map(|part| ExportRange {
                from: part.from,
                to: part.to,
            }),
            video: (video != ExportVideo::default()).then_some(video),
            motion_blur: self.motion_blur,
            review: None,
        }
    }
}
