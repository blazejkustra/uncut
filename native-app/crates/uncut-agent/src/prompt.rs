//! What an agent is told once, at the start of its conversation.

use crate::claude_skills::{self, ClaudeSkill};
use crate::hosts::InstalledSkill;

const CLAUDE: &str = include_str!("../assets/system-prompt.txt");
const CODEX: &str = include_str!("../assets/codex-system-prompt.txt");

const NEW_SKILL: &str = "When the user asks you to make a skill, save it as .claude/skills/<name>/SKILL.md in the project folder (a card asks them first) and end by saying: its path; that they call it with /<name> in the composer; that it works in this project only, and Uncut asks once before loading it; and that to use it everywhere they move that folder to ~/.claude/skills/ themselves, since you can't write there.";

pub fn of_claude(skills: &[InstalledSkill], claude_skills: &[ClaudeSkill]) -> String {
    format!(
        "{CLAUDE}{}{}",
        installed(skills),
        claude_skills::prompt(claude_skills)
    )
}

pub fn of_codex(skills: &[InstalledSkill]) -> String {
    format!("{CODEX}{}", installed(skills))
}

/// The skills that plugins bring, by name: their instructions are read when one fits.
fn installed(skills: &[InstalledSkill]) -> String {
    let lines: Vec<_> = skills
        .iter()
        .map(|skill| format!("- {}: {}\n", skill.name, skill.description))
        .collect();
    if lines.is_empty() {
        return format!("\n\n{NEW_SKILL}");
    }
    format!(
        "\n\nSkills (installed in Uncut; skill_read {{\"name\": …}} gives one's instructions; the user calls one with /name):\n{}{NEW_SKILL}",
        lines.concat()
    )
}

#[cfg(test)]
mod tests {
    use uncut_compat::text::utf16_len;

    use super::*;

    #[test]
    fn the_core_prompt_stays_short_and_names_every_topic() {
        for prompt in [CLAUDE, CODEX] {
            assert!(utf16_len(prompt) < 8000, "{}", utf16_len(prompt));
            for needed in [
                "edits (every timeline_edit op's fields",
                "production, text, picture, sound, components, graphics, footage",
                "Never invent facts",
                "never draw a placeholder screen",
                "words ÷ 3 s (2 s minimum",
                "never ·, • or * between words",
                "export_video saves the file when asked for an export, never unasked",
                "run project_check and fix each warning",
                "never /tmp or media/",
                "Never ask for a key in chat",
                "never search the disk",
                "Ask once about one that looks like a mistake, then leave it",
                "<directions> (the user's earlier messages word for word",
            ] {
                assert!(prompt.contains(needed), "{needed}");
            }
            assert!(!prompt.contains('—') && !prompt.contains("html"));
        }
        assert!(CLAUDE.contains("never graphic_write"));
    }
}
