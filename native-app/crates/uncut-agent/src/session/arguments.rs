//! The command line of Claude Code for a chat: its own tools within limits, Uncut's tools, and
//! none of the user's settings, hooks and servers.

use std::path::{Path, PathBuf};

use serde_json::Value;
use uncut_compat::json::stringify;

use crate::permissions::{Access, NEVER_ALLOWED, NOT_IN_LOOK};

const OWN_TOOLS: &str = "Bash,Read,Write,Edit,WebFetch,WebSearch,Skill";

/// Rules, or the file they are in when they hold commands that sign in.
pub enum Rules {
    Inline(Value),
    File(PathBuf),
}

pub struct Arguments<'a> {
    pub tools_file: &'a Path,
    pub rules: Rules,
    pub system_prompt: &'a str,
    pub access: Access,
    pub folders: &'a [String],
    pub plugins: &'a [PathBuf],
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// "summarized" for example.
    pub thinking: Option<&'a str>,
    /// Takes this system prompt when a conversation goes on, instead of the one it began with.
    pub has_fresh_prompt: bool,
    pub resumes: Option<&'a str>,
}

impl Arguments<'_> {
    pub fn list(&self) -> Vec<String> {
        let rules = match &self.rules {
            Rules::Inline(rules) => stringify(rules),
            Rules::File(file) => file.display().to_string(),
        };
        let mut list = Vec::new();
        list.extend(["-p", "--input-format", "stream-json"].map(str::to_string));
        list.extend(["--output-format", "stream-json", "--verbose"].map(str::to_string));
        list.extend(["--include-partial-messages", "--tools", OWN_TOOLS].map(str::to_string));
        list.push("--strict-mcp-config".to_string());
        let mut add = |name: &str, value: &str| {
            list.extend([name.to_string(), value.to_string()]);
        };
        add("--mcp-config", &self.tools_file.display().to_string());
        add("--setting-sources", "");
        add("--allowedTools", "mcp__uncut");
        add("--permission-mode", self.access.mode());
        add("--permission-prompt-tool", "stdio");
        add("--settings", &rules);
        add("--append-system-prompt", self.system_prompt);
        if self.has_fresh_prompt {
            add("--system-prompt-snapshot", "off");
        }
        let in_look = NOT_IN_LOOK.iter().filter(|_| self.access == Access::Look);
        let refused: Vec<&str> = std::iter::once(NEVER_ALLOWED)
            .chain(in_look.copied())
            .collect();
        add("--disallowedTools", &refused.join(","));
        for folder in self.folders {
            add("--add-dir", folder);
        }
        for plugin in self.plugins {
            add("--plugin-dir", &plugin.display().to_string());
        }
        if let Some(model) = self.model {
            add("--model", model);
        }
        if let Some(effort) = self.effort {
            add("--effort", effort);
        }
        if let Some(display) = self.thinking {
            add("--thinking", "adaptive");
            add("--thinking-display", display);
        }
        if let Some(conversation) = self.resumes {
            add("--resume", conversation);
        }
        list
    }
}
