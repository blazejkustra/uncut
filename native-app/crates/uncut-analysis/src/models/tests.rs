//! Downloads from a server of our own on this computer.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::sync::watch;
use uncut_media::Cancel;
use uncut_store::FileLock;

use super::download::{Download, DownloadError, Ending, Expected, download};
use super::{Models, ModelsState, Phase, Source, model_named};
use crate::cache::hex;
use crate::job::AnalysisError;

const PATIENCE: Duration = Duration::from_secs(20);
const SIZE: usize = 300_000;
/// What arrives this long after the last report is reported.
const BETWEEN_REPORTS: Duration = Duration::from_millis(250);

fn model_bytes() -> Vec<u8> {
    (0..SIZE).map(|index| (index * 7 % 251) as u8).collect()
}

/// Says on every connection what `answer` writes. Tells the headers it was asked with.
struct Server {
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start(answer: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let (told, answer) = (Arc::clone(&asked), Arc::new(answer));
        thread::spawn(move || {
            for connection in listener.incoming() {
                let (told, answer) = (Arc::clone(&told), Arc::clone(&answer));
                thread::spawn(move || {
                    let mut connection = connection.unwrap();
                    let request = request_of(&connection);
                    told.lock().unwrap().push(request.clone());
                    answer(&request, &mut connection);
                });
            }
        });
        Self { address, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn request_of(connection: &TcpStream) -> String {
    let lines = BufReader::new(connection).lines().map_while(Result::ok);
    let lines: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
    lines.join("\n").to_lowercase()
}

/// Leaves out what a client that has gone doesn't take.
fn say(connection: &mut TcpStream, head: &str, length: usize, body: &[u8]) {
    let head = format!("HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    let _ = connection.write_all(head.as_bytes());
    let _ = connection.write_all(body);
}

fn whole(_: &str, connection: &mut TcpStream) {
    say(connection, "200 OK\r\nETag: \"one\"", SIZE, &model_bytes());
}

/// As a server that knows ranges answers.
fn from_range(request: &str, connection: &mut TcpStream) {
    let range = request.split("range: bytes=").nth(1);
    let Some(range) = range else {
        return whole(request, connection);
    };
    let from: usize = range.split('-').next().unwrap().parse().unwrap();
    let head = format!(
        "206 Partial Content\r\nContent-Range: bytes {from}-{}/{SIZE}",
        SIZE - 1
    );
    say(connection, &head, SIZE - from, &model_bytes()[from..]);
}

/// Half of the file, and then nothing more until the client goes away.
fn half(_: &str, connection: &mut TcpStream) {
    let bytes = model_bytes();
    say(
        connection,
        "200 OK\r\nETag: \"one\"",
        SIZE,
        &bytes[..SIZE / 3],
    );
    thread::sleep(BETWEEN_REPORTS);
    let _ = connection.write_all(&bytes[SIZE / 3..SIZE / 2]);
    let _ = std::io::copy(connection, &mut std::io::sink());
}

struct Order {
    folder: TempDir,
    order: Download,
}

impl Order {
    fn from(server: &Server) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let hash = hex(&Sha256::digest(model_bytes()));
        let order = Download {
            url: format!("{}/model.bin", server.address),
            file: folder.path().join("models/model.bin"),
            expected: Some(Expected {
                bytes: SIZE as u64,
                sha256: Box::leak(hash.into_boxed_str()),
            }),
            patience: PATIENCE,
        };
        Self { folder, order }
    }

    /// What an earlier download left behind.
    fn has_begun(&self, part: &[u8], etag: &str) {
        fs::create_dir_all(self.folder.path().join("models")).unwrap();
        fs::write(self.file(".part"), part).unwrap();
        let origin = serde_json::json!({ "url": self.order.url, "etag": etag });
        fs::write(self.file(".part.json"), origin.to_string()).unwrap();
    }

    fn file(&self, ending: &str) -> std::path::PathBuf {
        self.folder.path().join(format!("models/model.bin{ending}"))
    }

    fn fetch(&self) -> Result<(), DownloadError> {
        download(&self.order, watch::channel(None).1, &mut |_, _| {})
    }

    fn assert_is_whole(&self) {
        assert_eq!(fs::read(self.file("")).unwrap(), model_bytes());
        self.assert_no_rest();
    }

    fn assert_no_rest(&self) {
        assert!(!self.file(".part").exists());
        assert!(!self.file(".part.json").exists());
    }
}

fn why(outcome: Result<(), DownloadError>) -> String {
    match outcome {
        Err(DownloadError::Failed(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_whole_model_gets_its_name() {
    let server = Server::start(whole);
    let order = Order::from(&server);
    let mut told = Vec::new();
    let ending = watch::channel(None).1;
    download(&order.order, ending, &mut |received, total| {
        told.push((received, total))
    })
    .unwrap();
    order.assert_is_whole();
    let size = SIZE as u64;
    assert_eq!(told.first(), Some(&(0, Some(size))));
    assert_eq!(told.last(), Some(&(size, Some(size))));
}

#[test]
fn a_download_that_was_cut_off_goes_on() {
    let server = Server::start(from_range);
    let order = Order::from(&server);
    order.has_begun(&model_bytes()[..100_000], "\"one\"");
    order.fetch().unwrap();
    order.assert_is_whole();
    let asked = server.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("range: bytes=100000-"), "{}", asked[0]);
    assert!(asked[0].contains("if-range: \"one\""), "{}", asked[0]);
}

#[test]
fn a_server_that_hangs_up_leaves_a_beginning() {
    let server = Server::start(|_, connection| {
        say(
            connection,
            "200 OK\r\nETag: \"one\"",
            SIZE,
            &model_bytes()[..123_456],
        );
    });
    let order = Order::from(&server);
    let why = why(order.fetch());
    assert!(
        why.ends_with("It resumes where it stopped next time."),
        "{why}"
    );
    assert_eq!(
        fs::read(order.file(".part")).unwrap(),
        model_bytes()[..123_456]
    );
    assert!(!order.file("").exists());
}

#[test]
fn another_file_on_the_server_is_taken_from_its_start() {
    let server = Server::start(whole);
    let order = Order::from(&server);
    order.has_begun(&[9; 100_000], "\"old\"");
    order.fetch().unwrap();
    order.assert_is_whole();
}

#[test]
fn a_part_that_the_server_doesnt_have_is_thrown_away() {
    let server = Server::start(|request, connection| {
        if request.contains("range:") {
            say(connection, "416 Range Not Satisfiable", 0, &[]);
        } else {
            whole(request, connection);
        }
    });
    let order = Order::from(&server);
    order.has_begun(&[9; 200_000], "\"one\"");
    order.fetch().unwrap();
    order.assert_is_whole();
    assert_eq!(server.asked().len(), 2);
}

#[test]
fn a_file_with_another_hash_or_size_is_no_model() {
    let other = Server::start(|_, connection| say(connection, "200 OK", SIZE, &[1; SIZE]));
    let order = Order::from(&other);
    assert!(why(order.fetch()).contains("checksum doesn't match"));
    order.assert_no_rest();
    assert!(!order.file("").exists());

    let bigger = Server::start(|_, connection| say(connection, "200 OK", SIZE + 1, &[1; SIZE + 1]));
    let order = Order::from(&bigger);
    assert!(why(order.fetch()).contains("bigger than the model should be"));
    order.assert_no_rest();

    let gone = Server::start(|_, connection| say(connection, "404 Not Found", 0, &[]));
    let order = Order::from(&gone);
    assert_eq!(
        why(order.fetch()),
        "The model server doesn't have it any more."
    );
}

#[test]
fn a_silent_server_is_given_up() {
    let server = Server::start(half);
    let mut order = Order::from(&server);
    order.order.patience = Duration::from_millis(300);
    assert!(why(order.fetch()).contains("nothing arrived for a minute"));
    assert_eq!(
        fs::metadata(order.file(".part")).unwrap().len(),
        SIZE as u64 / 2
    );
}

#[test]
fn a_cancel_leaves_nothing_and_a_pause_leaves_the_part() {
    let server = Server::start(half);
    for ending in [Ending::Cancel, Ending::Pause] {
        let order = Order::from(&server);
        let (end, ended) = watch::channel(None);
        let begun = Instant::now();
        let outcome = download(&order.order, ended, &mut |received, _| {
            if received >= SIZE as u64 / 2 {
                end.send_replace(Some(ending));
            }
        });
        assert_eq!(outcome, Err(DownloadError::Stopped));
        assert!(begun.elapsed() < PATIENCE / 2);
        assert_eq!(order.file(".part").exists(), ending == Ending::Pause);
        assert!(!order.file("").exists());
    }
}

#[test]
fn two_uncuts_dont_download_the_same_model() {
    let server = Server::start(whole);
    let order = Order::from(&server);
    order.has_begun(&[], "\"one\"");
    let _other = FileLock::try_take(&order.file(".part")).unwrap().unwrap();
    assert!(why(order.fetch()).starts_with("Another Uncut window is downloading"));
    assert!(server.asked().is_empty());
}

struct Shelf {
    folder: TempDir,
    models: Models,
    changes: Receiver<ModelsState>,
}

impl Shelf {
    fn from(server: &Server) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (tell, changes) = channel();
        let source = Source::Mirror(format!("{}/", server.address));
        let path = folder.path().join("models");
        let models = Models::new(path, None, source, move |state| {
            let _ = tell.send(state);
        });
        Self {
            folder,
            models,
            changes,
        }
    }

    fn wait_for(&self, phase: Phase) -> ModelsState {
        let is_there = |state: &ModelsState| state.downloads.iter().any(|it| it.phase == phase);
        loop {
            let state = self.changes.recv_timeout(PATIENCE).unwrap();
            if is_there(&state) {
                return state;
            }
        }
    }

    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(self.folder.path().join("models"));
        let entries = entries.into_iter().flatten().flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        let mut names: Vec<_> = names.filter(|name| !name.contains("lock")).collect();
        names.sort();
        names
    }
}

#[test]
fn those_who_wait_for_a_model_share_its_download() {
    let server = Server::start(|request, connection| {
        thread::sleep(Duration::from_millis(300));
        whole(request, connection);
    });
    let shelf = Shelf::from(&server);
    assert!(
        shelf
            .models
            .state()
            .models
            .iter()
            .all(|model| !model.is_installed)
    );
    let model = model_named("tiny.en").unwrap();
    let paths: Vec<_> = thread::scope(|scope| {
        let wait = || shelf.models.ensure(model, &Cancel::default(), &mut |_| {});
        let waiting: Vec<_> = (0..3).map(|_| scope.spawn(wait)).collect();
        waiting
            .into_iter()
            .map(|it| it.join().unwrap().unwrap())
            .collect()
    });
    assert_eq!(server.asked().len(), 1);
    for path in &paths {
        assert_eq!(fs::read(path).unwrap(), model_bytes());
    }
    let state = shelf.wait_for(Phase::Done);
    let installed = state.models.iter().filter(|model| model.is_installed);
    let installed: Vec<_> = installed.map(|model| model.info.id).collect();
    assert_eq!(installed, ["tiny.en"]);

    shelf
        .models
        .ensure(model, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(server.asked().len(), 1);
    fs::remove_file(&paths[0]).unwrap();
    let state = shelf.models.refresh();
    assert!(state.models.iter().all(|model| !model.is_installed));
}

#[test]
fn a_download_pauses_when_nobody_waits_and_goes_on_when_it_was_asked_for() {
    let server = Server::start(half);
    let shelf = Shelf::from(&server);
    let model = model_named("tiny.en").unwrap();
    let cancel = Cancel::default();
    let stop = |done: f64, cancel: &Cancel| (done >= 0.4).then(|| cancel.cancel());
    let outcome = shelf.models.ensure(model, &cancel, &mut |done| {
        stop(done, &cancel);
    });
    assert_eq!(outcome, Err(AnalysisError::Cancelled));
    shelf.wait_for(Phase::Cancelled);
    assert_eq!(
        shelf.files(),
        ["ggml-tiny.en.bin.part", "ggml-tiny.en.bin.part.json"]
    );

    shelf.models.download(model);
    let cancel = Cancel::default();
    let outcome = shelf.models.ensure(model, &cancel, &mut |done| {
        stop(done, &cancel);
    });
    assert_eq!(outcome, Err(AnalysisError::Cancelled));
    let is_on = |phase| {
        let downloads = shelf.models.state().downloads;
        downloads.iter().any(|download| download.phase == phase)
    };
    assert!(is_on(Phase::Downloading));
    shelf.models.cancel(None);
    shelf.wait_for(Phase::Cancelled);
    assert!(shelf.files().is_empty(), "{:?}", shelf.files());
}

#[test]
fn a_stopped_or_failed_download_tells_those_who_wait() {
    let server = Server::start(half);
    let shelf = Shelf::from(&server);
    let model = model_named("tiny.en").unwrap();
    let outcome = shelf.models.ensure(model, &Cancel::default(), &mut |_| {
        shelf.models.cancel(Some("tiny.en"));
    });
    let Err(AnalysisError::Failed(why)) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(why.contains("was stopped before it finished"), "{why}");

    let gone = Server::start(|_, connection| say(connection, "404 Not Found", 0, &[]));
    let shelf = Shelf::from(&gone);
    let outcome = shelf.models.ensure(model, &Cancel::default(), &mut |_| {});
    let Err(AnalysisError::Failed(why)) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(why.ends_with("couldn't be downloaded. The model server doesn't have it any more."));
    let state = shelf.wait_for(Phase::Failed);
    assert!(
        state.downloads[0]
            .error
            .as_deref()
            .unwrap()
            .contains("any more")
    );
}

#[test]
fn nothing_is_downloaded_by_itself() {
    let server = Server::start(whole);
    let shelf = Shelf::from(&server);
    shelf.models.refresh();
    shelf.models.select(model_named("tiny.en").unwrap());
    shelf.models.close();
    shelf.models.download(model_named("tiny.en").unwrap());
    let closed = shelf.models.ensure(
        model_named("tiny.en").unwrap(),
        &Cancel::default(),
        &mut |_| {},
    );
    assert_eq!(closed, Err(AnalysisError::Cancelled));
    assert!(server.asked().is_empty());
    assert!(!Path::new(&shelf.folder.path().join("models")).exists());
}
