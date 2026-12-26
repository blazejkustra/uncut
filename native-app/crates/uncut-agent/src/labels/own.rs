//! The tools that Claude Code and Codex bring themselves.

use url::Url;

use super::{Around, Input, clip};
use crate::permissions::{self, shell};

pub(super) fn label(tool: &str, input: Input<'_>, around: Around<'_>) -> Option<String> {
    let shown = |path| permissions::shown(path, around.project, around.home);
    let path = |name: &str| input.words(name).map(shown);
    let of_path = |name: &str, verb: &str, without: &str| match path(name) {
        Some(path) => format!("{verb} {path}"),
        None => without.to_string(),
    };
    Some(match tool {
        "WebSearch" => match input.words("query") {
            Some(query) => format!("Searched the web for \"{}\"", clip(query, 80)),
            None => "Searched the web".into(),
        },
        "WebFetch" => match input.words("url") {
            Some(address) => format!("Read {}", shown_address(address)),
            None => "Read a web page".into(),
        },
        "Bash" => command(input),
        "BashOutput" => "Checked a command's output".into(),
        "KillShell" | "KillBash" => "Stopped a command".into(),
        "Read" => of_path("file_path", "Read", "Read a file"),
        "NotebookRead" => of_path("notebook_path", "Read", "Read a notebook"),
        "Write" => of_path("file_path", "Wrote", "Wrote a file"),
        "Edit" | "MultiEdit" => of_path("file_path", "Edited", "Edited a file"),
        "NotebookEdit" => of_path("notebook_path", "Edited", "Edited a notebook"),
        "Glob" | "Grep" => {
            let place = path("path")
                .map(|path| format!(" in {path}"))
                .unwrap_or_default();
            let pattern = input.words("pattern").map(|pattern| clip(pattern, 60));
            match (tool, pattern) {
                ("Glob", Some(pattern)) => format!("Looked for files matching {pattern}{place}"),
                ("Glob", None) => "Looked for files".into(),
                (_, Some(pattern)) => format!("Searched the files for \"{pattern}\"{place}"),
                (_, None) => "Searched the files".into(),
            }
        }
        "LS" => of_path("path", "Listed", "Listed a folder"),
        "Task" | "Agent" => match input.words("description") {
            Some(task) => format!("Started a subagent \"{}\"", clip(task, 80)),
            None => "Started a subagent".into(),
        },
        "Skill" => match input.words("skill").or_else(|| input.words("command")) {
            Some(skill) => format!("Used the skill {}", clip(skill, 60)),
            None => "Used a skill".into(),
        },
        "TodoWrite" => "Updated the to-do list".into(),
        "media_download" => match input.words("url") {
            Some(address) => {
                let name = input
                    .words("name")
                    .map(|name| format!("{} from ", clip(name, 50)));
                let name = name.unwrap_or_default();
                format!("Downloaded {name}{}", shown_address(address))
            }
            None => "Downloaded a file".into(),
        },
        _ => return None,
    })
}

fn command(input: Input<'_>) -> String {
    let Some(command) = input.words("command") else {
        return "Ran a command".into();
    };
    let parts = shell::segments(command);
    let first = parts.first().map_or(command, String::as_str);
    let line = first.split('\n').next().unwrap_or_default();
    let has_more = command.contains('\n') || parts.len() > 1;
    let more = if has_more { " and more" } else { "" };
    format!("Ran `{}`{more}", clip(line, 70))
}

/// The host and the path of an address, for people.
fn shown_address(address: &str) -> String {
    let Ok(url) = Url::parse(address) else {
        return clip(address, 70);
    };
    let host = url.host_str().unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    let path = url.path();
    let path = path.strip_suffix('/').unwrap_or(path);
    clip(&format!("{host}{path}"), 70)
}
