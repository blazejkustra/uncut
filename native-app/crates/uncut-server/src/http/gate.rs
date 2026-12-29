//! Who may talk to the server. Every request passes here before anything else reads it.

use std::collections::HashMap;
use std::hint::black_box;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::http::header::{AUTHORIZATION, ORIGIN};
use axum::http::{HeaderMap, StatusCode, Uri};
use url::{Url, form_urlencoded};

const MOST_FAILURES: usize = 10;
const WINDOW: Duration = Duration::from_secs(60);
const BLOCK: Duration = Duration::from_secs(60);
const ADDRESSES_KEPT: usize = 1000;

#[derive(Debug)]
pub(crate) struct Gate {
    token: String,
    is_loopback: bool,
    allowed_origins: Vec<String>,
    failures: Mutex<HashMap<IpAddr, Failures>>,
}

/// Wrong tokens from one address.
#[derive(Debug, Default)]
struct Failures {
    times: Vec<Instant>,
    blocked_until: Option<Instant>,
}

pub(crate) type Refused = (StatusCode, &'static str);

const FORBIDDEN_ORIGIN: Refused = (StatusCode::FORBIDDEN, "Forbidden origin");
const FORBIDDEN: Refused = (StatusCode::FORBIDDEN, "Forbidden");
const UNAUTHORIZED: Refused = (StatusCode::UNAUTHORIZED, "Unauthorized");
const TOO_MANY: Refused = (
    StatusCode::TOO_MANY_REQUESTS,
    "Too many failed attempts; try again in a minute",
);

impl Gate {
    pub fn new(token: String, host: &str, allowed_origins: Vec<String>) -> Self {
        Self {
            token,
            is_loopback: is_loopback(host),
            allowed_origins,
            failures: Mutex::default(),
        }
    }

    /// The right token always gets in, however many wrong ones came from its address. A request
    /// without a token, or from a page of another site, says nothing about guessing and isn't
    /// counted, so a web page can't lock the owner out.
    pub fn check(
        &self,
        headers: &HeaderMap,
        uri: &Uri,
        address: IpAddr,
        now: Instant,
    ) -> Result<(), Refused> {
        if !self.is_origin_allowed(headers) {
            return Err(FORBIDDEN_ORIGIN);
        }
        let given = presented_token(headers, uri);
        if given.as_deref().is_some_and(|given| self.is_token(given)) {
            return Ok(());
        }
        let site = headers.get("sec-fetch-site");
        if site.is_some_and(|site| site == "cross-site") {
            return Err(FORBIDDEN);
        }
        if given.is_none_or(|given| given.is_empty()) {
            return Err(UNAUTHORIZED);
        }
        Err(self.count_failure(address.to_canonical(), now))
    }

    fn is_token(&self, given: &str) -> bool {
        !self.token.is_empty() && are_equal(given.as_bytes(), self.token.as_bytes())
    }

    fn is_origin_allowed(&self, headers: &HeaderMap) -> bool {
        headers.get_all(ORIGIN).iter().all(|origin| {
            let origin = origin.to_str();
            origin.is_ok_and(|origin| self.allows(origin))
        })
    }

    /// Pages of the web are refused before their token is read: a WebSocket has no other guard
    /// against them.
    fn allows(&self, origin: &str) -> bool {
        matches!(origin, "" | "null" | "file://")
            || self.allowed_origins.iter().any(|allowed| allowed == origin)
            || (self.is_loopback && is_local_page(origin))
    }

    fn count_failure(&self, address: IpAddr, now: Instant) -> Refused {
        let mut all = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let seen = all.entry(address).or_default();
        if seen.is_blocked(now) {
            return TOO_MANY;
        }
        seen.times.retain(|time| now - *time < WINDOW);
        seen.times.push(now);
        if seen.times.len() >= MOST_FAILURES {
            seen.blocked_until = Some(now + BLOCK);
            seen.times.clear();
        }
        if all.len() > ADDRESSES_KEPT {
            all.retain(|_, seen| seen.is_blocked(now) || seen.is_recent(now));
        }
        UNAUTHORIZED
    }
}

impl Failures {
    fn is_blocked(&self, now: Instant) -> bool {
        self.blocked_until.is_some_and(|until| until > now)
    }

    fn is_recent(&self, now: Instant) -> bool {
        self.times.iter().any(|time| now - *time < WINDOW)
    }
}

/// `Authorization: Bearer <token>`, else `?token=<token>`.
fn presented_token(headers: &HeaderMap, uri: &Uri) -> Option<String> {
    let header = headers.get(AUTHORIZATION);
    let bearer = header
        .and_then(|header| header.to_str().ok())
        .and_then(bearer_token);
    bearer.map(str::to_string).or_else(|| {
        let mut fields = form_urlencoded::parse(uri.query()?.as_bytes());
        let (_, token) = fields.find(|(name, _)| name == "token")?;
        Some(token.into_owned())
    })
}

pub(crate) fn bearer_token(header: &str) -> Option<&str> {
    let mut words = header.split_ascii_whitespace();
    let is_bearer = words.next()?.eq_ignore_ascii_case("bearer");
    let token = words.next()?;
    let is_whole = !header.starts_with(|first: char| first.is_ascii_whitespace());
    (is_bearer && is_whole && words.next().is_none()).then_some(token)
}

/// Takes the same time wherever the texts differ.
pub(crate) fn are_equal(one: &[u8], other: &[u8]) -> bool {
    let differences = one
        .iter()
        .zip(other)
        .fold(0, |seen, (one, other)| black_box(seen | (one ^ other)));
    one.len() == other.len() && differences == 0
}

/// Whether only programs of this computer reach a server bound to this host.
pub(crate) fn is_loopback(host: &str) -> bool {
    let address = host.parse::<IpAddr>();
    host == "localhost" || address.is_ok_and(|address| address.is_loopback())
}

fn is_local_page(origin: &str) -> bool {
    Url::parse(origin).is_ok_and(|url| {
        let host = url.host_str();
        url.scheme() == "http" && matches!(host, Some("127.0.0.1" | "localhost" | "[::1]"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    const TOKEN: &str = "a-token-of-the-right-length-1234";
    const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    fn gate(host: &str) -> Gate {
        Gate::new(
            TOKEN.to_string(),
            host,
            vec!["https://studio.example".to_string()],
        )
    }

    fn headers(fields: &[(&'static str, &str)]) -> HeaderMap {
        let value = |text: &str| HeaderValue::from_str(text).unwrap();
        fields
            .iter()
            .map(|(name, text)| (name.parse().unwrap(), value(text)))
            .collect()
    }

    fn check(gate: &Gate, fields: &[(&'static str, &str)], uri: &str) -> Result<(), Refused> {
        gate.check(
            &headers(fields),
            &uri.parse().unwrap(),
            HERE,
            Instant::now(),
        )
    }

    #[test]
    fn a_page_of_the_web_is_refused_even_with_the_token() {
        let uri = format!("/ws?token={TOKEN}");
        for host in ["127.0.0.1", "0.0.0.0"] {
            let gate = gate(host);
            for origin in [
                "https://evil.example",
                "http://evil.example",
                "http://127.0.0.1.evil.example",
                "http://localhost.evil.example",
                "http://localhost@evil.example",
                "https://localhost:3000",
                "file:///Users/me/page.html",
                "NULL",
                "not a url",
                "https://studio.example.evil",
            ] {
                let answer = check(&gate, &[("origin", origin)], &uri);
                assert_eq!(answer, Err(FORBIDDEN_ORIGIN), "{origin} on {host}");
            }
        }
    }

    #[test]
    fn our_own_pages_get_in_with_the_token() {
        let uri = format!("/ws?token={TOKEN}");
        for origin in ["", "null", "file://", "https://studio.example"] {
            for host in ["127.0.0.1", "0.0.0.0"] {
                assert_eq!(
                    check(&gate(host), &[("origin", origin)], &uri),
                    Ok(()),
                    "{origin}"
                );
            }
        }
        for origin in [
            "http://localhost:5173",
            "http://127.0.0.1",
            "http://[::1]:80",
        ] {
            let answer = check(&gate("localhost"), &[("origin", origin)], &uri);
            assert_eq!(answer, Ok(()), "{origin}");
            let answer = check(&gate("0.0.0.0"), &[("origin", origin)], &uri);
            assert_eq!(
                answer,
                Err(FORBIDDEN_ORIGIN),
                "{origin} from another computer"
            );
        }
    }

    #[test]
    fn two_origins_are_both_checked() {
        let gate = gate("127.0.0.1");
        let mut headers = headers(&[("origin", "null")]);
        headers.append(ORIGIN, HeaderValue::from_static("https://evil.example"));
        let uri = format!("/?token={TOKEN}").parse().unwrap();
        let answer = gate.check(&headers, &uri, HERE, Instant::now());
        assert_eq!(answer, Err(FORBIDDEN_ORIGIN));
    }

    #[test]
    fn only_the_whole_token_gets_in() {
        let gate = gate("127.0.0.1");
        let bearer = |text: &str| check(&gate, &[("authorization", text)], "/");
        assert_eq!(bearer(&format!("Bearer {TOKEN}")), Ok(()));
        assert_eq!(bearer(&format!("bearer   {TOKEN} ")), Ok(()));
        assert_eq!(bearer(&format!("Basic {TOKEN}")), Err(UNAUTHORIZED));
        assert_eq!(bearer(&format!("Bearer {TOKEN} x")), Err(UNAUTHORIZED));
        assert_eq!(
            bearer(&format!("Bearer {}", &TOKEN[1..])),
            Err(UNAUTHORIZED)
        );
        assert_eq!(bearer(&format!("Bearer {TOKEN}x")), Err(UNAUTHORIZED));
        assert_eq!(bearer("Bearer"), Err(UNAUTHORIZED));
        assert_eq!(check(&gate, &[], "/?token="), Err(UNAUTHORIZED));
        assert_eq!(check(&gate, &[], &format!("/{TOKEN}")), Err(UNAUTHORIZED));
        let first_counts = format!("/?token=wrong&token={TOKEN}");
        assert_eq!(check(&gate, &[], &first_counts), Err(UNAUTHORIZED));
    }

    #[test]
    fn an_empty_token_opens_nothing() {
        let gate = Gate::new(String::new(), "127.0.0.1", Vec::new());
        assert_eq!(check(&gate, &[], "/"), Err(UNAUTHORIZED));
        assert_eq!(check(&gate, &[], "/?token="), Err(UNAUTHORIZED));
    }

    #[test]
    fn ten_wrong_tokens_block_an_address_for_a_minute_and_never_the_owner() {
        let gate = gate("127.0.0.1");
        let start = Instant::now();
        let ask = |query: &str, seconds: u64, address: IpAddr| {
            let uri = format!("/?token={query}").parse().unwrap();
            let now = start + Duration::from_secs(seconds);
            gate.check(&HeaderMap::new(), &uri, address, now)
        };
        for _ in 0..MOST_FAILURES {
            assert_eq!(ask("wrong", 0, HERE), Err(UNAUTHORIZED));
        }
        assert_eq!(ask("wrong", 1, HERE), Err(TOO_MANY));
        assert_eq!(ask(TOKEN, 1, HERE), Ok(()));
        let mapped = "::ffff:127.0.0.1".parse().unwrap();
        assert_eq!(ask("wrong", 1, mapped), Err(TOO_MANY), "the same address");
        assert_eq!(
            ask("wrong", 1, "10.0.0.2".parse().unwrap()),
            Err(UNAUTHORIZED)
        );
        assert_eq!(ask("wrong", 61, HERE), Err(UNAUTHORIZED));
    }

    #[test]
    fn missing_tokens_and_other_sites_are_not_counted() {
        let gate = gate("127.0.0.1");
        for _ in 0..50 {
            assert_eq!(check(&gate, &[], "/"), Err(UNAUTHORIZED));
            let cross_site = [("sec-fetch-site", "cross-site")];
            assert_eq!(check(&gate, &cross_site, "/?token=wrong"), Err(FORBIDDEN));
        }
        assert_eq!(check(&gate, &[], "/?token=wrong"), Err(UNAUTHORIZED));
    }

    #[test]
    fn addresses_are_forgotten() {
        let gate = gate("127.0.0.1");
        let start = Instant::now();
        for number in 0..1100_u32 {
            gate.count_failure(IpAddr::from(number.to_be_bytes()), start);
        }
        gate.count_failure(HERE, start + WINDOW);
        assert_eq!(gate.failures.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_name_that_only_looks_local_is_not_loopback() {
        for host in ["127.0.0.1", "127.1.2.3", "::1", "localhost"] {
            assert!(is_loopback(host), "{host}");
        }
        for host in [
            "127.evil.example",
            "0.0.0.0",
            "::",
            "",
            "localhost.evil.example",
        ] {
            assert!(!is_loopback(host), "{host}");
        }
    }
}
