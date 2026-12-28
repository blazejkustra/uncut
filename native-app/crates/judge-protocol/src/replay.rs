use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::accepted::Accepted;
use crate::compare::Comparer;
use crate::connection::{Connection, Frame, Kind};
use crate::recording::{Line, Placed, Said};
use crate::server::{Around, Server};
use crate::sounds;

const FIRST: &str = "first";
const PROJECT_FEED: &str = "project.subscribe";
const IMPORT_FEED: &str = "media.jobs";
const EXPORT_FEED: &str = "export.jobs";
const MAKING_FEED: &str = "generate.jobs";
const LINK_FEED: &str = "link.jobs";
const FOOTAGE_FEED: &str = "footage.status";
const ANALYSIS_FEED: &str = "analysis.jobs";
const FEEDS: [&str; 7] = [
    PROJECT_FEED,
    IMPORT_FEED,
    EXPORT_FEED,
    MAKING_FEED,
    LINK_FEED,
    FOOTAGE_FEED,
    ANALYSIS_FEED,
];
/// How many states these tell on the way depends on the speed of the machine. The recording has
/// those it waited for.
const FEEDS_THAT_SETTLE: [&str; 3] = [LINK_FEED, FOOTAGE_FEED, ANALYSIS_FEED];
const APPROVE: &str = "plugins.approve";
/// Where the plugins inside the native app are shown to be.
const BUNDLED: &str = "builtin:";

type RequestId<'a> = (&'a str, u64);

/// One session, sent again to servers of its own in a folder of its own.
pub struct Replay<'a> {
    accepted: &'a Accepted,
    program: Option<&'a Path>,
    around: Around,
    work: TempDir,
    _home: TempDir,
    places: Vec<(&'static str, String)>,
}

#[derive(Default)]
pub struct Verdict {
    pub differences: Vec<String>,
    agreeing: usize,
    waiting: usize,
}

impl Verdict {
    pub fn summary(&self) -> String {
        let (agreeing, waiting) = (self.agreeing, self.waiting);
        let compared = agreeing + self.differences.len();
        format!("{agreeing} of {compared} answers and events agree, {waiting} wait for a method")
    }
}

impl<'a> Replay<'a> {
    pub fn new(
        accepted: &'a Accepted,
        judge: &Path,
        media: &Path,
        program: Option<&'a Path>,
    ) -> Result<Self> {
        let (work, home) = (tempfile::tempdir()?, tempfile::tempdir()?);
        fs::create_dir(home.path().join("Movies"))?;
        let judge = judge.canonicalize()?;
        let data = home.path().canonicalize()?.join(FIRST);
        let work_folder = work.path().canonicalize()?;
        let around = Around {
            judge: judge.clone(),
            home: home.path().to_path_buf(),
            programs: work_folder.join("bin"),
            media: media.join("media"),
            sounds: sounds::start(&judge.join("sounds.json"))?,
        };
        let places = vec![
            ("<work>", text_of(&work_folder)),
            ("<reference>", text_of(&media.canonicalize()?)),
            ("<home>", text_of(home.path())),
            ("<data>", text_of(&data)),
            ("<judge>", text_of(&judge)),
            ("<bundled>", BUNDLED.into()),
            ("<host>", host_name()),
            ("<version>", env!("CARGO_PKG_VERSION").into()),
            ("<sounds>", around.sounds.clone()),
        ];
        Ok(Self {
            accepted,
            program,
            around,
            work,
            _home: home,
            places,
        })
    }

    pub fn run(&self, lines: &[Line]) -> Result<Verdict> {
        let server = self.start_server(FIRST)?;
        let mut session = Session {
            replay: self,
            comparer: Comparer::new(server.pid()),
            first: Connection::to(server.port)?,
            second: None,
            methods: HashMap::new(),
            fingerprints: HashMap::new(),
            refused: HashSet::new(),
            last_place: 0,
            last_count: 0,
            last_share: 0.0,
            verdict: Verdict::default(),
        };
        for line in lines {
            session
                .follow(line)
                .with_context(|| format!("line {}", line.number))?;
        }
        session.require_silence()?;
        Ok(session.verdict)
    }

    fn start_server(&self, name: &str) -> Result<Server> {
        Server::start(self.program, &self.around, name)
    }

    /// Puts this run's folders in place of `<work>` and the like.
    fn filled(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => {
                let fill = |text: String, (mark, place): &(&str, String)| text.replace(mark, place);
                Value::String(self.places.iter().fold(text.clone(), fill))
            }
            Value::Array(items) => items.iter().map(|item| self.filled(item)).collect(),
            Value::Object(fields) => {
                let filled = fields
                    .iter()
                    .map(|(key, field)| (key.clone(), self.filled(field)));
                Value::Object(filled.collect())
            }
            _ => value.clone(),
        }
    }

    fn place(&self, file: &Placed) -> Result<()> {
        let path = self.filled(&json!(file.path));
        let path = Path::new(path.as_str().context("no path")?);
        fs::create_dir_all(path.parent().context("no folder")?)?;
        match &file.text {
            Some(text) => {
                let text = self.filled(&json!(text));
                let text = text.as_str().unwrap_or_default();
                match file.runs {
                    true => fs::write(path, self.around.script(text))?,
                    false => fs::write(path, text)?,
                }
            }
            None => fs::write(path, sounds::tone())?,
        }
        if file.runs {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }

    /// The projects the recorded session broke by hand before it opened them.
    fn write_broken_projects(&self) -> Result<()> {
        let film = self.work.path().join("Film.uncut/project.json");
        let film: Value = serde_json::from_slice(&fs::read(film)?)?;
        let broken = [
            ("invalid", "tracks", "none"),
            ("newer", "format", "uncut/99"),
        ];
        for (name, key, value) in broken {
            let folder = self.work.path().join(format!("{name}.uncut"));
            let mut project = film.clone();
            project[key] = json!(value);
            fs::create_dir(&folder)?;
            fs::write(folder.join("project.json"), project.to_string())?;
        }
        Ok(())
    }
}

struct Session<'a> {
    replay: &'a Replay<'a>,
    comparer: Comparer,
    first: Connection,
    second: Option<(Connection, Server)>,
    methods: HashMap<RequestId<'a>, &'a str>,
    fingerprints: HashMap<String, String>,
    /// Requests of methods that wait to be built, once they were answered.
    refused: HashSet<RequestId<'a>>,
    last_place: usize,
    last_count: u64,
    /// How far the export that runs has come.
    last_share: f64,
    verdict: Verdict,
}

impl<'a> Session<'a> {
    fn follow(&mut self, line: &'a Line) -> Result<()> {
        let request = (line.connection.as_str(), line.id);
        let (kind, expected) = match &line.said {
            Said::Request { method, payload } => {
                self.methods.insert(request, method);
                return self.send(line, method, payload);
            }
            Said::Reply(value) => (Kind::Reply, value),
            Said::Error(value) => (Kind::Error, value),
            Said::Event(value) => (Kind::Event, value),
            Said::File(file) => return self.replay.place(file),
        };
        let method = *self.methods.get(&request).context("an answer to nothing")?;
        if self.replay.accepted.waits(method) {
            return self.expect_refusal(line, method);
        }
        if is_in_between(method, expected) {
            return Ok(());
        }
        if FEEDS_THAT_SETTLE.contains(&method) {
            return self.wait_until_settled(line, method, expected);
        }
        let frame = self.next_frame(line, method)?;
        if method == EXPORT_FEED && was_cancelled_in_the_queue(expected, &frame.value) {
            self.connection_of(line)?.put_back(frame);
            return Ok(());
        }
        self.note_fingerprints(&frame.value);
        let found = self
            .misplaced(line, method, &frame)
            .or_else(|| self.difference(method, (kind, expected), &frame));
        self.count(line, method, found);
        Ok(())
    }

    fn send(&mut self, line: &Line, method: &str, payload: &Value) -> Result<()> {
        if payload["dir"] == "<work>/invalid.uncut" {
            self.replay.write_broken_projects()?;
        }
        let mut payload = self.replay.filled(payload);
        for key in ["jobId", "id"] {
            if let Some(id) = payload[key].as_str() {
                payload[key] = json!(self.comparer.own_id(id));
            }
        }
        if method == APPROVE {
            let shown = payload["id"]
                .as_str()
                .and_then(|id| self.fingerprints.get(id));
            payload["fingerprint"] = json!(shown);
        }
        self.connection_of(line)?.request(line.id, method, &payload)
    }

    /// Of the plugins as this server showed them last. They depend on the folders of the run.
    fn note_fingerprints(&mut self, answer: &Value) {
        let plugins = answer.get("plugins").unwrap_or(answer).as_array();
        for plugin in plugins.into_iter().flatten() {
            if let (Some(id), Some(fingerprint)) =
                (plugin["id"].as_str(), plugin["fingerprint"].as_str())
            {
                self.fingerprints
                    .insert(id.to_owned(), fingerprint.to_owned());
            }
        }
    }

    /// The second connection is to a server of its own, that runs until the first one goes on.
    fn connection_of(&mut self, line: &Line) -> Result<&mut Connection> {
        if line.connection == FIRST {
            self.second = None;
            return Ok(&mut self.first);
        }
        if self.second.is_none() {
            let server = self.replay.start_server(&line.connection)?;
            self.second = Some((Connection::to(server.port)?, server));
        }
        let (connection, _) = self.second.as_mut().context("no second server")?;
        Ok(connection)
    }

    /// Progress of an import or an export that the recording may not have is passed over, if it goes
    /// forward.
    fn next_frame(&mut self, line: &Line, method: &str) -> Result<Frame> {
        loop {
            let frame = self.connection_of(line)?.next_for(line.id)?;
            if !is_in_between(method, &frame.value) {
                self.last_share = 0.0;
                return Ok(frame);
            }
            if method == IMPORT_FEED {
                self.follow_import(&frame.value)?;
            } else {
                self.follow_export(&frame.value)?;
            }
        }
    }

    /// Passes over what is told until it is what the recording waited for.
    fn wait_until_settled(&mut self, line: &Line, method: &str, expected: &Value) -> Result<()> {
        let mut expected = self.replay.filled(expected);
        for key in self.replay.accepted.absent_from(method) {
            for item in expected.as_array_mut().into_iter().flatten() {
                item.as_object_mut().map(|item| item.remove(key));
            }
        }
        let mut last = None;
        loop {
            let Ok(frame) = self.connection_of(line)?.next_for(line.id) else {
                let last = last.unwrap_or_else(|| "nothing came".to_owned());
                self.count(line, method, Some(format!("never settled: {last}")));
                return Ok(());
            };
            let mut comparer = self.comparer.clone();
            last = comparer.difference(
                &without_revision(&expected),
                &without_revision(&frame.value),
            );
            if last.is_none() {
                self.comparer = comparer;
                self.count(line, method, None);
                return Ok(());
            }
        }
    }

    fn follow_import(&mut self, jobs: &Value) -> Result<()> {
        let count = progress_of(jobs);
        ensure!(count > self.last_count, "progress went back to {count}");
        self.last_count = count;
        Ok(())
    }

    fn follow_export(&mut self, jobs: &Value) -> Result<()> {
        let share = share_of(jobs).context("an export without progress")?;
        ensure!(share >= self.last_share, "progress went back to {share}");
        self.last_share = share;
        Ok(())
    }

    /// Changes of the project come before the answer to the call that made them.
    fn misplaced(&mut self, line: &Line, method: &str, frame: &Frame) -> Option<String> {
        let is_ordered = method == PROJECT_FEED || !FEEDS.contains(&method);
        if line.connection != FIRST || !is_ordered {
            return None;
        }
        let is_early = frame.place < self.last_place;
        self.last_place = self.last_place.max(frame.place);
        is_early.then(|| "came before what it followed in the recording".to_string())
    }

    fn difference(
        &mut self,
        method: &str,
        (kind, expected): (Kind, &Value),
        frame: &Frame,
    ) -> Option<String> {
        if frame.kind != kind {
            let (got, value) = (frame.kind, &frame.value);
            return Some(format!("expected {kind:?} {expected}, got {got:?} {value}"));
        }
        let mut expected = self.replay.filled(expected);
        for key in self.replay.accepted.absent_from(method) {
            if frame.value.get(key).is_some() {
                return Some(format!("/{key}: accepted.tsv says it is absent"));
            }
            expected.as_object_mut()?.remove(key);
        }
        let mut answer = frame.value.clone();
        for key in self.replay.accepted.added_to(method) {
            remove_everywhere(&mut answer, key);
        }
        self.replay
            .accepted
            .settle_items(method, &expected, &mut answer);
        self.replay
            .accepted
            .settle_message(method, &expected, &mut answer);
        self.comparer.difference(&expected, &answer)
    }

    fn expect_refusal(&mut self, line: &'a Line, method: &str) -> Result<()> {
        if !self.refused.insert((&line.connection, line.id)) {
            return Ok(());
        }
        let frame = self.connection_of(line)?.next_for(line.id)?;
        if frame.kind == Kind::Error && frame.value["reason"] == "not-available" {
            self.verdict.waiting += 1;
        } else {
            let found = format!("accepted.tsv says it isn't built: {}", frame.value);
            self.count(line, method, Some(found));
        }
        Ok(())
    }

    fn count(&mut self, line: &Line, method: &str, difference: Option<String>) {
        match difference {
            None => self.verdict.agreeing += 1,
            Some(found) => {
                let shown = format!("line {} {method} {found}", line.number);
                self.verdict.differences.push(shown);
            }
        }
    }

    fn require_silence(&mut self) -> Result<()> {
        for frame in self.first.leftovers()? {
            let method = self.methods.get(&(FIRST, frame.id)).copied();
            if method.is_some_and(|method| FEEDS_THAT_SETTLE.contains(&method)) {
                continue;
            }
            let shown = format!(
                "at the end {} said more than in the recording: {}",
                method.unwrap_or("nothing asked for"),
                frame.value
            );
            self.verdict.differences.push(shown);
        }
        Ok(())
    }
}

fn remove_everywhere(value: &mut Value, key: &str) {
    match value {
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| remove_everywhere(item, key)),
        Value::Object(fields) => {
            fields.shift_remove(key);
            fields
                .values_mut()
                .for_each(|field| remove_everywhere(field, key));
        }
        _ => {}
    }
}

/// A revision counts the changes, also those on the way.
fn without_revision(state: &Value) -> Value {
    let mut state = state.clone();
    if let Some(fields) = state.as_object_mut() {
        fields.remove("revision");
    }
    state
}

/// Which counts between the first and the last are told depends on the speed of the machine.
fn is_in_between(method: &str, jobs: &Value) -> bool {
    let job = last_job(jobs);
    match method {
        IMPORT_FEED => job.is_some_and(is_import_in_between),
        EXPORT_FEED => job.is_some_and(is_export_in_between),
        _ => false,
    }
}

fn is_import_in_between(job: &Value) -> bool {
    let is_between = |count: &str, total: &str| {
        job[count].as_u64() > Some(0) && job[count].as_u64() < job[total].as_u64()
    };
    match job["phase"].as_str() {
        Some("probing") => is_between("probed", "total"),
        Some("posters") => is_between("postersDone", "postersTotal"),
        _ => false,
    }
}

/// Drawings are counted while they are made ahead, which only the TypeScript app has to do.
fn is_export_in_between(job: &Value) -> bool {
    match job["phase"].as_str() {
        Some("preparing") => job["step"]["total"].is_u64(),
        Some("rendering") => job["progress"].as_f64().is_some_and(|share| share > 0.0),
        _ => false,
    }
}

/// Whether the cancel of a client was faster than the start of the export, which the recording has.
fn was_cancelled_in_the_queue(expected: &Value, jobs: &Value) -> bool {
    let is_in = |jobs: &Value, phase: &str| last_job(jobs).is_some_and(|job| job["phase"] == phase);
    is_in(expected, "preparing") && is_in(jobs, "cancelled")
}

fn share_of(jobs: &Value) -> Option<f64> {
    last_job(jobs)?["progress"].as_f64()
}

fn progress_of(jobs: &Value) -> u64 {
    let count = |key: &str| last_job(jobs).and_then(|job| job[key].as_u64());
    count("probed").unwrap_or(0) + count("postersDone").unwrap_or(0)
}

fn last_job(jobs: &Value) -> Option<&Value> {
    jobs.as_array()?.last()
}

fn text_of(path: &Path) -> String {
    path.display().to_string()
}

fn host_name() -> String {
    let name = rustix::system::uname();
    name.nodename().to_string_lossy().into_owned()
}
