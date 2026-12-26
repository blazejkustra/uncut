//! `uncut mcp-bridge`: between the agent's program and the app. It lives as long as both do.

use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::{env, process, thread};

use super::BRIDGE_ARGUMENT;
use crate::process::GroupId;
use crate::session::{SOCKET_VARIABLE, TOKEN_VARIABLE};

/// Runs as a bridge when the arguments say so. None: this is another run of Uncut.
pub fn run_as_mcp_bridge() -> Option<ExitCode> {
    if env::args().nth(1).as_deref() != Some(BRIDGE_ARGUMENT) {
        return None;
    }
    Some(match pass_on() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[uncut] the bridge to Uncut's tools: {error}");
            ExitCode::FAILURE
        }
    })
}

/// When the app goes away without a word, the agent's programs have nobody to work for, so they go
/// too.
fn pass_on() -> io::Result<()> {
    let set =
        |name: &str| env::var(name).map_err(|_| io::Error::other(format!("{name} isn't set")));
    let (socket, token) = (set(SOCKET_VARIABLE)?, set(TOKEN_VARIABLE)?);
    let mut to_app = UnixStream::connect(socket)?;
    writeln!(to_app, "{token}")?;
    let mut from_app = BufReader::new(to_app.try_clone()?);
    let mut group = String::new();
    from_app.read_line(&mut group)?;
    let group = group.trim().parse().ok().and_then(GroupId::of);
    let group = group.ok_or_else(|| io::Error::other("Uncut doesn't know this session"))?;
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut to_app);
        let _ = to_app.shutdown(Shutdown::Both);
        process::exit(0);
    });
    io::copy(&mut from_app, &mut io::stdout().lock())?;
    group.kill();
    Err(io::Error::other("Uncut is gone"))
}
