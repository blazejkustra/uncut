//! What each agent of a project is for, and what it is told about the others.

use uncut_protocol::agent::AgentFocus;

pub fn name(focus: AgentFocus) -> &'static str {
    match focus {
        AgentFocus::General => "Editor",
        AgentFocus::Cuts => "Cuts",
        AgentFocus::Graphics => "Graphics",
        AgentFocus::Look => "Look",
        AgentFocus::Sound => "Sound",
        AgentFocus::Captions => "Captions",
    }
}

fn words(focus: AgentFocus) -> &'static str {
    match focus {
        AgentFocus::General => "anything in the edit",
        AgentFocus::Cuts => "the main track: cuts, the transcript, pacing and order",
        AgentFocus::Graphics => {
            "text, titles, graphics and components on overlay tracks, and the graphics/*.js files"
        }
        AgentFocus::Look => "effects, colour, transforms, keys and transitions",
        AgentFocus::Sound => "audio tracks, music, the mixer, volume and fades",
        AgentFocus::Captions => "captions and subtitles",
    }
}

#[derive(Clone, Debug)]
pub struct Teammate {
    pub name: String,
    pub focus: AgentFocus,
    pub is_working: bool,
}

/// The `<agents>` block of a message. Empty for the only agent of a project without a focus.
pub fn team_block(me: &Teammate, others: &[Teammate]) -> String {
    if others.is_empty() && me.focus == AgentFocus::General {
        return String::new();
    }
    let mut lines = vec![format!(
        "You are {}, one of the agents editing this project. Your focus: {}.",
        me.name,
        words(me.focus)
    )];
    if me.focus != AgentFocus::General {
        lines.push("Stay in your focus; outside it make small fixes only, and leave the rest to the agent whose focus it is (or tell the user).".into());
    }
    if !others.is_empty() {
        lines.push(
            "The other agents edit the same project at the same time, each in its own chat:".into(),
        );
        lines.extend(others.iter().map(|other| {
            let working = if other.is_working {
                " (working now)"
            } else {
                ""
            };
            format!("- {}: {}{working}", other.name, words(other.focus))
        }));
        lines.push("Their edits reach you in your notes and edit results, named (\"by Graphics: ...\"): build on them, don't redo or revert them; if you disagree, tell the user. An edit of an item another agent changed after your baseRevision is refused: read the project again and keep their change.".into());
        lines.push("Two agents inserting clips by position on Main shift each other's clips without a conflict: read the project right before an insert on Main and check where it landed.".into());
    }
    format!("<agents>\n{}\n</agents>", lines.join("\n"))
}
