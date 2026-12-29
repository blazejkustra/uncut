//! The user's own messages, word for word, with every message to an agent.

use uncut_compat::text::{trim, utf16_len};
use uncut_protocol::agent::{Turn, TurnKind};

use crate::js::head;

/// The prompt of a turn that an outside agent works in.
pub const EXTERNAL_PROMPT: &str = "An outside agent is working over MCP";

const LONGEST: usize = 1000;
/// Of all together. The newest are kept.
const LONGEST_ALL: usize = 5000;

pub fn block<'a>(turns: impl Iterator<Item = &'a Turn>) -> String {
    let is_direction =
        |turn: &&Turn| turn.kind != Some(TurnKind::Compact) && turn.prompt != EXTERNAL_PROMPT;
    let lines: Vec<_> = turns
        .filter(is_direction)
        .enumerate()
        .map(|(index, turn)| {
            let text = trim(&turn.prompt);
            let text = match utf16_len(text) > LONGEST {
                true => head(text, LONGEST) + "…",
                false => text.to_string(),
            };
            let day = turn.started_at.get(..10).unwrap_or(&turn.started_at);
            format!("Turn {}, {day}: {text}", index + 1)
        })
        .collect();
    let mut length = 0;
    let fits = |line: &&String| {
        let is_short = length + utf16_len(line) <= LONGEST_ALL;
        length += utf16_len(line) + 1;
        is_short
    };
    let kept = lines.iter().rev().take_while(fits).count();
    if kept == 0 {
        return String::new();
    }
    let older = match lines.len() - kept {
        0 => String::new(),
        older => format!(" ({older} older ones left out)"),
    };
    let lines = lines[lines.len() - kept..].join("\n");
    format!(
        "<directions>\nThe user's messages in this project, word for word, newest last{older}. Each direction in them holds until a later message changes it; your brief, storyboard and summaries never replace them.\n{lines}\n</directions>"
    )
}
