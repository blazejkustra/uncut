//! Which addresses may be asked. What an answer from the internet points at must not lead to this
//! computer or its network, however it is spelled.

use std::error::Error;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use uncut_compat::trouble;
use url::{Host, Url};

const LONGEST_CONNECT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reach {
    /// https on the public internet: for addresses that came from someone else.
    Public,
    /// The Uncut server the user connected to: this computer, a private network or a VPN too.
    OwnServer,
    /// `Public` for tests with a server on this computer, which plain http may reach.
    #[cfg(feature = "test-support")]
    LoopbackAsPublic,
}

const NOT_PUBLIC_V4: [(Ipv4Addr, u32); 14] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(192, 0, 2, 0), 24),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(198, 51, 100, 0), 24),
    (Ipv4Addr::new(203, 0, 113, 0), 24),
    (Ipv4Addr::new(224, 0, 0, 0), 4),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];

/// With every range that wraps an IPv4 address: compatible, NAT64, Teredo and 6to4.
const NOT_PUBLIC_V6: [(Ipv6Addr, u32); 12] = [
    (Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 0), 96),
    (Ipv6Addr::new(0, 0, 0, 0, 0xffff, 0, 0, 0), 96),
    (Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96),
    (Ipv6Addr::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48),
    (Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64),
    (Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
    (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
    (Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8),
];

/// Whether an address is on the public internet: not this computer, a private network, a link or
/// a group of receivers.
pub fn is_public(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(address) => !NOT_PUBLIC_V4
            .iter()
            .any(|(net, bits)| address.to_bits() >> (32 - bits) == net.to_bits() >> (32 - bits)),
        IpAddr::V6(address) => !NOT_PUBLIC_V6
            .iter()
            .any(|(net, bits)| address.to_bits() >> (128 - bits) == net.to_bits() >> (128 - bits)),
    }
}

impl Reach {
    fn reaches(self, address: IpAddr) -> bool {
        match self {
            Self::Public => is_public(address),
            Self::OwnServer => {
                !address.to_canonical().is_multicast() && !address.to_canonical().is_unspecified()
            }
            #[cfg(feature = "test-support")]
            Self::LoopbackAsPublic => address.to_canonical().is_loopback(),
        }
    }

    fn allows_plain_http(self) -> bool {
        self != Self::Public
    }

    /// Why this address may not be asked, or nothing. A name is looked at once more when it is
    /// resolved.
    pub fn problem(self, url: &Url) -> Option<String> {
        let is_plain = url.scheme() == "http" && self.allows_plain_http();
        if url.scheme() != "https" && !is_plain {
            return Some("the file's address isn't https".into());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Some("the file's address has a password in it".into());
        }
        let address = match url.host()? {
            Host::Domain(_) => return None,
            Host::Ipv4(address) => IpAddr::V4(address),
            Host::Ipv6(address) => IpAddr::V6(address),
        };
        let shown = url.host_str().unwrap_or_default();
        (!self.reaches(address)).then(|| format!("{shown} is a private or local address"))
    }
}

/// Looks names up and hands out their addresses only when all of them may be asked. The
/// connection goes to the addresses that were looked at, so a second answer can't change them.
struct Lookup(Reach);

impl Resolve for Lookup {
    fn resolve(&self, name: Name) -> Resolving {
        let reach = self.0;
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let found: Vec<SocketAddr> = found.collect();
            if found.is_empty() || !found.iter().all(|address| reach.reaches(address.ip())) {
                return Err(NotPublic(name.as_str().to_owned()).into());
            }
            let addresses: Addrs = Box::new(found.into_iter());
            Ok(addresses)
        })
    }
}

/// Follows no redirect by itself and goes through no proxy, which would look names up on its own.
pub fn client(reach: Reach) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .referer(false)
        .connect_timeout(LONGEST_CONNECT)
        .dns_resolver(std::sync::Arc::new(Lookup(reach)))
}

pub(super) fn blocking_client(reach: Reach) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .referer(false)
        .connect_timeout(LONGEST_CONNECT)
        .dns_resolver(std::sync::Arc::new(Lookup(reach)))
}

/// What went wrong with a request, without its address, which may hold a secret.
pub fn reason_of(error: reqwest::Error) -> String {
    let error = error.without_url();
    if error.is_timeout() {
        return "no answer in time".into();
    }
    let causes = || std::iter::successors(Some(&error as &dyn Error), |cause| (*cause).source());
    if let Some(refused) = causes().find_map(|cause| cause.downcast_ref::<NotPublic>()) {
        return refused.to_string();
    }
    let said: Vec<_> = causes().map(ToString::to_string).collect();
    tracing::warn!("a request failed: {}", said.join(": "));
    if said.iter().any(|said| said.contains("dns error")) {
        return "its address wasn't found. Check that you're online".into();
    }
    if said.iter().any(|said| said.contains("certificate")) {
        return "its certificate can't be trusted".into();
    }
    match causes().find_map(|cause| cause.downcast_ref::<io::Error>()) {
        Some(error) => trouble::reason(error),
        None => "the connection broke off".into(),
    }
}

/// Why `Lookup` hands out no address.
#[derive(Debug, thiserror::Error)]
#[error("{0} points at a private or local address")]
struct NotPublic(String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_the_internet_are_public() {
        for address in [
            "1.1.1.1",
            "8.8.8.8",
            "172.32.0.1",
            "100.128.0.1",
            "2606:4700::1111",
        ] {
            assert!(is_public(address.parse().unwrap()), "{address}");
        }
        for address in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "127.9.9.9",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:7f00:1",
            "::ffff:0:7f00:1",
            "64:ff9b::7f00:1",
            "64:ff9b:1::a00:1",
            "2001:0:1::1",
            "2002:7f00:1::",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn only_https_without_a_password_is_asked() {
        let problem = |text: &str| Reach::Public.problem(&Url::parse(text).unwrap());
        assert_eq!(problem("https://example.com/a.mp4"), None);
        assert_eq!(problem("https://1.1.1.1/a.mp4"), None);
        for text in [
            "http://example.com/a.mp4",
            "file:///etc/passwd",
            "ftp://example.com/a.mp4",
            "data:text/plain,hello",
            "https://me:secret@example.com/a.mp4",
            "https://127.0.0.1/a.mp4",
            "https://2130706433/a.mp4",
            "https://0x7f.1/a.mp4",
            "https://[::ffff:10.0.0.1]/a.mp4",
        ] {
            assert!(problem(text).is_some(), "{text}");
        }
        assert!(
            !problem("https://me:secret@example.com/")
                .unwrap()
                .contains("secret")
        );
    }

    #[test]
    fn an_own_server_may_be_on_the_network() {
        let problem = |text: &str| Reach::OwnServer.problem(&Url::parse(text).unwrap());
        assert_eq!(problem("http://100.64.3.2:4100/media/1"), None);
        assert_eq!(problem("http://127.0.0.1:4100/media/1"), None);
        assert!(problem("file:///etc/passwd").is_some());
        assert!(problem("http://224.0.0.1/").is_some());
    }
}
