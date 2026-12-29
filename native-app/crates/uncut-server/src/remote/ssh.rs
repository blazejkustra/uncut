//! What someone types to start a server on another Mac over SSH and to reach it. Uncut shows it and
//! never runs it.

const APP: &str = "/Applications/Uncut.app/Contents/MacOS/uncut";
const DATA: &str = r#""$HOME/Library/Application Support/Uncut Server""#;
const LEAST_PORT: u16 = 1024;
const PROBLEM: &str = "Use a host like you@studio.local, and ports from 1024 to 65535.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshCommands {
    pub start: String,
    pub tunnel: String,
    /// Where the server is on this Mac while the tunnel is open.
    pub address: String,
}

impl SshCommands {
    /// The server listens only on its own Mac, so nothing is open to the network.
    pub fn new(target: &str, there: u16, here: u16) -> Result<Self, String> {
        let target = target.trim();
        if !is_target(target) || there.min(here) < LEAST_PORT {
            return Err(PROBLEM.to_string());
        }
        let server = format!(r#""{APP}" server --port {there} --data-dir {DATA}"#);
        Ok(Self {
            start: format!("ssh {target} '{server}'"),
            tunnel: format!("ssh -N -L {here}:127.0.0.1:{there} {target}"),
            address: format!("http://127.0.0.1:{here}"),
        })
    }
}

/// A host with or without a user, or a name in the settings of ssh. Nothing a shell reads.
fn is_target(text: &str) -> bool {
    let (host, port) = text.split_once(':').unwrap_or((text, "22"));
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._@%+-".contains(&byte);
    let is_host = !host.is_empty() && !host.starts_with('-') && host.bytes().all(is_plain);
    is_host && port.parse::<u16>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_have_the_host_and_both_ports() {
        let commands = SshCommands::new(" me@studio.local ", 8790, 8791).unwrap();
        assert_eq!(
            commands.start,
            "ssh me@studio.local '\"/Applications/Uncut.app/Contents/MacOS/uncut\" server --port \
             8790 --data-dir \"$HOME/Library/Application Support/Uncut Server\"'"
        );
        let tunnel = "ssh -N -L 8791:127.0.0.1:8790 me@studio.local";
        assert_eq!(commands.tunnel, tunnel);
        assert_eq!(commands.address, "http://127.0.0.1:8791");
        for target in ["", "-oProxyCommand=x", "a b", "a;b", "a'b", "$(x)", "a:b"] {
            assert!(SshCommands::new(target, 8790, 8790).is_err(), "{target}");
        }
        assert!(SshCommands::new("studio", 80, 8790).is_err());
    }
}
