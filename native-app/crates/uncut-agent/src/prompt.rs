//! What an agent is told once, at the start of its conversation.

use crate::claude_skills::{self, ClaudeSkill};
use crate::message::brand::Skill;

const CLAUDE: &str = include_str!("../assets/system-prompt.txt");
const CODEX: &str = include_str!("../assets/codex-system-prompt.txt");

const NEW_SKILL: &str = "When the user asks you to make a skill, save it as .claude/skills/<name>/SKILL.md in the project folder (a card asks them first) and end by saying: its path; that they call it with /<name> in the composer; that it works in this project only, and Uncut asks once before loading it; and that to use it everywhere they move that folder to ~/.claude/skills/ themselves, since you can't write there.";

pub fn of_claude(skills: &[Skill], claude_skills: &[ClaudeSkill]) -> String {
    format!(
        "{CLAUDE}{}{}",
        installed(skills),
        claude_skills::prompt(claude_skills)
    )
}

pub fn of_codex(skills: &[Skill]) -> String {
    format!("{CODEX}{}", installed(skills))
}

/// The skills that plugins bring, by name: their instructions are read when one fits.
fn installed(skills: &[Skill]) -> String {
    let skills = skills.iter().filter(|skill| skill.plugin.is_some());
    let lines: Vec<_> = skills
        .map(|skill| format!("- {}: {}\n", skill.id, skill.description))
        .collect();
    if lines.is_empty() {
        return format!("\n\n{NEW_SKILL}");
    }
    format!(
        "\n\nSkills (installed in Uncut; skill_read {{\"name\": …}} gives one's instructions; the user calls one with /name):\n{}{NEW_SKILL}",
        lines.concat()
    )
}
