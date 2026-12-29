//! The agents: Claude Code and Codex as child processes, their chats, what they may do, and the
//! tools of Uncut they call.

mod bridge;
mod chat;
pub mod claude_skills;
mod cleanup;
mod critic;
mod cursor;
pub mod environment;
mod focus;
pub mod hosts;
mod js;
mod labels;
mod limits;
mod message;
mod models;
mod notes;
pub mod permissions;
mod plan;
mod posix;
mod process;
mod prompt;
mod refusals;
mod roster;
mod session;
mod team;
pub mod tools;
mod usage;

pub use bridge::{BRIDGE_ARGUMENT, run_as_mcp_bridge};
pub use plan::{checks_of, sound_of};
pub use session::BridgeProgram;
pub use team::{
    Agents, Asks, ByFolder, CardAnswer, Cards, ClientEdits, Options, Patience, Publisher,
    ToolCaller, TurnRefusal, Verdict,
};
