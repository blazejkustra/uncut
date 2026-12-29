//! The way from an agent's program to Uncut's tools. The program starts Uncut again as an MCP
//! server on stdin and stdout, which only passes lines on to a socket of the running app.

mod mcp;
mod pipe;
mod socket;

pub use pipe::run_as_mcp_bridge;
pub use socket::Socket;

/// The argument that makes Uncut a bridge.
pub const BRIDGE_ARGUMENT: &str = "mcp-bridge";
