//! Where a server is: what someone types or pastes, and whether what goes there can be read on the
//! way.

use std::net::IpAddr;

use uncut_media::remote::is_public;
use url::{Host, Url, form_urlencoded};

const EMPTY: &str = "Paste the server's address, like http://studio.local:8790.";
const NO_ADDRESS: &str = "That isn't a server address. It looks like http://studio.local:8790.";
const OTHER_SCHEME: &str = "Use an http:// or https:// address.";
const WITH_PASSWORD: &str = "Leave the user name out of the address; the token is the password.";
const CLEAR_ON_THE_INTERNET: &str = "This address is on the internet and not encrypted, so others \
     could read the token and the footage. Use an SSH tunnel, Tailscale or https.";
pub const NOT_ENCRYPTED: &str = "Not encrypted: the token and footage travel in clear. Use an SSH \
     tunnel, Tailscale or https.";

/// "http://studio.local:8790": without a password, a query and a slash at the end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerAddress(Url);

impl ServerAddress {
    /// Takes a host with a port, an http address and the address of the WebSocket.
    pub fn parse(typed: &str) -> Result<Self, String> {
        let typed = typed.trim();
        if typed.is_empty() {
            return Err(EMPTY.to_string());
        }
        let typed = match typed.split_once("://") {
            Some(("ws" | "WS", rest)) => format!("http://{rest}"),
            Some(("wss" | "WSS", rest)) => format!("https://{rest}"),
            Some(_) => typed.to_string(),
            None => format!("http://{typed}"),
        };
        let mut url = Url::parse(&typed).map_err(|_| NO_ADDRESS)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(OTHER_SCHEME.to_string());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(WITH_PASSWORD.to_string());
        }
        url.set_query(None);
        url.set_fragment(None);
        let path = url.path().trim_end_matches('/');
        let path = path.strip_suffix("/ws").unwrap_or(path).to_string();
        url.set_path(&path);
        if let Some(problem) = clear_problem(&url) {
            return Err(problem);
        }
        Ok(Self(url))
    }

    pub fn shown(&self) -> String {
        self.0.as_str().trim_end_matches('/').to_string()
    }

    /// The host with its port, for sentences.
    pub fn host(&self) -> String {
        let host = self.0.host_str().unwrap_or_default();
        match self.0.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        }
    }

    pub fn host_name(&self) -> &str {
        self.0.host_str().unwrap_or_default()
    }

    /// `path` starts with a slash and is encoded.
    pub fn at(&self, path: &str) -> String {
        format!("{}{path}", self.shown())
    }

    /// Others on the network could read what goes there.
    pub fn is_in_clear(&self) -> bool {
        self.0.scheme() == "http" && !self.is_private_way()
    }

    fn is_private_way(&self) -> bool {
        match self.0.host() {
            Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".ts.net"),
            Some(Host::Ipv4(address)) => is_own_or_tailscale(address.into()),
            Some(Host::Ipv6(address)) => is_own_or_tailscale(address.into()),
            None => false,
        }
    }

    /// Looks the name up: one that leads to the internet isn't asked in clear.
    pub(super) async fn check(&self) -> Result<(), String> {
        let (Some(Host::Domain(name)), "http") = (self.0.host(), self.0.scheme()) else {
            return Ok(());
        };
        let port = self.0.port_or_known_default().unwrap_or(80);
        let Ok(mut found) = tokio::net::lookup_host((name, port)).await else {
            return Ok(());
        };
        if found.any(|address| is_public(address.ip())) {
            return Err(CLEAR_ON_THE_INTERNET.to_string());
        }
        Ok(())
    }
}

fn is_own_or_tailscale(address: IpAddr) -> bool {
    const TAILSCALE: u32 = 0x6440_0000;
    match address.to_canonical() {
        IpAddr::V4(address) => address.is_loopback() || address.to_bits() >> 22 == TAILSCALE >> 22,
        IpAddr::V6(address) => address.is_loopback(),
    }
}

fn clear_problem(url: &Url) -> Option<String> {
    let address = match url.host()? {
        Host::Domain(_) => return None,
        Host::Ipv4(address) => IpAddr::V4(address),
        Host::Ipv6(address) => IpAddr::V6(address),
    };
    let is_refused = url.scheme() == "http" && is_public(address);
    is_refused.then(|| CLEAR_ON_THE_INTERNET.to_string())
}

/// The address and the token in the line that a server prints: `uncut://pair?url=…&token=…`.
pub fn pairing_in(text: &str) -> Option<(String, String)> {
    let (start, query) = text.trim().split_once('?')?;
    if !start.eq_ignore_ascii_case("uncut://pair") {
        return None;
    }
    let field = |wanted: &str| {
        let mut fields = form_urlencoded::parse(query.as_bytes());
        let (_, value) = fields.find(|(name, value)| name == wanted && !value.is_empty())?;
        Some(value.into_owned())
    };
    Some((field("url")?, field("token")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_as_people_write_it() {
        for (typed, shown) in [
            ("studio.local:8790", "http://studio.local:8790"),
            (" http://10.0.0.4:8790/ ", "http://10.0.0.4:8790"),
            (
                "wss://studio.example/uncut/ws",
                "https://studio.example/uncut",
            ),
            ("ws://127.0.0.1:8790/ws?token=x", "http://127.0.0.1:8790"),
        ] {
            let address = ServerAddress::parse(typed).map(|it| it.shown());
            assert_eq!(address.as_deref(), Ok(shown), "{typed}");
        }
        for (typed, problem) in [
            ("", EMPTY),
            ("http://", NO_ADDRESS),
            ("ftp://studio.local", OTHER_SCHEME),
            ("http://me:secret@studio.local", WITH_PASSWORD),
            ("http://1.1.1.1:8790", CLEAR_ON_THE_INTERNET),
        ] {
            assert_eq!(
                ServerAddress::parse(typed),
                Err(problem.to_string()),
                "{typed}"
            );
        }
        assert!(ServerAddress::parse("https://1.1.1.1").is_ok());
    }

    #[test]
    fn only_this_computer_tailscale_and_https_are_private() {
        let is_clear = |typed: &str| ServerAddress::parse(typed).unwrap().is_in_clear();
        for typed in [
            "studio.local:1",
            "192.168.1.4:8790",
            "10.0.0.1",
            "mac.ts.net.lan",
        ] {
            assert!(is_clear(typed), "{typed}");
        }
        for typed in [
            "localhost:8790",
            "127.0.0.1",
            "[::1]:8790",
            "mac.tail1.ts.net:8790",
            "100.64.3.2",
            "https://1.1.1.1",
        ] {
            assert!(!is_clear(typed), "{typed}");
        }
    }

    #[test]
    fn the_line_of_a_server_has_its_address_and_its_token() {
        let line = " uncut://pair?url=http%3A%2F%2F10.0.0.4%3A8790&token=abc\n";
        let pairing = Some(("http://10.0.0.4:8790".to_string(), "abc".to_string()));
        assert_eq!(pairing_in(line), pairing);
        assert_eq!(pairing_in("http://10.0.0.4:8790"), None);
        assert_eq!(pairing_in("uncut://pair?url=x"), None);
    }
}
