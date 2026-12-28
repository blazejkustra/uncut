//! The token of a headless server. It is made once, kept in a file that only its user can read,
//! and shown when the server starts, to be pasted into Uncut on another computer.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, UdpSocket};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::http::is_loopback;

pub(crate) const TOKEN_FILE: &str = "server-token";
const TOKEN_BYTES: usize = 32;
const TOKEN_LENGTHS: std::ops::RangeInclusive<usize> = 32..=256;

/// What JavaScript's `encodeURIComponent` leaves as it is.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// The token in `file`, made the first time.
pub(crate) fn load_or_make_token(file: &Path) -> io::Result<String> {
    if let Some(folder) = file.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
    }
    match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => make_token(file),
        Err(error) => Err(error),
        Ok(text) => {
            let token = text.trim();
            if !is_token(token) {
                return Err(io::Error::other(format!(
                    "{} doesn't hold a token Uncut made; delete it to make a new one",
                    file.display()
                )));
            }
            fs::set_permissions(file, Permissions::from_mode(0o600))?;
            Ok(token.to_string())
        }
    }
}

/// Another token in the place of the one in `file`.
pub(crate) fn renew_token(file: &Path) -> io::Result<String> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => load_or_make_token(file),
    }
}

/// Never writes over a file, or through a link, that is there by now.
fn make_token(file: &Path) -> io::Result<String> {
    let mut bytes = [0; TOKEN_BYTES];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let mut options = OpenOptions::new();
    let mut made = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?;
    writeln!(made, "{token}")?;
    Ok(token)
}

fn is_token(text: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    TOKEN_LENGTHS.contains(&text.len()) && text.bytes().all(is_part)
}

/// What a server says about itself once it listens.
pub(crate) struct Pairing<'a> {
    pub host: &'a str,
    pub port: u16,
    pub token: &'a str,
    pub token_file: Option<&'a Path>,
    /// The address from outside, when a container or a proxy hides the real one.
    pub public_url: Option<&'a str>,
}

impl Pairing<'_> {
    pub fn text(&self) -> String {
        let url = self
            .public_url
            .map_or_else(|| self.own_url(), str::to_string);
        let encoded = |text: &str| utf8_percent_encode(text, COMPONENT).to_string();
        let link = format!(
            "uncut://pair?url={}&token={}",
            encoded(&url),
            encoded(self.token)
        );
        let mut lines = vec![format!("Uncut server listening on {url}")];
        if !is_loopback(self.host) && !url.starts_with("https:") {
            lines.push(
                "Warning: plain http, not encrypted. The token and your footage travel in clear on \
                 this network: use an SSH tunnel, Tailscale or an https proxy."
                    .to_string(),
            );
        }
        let kept = self
            .token_file
            .map(|file| format!(" (kept in {})", file.display()));
        lines.push(format!("Token: {}{}", self.token, kept.unwrap_or_default()));
        lines.push(
            "In Uncut turn on Environments in Settings, Labs. Then add a machine in Settings, \
             Environments and paste this line:"
                .to_string(),
        );
        lines.push(link);
        lines.join("\n") + "\n"
    }

    fn own_url(&self) -> String {
        let host = reachable_host(self.host);
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host
        };
        format!("http://{host}:{}", self.port)
    }
}

/// A server that listens on every address is named by the one this computer has on its network.
fn reachable_host(host: &str) -> String {
    if !matches!(host, "0.0.0.0" | "::" | "") {
        return host.to_string();
    }
    let address = address_on_network().filter(|address| !address.is_loopback());
    address.map_or_else(|| "127.0.0.1".to_string(), |address| address.to_string())
}

/// Asks the system which address it would use. Connecting a UDP socket sends nothing.
fn address_on_network() -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_token_is_made_once_and_only_its_user_reads_it() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("data").join(TOKEN_FILE);
        let token = load_or_make_token(&file).unwrap();
        assert_eq!(token.len(), 43);
        assert!(is_token(&token));
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(file.parent().unwrap()), 0o700);
        fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load_or_make_token(&file).unwrap(), token);
        assert_eq!(mode(&file), 0o600);
    }

    #[test]
    fn a_file_of_something_else_is_neither_used_nor_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(TOKEN_FILE);
        for text in [
            "",
            "short",
            &"a".repeat(300),
            "a token with spaces in it, long enough",
        ] {
            fs::write(&file, text).unwrap();
            let error = load_or_make_token(&file).unwrap_err().to_string();
            assert!(error.contains("doesn't hold a token Uncut made"), "{error}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[test]
    fn a_link_to_nowhere_is_not_written_through() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(TOKEN_FILE);
        let target = folder.path().join("elsewhere");
        symlink(&target, &file).unwrap();
        load_or_make_token(&file).unwrap_err();
        assert!(!target.exists());
    }

    fn pairing<'a>(host: &'a str, public_url: Option<&'a str>) -> Pairing<'a> {
        Pairing {
            host,
            port: 8790,
            token: "a_token-1",
            token_file: None,
            public_url,
        }
    }

    #[test]
    fn the_pairing_line_names_the_address_and_the_token() {
        let text = pairing("127.0.0.1", None).text();
        let link = "uncut://pair?url=http%3A%2F%2F127.0.0.1%3A8790&token=a_token-1\n";
        assert!(text.ends_with(link), "{text}");
        assert!(!text.contains("Warning"));
        assert!(pairing("::1", None).text().contains("on http://[::1]:8790"));
    }

    #[test]
    fn plain_http_beyond_this_computer_is_warned_of() {
        assert!(
            pairing("0.0.0.0", None)
                .text()
                .contains("Warning: plain http")
        );
        let proxied = pairing("0.0.0.0", Some("https://studio.example"));
        assert!(!proxied.text().contains("Warning"));
        assert!(proxied.text().contains("url=https%3A%2F%2Fstudio.example&"));
    }
}
