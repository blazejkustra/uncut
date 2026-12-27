//! Requests to the services. A key goes to the host of its service and to no other, and no answer
//! or error is passed on with the key in it.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, HeaderValue, LOCATION};
use reqwest::{Client, Method, Request, RequestBuilder, Response, StatusCode};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use uncut_compat::text::first_units;
use uncut_compat::trouble;
use uncut_media::remote::{MOST_REDIRECTS, Reach, client, reason_of};
use uncut_store::Secret;
use url::Url;

use super::{NewFile, cannot_write};

/// A picture may come as text in an answer.
const LARGEST_ANSWER: usize = 64 * 1024 * 1024;
const LARGEST_FILE: u64 = 1024 * 1024 * 1024;
/// Services think for minutes before they answer.
const LONGEST_SILENCE: Duration = Duration::from_secs(300);
const ERROR_READ: usize = 64 * 1024;
const ERROR_SHOWN: usize = 300;
const ERROR_PARSED: usize = 4000;

#[derive(Clone, Debug)]
pub struct Service {
    pub name: &'static str,
    pub base: Url,
    /// The header that takes the key.
    pub header: &'static str,
    pub before_key: &'static str,
}

impl Service {
    /// The host with its port.
    pub fn host(&self) -> String {
        host_of(&self.base)
    }

    pub fn is_at(&self, url: &Url) -> bool {
        url.origin() == self.base.origin()
    }

    fn unlock(&self, request: &mut Request, key: &Secret) -> Result<(), String> {
        let value = format!("{}{}", self.before_key, key.reveal());
        let mut value = HeaderValue::from_str(&value)
            .map_err(|_| format!("The {} key can't be sent as it is.", self.name))?;
        value.set_sensitive(true);
        request.headers_mut().insert(self.header, value);
        Ok(())
    }
}

pub fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    url.port()
        .map_or_else(|| host.to_string(), |port| format!("{host}:{port}"))
}

/// Connects when the first request goes out.
pub struct Web {
    reach: Reach,
    client: OnceLock<Client>,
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
        let made = client(self.reach).read_timeout(LONGEST_SILENCE).build();
        let made = made.map_err(reason_of)?;
        Ok(self.client.get_or_init(|| made))
    }

    pub fn request(&self, method: Method, url: Url) -> Result<RequestBuilder, String> {
        Ok(self.client()?.request(method, url))
    }

    /// Sends a request with the service's key, only to the service itself. Follows nothing.
    pub async fn send(
        &self,
        service: &Service,
        key: &Secret,
        request: RequestBuilder,
    ) -> Result<Response, String> {
        let mut request = request.build().map_err(reason_of)?;
        if !service.is_at(request.url()) {
            return Err(format!(
                "Uncut sends your {} key only to {}, not {}.",
                service.name,
                service.host(),
                host_of(request.url())
            ));
        }
        if let Some(problem) = self.reach.problem(request.url()) {
            let name = service.name;
            return Err(format!("{name}: {problem}, so your key wasn't sent."));
        }
        service.unlock(&mut request, key)?;
        self.execute(service, key, request).await
    }

    async fn execute(
        &self,
        service: &Service,
        key: &Secret,
        request: Request,
    ) -> Result<Response, String> {
        let answer = self.client()?.execute(request).await;
        answer.map_err(|error| {
            let reason = redact(&reason_of(error), key);
            format!("Couldn't reach {}: {reason}.", service.name)
        })
    }

    /// Fetches a file a service points at. The key goes along only as long as that is the service
    /// itself. Each redirect is checked like the first address.
    pub async fn fetch(
        &self,
        service: &Service,
        key: &Secret,
        mut url: Url,
    ) -> Result<Response, String> {
        let name = service.name;
        for _ in 0..=MOST_REDIRECTS {
            if let Some(problem) = self.reach.problem(&url) {
                return Err(format!("{name}'s download can't be fetched: {problem}."));
            }
            let response = self.get_with_retry(service, key, &url).await?;
            let status = response.status();
            if !status.is_redirection() || status == StatusCode::NOT_MODIFIED {
                return Ok(response);
            }
            let next = response.headers().get(LOCATION);
            let next = next.and_then(|next| url.join(next.to_str().ok()?).ok());
            url = next
                .ok_or_else(|| format!("{name} redirected the download without saying where."))?;
        }
        Err(format!(
            "{name}'s download redirected more than {MOST_REDIRECTS} times."
        ))
    }

    async fn get_with_retry(
        &self,
        service: &Service,
        key: &Secret,
        url: &Url,
    ) -> Result<Response, String> {
        let request = || {
            let mut request = Request::new(Method::GET, url.clone());
            if service.is_at(url) {
                service.unlock(&mut request, key)?;
            }
            Ok::<_, String>(request)
        };
        match self.client()?.execute(request()?).await {
            Ok(response) => Ok(response),
            Err(_) => self.execute(service, key, request()?).await,
        }
    }
}

pub fn redact(text: &str, key: &Secret) -> String {
    match key.reveal() {
        "" => text.to_string(),
        key => text.replace(key, "[key]"),
    }
}

pub fn content_type(response: &Response) -> &str {
    let kind = response.headers().get(CONTENT_TYPE);
    kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default()
}

/// Whether an answer is words and no file.
pub fn is_text(response: &Response) -> bool {
    let kind = content_type(response).to_ascii_lowercase();
    kind.contains("json") || kind.contains("text/")
}

enum Unread {
    TooLong,
    BrokeOff(String),
}

/// Stops reading as soon as there is too much, whatever the headers say.
async fn read(mut response: Response, most: usize) -> Result<Vec<u8>, Unread> {
    if response
        .content_length()
        .is_some_and(|length| length > most as u64)
    {
        return Err(Unread::TooLong);
    }
    let mut bytes = Vec::new();
    let broke_off = |error| Unread::BrokeOff(reason_of(error));
    while let Some(chunk) = response.chunk().await.map_err(broke_off)? {
        if bytes.len() + chunk.len() > most {
            return Err(Unread::TooLong);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub async fn read_text(
    service: &Service,
    response: Response,
    most: usize,
    too_long: &str,
) -> Result<String, String> {
    let bytes = read(response, most).await.map_err(|unread| match unread {
        Unread::TooLong => format!("{}'s reply is {too_long}.", service.name),
        Unread::BrokeOff(reason) => format!("{}'s reply broke off: {reason}.", service.name),
    })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// An answer in JSON, or the refusal in a sentence.
pub async fn read_json(
    service: &Service,
    response: Response,
    key: &Secret,
) -> Result<Value, String> {
    if !response.status().is_success() {
        return Err(refusal(service, response, key).await);
    }
    let text = read_text(service, response, LARGEST_ANSWER, "too large").await?;
    let answer = serde_json::from_str(&text);
    answer.map_err(|_| {
        let name = service.name;
        format!("{name} answered with something that isn't JSON.")
    })
}

/// What a service says about a refusal, with its own words where there are some.
pub async fn refusal(service: &Service, response: Response, key: &Secret) -> String {
    let status = response.status().as_u16();
    let body = read(response, ERROR_READ).await.unwrap_or_default();
    let detail = first_units(&String::from_utf8_lossy(&body), ERROR_PARSED);
    let detail = match serde_json::from_str::<Value>(&detail) {
        Ok(answer) => reason_in(&answer).unwrap_or_default(),
        Err(_) => detail.trim().lines().next().unwrap_or_default().to_string(),
    };
    let detail = first_units(&redact(&detail, key), ERROR_SHOWN);
    let detail = match detail.as_str() {
        "" => String::new(),
        detail => format!(": {detail}"),
    };
    let name = service.name;
    match status {
        401 | 403 => {
            format!("{name} didn't accept your key{detail}. Check it in Settings › Keys.")
        }
        429 => format!("{name} says too many requests or no credit left{detail}."),
        _ if detail.is_empty() => format!("{name} {}.", trouble::answered(status)),
        _ => format!("{name} refused the request{detail}."),
    }
}

/// The places where services put their reason: `error`, `detail` and `message`.
fn reason_in(answer: &Value) -> Option<String> {
    let text = |value: &Value| value.as_str().map(str::to_string);
    let error = answer.get("error");
    let of_error = error.and_then(|error| text(error).or_else(|| text(error.get("message")?)));
    of_error
        .or_else(|| detail_in(answer))
        .or_else(|| text(answer.get("message")?))
}

pub fn detail_in(answer: &Value) -> Option<String> {
    match answer.get("detail")? {
        Value::String(detail) => Some(detail.clone()),
        Value::Array(details) => {
            let reasons = details.iter().map(|detail| detail.get("msg"));
            let reasons = reasons.map(|reason| reason.and_then(Value::as_str).unwrap_or_default());
            Some(reasons.collect::<Vec<_>>().join("; "))
        }
        detail => detail.get("message")?.as_str().map(str::to_string),
    }
}

/// Writes an answer to a new file, never over one that is there.
pub async fn download(
    service: &Service,
    mut response: Response,
    path: PathBuf,
) -> Result<NewFile, String> {
    let name = service.name;
    let (made, mut file) = NewFile::create(path).await?;
    let mut length = 0;
    loop {
        let chunk = response.chunk().await;
        let chunk = chunk.map_err(|error| {
            let reason = reason_of(error);
            format!("{name}'s download broke off: {reason}.")
        })?;
        let Some(chunk) = chunk else {
            break;
        };
        length += chunk.len() as u64;
        if length > LARGEST_FILE {
            return Err(format!("{name}'s file is over 1 GB."));
        }
        file.write_all(&chunk).await.map_err(cannot_write)?;
    }
    if length == 0 {
        return Err(format!("{name} sent an empty file."));
    }
    file.flush().await.map_err(cannot_write)?;
    Ok(made)
}
