//! `project_open`: an outside agent begins with a folder of footage or a project.

use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value, json};
use uncut_agent::OutsideAnswer;
use uncut_agent::tools::ToolPart;
use uncut_protocol::{Client, NewProject, ProjectCreate, call};

use crate::service::{Core, LocalClient};

pub(super) const TOOL: &str = "project_open";

pub(super) fn described() -> Value {
    json!({
        "name": TOOL,
        "description": "Open something in Uncut when no project is open. Pass path: a .uncut project opens as it is; a footage folder becomes a new project named after it, in the user's Movies folder, with the folder's media files imported (not its subfolders; media_import adds those).",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["path"],
            "properties": {
                "path": { "type": "string", "minLength": 1, "description": "The absolute path (or ~/...) of a footage folder or a .uncut project." },
                "name": { "type": "string", "minLength": 1, "description": "The new project's name, for a footage folder. Defaults to the folder's name." },
            },
        },
    })
}

/// What `project_open` was asked to open. None when the message calls something else.
pub fn project_asked_for(message: &Value) -> Option<PathBuf> {
    let params = &message["params"];
    let is_open = message["method"] == "tools/call" && params["name"] == TOOL;
    is_open.then(|| path_in(&params["arguments"]["path"]))
}

/// "~" is the user's home folder.
fn path_in(value: &Value) -> PathBuf {
    let path = Path::new(value.as_str().unwrap_or_default().trim());
    match (path.strip_prefix("~"), env::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    }
}

/// A folder of footage becomes a new project in this service.
pub(super) async fn open(core: &Arc<Core>, arguments: &Map<String, Value>) -> OutsideAnswer {
    let folder = path_in(arguments.get("path").unwrap_or(&Value::Null));
    if !folder.is_absolute() {
        return OutsideAnswer::refused(
            "Pass path: the absolute path of a footage folder or a .uncut project.",
        );
    }
    if !folder.is_dir() {
        let shown = folder.display();
        return OutsideAnswer::refused(format!("{shown} isn't a folder on this Mac."));
    }
    if !core.shown.is_empty() {
        return OutsideAnswer::refused("This Uncut window has a project open already.");
    }
    let wanted = arguments.get("name").and_then(Value::as_str).map(str::trim);
    let name = wanted.filter(|name| !name.is_empty()).map(str::to_string);
    let name = name.unwrap_or_else(|| {
        let own = folder.file_name().unwrap_or_default();
        own.to_string_lossy().into_owned()
    });
    let made = match make(core, &name).await {
        Ok(made) => made,
        Err(why) => return OutsideAnswer::refused(why),
    };
    let mut import = Map::new();
    import.insert("path".to_string(), folder.display().to_string().into());
    let agents = &core.agents.agents;
    let importing = agents.call_from_outside("media_import", import, HashSet::new());
    let mut imported = importing.await;
    let opened = ToolPart::Text(format!("Project opened at {made}."));
    imported.answer.parts.insert(0, opened);
    imported
}

/// Where the project is.
async fn make(core: &Arc<Core>, name: &str) -> Result<String, String> {
    let home = env::home_dir().ok_or("There is no home folder for a new project.")?;
    let movies = home.join("Movies");
    let parent = if movies.is_dir() { movies } else { home };
    let new = NewProject {
        name: free_name(&parent, name),
        parent_dir: parent.display().to_string(),
        title: None,
        canvas: None,
        match_first_clip: None,
    };
    let client: Arc<dyn Client> = Arc::new(LocalClient::new(Arc::clone(core)));
    let made = call::<ProjectCreate>(&client, new).await;
    made.map(|project| project.dir)
        .map_err(|refusal| refusal.message)
}

/// "Harbour", else "Harbour 2".
fn free_name(parent: &Path, name: &str) -> String {
    let is_free = |name: &String| !parent.join(format!("{name}.uncut")).exists();
    let numbered = (2..).map(|number| format!("{name} {number}"));
    let mut names = std::iter::once(name.to_string()).chain(numbered);
    names.find(is_free).unwrap_or_else(|| name.to_string())
}
