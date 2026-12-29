use std::path::PathBuf;

use clap::Parser;

use crate::Asks;

const GUIDE: &str = "\
Claude Code:  claude mcp add uncut -- uncut mcp --project ~/Movies/Film.uncut
Codex:        codex mcp add uncut -- uncut mcp --project ~/Movies/Film.uncut

A project that is open in Uncut is worked on there: turn on the switch in Settings, Agent, Outside agents.";

/// Gives Uncut's tools to an agent like Claude Code or Codex, without Uncut's window.
#[derive(Debug, Parser)]
#[command(name = "uncut mcp", bin_name = "uncut mcp", version, after_help = GUIDE)]
pub(super) struct Arguments {
    /// The project to work on. Without it the agent works on the one that is open in Uncut, or chooses one with project_open
    #[arg(long)]
    pub project: Option<PathBuf>,
    #[arg(
        long,
        value_name = "KIND",
        value_delimiter = ',',
        value_parser = kind,
        help = help_of_allow()
    )]
    pub allow: Vec<Asks>,
    /// Where Uncut keeps its settings, when that isn't the usual folder
    #[arg(long, env = "UNCUT_DATA_DIR", hide_env_values = true)]
    pub data_dir: Option<PathBuf>,
}

fn kind(flag: &str) -> Result<Asks, String> {
    Asks::of_flag(flag.trim()).ok_or_else(|| {
        let known: Vec<_> = Asks::allowable().map(|(_, name, _)| name).collect();
        format!("the kinds are {}", known.join(", "))
    })
}

fn help_of_allow() -> String {
    let kinds = Asks::allowable().map(|(_, name, what)| format!("\n  {name}: {what}"));
    format!(
        "Does what Uncut would ask the user about in its window. Refused without it. Can be given again, or with commas:{}",
        kinds.collect::<String>()
    )
}
