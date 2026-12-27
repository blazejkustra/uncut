//! Requests to the sources, and to the addresses that their answers name.

use std::sync::OnceLock;
use std::time::Duration;

use reqwest::header::{
    ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, LOCATION, RANGE,
};
use reqwest::{Client, Request, Response, StatusCode};
use uncut_media::remote::{MOST_REDIRECTS, Reach, client, reason_of};
use uncut_store::Secret;
use url::Url;

const AGENT: &str = "Uncut (https://github.com/blazejkustra/uncut)";
/// For the first byte of an answer, and between two of them.
const LONGEST_SILENCE: Duration = Duration::from_secs(30);

/// Connects when the first request goes out.
pub struct Web {
    reach: Reach,
    client: OnceLock<Client>,
}

pub enum Unanswered {
    InTime,
    Because(String),
}

impl Web {
    pub fn new(reach: Reach) -> Self {
        Self {
            reach,
            client: OnceLock::new(),
        }
    }

    fn client(&self) -> Result<&Client, String> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        let made = client(self.reach)
            .user_agent(AGENT)
            .read_timeout(LONGEST_SILENCE)
            .build();
        let made = made.map_err(reason_of)?;
        Ok(self.client.get_or_init(|| made))
    }

    /// An answer of a source, which redirects nowhere. The key goes only into its header.
    pub async fn ask(&self, url: &str, key: Option<&Secret>) -> Result<Response, Unanswered> {
        let url = Url::parse(url).map_err(|error| Unanswered::Because(error.to_string()))?;
        let client = self.client().map_err(Unanswered::Because)?;
        let mut request = client.get(url).header(ACCEPT, "application/json");
        if let Some(key) = key {
            let value = HeaderValue::from_str(&format!("Token {}", key.reveal()));
            let mut value = value.map_err(|_| Unanswered::Because("the key is broken".into()))?;
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }
        let request = request
            .build()
            .map_err(|error| Unanswered::Because(reason_of(error)))?;
        let response = self.send(request).await?;
        if response.status().is_redirection() {
            let problem = "it redirected to another address";
            return Err(Unanswered::Because(problem.into()));
        }
        Ok(response)
    }

    /// A file that an answer named. Each redirect is checked like the first address.
    pub async fn file(&self, url: &str, range: Option<&HeaderValue>) -> Result<Response, String> {
        let mut url = Url::parse(url).map_err(|error| error.to_string())?;
        for _ in 0..=MOST_REDIRECTS {
            let mut request = self.client()?.get(url.clone());
            if let Some(range) = range {
                request = request.header(RANGE, range);
            }
            let request = request.build().map_err(reason_of)?;
            let response = self.send(request).await.map_err(Unanswered::into_reason)?;
            let status = response.status();
            if !status.is_redirection() || status == StatusCode::NOT_MODIFIED {
                return Ok(response);
            }
            let next = response.headers().get(LOCATION);
            let next = next.and_then(|next| next.to_str().ok());
            let next = next.and_then(|next| url.join(next).ok());
            url = next.ok_or("it redirected without saying where")?;
        }
        Err("too many redirects".into())
    }

    /// One answer, which may be a redirect.
    pub async fn get(&self, url: Url, headers: HeaderMap) -> Result<Response, String> {
        if let Some(problem) = self.reach.problem(&url) {
            return Err(problem);
        }
        let request = self.client()?.get(url).headers(headers).build();
        let request = request.map_err(reason_of)?;
        self.send(request).await.map_err(Unanswered::into_reason)
    }

    /// Once more when a kept connection turned out to be closed.
    async fn send(&self, request: Request) -> Result<Response, Unanswered> {
        if let Some(problem) = self.reach.problem(request.url()) {
            return Err(Unanswered::Because(problem));
        }
        let client = self.client().map_err(Unanswered::Because)?;
        let again = request.try_clone();
        let answer = match (client.execute(request).await, again) {
            (Err(error), Some(again)) if !error.is_timeout() && !error.is_connect() => {
                client.execute(again).await
            }
            (answer, _) => answer,
        };
        answer.map_err(Unanswered::of)
    }
}

impl Unanswered {
    fn of(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::InTime
        } else {
            Self::Because(reason_of(error))
        }
    }

    pub fn into_reason(self) -> String {
        match self {
            Self::InTime => "no answer in time".into(),
            Self::Because(reason) => reason,
        }
    }
}

/// The whole answer, unless it is longer than it may be.
pub async fn read(mut response: Response, most: usize) -> Result<Option<Vec<u8>>, Unanswered> {
    let mut bytes = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(Unanswered::of)? {
        if bytes.len() + piece.len() > most {
            return Ok(None);
        }
        bytes.extend_from_slice(&piece);
    }
    Ok(Some(bytes))
}

/// "text/html" for example, without its parameters.
pub fn content_type(response: &Response) -> String {
    let kind = response.headers().get(CONTENT_TYPE);
    let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default();
    kind.trim().to_ascii_lowercase()
}

pub fn is_sound(kind: &str) -> bool {
    kind.starts_with("audio/") || kind == "application/ogg"
}

/// Servers of files often don't know what they send.
pub fn may_be_sound(kind: &str) -> bool {
    let is_unknown = ["", "application/octet-stream", "binary/octet-stream"].contains(&kind);
    is_unknown || is_sound(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sounds_come_through() {
        for kind in ["audio/mpeg", "application/ogg"] {
            assert!(is_sound(kind) && may_be_sound(kind), "{kind}");
        }
        for kind in ["application/octet-stream", ""] {
            assert!(!is_sound(kind) && may_be_sound(kind), "{kind}");
        }
        for kind in ["text/html", "application/json", "video/mp4", "image/png"] {
            assert!(!is_sound(kind) && !may_be_sound(kind), "{kind}");
        }
    }
}
