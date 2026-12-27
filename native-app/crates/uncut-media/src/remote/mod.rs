//! Files on a server, read by byte ranges.

mod blocks;
mod reach;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{
    ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_RANGE, ETAG, HeaderMap, HeaderName,
    IF_RANGE, LAST_MODIFIED, LOCATION, RANGE,
};
use tempfile::NamedTempFile;
use url::Url;

use crate::bytes::ByteSource;
use crate::{MediaError, Token};
use blocks::Blocks;
pub use reach::{Reach, client, is_public, reason_of};
use uncut_compat::trouble;

pub const MOST_REDIRECTS: usize = 5;
/// The most that is fetched when a tool needs the whole file.
const LARGEST_COPY: u64 = 1024 * 1024 * 1024;
const COPIED_AT_ONCE: usize = 8 * 1024 * 1024;
/// For one range, with its bytes.
const LONGEST_ANSWER: Duration = Duration::from_secs(30);

static CLIENTS: LazyLock<Mutex<HashMap<Reach, Client>>> = LazyLock::new(Mutex::default);

/// A file on a server. Its length and version are those of the first answer: a file that changes
/// fails instead of mixing two versions.
pub struct RemoteBytes {
    client: Client,
    reach: Reach,
    token: Option<Token>,
    asked: Url,
    /// Where redirects led.
    place: Mutex<Url>,
    len: u64,
    version: Version,
    blocks: Mutex<Blocks>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Version {
    tag: Option<String>,
    changed: Option<String>,
}

impl Version {
    fn of(headers: &HeaderMap) -> Self {
        Self {
            tag: text(headers, ETAG),
            changed: text(headers, LAST_MODIFIED),
        }
    }

    /// Only a strong tag tells that the bytes are the same.
    fn strong_tag(&self) -> Option<&str> {
        self.tag.as_deref().filter(|tag| !tag.starts_with("W/"))
    }
}

/// One checked answer.
struct Part {
    bytes: Vec<u8>,
    total: u64,
    version: Version,
}

impl RemoteBytes {
    /// Asks for the first bytes, which tell the length.
    pub fn open(url: &str, token: Option<Token>, reach: Reach) -> Result<Self, MediaError> {
        let asked = Url::parse(url).map_err(|_| unreadable("the file's address isn't a URL"))?;
        let mut file = Self {
            client: client_for(reach)?,
            reach,
            token,
            place: Mutex::new(asked.clone()),
            asked,
            len: 0,
            version: Version::default(),
            blocks: Mutex::default(),
        };
        if let Some(first) = file.fetch(0..blocks::SIZE as u64, None)? {
            file.len = first.total;
            file.version = first.version;
            lock(&file.blocks).put(0, first.bytes);
        }
        Ok(file)
    }

    /// None for an empty file. `known` is what the file was when it was opened.
    fn fetch(
        &self,
        range: Range<u64>,
        known: Option<(u64, &Version)>,
    ) -> Result<Option<Part>, MediaError> {
        let place = lock(&self.place).clone();
        let answer = match self.ask(place.clone(), &range, known) {
            Err(Asked::Refused(_)) if place != self.asked => {
                self.ask(self.asked.clone(), &range, known)
            }
            answer => answer,
        };
        let (place, response) = answer.map_err(Asked::into_error)?;
        *lock(&self.place) = place;
        read_part(response, &range, known)
    }

    /// Follows redirects by hand, each address checked. The token goes to the host it is for.
    fn ask(
        &self,
        mut url: Url,
        range: &Range<u64>,
        known: Option<(u64, &Version)>,
    ) -> Result<(Url, Response), Asked> {
        for _ in 0..=MOST_REDIRECTS {
            if let Some(problem) = self.reach.problem(&url) {
                return Err(Asked::Failed(unreadable(problem)));
            }
            let is_elsewhere = url.origin() != self.asked.origin();
            if is_elsewhere && self.token.is_some() {
                let problem = "the server points at another server";
                return Err(Asked::Failed(unreadable(problem)));
            }
            let response = self.send(&url, range, known)?;
            let status = response.status();
            if !status.is_redirection() || status == StatusCode::NOT_MODIFIED {
                return match status.as_u16() {
                    401 | 403 | 404 | 410 => Err(Asked::Refused(status)),
                    _ => Ok((url, response)),
                };
            }
            let next = text(response.headers(), LOCATION);
            let next = next.and_then(|next| url.join(&next).ok());
            url = next.ok_or_else(|| {
                Asked::Failed(unreadable("the server redirected without saying where"))
            })?;
        }
        let problem = format!("the server redirected more than {MOST_REDIRECTS} times");
        Err(Asked::Failed(unreadable(problem)))
    }

    /// Once more when the connection was dropped: asking for bytes changes nothing.
    fn send(
        &self,
        url: &Url,
        range: &Range<u64>,
        known: Option<(u64, &Version)>,
    ) -> Result<Response, Asked> {
        let once = || {
            let last = range.end - 1;
            let mut request = self
                .client
                .get(url.clone())
                .header(RANGE, format!("bytes={}-{last}", range.start))
                .header(ACCEPT_ENCODING, "identity");
            if let Some(Token(token)) = &self.token {
                request = request.header(AUTHORIZATION, format!("Bearer {token}"));
            }
            if let Some(tag) = known.and_then(|(_, version)| version.strong_tag()) {
                request = request.header(IF_RANGE, tag);
            }
            request.send()
        };
        let answer = once().or_else(|error| {
            if error.is_timeout() {
                Err(error)
            } else {
                once()
            }
        });
        answer.map_err(|error| {
            let reason = reason_of(error);
            Asked::Failed(unreadable(format!("couldn't reach the server: {reason}")))
        })
    }

    fn block(&self, number: u64) -> io::Result<std::sync::Arc<[u8]>> {
        let size = blocks::SIZE as u64;
        let mut blocks = lock(&self.blocks);
        if let Some(block) = blocks.get(number) {
            return Ok(block);
        }
        let last = self.len.div_ceil(size);
        let count = blocks.worth_fetching(number).min(last - number);
        drop(blocks);
        let end = (number + count).saturating_mul(size).min(self.len);
        let range = number * size..end;
        let part = self.fetch(range, Some((self.len, &self.version)));
        let part = part.map_err(|error| io::Error::other(error.to_string()))?;
        let bytes = part.map(|part| part.bytes).unwrap_or_default();
        let mut blocks = lock(&self.blocks);
        for (number, chunk) in (number..).zip(bytes.chunks(blocks::SIZE)) {
            blocks.put(number, chunk.to_vec());
        }
        blocks
            .get(number)
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }

    /// The whole file on this computer, for the tools that open only files. Gone when it is
    /// dropped. Keeps the extension, which tells ffmpeg how to read a picture.
    pub fn copy(&self) -> Result<NamedTempFile, MediaError> {
        if self.len > LARGEST_COPY {
            return Err(MediaError::unsupported(
                "the file is over 1 GB, too large to read on a server without an index",
            ));
        }
        let extension = extension_of(&self.asked);
        let mut copy = tempfile::Builder::new()
            .prefix("uncut-remote-")
            .suffix(&extension)
            .tempfile()?;
        let mut at = 0;
        while at < self.len {
            let end = (at + COPIED_AT_ONCE as u64).min(self.len);
            let part = self.fetch(at..end, Some((self.len, &self.version)))?;
            let part = part.ok_or_else(changed)?;
            copy.write_all(&part.bytes)?;
            at = end;
        }
        copy.flush()?;
        Ok(copy)
    }
}

impl ByteSource for RemoteBytes {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if offset >= self.len || buffer.is_empty() {
            return Ok(0);
        }
        let size = blocks::SIZE as u64;
        let block = self.block(offset / size)?;
        let rest = block.get((offset % size) as usize..).unwrap_or_default();
        if rest.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let count = rest.len().min(buffer.len());
        buffer[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }
}

enum Asked {
    /// An address that a redirect gave may be good for a short time only.
    Refused(StatusCode),
    Failed(MediaError),
}

impl Asked {
    fn into_error(self) -> MediaError {
        match self {
            Self::Refused(StatusCode::NOT_FOUND | StatusCode::GONE) => {
                MediaError::NotFound("no such file on the server".into())
            }
            Self::Refused(status) => {
                unreadable(format!("the server {}", trouble::answered(status.as_u16())))
            }
            Self::Failed(error) => error,
        }
    }
}

/// Checks that the answer is the asked part of the known file before its bytes are used.
fn read_part(
    response: Response,
    range: &Range<u64>,
    known: Option<(u64, &Version)>,
) -> Result<Option<Part>, MediaError> {
    let headers = response.headers();
    match response.status() {
        StatusCode::PARTIAL_CONTENT => {}
        StatusCode::RANGE_NOT_SATISFIABLE if known.is_none() => {
            let is_empty = text(headers, CONTENT_RANGE).as_deref() == Some("bytes */0");
            return if is_empty {
                Ok(None)
            } else {
                Err(wrong_part())
            };
        }
        StatusCode::OK if known.is_some() => return Err(changed()),
        StatusCode::OK => {
            return Err(MediaError::unsupported(
                "the server doesn't send parts of files",
            ));
        }
        status => {
            let did = trouble::answered(status.as_u16());
            return Err(unreadable(format!("the server {did}")));
        }
    }
    if text(headers, CONTENT_ENCODING).is_some_and(|encoding| encoding != "identity") {
        return Err(unreadable("the server packs its files"));
    }
    let sent = text(headers, CONTENT_RANGE).and_then(|text| content_range(&text));
    let (sent, total) = sent.ok_or_else(wrong_part)?;
    if sent.start != range.start || sent.end != range.end.min(total) {
        return Err(wrong_part());
    }
    let version = Version::of(headers);
    if known.is_some_and(|(len, known)| len != total || *known != version) {
        return Err(changed());
    }
    let length = sent.end - sent.start;
    let mut bytes = Vec::with_capacity(length as usize);
    let read = response.take(length + 1).read_to_end(&mut bytes);
    read.map_err(|error| {
        unreadable(format!(
            "the server's answer broke off: {}",
            trouble::reason(&error)
        ))
    })?;
    if bytes.len() as u64 != length {
        return Err(wrong_part());
    }
    Ok(Some(Part {
        bytes,
        total,
        version,
    }))
}

/// ".mp4" for example. Nothing else of an address becomes part of a file name.
fn extension_of(url: &Url) -> String {
    let extension = url.path().rsplit_once('.').map_or("", |(_, end)| end);
    let is_plain = extension.bytes().all(|byte| byte.is_ascii_alphanumeric());
    match extension.len() {
        1..=5 if is_plain => format!(".{extension}"),
        _ => String::new(),
    }
}

/// "bytes 0-99/1000", as the bytes sent and the length of the file.
fn content_range(text: &str) -> Option<(Range<u64>, u64)> {
    let (sent, total) = text.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = sent.split_once('-')?;
    let total: u64 = total.trim().parse().ok()?;
    let (first, last): (u64, u64) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
    (first <= last && last < total).then(|| (first..last + 1, total))
}

fn client_for(reach: Reach) -> Result<Client, MediaError> {
    let mut clients = lock(&CLIENTS);
    if let Some(client) = clients.get(&reach) {
        return Ok(client.clone());
    }
    let client = reach::blocking_client(reach)
        .timeout(LONGEST_ANSWER)
        .build();
    let client = client.map_err(|error| unreadable(reason_of(error)))?;
    clients.insert(reach, client.clone());
    Ok(client)
}

fn text(headers: &HeaderMap, name: HeaderName) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_string)
}

fn unreadable(text: impl Into<String>) -> MediaError {
    MediaError::unreadable(text)
}

fn changed() -> MediaError {
    unreadable("the file changed on the server")
}

fn wrong_part() -> MediaError {
    unreadable("the server sent another part of the file than the one it was asked for")
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_takes_only_a_plain_extension() {
        let extension = |url| extension_of(&Url::parse(url).unwrap());
        assert_eq!(extension("https://example.com/a/b.mp4?x=1.exe"), ".mp4");
        for tricky in [
            "https://example.com/a.%2e%2e%2fetc",
            "https://example.com/a.b/../../c",
            "https://example.com/a.mp4%00",
            "https://example.com/",
        ] {
            assert_eq!(extension(tricky), "", "{tricky}");
        }
    }

    #[test]
    fn a_content_range_has_to_make_sense() {
        assert_eq!(content_range("bytes 0-99/1000"), Some((0..100, 1000)));
        for wrong in [
            "bytes 0-99/*",
            "bytes */1000",
            "bytes 5-4/1000",
            "bytes 0-1000/1000",
            "items 0-9/10",
            "bytes 0-18446744073709551615/18446744073709551615",
            "bytes -1-9/10",
        ] {
            assert_eq!(content_range(wrong), None, "{wrong}");
        }
    }
}
