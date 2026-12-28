//! Uncut's own tools, which the agents call over MCP. A tool reads the project as it is at the
//! call and never waits for the interface.

mod analyses;
mod answer;
mod arguments;
mod ask;
mod boot;
mod brand;
mod brief;
mod captions;
mod check;
mod contact_sheet;
mod credits;
mod docs;
mod download;
mod edit;
mod export;
mod export_place;
mod footage;
mod format;
mod frames;
mod gate;
mod generate;
mod graphic;
mod graphic_file;
mod import;
mod import_plan;
mod legible;
mod library;
mod made;
mod measure;
mod modules;
mod outline;
mod own_steps;
mod peek;
mod people;
mod plan;
mod project;
mod reference;
mod review;
mod review_evidence;
mod review_motion;
mod scaled;
mod screen;
mod sheets;
mod show;
mod sights;
mod skills;
mod spoken;
mod stills;
mod storyboard;
mod subtitles;
mod text_cut;
mod timeline_file;
mod timeline_range;
mod translate;
mod voices;

use std::pin::Pin;
use std::sync::LazyLock;

use serde_json::{Map, Value};

pub use answer::{ToolAnswer, ToolPart};
pub use docs::graphics_guide;
pub(crate) use format::label_of as format_of;
pub(crate) use gate::{Gate, gate};
pub(crate) use made::{Edited, Editor, Making, Others};
pub use show::Shown;

use crate::hosts::ProjectView;
use crate::team::ToolCaller;

/// The arguments of a call.
pub type Arguments = Map<String, Value>;
pub type Answering = Pin<Box<dyn Future<Output = ToolAnswer> + Send>>;

/// One call by the agent of a running turn.
pub struct Call {
    pub arguments: Arguments,
    /// The project as it was when the call came.
    pub view: ProjectView,
    pub caller: ToolCaller,
}

/// A tool that works. The others of the list below aren't offered yet.
struct Tool {
    name: &'static str,
    run: fn(Call) -> Answering,
}

macro_rules! tool {
    ($name:literal, $run:path) => {
        Tool {
            name: $name,
            run: |call| Box::pin($run(call)),
        }
    };
}

const TOOLS: &[Tool] = &[
    tool!("project_read", project::read),
    tool!("timeline_edit", edit::edit),
    tool!("format_change", format::change),
    tool!("copy_remove", format::remove),
    tool!("modules_list", modules::list),
    tool!("shader_write", modules::write_shader),
    tool!("project_check", check::check),
    tool!("ui_show", show::show),
    tool!("ask_user", ask::ask),
    tool!("plan_read", plan::read),
    tool!("brief_write", brief::write),
    tool!("storyboard_propose", storyboard::propose),
    tool!("review_submit", review::submit),
    tool!("media_analyze", analyses::analyze),
    tool!("media_rank", analyses::rank),
    tool!("beat_grid", analyses::beat_grid),
    tool!("transcript_read", analyses::read_transcript),
    tool!("transcript_edit", text_cut::edit),
    tool!("captions_make", captions::make),
    tool!("captions_translate", translate::translate),
    tool!("media_import", import::import),
    tool!("media_download", download::download),
    tool!("media_search", footage::search),
    tool!("media_describe", footage::describe),
    tool!("library_search", library::search),
    tool!("library_add", library::add),
    tool!("project_peek", peek::peek),
    tool!("skill_read", skills::read),
    tool!("brand_read", brand::read),
    tool!("brand_write", brand::write),
    tool!("subtitles_export", subtitles::export),
    tool!("timeline_export", timeline_file::export),
    tool!("export_video", export::export),
    tool!("generate_media", generate::generate),
    tool!("voice_list", voices::list),
    tool!("voice_clone", voices::clone),
    tool!("render_frames", frames::render),
    tool!("contact_sheet", contact_sheet::draw),
    tool!("measure", measure::measure),
    tool!("reference_frames", reference::look),
    tool!("graphic_write", graphic::write),
    tool!("graphic_elements", graphic::elements),
    tool!("graphic_element_edit", graphic::edit_elements),
    tool!("screen_record", screen::record),
    tool!("argent_boot", boot::boot),
    tool!("docs_read", docs::read),
];

/// Tools for agents outside Uncut alone. Uncut's own have the undo buttons of their chat.
const OUTSIDE: &[Tool] = &[
    tool!("project_undo", own_steps::undo),
    tool!("project_redo", own_steps::redo),
];

static DESCRIBED_OUTSIDE: LazyLock<Vec<Value>> = LazyLock::new(|| {
    let described = serde_json::from_str(include_str!("../../assets/outside.json"));
    described.unwrap_or_else(|error| panic!("assets/outside.json: {error}"))
});

/// Every tool of Uncut as the agents are told of it: name, description and schema.
static DESCRIBED: LazyLock<Vec<Value>> = LazyLock::new(|| {
    let described = serde_json::from_str(include_str!("../../assets/tools.json"));
    described.unwrap_or_else(|error| panic!("assets/tools.json: {error}"))
});

/// The tools an agent may call, as `tools/list` answers.
pub fn listed() -> Vec<Value> {
    let is_ready = |tool: &&Value| TOOLS.iter().any(|ready| tool["name"] == ready.name);
    DESCRIBED.iter().filter(is_ready).cloned().collect()
}

/// Uncut's own tools that are of use only beside a tool of a plugin.
const BESIDE: [(&str, &str); 1] = [("argent_boot", "argent_record")];

/// Those of `listed` that make sense with these tools of plugins.
pub fn listed_beside(of_plugins: &[Value]) -> Vec<Value> {
    let is_there = |name: &str| of_plugins.iter().any(|tool| tool["name"] == name);
    let is_lost = |tool: &Value| {
        let mut beside = BESIDE.iter();
        beside.any(|(own, other)| tool["name"] == *own && !is_there(other))
    };
    listed().into_iter().filter(|tool| !is_lost(tool)).collect()
}

/// Describes them as they work without a window.
pub fn without_window(listed: &mut [Value]) {
    let recording = listed
        .iter_mut()
        .find(|tool| tool["name"] == "screen_record");
    if let Some(recording) = recording {
        recording["description"] = screen::WITHOUT_WINDOW.into();
    }
}

/// Those that an agent outside Uncut may call beside them.
pub fn listed_outside() -> Vec<Value> {
    DESCRIBED_OUTSIDE.clone()
}

/// Makes files outside the project, or leaves it as it is.
const NO_CHANGE: [&str; 4] = [
    "copy_remove",
    "export_video",
    "subtitles_export",
    "timeline_export",
];

fn has_project_field(name: &str) -> bool {
    let tool = DESCRIBED.iter().find(|tool| tool["name"] == name);
    tool.is_some_and(|tool| !tool["inputSchema"]["properties"]["project"].is_null())
}

/// `project` means any project there.
pub(crate) fn has_own_project(name: &str) -> bool {
    name == "project_peek" || !is_known(name)
}

/// Whether a call can be about a copy that the chat made.
pub(crate) fn takes_project(name: &str) -> bool {
    has_project_field(name) && !has_own_project(name)
}

/// Whether a tool only reads, looks, asks or plans.
pub fn only_looks(name: &str) -> bool {
    gate::LOOKING.contains(&name)
}

/// Whether a tool may cost the user money. That of a plugin may.
pub fn may_cost(name: &str) -> bool {
    let is_own = is_known(name) || OUTSIDE.iter().any(|tool| tool.name == name);
    matches!(name, "generate_media" | "voice_clone") || !is_own
}

/// Whether the call changes the project that it is about.
pub(crate) fn changes_project(name: &str, arguments: &Arguments) -> bool {
    let makes_copy = name == "format_change" && arguments.get("where") == Some(&"copy".into());
    let is_try = arguments.get("dryRun") == Some(&Value::Bool(true));
    !(gate::LOOKING.contains(&name) || NO_CHANGE.contains(&name) || makes_copy || is_try)
}

/// Whether Uncut has a tool with this name, ready or not.
pub fn is_known(name: &str) -> bool {
    DESCRIBED.iter().any(|tool| tool["name"] == name)
}

pub(crate) async fn run(name: &str, call: Call) -> ToolAnswer {
    let outside = OUTSIDE.iter().filter(|_| call.caller.is_outside());
    match TOOLS.iter().chain(outside).find(|tool| tool.name == name) {
        Some(tool) => (tool.run)(call).await,
        None if is_known(name) => {
            ToolAnswer::refused(format!("{name} isn't in this build of Uncut yet."))
        }
        None => modules::of_plugin(name, call)
            .await
            .unwrap_or_else(|| ToolAnswer::refused(format!("Unknown tool {name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ready_tool_is_described() {
        let listed = listed();
        assert_eq!(listed.len(), TOOLS.len());
        assert!(listed.iter().all(|tool| tool["inputSchema"].is_object()));
        let outside = listed_outside()
            .into_iter()
            .map(|tool| tool["name"].clone());
        assert!(outside.eq(OUTSIDE.iter().map(|tool| tool.name)));
        assert!(is_known("render_frames") && !is_known("Bash"));
    }
}
