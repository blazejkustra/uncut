//! `media_rank`: which takes are the cleanest.

use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use uncut_compat::json::stringify;
use uncut_compat::text::trim;
use uncut_model::{Media, MediaKind};

use super::arguments::{Problem, given, media_ids};
use super::shape::Fields;
use super::{AgentTools, Asked, STOPPED, Told, off_the_loop, picture};
use crate::analyzer::Analyzer;
use crate::queue::Outcome;
use crate::scores::{RankBy, USUAL_STRETCH, best_stretch, rank, take_scores};

const MOST_TAKES: usize = 50;
const LONGEST_STRETCH: f64 = 600.0;

/// What came of the takes.
#[derive(Default)]
struct Ranking {
    ranked: Vec<(f64, Fields)>,
    pending: Vec<Value>,
    failed: Vec<Value>,
    skipped: Vec<Value>,
}

impl AgentTools {
    /// Takes from the best to the worst.
    pub async fn media_rank(&self, asked: Asked) -> Told {
        let by = rank_by(&asked)?;
        let stretch = stretch_of(&asked)?;
        let chosen = chosen(&asked).await?;
        let (takes, others): (Vec<_>, Vec<_>) = chosen
            .into_iter()
            .partition(|media| media.kind == MediaKind::Video);
        let mut ranking = Ranking {
            skipped: others.into_iter().map(why_skipped).collect(),
            ..Ranking::default()
        };
        if takes.is_empty() {
            return Err(stringify(&json!({
                "ranked": [],
                "skipped": ranking.skipped,
                "note": "Nothing to rank: media_rank ranks video takes.",
            })));
        }
        if takes.len() > MOST_TAKES {
            return Err(format!(
                "That's {} videos; media_rank ranks at most {MOST_TAKES} per call. Pass media with fewer ids.",
                takes.len()
            ));
        }
        let wanted = takes.iter().map(|take| asked.wants(take, Analyzer::Video));
        let answers = self.ask(wanted.collect()).await?;
        for (take, answer) in takes.into_iter().zip(answers) {
            match answer.outcome {
                None => {
                    let state = self.pending(answer.job.as_deref());
                    let told = Fields::new().with("media", take.id.as_str()).and(state);
                    ranking.pending.push(told.into());
                }
                Some(Outcome::Failed(why)) => ranking.fail(take, &why),
                Some(Outcome::Cancelled) => ranking.fail(take, STOPPED),
                Some(Outcome::Done { result, is_cached }) => {
                    ranking.add(&asked, take, &result, is_cached, by, stretch);
                }
            }
        }
        Ok(ranking.told(by, stretch, self.waited()))
    }
}

impl Ranking {
    fn fail(&mut self, take: &Media, why: &str) {
        let failed = json!({ "media": take.id, "error": why });
        self.failed.push(failed);
    }

    fn add(
        &mut self,
        asked: &Asked,
        take: &Media,
        study: &Value,
        is_cached: bool,
        by: RankBy,
        stretch: f64,
    ) {
        if study["hasVideo"] != true {
            let reason = "ffmpeg found no picture in it.";
            self.skipped
                .push(json!({ "media": take.id, "reason": reason }));
            return;
        }
        let scores = take_scores(study);
        let best = best_stretch(study, stretch);
        let frames = asked.frames(take);
        let told = Fields::new()
            .with("media", take.id.as_str())
            .with("name", take.name.as_str())
            .and(picture::take(
                study,
                is_cached,
                &scores,
                best.as_ref(),
                frames,
            ));
        self.ranked.push((rank(&scores, best.as_ref(), by), told));
    }

    fn told(mut self, by: RankBy, stretch: f64, waited: u64) -> Value {
        self.ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let ranked = self.ranked.into_iter().enumerate();
        let ranked = ranked
            .map(|(place, (_, told))| Value::from(Fields::new().with("rank", place + 1).and(told)));
        let some = |list: Vec<Value>| (!list.is_empty()).then_some(list);
        let note = note_on(by, stretch);
        let note = match self.pending.len() {
            0 => note,
            count => format!("{} {note}", still_pending(count, waited)),
        };
        Fields::new()
            .with("by", by.name())
            .with("ranked", ranked.collect::<Value>())
            .maybe("pending", some(self.pending))
            .maybe("failed", some(self.failed))
            .maybe("skipped", some(self.skipped))
            .with("note", note)
            .into()
    }
}

fn still_pending(count: usize, waited: u64) -> String {
    let takes = match count {
        1 => "take is",
        _ => "takes are",
    };
    format!(
        "{count} {takes} still being analysed after {waited} s and aren't ranked yet: call media_rank again with the same arguments (it joins the running jobs; finished ones come from the cache)."
    )
}

fn note_on(by: RankBy, stretch: f64) -> String {
    let measure = match by {
        RankBy::Clean => "cleanScore (the whole take)",
        RankBy::Best => "the best stretch's cleanScore",
        other => other.name(),
    };
    format!(
        "Ranked by {measure}, best first. best is the cleanest {stretch} s inside one shot (shorter when no shot is that long): start and end are project frames of the media, usable as in and in + duration. {}",
        picture::NOTE
    )
}

fn why_skipped(media: &Media) -> Value {
    let reason = match media.kind {
        MediaKind::Audio => "A sound file, with no picture.",
        _ => "A still image: there's no take to rank.",
    };
    json!({ "media": media.id, "reason": reason })
}

fn rank_by(asked: &Asked) -> Result<RankBy, Problem> {
    let name = given(asked, "by").filter(|by| !by.is_null());
    let Some(name) = name else {
        return Ok(RankBy::Clean);
    };
    let known = RankBy::ALL.into_iter().find(|by| name == by.name());
    known.ok_or_else(|| {
        let names = RankBy::ALL.map(RankBy::name).join(", ");
        format!("by must be one of {names}.")
    })
}

fn stretch_of(asked: &Asked) -> Result<f64, Problem> {
    let window = given(asked, "window").filter(|window| !window.is_null());
    let Some(window) = window else {
        return Ok(USUAL_STRETCH);
    };
    let is_right =
        |seconds: &f64| seconds.fract() == 0.0 && (1.0..=LONGEST_STRETCH).contains(seconds);
    let seconds = window.as_f64().filter(is_right);
    Ok(seconds.ok_or("window must be a whole number of seconds, 1 to 600.")?)
}

/// The media to look at: those named, those from a folder, or every video.
async fn chosen(asked: &Asked) -> Result<Vec<&Media>, Problem> {
    let all = asked.project.media.iter().map(AsRef::as_ref);
    match (given(asked, "media"), given(asked, "folder")) {
        (Some(_), Some(_)) => Err("Pass media or folder, not both: media ranks those ids, folder the project's media from that folder.".to_owned()),
        (Some(named), None) => named_media(asked, named),
        (None, Some(folder)) => from_folder(asked, folder).await,
        (None, None) => {
            let videos: Vec<_> = all.filter(|media| media.kind == MediaKind::Video).collect();
            let problem = "This project has no video yet. Import the takes first (media_import), then rank them.";
            some_of(videos, || problem.to_owned())
        }
    }
}

fn some_of<T>(list: Vec<T>, problem: impl FnOnce() -> Problem) -> Result<Vec<T>, Problem> {
    match list.is_empty() {
        true => Err(problem()),
        false => Ok(list),
    }
}

fn named_media<'a>(asked: &'a Asked, named: &Value) -> Result<Vec<&'a Media>, Problem> {
    let named = match named {
        Value::Array(ids) => ids.as_slice(),
        one => std::slice::from_ref(one),
    };
    let ids: Option<Vec<_>> = named.iter().map(Value::as_str).collect();
    let ids = ids.filter(|ids| !ids.is_empty());
    let ids = ids.ok_or("media must be a list of media ids from project_read.")?;
    let find = |id: &str| asked.project.media.iter().find(|media| media.id == id);
    let unknown = ids.iter().filter(|id| find(id).is_none());
    let unknown: Vec<_> = unknown.map(|id| format!("\"{id}\"")).collect();
    if !unknown.is_empty() {
        return Err(format!(
            "There's no media {}. project_read lists the media ids: {}.",
            unknown.join(", "),
            media_ids(&asked.project)
        ));
    }
    let mut chosen: Vec<&Media> = Vec::new();
    for media in ids.into_iter().filter_map(find) {
        if chosen.iter().all(|other| other.id != media.id) {
            chosen.push(media);
        }
    }
    Ok(chosen)
}

async fn from_folder<'a>(asked: &'a Asked, folder: &Value) -> Result<Vec<&'a Media>, Problem> {
    let written = folder.as_str().filter(|folder| !trim(folder).is_empty());
    let written = written.ok_or("folder must be a folder's absolute path.")?;
    let folder = with_home(written);
    if !folder.is_absolute() {
        return Err(format!(
            "\"{written}\" isn't an absolute path. Pass the full path of the folder the takes are in."
        ));
    }
    let media = asked.project.media.iter();
    let files: Vec<_> = media.map(|media| asked.folder.join(&media.path)).collect();
    let shown = folder.display().to_string();
    let are_in = off_the_loop(move || {
        let folder = real(&folder);
        let files = files.iter().map(|file| real(file).starts_with(&folder));
        files.collect::<Vec<_>>()
    });
    let are_in = are_in.await?.into_iter();
    let media = asked.project.media.iter().zip(are_in);
    let chosen = media.filter(|(_, is_in)| *is_in);
    some_of(chosen.map(|(media, _)| media.as_ref()).collect(), || {
        format!(
            "No media in this project is from {shown}. Import the takes first (media_import with that folder), then rank them."
        )
    })
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// A path as people write it, with quotes, escaped spaces or a home folder.
fn with_home(path: &str) -> PathBuf {
    let path = trim(path);
    let unquoted = ['"', '\''].iter().find_map(|quote| {
        let inside = path.strip_prefix(*quote)?.strip_suffix(*quote)?;
        Some(trim(inside))
    });
    let path = unquoted.unwrap_or(path).replace("\\ ", " ");
    let mut marks = ["~", "$HOME", "${HOME}"].into_iter();
    let rest = marks.find_map(|mark| {
        let rest = path.strip_prefix(mark)?;
        (rest.is_empty() || rest.starts_with('/')).then_some(rest)
    });
    match (rest, std::env::home_dir()) {
        (Some(rest), Some(home)) => below(home, rest.trim_start_matches('/')),
        _ => path.into(),
    }
}

/// `join(folder, path)` of `node:path`.
fn below(folder: PathBuf, path: &str) -> PathBuf {
    let mut joined = folder;
    for part in Path::new(path).components() {
        match part {
            Component::ParentDir => {
                joined.pop();
            }
            Component::Normal(name) => joined.push(name),
            _ => {}
        }
    }
    if path.ends_with('/') {
        joined.push("");
    }
    joined
}
