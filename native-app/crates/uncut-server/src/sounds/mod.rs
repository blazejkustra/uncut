//! The sound library: Openverse and Freesound, the sounds that come with Uncut and the user's own
//! folders. Nothing goes out before the user searches, and only free sounds come back.

mod download;
mod effects;
mod folders;
mod limits;
mod music_app;
mod saving;
mod sources;
pub(crate) mod web;

use std::borrow::Cow;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use reqwest::header::HeaderValue;
use reqwest::{Response, StatusCode};
use serde_json::{Map, Value, json};
use uncut_compat::number::parse;
use uncut_compat::text::{trim, utf16_len};
use uncut_core::library::{
    BundledSound, Candidate, FOLDER_MODULE, Query, SoundKind, limit_sentence,
};
use uncut_media::MediaKind;
use uncut_media::probe::probe_file;
use uncut_media::remote::Reach;
use uncut_media::tools::Tools;
use uncut_plugins::generators::Keys;
use uncut_protocol::{
    AddedSound, Answer, KeyProvider, LibraryHit, LibraryKind, LibraryLicence, LibraryLimit,
    LibraryResult, LibrarySearch, LibrarySource, LibraryState, LimitScope, Refusal, SearchesLeft,
    SoundFolder,
};
use uncut_store::Secret;

use crate::refusals;
use crate::service::Core;
use folders::{Folders, Unusable};
use limits::{Limit, Limiter, MINUTE, Report};
use saving::{MediaFolder, stem_of};
use sources::{Found, PAGE_SIZE, Page, Sources, name_of, parse_id, word_of};
use web::{Unanswered, Web, content_type, may_be_sound, read};

const NO_PROJECT: &str = "No project is open";
const LONGEST_QUERY: usize = 200;
const LAST_PAGE: f64 = 50.0;
const SEARCHES_KEPT: usize = 200;
/// In milliseconds.
const SEARCH_KEPT_FOR: i64 = 30 * MINUTE;
const SOUNDS_KEPT: usize = 4000;
const LARGEST_ANSWER: usize = 4 * 1024 * 1024;

/// The time in milliseconds since 1970.
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub(crate) fn clock() -> Clock {
    Arc::new(|| jiff::Timestamp::now().as_millisecond())
}

/// Where sounds come from. The real sources, or servers of a test.
#[derive(Clone, Debug)]
pub struct SoundPlaces {
    pub openverse: String,
    pub freesound: String,
    pub reach: Reach,
    /// The folder that the Music app keeps its library in.
    pub music: Option<PathBuf>,
    /// How long a source may take to answer. It gets one more try of twice that.
    pub answer_within: Duration,
    /// How long a sound may take to come.
    pub download_within: Duration,
}

impl Default for SoundPlaces {
    fn default() -> Self {
        let other = std::env::var_os("UNCUT_MUSIC_LIBRARY_DIR").filter(|folder| !folder.is_empty());
        let music = || Some(std::env::home_dir()?.join("Music"));
        Self {
            openverse: "https://api.openverse.org".into(),
            freesound: "https://freesound.org".into(),
            reach: Reach::Public,
            music: other.map(PathBuf::from).or_else(music),
            answer_within: Duration::from_secs(30),
            download_within: Duration::from_secs(300),
        }
    }
}

pub(crate) struct Start<'a> {
    pub data_folder: &'a Path,
    pub places: SoundPlaces,
    pub keys: Keys,
    pub tools: Tools,
    pub clock: Clock,
}

pub(crate) struct Sounds {
    sources: Sources,
    web: Web,
    keys: Keys,
    tools: Tools,
    clock: Clock,
    answer_within: Duration,
    download_within: Duration,
    folders: Folders,
    memory: Mutex<Memory>,
}

/// What the sources said lately.
struct Memory {
    openverse: Limiter,
    freesound: Limiter,
    openverse_left: SearchesLeft,
    /// The pages that were asked for, the oldest first.
    pages: IndexMap<String, (i64, LibraryResult)>,
    /// Only these can be played: their addresses came from a search.
    sounds: IndexMap<String, Found>,
}

enum Said {
    Yes(Value),
    /// The source takes no more searches for now.
    Limited(Limit),
}

impl Memory {
    fn limiter(&mut self, source: LibrarySource) -> &mut Limiter {
        match source {
            LibrarySource::Openverse => &mut self.openverse,
            LibrarySource::Freesound => &mut self.freesound,
        }
    }

    fn remember(&mut self, sounds: &[Found]) {
        for sound in sounds {
            let id = id_of(&sound.hit);
            self.sounds.shift_remove(&id);
            self.sounds.insert(id, sound.clone());
        }
        let past = self.sounds.len().saturating_sub(SOUNDS_KEPT);
        self.sounds.drain(..past);
    }

    fn keep_page(&mut self, asked: String, at: i64, result: LibraryResult) {
        self.pages.insert(asked, (at, result));
        let past = self.pages.len().saturating_sub(SEARCHES_KEPT);
        self.pages.drain(..past);
    }
}

impl Sounds {
    /// Checks every address like the library does.
    pub fn web(&self) -> &Web {
        &self.web
    }

    pub fn new(start: Start) -> Self {
        let places = start.places;
        Self {
            folders: Folders::new(start.data_folder, places.music, Arc::clone(&start.clock)),
            web: Web::new(places.reach),
            sources: Sources {
                openverse: places.openverse,
                freesound: places.freesound,
                reach: places.reach,
            },
            keys: start.keys,
            tools: start.tools,
            clock: start.clock,
            answer_within: places.answer_within,
            download_within: places.download_within,
            memory: Mutex::new(Memory {
                openverse: Limiter::of(LibrarySource::Openverse),
                freesound: Limiter::of(LibrarySource::Freesound),
                openverse_left: SearchesLeft::default(),
                pages: IndexMap::new(),
                sounds: IndexMap::new(),
            }),
        }
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn limit(&self, source: LibrarySource) -> Option<LibraryLimit> {
        let now = (self.clock)();
        self.memory().limiter(source).limit(now).map(Limit::shown)
    }

    pub async fn state(&self) -> LibraryState {
        let mut sources = vec![LibrarySource::Openverse];
        if self.keys.has(KeyProvider::Freesound).await {
            sources.push(LibrarySource::Freesound);
        }
        LibraryState {
            sources,
            limit: self.limit(LibrarySource::Openverse),
        }
    }

    /// Searches in people's words: a famous name searches for what sounds like it, and letters that
    /// were held too long are tried once more without.
    pub async fn search(&self, asked: LibrarySearch) -> Result<LibraryResult, Refusal> {
        let source = asked.source.unwrap_or(LibrarySource::Openverse);
        let query = Query::new(&asked.query);
        let typed = query.text().to_owned();
        if typed.is_empty() {
            return Err(refused("bad-request", "Type what to search for."));
        }
        if utf16_len(&typed) > LONGEST_QUERY {
            let problem = format!("Searches are at most {LONGEST_QUERY} characters.");
            return Err(refused("bad-request", problem));
        }
        let number = asked.page.unwrap_or(1.0).floor().clamp(1.0, LAST_PAGE) as u32;
        let page = |query: &str| Page {
            kind: asked.kind,
            query: query.to_owned(),
            licence: asked.licence,
            length: asked.length,
            is_songs: asked.songs == Some(true),
            number,
        };
        let tag = query.alias.map(|alias| alias.tag);
        let tag = tag.filter(|_| source == LibrarySource::Freesound);
        let mut sent = query.online().to_owned();
        let mut result = self.page(source, &page(&sent), tag).await?;
        let shorter = without_held_letters(&typed);
        let has_nothing = result.limit.is_none() && result.hits.is_empty() && number == 1;
        let is_other = shorter.to_lowercase() != typed.to_lowercase();
        if has_nothing && query.alias.is_none() && is_other {
            result = self.page(source, &page(&shorter), None).await?;
            sent = shorter;
        }
        let ranked = match query.alias {
            Some(alias) => Query::new(&format!("{typed} {}", alias.online)),
            None => Query::new(&typed),
        };
        result.hits = in_order(result.hits, &ranked, asked.kind);
        result.searched = (sent.to_lowercase() != typed.to_lowercase()).then_some(sent);
        result.alias = query.alias.map(|alias| alias.name.to_owned());
        result.note = query.note();
        Ok(result)
    }

    /// One page of a source for the words as they are sent, from memory if it was asked for lately.
    async fn page(
        &self,
        source: LibrarySource,
        page: &Page,
        tag: Option<&str>,
    ) -> Result<LibraryResult, Refusal> {
        let asked = remembered_as(source, page, tag);
        if let Some(known) = self.known_page(source, &asked) {
            return Ok(known);
        }
        let key = self.key_of(source).await?;
        let url = self.sources.page_url(source, page, tag);
        let mut result = LibraryResult {
            hits: Vec::new(),
            total: 0.0,
            page: page.number.into(),
            pages: 0.0,
            source,
            cached: false,
            limit: None,
            left: None,
            searched: None,
            alias: None,
            note: None,
        };
        let answer = match self.ask(source, &url, key.as_ref()).await? {
            Said::Yes(answer) => answer,
            Said::Limited(limit) => {
                result.limit = Some(limit.shown());
                return Ok(result);
            }
        };
        let sounds = answer["results"].as_array().into_iter().flatten();
        let sounds = sounds.filter_map(|sound| self.sources.read(source, sound));
        let sounds: Vec<_> = sounds.collect();
        let number = |key: &str| answer[key].as_f64();
        let total = number("result_count").or_else(|| number("count"));
        result.total = total.unwrap_or(sounds.len() as f64);
        let pages = number("page_count");
        result.pages = pages.unwrap_or_else(|| (result.total / PAGE_SIZE as f64).ceil());
        result.hits = sounds.iter().map(|sound| sound.hit.clone()).collect();
        let mut memory = self.memory();
        memory.remember(&sounds);
        if source == LibrarySource::Openverse {
            let left = memory.openverse_left;
            result.left = (left != SearchesLeft::default()).then_some(left);
        }
        memory.keep_page(asked, (self.clock)(), result.clone());
        Ok(result)
    }

    fn known_page(&self, source: LibrarySource, asked: &str) -> Option<LibraryResult> {
        let limit = self.limit(source);
        let memory = self.memory();
        let (at, result) = memory.pages.get(asked)?;
        ((self.clock)() - at < SEARCH_KEPT_FOR).then(|| LibraryResult {
            cached: true,
            limit,
            ..result.clone()
        })
    }

    async fn key_of(&self, source: LibrarySource) -> Result<Option<Secret>, Refusal> {
        if source == LibrarySource::Openverse {
            return Ok(None);
        }
        let key = self.keys.get(KeyProvider::Freesound).await;
        let key = key.map_err(refusals::of_generate)?;
        let problem = "Add your Freesound key in Settings to search Freesound.";
        key.map(Some).ok_or_else(|| refused("no-key", problem))
    }

    /// One request that counts, read as JSON. The key is never part of a refusal.
    async fn ask(
        &self,
        source: LibrarySource,
        url: &str,
        key: Option<&Secret>,
    ) -> Result<Said, Refusal> {
        let now = (self.clock)();
        if let Err(limit) = self.memory().limiter(source).take(now) {
            return Ok(Said::Limited(limit));
        }
        let answer = match self.ask_within(self.answer_within, url, key).await {
            Err(Unanswered::InTime) => self.ask_within(self.answer_within * 2, url, key).await,
            answer => answer,
        };
        let name = name_of(source);
        let (status, report, body) = answer.map_err(|problem| {
            let mut reason = problem.into_reason();
            if let Some(key) = key {
                reason = reason.replace(key.reveal(), "[key]");
            }
            refused("network", format!("Couldn't reach {name}: {reason}"))
        })?;
        self.report(source, report);
        match status {
            StatusCode::TOO_MANY_REQUESTS => {
                let now = (self.clock)();
                let limit = self.memory().limiter(source).limit(now);
                Ok(Said::Limited(limit.unwrap_or(Limit {
                    scope: LimitScope::Minute,
                    until: now + MINUTE,
                })))
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(match source {
                LibrarySource::Freesound => {
                    let problem = "Freesound didn't accept your key. Check it in Settings.";
                    refused("refused", problem)
                }
                LibrarySource::Openverse => {
                    let status = status.as_u16();
                    refused("refused", format!("{name} refused the search ({status})."))
                }
            }),
            status if !status.is_success() => {
                let status = status.as_u16();
                Err(refused("refused", format!("{name} answered {status}.")))
            }
            _ => {
                let body = body
                    .ok_or_else(|| refused("refused", format!("{name}'s reply is too large.")))?;
                let json = serde_json::from_slice(&body);
                json.map(Said::Yes).map_err(|_| {
                    let problem = format!("{name} answered with something that isn't JSON.");
                    refused("refused", problem)
                })
            }
        }
    }

    async fn ask_within(
        &self,
        patience: Duration,
        url: &str,
        key: Option<&Secret>,
    ) -> Result<(StatusCode, Report, Option<Vec<u8>>), Unanswered> {
        let asking = async {
            let response = self.web.ask(url, key).await?;
            let status = response.status();
            let report = report_in(&response);
            let body = if status.is_success() {
                read(response, LARGEST_ANSWER).await?
            } else {
                None
            };
            Ok((status, report, body))
        };
        let answer = tokio::time::timeout(patience, asking).await;
        answer.unwrap_or(Err(Unanswered::InTime))
    }

    fn report(&self, source: LibrarySource, report: Report) {
        let now = (self.clock)();
        let mut memory = self.memory();
        match source {
            LibrarySource::Openverse => {
                memory.openverse_left = SearchesLeft {
                    minute: report.minute,
                    day: report.day,
                };
                memory.openverse.report(report, now);
            }
            LibrarySource::Freesound => {
                let only_refusals = Report {
                    minute: None,
                    day: None,
                    ..report
                };
                memory.freesound.report(only_refusals, now);
            }
        }
    }

    /// A sound of a recent search, or else asked for by its id.
    async fn sound(&self, id: &str) -> Result<Found, Refusal> {
        let known = self.memory().sounds.get(id).cloned();
        if let Some(known) = known {
            return Ok(known);
        }
        let (source, own_id) = parse_id(id).ok_or_else(|| {
            let ids = "openverse:<id>, freesound:<id> or sfx:<id>";
            refused(
                "bad-request",
                format!("\"{id}\" isn't a library id ({ids})."),
            )
        })?;
        let key = self.key_of(source).await?;
        let url = self.sources.sound_url(source, own_id);
        let answer = match self.ask(source, &url, key.as_ref()).await? {
            Said::Yes(answer) => answer,
            Said::Limited(limit) => {
                let is_daily = limit.scope == LimitScope::Day;
                let left = (limit.until - (self.clock)()) as f64;
                let problem = limit_sentence(name_of(source), is_daily, left);
                return Err(refused("limit", problem));
            }
        };
        let found = self.sources.read(source, &answer);
        let found = found.filter(|found| found.hit.id == own_id);
        let found = found.ok_or_else(|| {
            let name = name_of(source);
            let problem = format!("{name} has no CC0 or CC BY sound {own_id}.");
            refused("refused", problem)
        })?;
        self.memory().remember(std::slice::from_ref(&found));
        Ok(found)
    }

    /// Puts a sound into the project's folder. The project itself isn't changed.
    pub async fn add(
        self: &Arc<Self>,
        id: String,
        project: PathBuf,
    ) -> Result<AddedSound, Refusal> {
        let sounds = Arc::clone(self);
        if let Some(name) = id.strip_prefix("sfx:") {
            let name = name.to_owned();
            return in_background(move || add_bundled(&name, &project)).await;
        }
        if id.strip_prefix("folder:").is_some_and(is_file_id) {
            return in_background(move || sounds.add_own(&id, &project)).await;
        }
        let adding = async {
            let found = self.sound(&id).await?;
            self.download(&found, &project).await
        };
        let added = tokio::time::timeout(self.download_within, adding).await;
        added.unwrap_or_else(|_| {
            let problem = "Couldn't download the sound: it took too long";
            Err(refused("network", problem))
        })
    }

    fn add_own(&self, id: &str, project: &Path) -> Result<AddedSound, Refusal> {
        let found = self.folders.find(id.trim_start_matches("folder:"));
        let found = found.ok_or_else(|| {
            let problem = "That sound isn't in your folders any more. Rescan them in Folders.";
            refused("bad-request", problem)
        })?;
        let name = found.sound.name;
        let stem = stem_of(&name, "");
        let file = File::open(&found.path).map_err(|_| {
            let shown = found.path.display();
            refused("io", format!("{shown} is missing."))
        })?;
        let seconds = seconds_of(&self.tools, &found.path);
        let seconds = seconds
            .ok_or_else(|| refused("refused", format!("{name} isn't a sound Uncut can read.")))?;
        let path = copy_into(project, file, &stem, &found.sound.ext)?;
        let source = json!({
            "module": FOLDER_MODULE,
            "libraryId": id,
            "title": name,
            "origin": found.path,
            "folder": found.folder,
        });
        Ok(AddedSound {
            path,
            seconds,
            name,
            source: object(source),
        })
    }

    /// The sound of a recent search as its source sends it. None for any other sound.
    pub async fn preview(
        &self,
        id: &str,
        range: Option<&HeaderValue>,
    ) -> Option<Result<Response, String>> {
        let address = self.address_of(id)?;
        let asking = tokio::time::timeout(self.download_within, self.web.file(&address, range));
        let answer = asking.await.unwrap_or(Err("it took too long".into()));
        Some(answer.and_then(|answer| {
            let is_sound = !answer.status().is_success() || may_be_sound(&content_type(&answer));
            is_sound.then_some(answer).ok_or("it isn't a sound".into())
        }))
    }

    pub fn download_within(&self) -> Duration {
        self.download_within
    }

    /// Where the file of a sound from a recent search is.
    pub fn address_of(&self, id: &str) -> Option<String> {
        let memory = self.memory();
        let sound = memory.sounds.get(id)?;
        Some(sound.file_url.clone())
    }

    /// The file of a sound in one of the user's folders.
    pub fn file_of(&self, sound: &str) -> Option<PathBuf> {
        is_file_id(sound)
            .then(|| self.folders.find(sound))?
            .map(|found| found.path)
    }

    pub fn list_folders(&self, is_rescan: bool) -> Vec<SoundFolder> {
        self.folders.list(is_rescan)
    }

    pub fn add_folder(&self, path: &str) -> Result<Vec<SoundFolder>, Refusal> {
        self.folders.add(path).map_err(of_folders)
    }

    pub fn remove_folder(&self, id: &str) -> Result<Vec<SoundFolder>, Refusal> {
        self.folders.remove(id).map_err(of_folders)
    }
}

/// The file of a sound that comes with Uncut.
pub(crate) fn effect_file(name: &str) -> Option<Cow<'static, [u8]>> {
    effects::file(name)
}

/// Asks the library without holding up the thread that answers.
pub(crate) fn ask<T, F>(
    core: &Arc<Core>,
    work: impl FnOnce(Arc<Sounds>) -> F + Send + 'static,
) -> Answer<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T, Refusal>> + Send + 'static,
{
    let working = core.runtime.spawn(work(Arc::clone(&core.sounds)));
    Box::pin(async move { working.await.map_err(|_| refusals::closing())? })
}

/// The user's folders are read from the disk, which may take a while.
pub(crate) fn with_folders(
    core: &Arc<Core>,
    work: impl FnOnce(&Sounds) -> Result<Vec<SoundFolder>, Refusal> + Send + 'static,
) -> Answer<Vec<SoundFolder>> {
    let sounds = Arc::clone(&core.sounds);
    core.off_the_loop(move || work(&sounds))
}

/// Adds a sound to the folder of the open project.
pub(crate) fn add(core: &Arc<Core>, id: String) -> Answer<AddedSound> {
    let shown = Arc::clone(&core.shown);
    let open = core.project.ask(move |_| Ok(shown.project()));
    ask(core, async move |sounds| {
        let open = open.await?;
        let open = open.ok_or_else(|| refused("no-project", NO_PROJECT))?;
        sounds.add(id, open.folder).await
    })
}

fn add_bundled(id: &str, project: &Path) -> Result<AddedSound, Refusal> {
    let sound = BundledSound::named(id);
    let sound = sound
        .ok_or_else(|| refused("bad-request", format!("There's no bundled sound \"{id}\".")))?;
    let file = &sound.file;
    let bytes = effects::file(file).ok_or_else(|| {
        let problem = format!("The bundled file {file} is missing from this copy of Uncut.");
        refused("io", problem)
    })?;
    let (stem, extension) = file.rsplit_once('.').unwrap_or((file, ""));
    Ok(AddedSound {
        path: copy_into(project, &*bytes, stem, extension)?,
        seconds: sound.seconds,
        name: sound.title.clone(),
        source: sound.credit().to_source().into_iter().collect(),
    })
}

fn copy_into(
    project: &Path,
    from: impl std::io::Read,
    stem: &str,
    extension: &str,
) -> Result<String, Refusal> {
    let folder = MediaFolder::of(project);
    let folder = folder.map_err(|problem| problem.into_problem(&format!("{stem}.{extension}")));
    let copied = folder.and_then(|folder| folder.copy(from, stem, extension));
    copied.map_err(|problem| refused("io", problem))
}

/// The length of a file with a sound in it.
fn seconds_of(tools: &Tools, file: &Path) -> Option<f64> {
    let probe = probe_file(tools, file).ok()?;
    let has_sound = probe.kind == MediaKind::Audio || probe.has_audio;
    let seconds = probe.duration_seconds.filter(|seconds| *seconds > 0.0);
    seconds.filter(|_| has_sound)
}

async fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    let working = tokio::task::spawn_blocking(work);
    working.await.map_err(|_| refusals::closing())?
}

fn refused(reason: &str, message: impl Into<String>) -> Refusal {
    refusals::of_library(reason, message)
}

fn of_folders(problem: Unusable) -> Refusal {
    refused("bad-request", problem.0)
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(fields) => fields,
        _ => Map::new(),
    }
}

fn id_of(hit: &LibraryHit) -> String {
    format!("{}:{}", word_of(hit.source), hit.id)
}

fn is_file_id(id: &str) -> bool {
    let is_hexadecimal = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    id.len() == 16 && id.bytes().all(is_hexadecimal)
}

fn remembered_as(source: LibrarySource, page: &Page, tag: Option<&str>) -> String {
    json!([
        source,
        page.kind,
        page.query.to_lowercase(),
        tag,
        page.licence,
        page.length,
        page.kind == LibraryKind::Music && page.is_songs,
        page.number,
    ])
    .to_string()
}

fn report_in(response: &Response) -> Report {
    let number = |name: &str| {
        let text = response.headers().get(name)?.to_str().ok()?;
        let number = parse(text);
        (number.is_finite() && !trim(text).is_empty()).then_some(number)
    };
    Report {
        minute: number("x-ratelimit-available-anon_burst"),
        day: number("x-ratelimit-available-anon_sustained"),
        retry_after: number("retry-after"),
        is_refused: response.status() == StatusCode::TOO_MANY_REQUESTS,
    }
}

fn in_order(hits: Vec<LibraryHit>, query: &Query, kind: LibraryKind) -> Vec<LibraryHit> {
    let kind = match kind {
        LibraryKind::Music => SoundKind::Music,
        LibraryKind::Sfx => SoundKind::Effect,
    };
    let order = query.rank(
        hits.iter().map(|hit| Candidate {
            title: &hit.title,
            tags: &hit.tags,
            is_public_domain: hit.licence == LibraryLicence::Cc0,
            seconds: hit.seconds,
            ..Candidate::default()
        }),
        kind,
    );
    order.into_iter().map(|at| hits[at].clone()).collect()
}

/// "whoosh" for "whooooosh": a letter three times or more is written twice.
fn without_held_letters(text: &str) -> String {
    let mut short = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(first) = letters.next() {
        let mut count = 1;
        let mut held = String::from(first);
        while let Some(next) = letters.next_if(|next| next.eq_ignore_ascii_case(&first)) {
            held.push(next);
            count += 1;
        }
        if count > 2 && first.is_ascii_alphabetic() {
            short.extend([first, first]);
        } else {
            short.push_str(&held);
        }
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_that_were_held_are_written_twice() {
        for (typed, short) in [
            ("whoooosh", "whoosh"),
            ("whoosh", "whoosh"),
            ("WhoOoOsh", "Whoosh"),
            ("aaa bbb", "aa bb"),
            ("1000", "1000"),
            ("éééé", "éééé"),
        ] {
            assert_eq!(without_held_letters(typed), short);
        }
    }
}
