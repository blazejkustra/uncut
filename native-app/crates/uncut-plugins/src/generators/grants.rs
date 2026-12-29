//! Lets a plugin's program ask its service through Uncut, which adds the key and saves the file.
//! The program never has the key. What it may do ends with the call it was granted for.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, RequestBuilder, Response};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uncut_store::Secret;
use url::Url;
use uuid::Uuid;

use super::services::{
    NewFile, Sent, Service, Web, content_type, download, is_text, read_text, redact, with_extension,
};
use crate::host::Requests;

pub const FETCH: &str = "uncut/fetch";
/// Where a call tells its grant.
pub const GRANT: &str = "uncut/grant";

const LARGEST_ANSWER: usize = 12 * 1024 * 1024;
const LARGEST_BODY: usize = 1024 * 1024;
const LONGEST_HEADER: usize = 1000;
const LONGEST_HEADER_NAME: usize = 64;
/// Headers that carry a key, or that the connection sets itself.
const REFUSED_HEADERS: [&str; 5] = [
    "cookie",
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
];
const REFUSED_IN_HEADERS: [&str; 5] = ["key", "token", "secret", "auth", "proxy-"];

/// What a call may do with a key.
pub struct Grant {
    pub plugin: String,
    pub service: Service,
    pub key: Secret,
    pub cancel: CancellationToken,
    /// The file it makes, without its extension. None: it may only read.
    pub out: Option<PathBuf>,
    /// Called right before each request that may cost something.
    pub sent: Sent,
}

struct Given {
    grant: Grant,
    saved: Mutex<Saved>,
}

enum Saved {
    Nothing,
    /// A download runs.
    Taken,
    File(NewFile),
}

type All = Arc<Mutex<HashMap<String, Arc<Given>>>>;

/// The grants of the calls that run.
#[derive(Clone)]
pub struct Grants {
    web: Arc<Web>,
    all: All,
}

/// Ends the grant when it goes away.
pub struct OpenGrant {
    pub token: String,
    given: Arc<Given>,
    all: All,
}

impl OpenGrant {
    /// The file that was saved, if any.
    pub fn end(self) -> Option<NewFile> {
        lock(&self.all).remove(&self.token);
        match std::mem::replace(&mut *lock(&self.given.saved), Saved::Taken) {
            Saved::File(file) => Some(file),
            Saved::Nothing | Saved::Taken => None,
        }
    }
}

impl Drop for OpenGrant {
    fn drop(&mut self) {
        lock(&self.all).remove(&self.token);
    }
}

impl Grants {
    pub fn new(web: Arc<Web>) -> Self {
        Self {
            web,
            all: Arc::default(),
        }
    }

    pub fn open(&self, grant: Grant) -> OpenGrant {
        let token = Uuid::new_v4().to_string();
        let given = Arc::new(Given {
            grant,
            saved: Mutex::new(Saved::Nothing),
        });
        lock(&self.all).insert(token.clone(), Arc::clone(&given));
        OpenGrant {
            token,
            given,
            all: Arc::clone(&self.all),
        }
    }

    /// Answers what the plugins' programs ask.
    pub fn requests(&self) -> Requests {
        let grants = self.clone();
        Arc::new(move |plugin, method, asked| {
            if method != FETCH {
                return None;
            }
            let (grants, plugin) = (grants.clone(), plugin.to_string());
            Some(Box::pin(
                async move { grants.answer(&plugin, &asked).await },
            ))
        })
    }

    async fn answer(&self, plugin: &str, asked: &Value) -> Result<Value, String> {
        let token = asked.get("grant").and_then(Value::as_str);
        let given = token.and_then(|token| lock(&self.all).get(token).cloned());
        let given = given.filter(|given| given.grant.plugin == plugin);
        let given = given.ok_or(
            "This request has no grant from Uncut: only a generator's call may use uncut/fetch, \
             until it ends.",
        )?;
        let grant = &given.grant;
        let cancelled = || "The generation was cancelled.".to_string();
        if grant.cancel.is_cancelled() {
            return Err(cancelled());
        }
        tokio::select! {
            answer = self.fetch(&given, asked) => {
                answer.map_err(|problem| redact(&problem, &grant.key))
            }
            () = grant.cancel.cancelled() => Err(cancelled()),
        }
    }

    async fn fetch(&self, given: &Given, asked: &Value) -> Result<Value, String> {
        let Asked {
            request,
            may_cost,
            extension,
        } = self.read(given, asked)?;
        let grant = &given.grant;
        if may_cost {
            (grant.sent)();
        }
        let response = self.web.send(&grant.service, &grant.key, request).await?;
        if let Some(extension) = extension
            && response.status().is_success()
            && !is_text(&response)
        {
            return save(given, response, &extension).await;
        }
        let (status, kind) = (
            response.status().as_u16(),
            content_type(&response).to_string(),
        );
        let text = read_text(&grant.service, response, LARGEST_ANSWER, "over 12 MB").await?;
        Ok(json!({ "status": status, "contentType": kind, "text": redact(&text, &grant.key) }))
    }

    fn read(&self, given: &Given, asked: &Value) -> Result<Asked, String> {
        let grant = &given.grant;
        let url = asked.get("url").and_then(Value::as_str).unwrap_or_default();
        let url: Url = grant
            .service
            .base
            .join(url)
            .map_err(|_| "url isn't a URL.")?;
        let method = match asked.get("method").map(Value::as_str) {
            None | Some(Some("GET")) => Method::GET,
            Some(Some("POST")) => Method::POST,
            Some(Some("DELETE")) => Method::DELETE,
            _ => return Err("method is GET, POST or DELETE.".into()),
        };
        let may_cost = method != Method::GET;
        if may_cost && grant.out.is_none() {
            return Err("This call may only read (GET), not make anything.".into());
        }
        let mut request = self.web.request(method, url)?.headers(headers(asked)?);
        if let Some(body) = asked.get("body") {
            let body = body.as_str();
            let body = body.ok_or("body must be a string (JSON.stringify it).")?;
            if !may_cost {
                return Err("A GET has no body.".into());
            }
            if body.len() > LARGEST_BODY {
                return Err("body is over 1 MB.".into());
            }
            request = request.body(body.to_string());
        }
        Ok(Asked {
            request,
            may_cost,
            extension: extension(given, asked)?,
        })
    }
}

struct Asked {
    request: RequestBuilder,
    may_cost: bool,
    /// Of the file to save the answer in.
    extension: Option<String>,
}

fn headers(asked: &Value) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    let Some(asked) = asked.get("headers") else {
        return Ok(headers);
    };
    let asked = asked.as_object();
    let asked = asked.ok_or("headers must be an object of strings.")?;
    for (name, value) in asked {
        let value = value.as_str().filter(|value| value.len() <= LONGEST_HEADER);
        let value = value.and_then(|value| HeaderValue::from_str(value).ok());
        let name = Some(name.to_ascii_lowercase()).filter(|name| is_allowed(name));
        let name = name.and_then(|name| HeaderName::from_bytes(name.as_bytes()).ok());
        if let (Some(name), Some(value)) = (name, value) {
            headers.insert(name, value);
        }
    }
    Ok(headers)
}

fn is_allowed(name: &str) -> bool {
    let is_plain = name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    is_plain
        && name.len() <= LONGEST_HEADER_NAME
        && !REFUSED_HEADERS.contains(&name)
        && !REFUSED_IN_HEADERS.iter().any(|part| name.contains(part))
}

fn extension(given: &Given, asked: &Value) -> Result<Option<String>, String> {
    let Some(asked) = asked.get("save") else {
        return Ok(None);
    };
    let is_extension = |text: &&str| {
        let is_part = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        (2..=4).contains(&text.len()) && text.bytes().all(is_part)
    };
    let extension = asked.as_str().filter(is_extension);
    let extension = extension.ok_or("save is the file's extension, e.g. mp3.")?;
    if given.grant.out.is_none() {
        return Err("This call doesn't make a file, so nothing can be saved.".into());
    }
    match &*lock(&given.saved) {
        Saved::Nothing => Ok(Some(extension.to_string())),
        Saved::Taken | Saved::File(_) => {
            Err("This call saved its file already (one a call).".into())
        }
    }
}

/// One file a call: the place is taken before the download begins.
async fn save(given: &Given, response: Response, extension: &str) -> Result<Value, String> {
    let grant = &given.grant;
    let out = grant
        .out
        .as_deref()
        .ok_or("This call doesn't make a file.")?;
    {
        let mut saved = lock(&given.saved);
        if !matches!(*saved, Saved::Nothing) {
            return Err("This call saved its file already (one a call).".into());
        }
        *saved = Saved::Taken;
    }
    let (status, kind) = (
        response.status().as_u16(),
        content_type(&response).to_string(),
    );
    let path = with_extension(out, extension);
    let file = match download(&grant.service, response, path.clone()).await {
        Ok(file) => file,
        Err(problem) => {
            *lock(&given.saved) = Saved::Nothing;
            return Err(problem);
        }
    };
    let bytes = std::fs::metadata(&path).map(|about| about.len());
    *lock(&given.saved) = Saved::File(file);
    Ok(json!({
        "status": status,
        "contentType": kind,
        "file": path,
        "bytes": bytes.unwrap_or_default(),
    }))
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}
