//! Files from the web that an agent asks for: pictures, videos, sounds and fonts.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use percent_encoding::percent_decode_str;
use regex::Regex;
use reqwest::Response;
use reqwest::header::{ACCEPT, CONTENT_LENGTH, HeaderMap, HeaderValue, LOCATION, USER_AGENT};
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;
use uncut_agent::hosts::{DownloadAsked, Downloaded};
use uncut_compat::text::decomposed_to_plain;
use uncut_compat::trouble;
use uncut_media::remote::{MOST_REDIRECTS, reason_of};
use uncut_scene::{FONT_ENDINGS, family_in};
use uncut_store::folder_in_project;
use url::Url;

use crate::sounds::web::{Web, content_type};
use crate::whole_files::link_new;

const MB: u64 = 1024 * 1024;
const LARGEST: u64 = 300 * MB;
const LARGEST_FONT: u64 = 2 * MB;
const LONGEST_NAME: usize = 80;
const MOST_WITH_ONE_NAME: usize = 999;
const AGENT: HeaderValue = HeaderValue::from_static("Mozilla/5.0 (Macintosh) Uncut");
const WANTED: HeaderValue = HeaderValue::from_static("image/*,video/*,audio/*;q=0.9,*/*;q=0.5");

const KINDS: [(&str, &str); 31] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
    ("image/svg+xml", "svg"),
    ("image/avif", "avif"),
    ("video/mp4", "mp4"),
    ("video/quicktime", "mov"),
    ("video/webm", "webm"),
    ("audio/mpeg", "mp3"),
    ("audio/mp3", "mp3"),
    ("audio/wav", "wav"),
    ("audio/x-wav", "wav"),
    ("audio/wave", "wav"),
    ("audio/mp4", "m4a"),
    ("audio/x-m4a", "m4a"),
    ("audio/aac", "aac"),
    ("audio/ogg", "ogg"),
    ("audio/flac", "flac"),
    ("font/woff2", "woff2"),
    ("font/woff", "woff"),
    ("font/ttf", "ttf"),
    ("font/otf", "otf"),
    ("font/sfnt", "ttf"),
    ("application/font-woff", "woff"),
    ("application/font-woff2", "woff2"),
    ("application/x-font-woff", "woff"),
    ("application/x-font-ttf", "ttf"),
    ("application/x-font-otf", "otf"),
    ("application/x-font-opentype", "otf"),
    ("application/vnd.ms-opentype", "otf"),
];
/// Servers of files often don't know what they send.
const UNKNOWN_KINDS: [&str; 3] = ["application/octet-stream", "binary/octet-stream", ""];

/// What must not be in a picture that comes from somebody else.
static ACTIVE_SVG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)<script|<foreignObject|<!DOCTYPE|<!ENTITY|\son[a-z]+\s*=|javascript:|(?:xlink:)?href\s*=\s*["']\s*(?:https?:|//|file:|data:text)|@import|url\(\s*["']?\s*(?:https?:|//)"#,
    )
    .expect("a valid pattern")
});
static SVG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<svg[\s>]").expect("a valid pattern"));

/// The file is whole and known to be what it says when it gets its name. The text of a problem is
/// for the agent.
pub(super) async fn download(web: &Web, asked: DownloadAsked) -> Result<Downloaded, String> {
    let work = asked.work.clone();
    tokio::select! {
        done = fetch(web, asked) => done,
        () = work.cancelled() => Err("Cancelled.".into()),
    }
}

async fn fetch(web: &Web, asked: DownloadAsked) -> Result<Downloaded, String> {
    let (response, url) = follow(web, &asked.url).await?;
    let host = host_of(&url);
    let status = response.status().as_u16();
    if status != 200 {
        let path = cut(url.path(), 120);
        return Err(format!("{host} answered {status} for {path}."));
    }
    let kind = content_type(&response);
    let ending = ending_of(&kind, &url).ok_or_else(|| not_media(&host, &kind))?;
    let most = LARGEST.min(asked.most_bytes);
    let length = response.headers().get(CONTENT_LENGTH);
    let length = length.and_then(|length| length.to_str().ok()?.parse::<u64>().ok());
    if let Some(length) = length.filter(|length| *length > most) {
        let (length, most) = ((length + MB / 2) / MB, most / MB);
        return Err(format!(
            "The file is {length} MB; media_download takes at most {most} MB now."
        ));
    }
    let name = asked.name.as_deref().map(str::trim);
    let name = name.filter(|name| !name.is_empty()).map(str::to_owned);
    let stem = safe_name(&name.unwrap_or_else(|| name_in(&url)));
    let part_of = |problem: String| {
        let path = cut(url.path(), 80);
        format!("Couldn't download {host}{path}: {problem}")
    };
    let place = folder_in_project(&asked.folder, "media/downloads");
    let place = place.map_err(|error| part_of(trouble::reason(&error)))?;
    let (part, bytes) = write(response, &place, most).await.map_err(part_of)?;
    let folder = asked.folder;
    let saving = tokio::task::spawn_blocking(move || {
        let problem = wrong_bytes(part.path(), ending);
        problem.map_or(Ok(()), |problem| Err((false, problem)))?;
        if FONT_ENDINGS.contains(&ending) {
            let saved = save_font(&part, bytes, &folder, &stem, ending);
            return saved.map_err(|problem| (true, problem));
        }
        let named = |number| match number {
            1 => format!("{stem}.{ending}"),
            number => format!("{stem} {number}.{ending}"),
        };
        let path = save(&part, &place, named).map_err(|problem| (false, problem))?;
        Ok((path, None))
    });
    let saved = saving.await.map_err(|_| part_of(trouble::CRASHED.into()))?;
    let (path, family) = saved.map_err(|(is_whole_text, problem)| {
        if is_whole_text {
            problem
        } else {
            part_of(problem)
        }
    })?;
    Ok(Downloaded {
        path,
        bytes,
        kind: if kind.is_empty() {
            ending.to_owned()
        } else {
            kind
        },
        url: url.into(),
        family,
    })
}

/// Each address on the way is checked like the first.
pub(crate) async fn follow(web: &Web, asked: &str) -> Result<(Response, Url), String> {
    let shown = cut(asked, 200);
    let url = Url::parse(asked).map_err(|_| format!("{shown} isn't a web address."));
    let mut url = url?;
    let headers = HeaderMap::from_iter([(USER_AGENT, AGENT), (ACCEPT, WANTED)]);
    for hop in 0.. {
        let host = host_of(&url);
        let response = web.get(url.clone(), headers.clone()).await;
        let response =
            response.map_err(|problem| format!("Couldn't download {host}: {problem}"))?;
        let status = response.status();
        if !status.is_redirection() {
            return Ok((response, url));
        }
        let next = response.headers().get(LOCATION);
        let next = next.and_then(|next| next.to_str().ok());
        let next = next
            .and_then(|next| url.join(next).ok())
            .ok_or_else(|| format!("{host} answered {} with nowhere to go.", status.as_u16()))?;
        if hop >= MOST_REDIRECTS {
            break;
        }
        url = next;
    }
    Err(format!("Too many redirects from {shown}."))
}

pub(crate) fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

pub(crate) fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

pub(crate) fn ending_of(kind: &str, url: &Url) -> Option<&'static str> {
    let known = KINDS.iter().find(|(known, _)| *known == kind);
    if let Some((_, ending)) = known {
        return Some(ending);
    }
    if !UNKNOWN_KINDS.contains(&kind) {
        return None;
    }
    let ending = Path::new(url.path()).extension()?.to_str()?;
    let ending = ending.to_ascii_lowercase();
    let ending = if ending == "jpeg" { "jpg" } else { &ending };
    let mut endings = KINDS.iter().map(|(_, ending)| *ending);
    endings.find(|known| *known == ending)
}

fn not_media(host: &str, kind: &str) -> String {
    let sent = if kind.is_empty() {
        "a file of no type"
    } else {
        kind
    };
    let hint = if kind == "text/html" {
        " (that's a web page: find the file's own address in it)"
    } else {
        ""
    };
    format!("{host} sent {sent}, not a picture, video or sound (or a font file){hint}.")
}

/// The last part of the address, without its ending.
pub(crate) fn name_in(url: &Url) -> String {
    let last = url.path().rsplit('/').next().unwrap_or_default();
    let last = percent_decode_str(last).decode_utf8_lossy().into_owned();
    match last.rsplit_once('.') {
        Some((name, ending))
            if (1..=5).contains(&ending.len())
                && ending.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            name.to_owned()
        }
        _ => last,
    }
}

/// Letters, digits, spaces, dots, dashes and underscores.
pub(crate) fn safe_name(raw: &str) -> String {
    let is_accent = |letter: &char| ('\u{300}'..='\u{36f}').contains(letter);
    let mut name = String::new();
    for letter in decomposed_to_plain(raw)
        .chars()
        .filter(|one| !is_accent(one))
    {
        if letter.is_ascii_alphanumeric() || " ._".contains(letter) {
            name.push(letter);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let is_edge = |letter: char| letter == '.' || letter == '-' || letter.is_whitespace();
    let name = cut(name.trim_matches(is_edge), LONGEST_NAME);
    if name.is_empty() {
        "download".into()
    } else {
        name
    }
}

pub(crate) async fn write(
    mut response: Response,
    folder: &Path,
    most: u64,
) -> Result<(NamedTempFile, u64), String> {
    let failed = |error: std::io::Error| trouble::reason(&error);
    let part = tempfile::Builder::new()
        .prefix(".")
        .suffix(".part")
        .tempfile_in(folder)
        .map_err(failed)?;
    let mut file = tokio::fs::File::from_std(part.as_file().try_clone().map_err(failed)?);
    let mut bytes = 0;
    while let Some(piece) = response.chunk().await.map_err(reason_of)? {
        bytes += piece.len() as u64;
        if bytes > most {
            return Err(format!("the file is over {} MB", most / MB));
        }
        file.write_all(&piece).await.map_err(failed)?;
    }
    file.flush().await.map_err(failed)?;
    if bytes == 0 {
        return Err("the file is empty".into());
    }
    Ok((part, bytes))
}

fn save(
    part: &NamedTempFile,
    folder: &Path,
    named: impl Fn(usize) -> String,
) -> Result<PathBuf, String> {
    readable_by_others(part).map_err(|error| trouble::reason(&error))?;
    for number in 1..=MOST_WITH_ONE_NAME {
        let target = folder.join(named(number));
        if link_new(part.path(), &target).map_err(|error| trouble::reason(&error))? {
            return Ok(target);
        }
    }
    Err("too many files have that name".into())
}

/// A temporary file is its owner's alone, a file of a project is like any other.
fn readable_by_others(part: &NamedTempFile) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = part.as_file();
        file.set_permissions(fs::Permissions::from_mode(0o644))?;
    }
    Ok(())
}

fn save_font(
    part: &NamedTempFile,
    bytes: u64,
    project: &Path,
    stem: &str,
    ending: &str,
) -> Result<(PathBuf, Option<String>), String> {
    if bytes > LARGEST_FONT {
        let size = bytes as f64 / MB as f64;
        return Err(format!(
            "the font file is {size:.1} MB; fonts over {} MB aren't used.",
            LARGEST_FONT / MB
        ));
    }
    let family = family_in(part.path(), &format!("{stem}.{ending}"));
    let family = family.map_err(|problem| format!("{problem}."))?;
    let place = folder_in_project(project, "fonts").map_err(|error| trouble::reason(&error))?;
    let named = |number| match number {
        1 => format!("{stem}.{ending}"),
        number => format!("{stem}-{number}.{ending}"),
    };
    Ok((save(part, &place, named)?, Some(family)))
}

/// Why a file isn't what its type says, by its first bytes. A text playlist or a web page labelled
/// as a video is refused, and so is a drawing that does more than draw.
pub(crate) fn wrong_bytes(file: &Path, ending: &str) -> Option<String> {
    let Ok(bytes) = first_bytes(file, ending) else {
        return Some("the file couldn't be read".into());
    };
    if ending == "svg" {
        let text = String::from_utf8_lossy(&bytes);
        if !SVG.is_match(&text) {
            return Some("the file isn't an SVG".into());
        }
        let is_active = ACTIVE_SVG.is_match(&text);
        return is_active
            .then(|| "the SVG has scripts or outside references; find a PNG of it".to_owned());
    }
    let kind = ending.to_uppercase();
    (!has_signature(&bytes, ending))
        .then(|| format!("the file's content isn't {kind} (it may be a web page or a playlist)"))
}

fn first_bytes(file: &Path, ending: &str) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let most = if ending == "svg" { LARGEST } else { 16 };
    let mut bytes = Vec::new();
    fs::File::open(file)?.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn has_signature(bytes: &[u8], ending: &str) -> bool {
    let at = |offset: usize, signature: &[u8]| {
        let found = bytes.get(offset..offset + signature.len());
        found == Some(signature)
    };
    let pair = |mask: u8| bytes.len() > 1 && bytes[0] == 0xff && bytes[1] & mask == mask;
    match ending {
        "png" => at(0, b"\x89PNG"),
        "jpg" => at(0, b"\xff\xd8\xff"),
        "gif" => at(0, b"GIF8"),
        "webp" => at(0, b"RIFF") && at(8, b"WEBP"),
        "avif" | "mp4" | "m4a" => at(4, b"ftyp"),
        "mov" => [b"ftyp", b"moov", b"wide", b"mdat", b"free"]
            .iter()
            .any(|name| at(4, *name)),
        "webm" => at(0, b"\x1a\x45\xdf\xa3"),
        "mp3" => at(0, b"ID3") || pair(0xe0),
        "aac" => pair(0xf0),
        "wav" => at(0, b"RIFF") && at(8, b"WAVE"),
        "ogg" => at(0, b"OggS"),
        "flac" => at(0, b"fLaC"),
        "ttf" => at(0, b"\0\x01\0\0") || at(0, b"true") || at(0, b"ttcf"),
        "otf" => at(0, b"OTTO") || at(0, b"\0\x01\0\0"),
        "woff" => at(0, b"wOFF"),
        "woff2" => at(0, b"wOF2"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;
    use tokio_util::sync::CancellationToken;
    use uncut_media::remote::Reach;
    use uncut_store::LeadsOut;

    use super::*;

    const PNG: &str = "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n";

    const WEB_FONT: &[u8] = include_bytes!("../../../uncut-scene/tests/fonts/nameless.woff2");

    /// Answers each address with what follows, and hangs up.
    fn serve(answers: &'static [(&'static str, &'static str, usize)]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, answers);
            }
        });
        address
    }

    fn answer(mut stream: TcpStream, answers: &[(&str, &str, usize)]) {
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let first = lines.next().unwrap().unwrap();
        while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
        let path = first.split(' ').nth(1).unwrap();
        let (_, head, padding) = answers.iter().find(|(known, ..)| *known == path).unwrap();
        let mut bytes = format!("{head}Connection: close\r\n\r\n").into_bytes();
        if *padding > 0 {
            bytes.extend(b"\x89PNG");
            bytes.resize(bytes.len() + padding, 0);
        }
        if head.contains("font/woff2") {
            bytes.extend(WEB_FONT);
        }
        let _ = stream.write_all(&bytes);
    }

    async fn get(project: &TempDir, url: String) -> Result<Downloaded, String> {
        let asked = DownloadAsked {
            url,
            folder: project.path().into(),
            name: None,
            most_bytes: MB,
            work: CancellationToken::new(),
        };
        download(&Web::new(Reach::LoopbackAsPublic), asked).await
    }

    fn downloads_of(project: &TempDir) -> Vec<String> {
        let folder = fs::read_dir(project.path().join("media/downloads"));
        let files = folder.into_iter().flatten().flatten();
        let names = files.map(|file| file.file_name().to_string_lossy().into_owned());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn a_web_font_goes_to_the_fonts_of_the_project() {
        const FONT: &str = "HTTP/1.1 200 OK\r\nContent-Type: font/woff2\r\n";
        let project = tempfile::tempdir().unwrap();
        let address = serve(&[("/Geist-Medium.woff2", FONT, 0)]);
        let got = get(&project, format!("{address}/Geist-Medium.woff2")).await;
        let got = got.unwrap();
        assert_eq!(got.family.as_deref(), Some("Geist"));
        assert!(got.path.ends_with("fonts/Geist-Medium.woff2"));
        assert!(uncut_scene::Fonts::load(&[got.path]).has("Geist"));
    }

    #[tokio::test]
    async fn a_file_that_is_too_large_leaves_nothing() {
        const SAID: &str =
            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 5242880\r\n";
        let server = serve(&[("/said.png", SAID, 1), ("/unsaid.png", PNG, 3 << 20)]);
        let project = tempfile::tempdir().unwrap();
        let said = get(&project, format!("{server}/said.png")).await;
        let said = said.unwrap_err();
        assert!(
            said.contains("5 MB; media_download takes at most 1 MB"),
            "{said}"
        );
        let unsaid = get(&project, format!("{server}/unsaid.png")).await;
        let unsaid = unsaid.unwrap_err();
        assert!(unsaid.contains("the file is over 1 MB"), "{unsaid}");
        assert!(downloads_of(&project).is_empty());
    }

    #[tokio::test]
    async fn a_redirect_is_followed_to_public_addresses_only() {
        const TO_FILE: &str = "HTTP/1.1 302 Found\r\nLocation: /logo.png\r\n";
        const TO_PRIVATE: &str = "HTTP/1.1 302 Found\r\nLocation: http://10.0.0.1/logo.png\r\n";
        const TO_DISK: &str = "HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\n";
        const TO_ITSELF: &str = "HTTP/1.1 302 Found\r\nLocation: /round\r\n";
        let server = serve(&[
            ("/logo.png", PNG, 100),
            ("/moved", TO_FILE, 0),
            ("/private", TO_PRIVATE, 0),
            ("/disk", TO_DISK, 0),
            ("/round", TO_ITSELF, 0),
        ]);
        let project = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let kept = get(&project, format!("{server}/moved")).await.unwrap();
            assert_eq!(kept.url, format!("{server}/logo.png"));
            assert_eq!(kept.bytes, 104);
        }
        for (path, words) in [
            ("private", "is a private or local address"),
            ("disk", "isn't https"),
            ("round", "Too many redirects"),
        ] {
            let refused = get(&project, format!("{server}/{path}")).await;
            let refused = refused.unwrap_err();
            assert!(refused.contains(words), "{path}: {refused}");
        }
        assert_eq!(downloads_of(&project), ["logo 2.png", "logo.png"]);
    }

    #[test]
    fn names_are_safe_on_a_disk() {
        for (raw, name) in [
            ("Argent logo", "Argent logo"),
            ("../../etc/passwd", "etc-passwd"),
            ("Żółw", "Zo-w"),
            ("a//b??c", "a-b-c"),
            (" .hidden. ", "hidden"),
            ("???", "download"),
            ("", "download"),
        ] {
            assert_eq!(safe_name(raw), name, "{raw}");
        }
        assert_eq!(safe_name(&"a".repeat(200)).len(), LONGEST_NAME);
    }

    #[test]
    fn a_file_is_named_by_its_address() {
        let name = |url: &str| name_in(&Url::parse(url).unwrap());
        assert_eq!(name("https://a.b/x/My%20logo.png?x=1"), "My logo");
        assert_eq!(name("https://a.b/v1.toolong"), "v1.toolong");
        assert_eq!(name("https://a.b/"), "");
    }

    #[test]
    fn the_type_says_what_a_file_is_and_the_address_only_when_the_type_says_nothing() {
        let ending = |kind: &str, url: &str| ending_of(kind, &Url::parse(url).unwrap());
        assert_eq!(ending("image/png", "https://a.b/x.mp4"), Some("png"));
        assert_eq!(ending("", "https://a.b/x.JPEG"), Some("jpg"));
        assert_eq!(ending("application/octet-stream", "https://a.b/x"), None);
        assert_eq!(
            ending("application/octet-stream", "https://a.b/x.exe"),
            None
        );
        assert_eq!(ending("text/html", "https://a.b/x.png"), None);
    }

    #[test]
    fn a_drawing_with_scripts_or_outside_references_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("logo.svg");
        let problem = |svg: &str| {
            fs::write(&file, svg).unwrap();
            wrong_bytes(&file, "svg")
        };
        assert_eq!(
            problem("<svg viewBox='0 0 1 1'><path d='M0 0'/></svg>"),
            None
        );
        for active in [
            "<svg><script>1</script></svg>",
            "<svg onload = 'x()'></svg>",
            "<svg><image href='https://a.b/c.png'/></svg>",
            "<svg><image xlink:href=\"file:///etc/passwd\"/></svg>",
            "<!DOCTYPE svg [<!ENTITY a 'b'>]><svg></svg>",
            "<svg><style>@import 'x'</style></svg>",
            "<svg><rect fill='url( //a.b/c)'/></svg>",
        ] {
            assert!(problem(active).is_some(), "{active}");
        }
        assert_eq!(problem("hello").as_deref(), Some("the file isn't an SVG"));
        let late = format!("<svg>{}<script/></svg>", " ".repeat(6 << 20));
        assert!(problem(&late).is_some());
    }

    #[test]
    fn a_page_that_says_it_is_a_video_is_refused() {
        assert!(!has_signature(b"<!doctype html><html>", "mp4"));
        assert!(!has_signature(b"#EXTM3U\n#EXT-X-VERS", "mp3"));
        assert!(has_signature(b"\0\0\0\x20ftypisom", "mp4"));
        assert!(!has_signature(b"", "png"));
    }

    #[test]
    fn a_folder_that_leads_out_of_the_project_gets_nothing() {
        let (project, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        symlink(outside.path(), project.path().join("media")).unwrap();
        let place = folder_in_project(project.path(), "media/downloads");
        assert!(LeadsOut::is_why(&place.unwrap_err()));
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        symlink(outside.path().join("gone"), project.path().join("fonts")).unwrap();
        assert!(folder_in_project(project.path(), "fonts").is_err());
    }
}
