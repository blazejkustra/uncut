//! A window's side of a server on another computer.

use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use uncut_engine::MediaLibrary;
use uncut_media::tools::Tools;
use uncut_media::{Cancel, MediaFile, Token};
use uncut_protocol::{
    Client, Edit, ExportJobs, MediaImport, NewProject, Nothing, ProjectCreate, ProjectEdit,
    ProjectGet, ProjectSnapshot, ProjectSubscribe, Refusal, call, subscribe,
};
use uncut_server::Access;
use uncut_server::remote::{
    Place, RemoteClient, RemoteFootage, ServerAddress, Status, Transfer, download_export,
    upload_file,
};

use crate::support::{Server, TOKEN, access, insert_title, projects, service, titles};

const PATIENCE: Duration = Duration::from_secs(20);

fn place(address: SocketAddr, token: &str) -> Place {
    Place {
        address: ServerAddress::parse(&address.to_string()).unwrap(),
        token: Token(token.to_string()),
    }
}

fn connect(place: &Place) -> (Arc<dyn Client>, Receiver<Status>) {
    let (tell, told) = channel();
    let tell = Mutex::new(tell);
    let tell = Box::new(move |status| {
        let _ = tell.lock().unwrap().send(status);
    });
    let client = RemoteClient::connect(place.clone(), "test", tell).unwrap();
    (Arc::new(client), told)
}

#[track_caller]
fn wait_for<T>(told: &Receiver<T>, is_wanted: impl Fn(&T) -> bool) -> T {
    let start = Instant::now();
    loop {
        let next = told.recv_timeout(PATIENCE).unwrap();
        if is_wanted(&next) {
            return next;
        }
        assert!(start.elapsed() < PATIENCE);
    }
}

fn wait<T: Send + 'static>(answer: uncut_protocol::Answer<T>) -> Result<T, Refusal> {
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(answer)
}

fn create(client: &Arc<dyn Client>, parent: &Path, name: &str) -> ProjectSnapshot {
    let new = json!({ "parentDir": parent, "name": name });
    let new: NewProject = serde_json::from_value(new).unwrap();
    wait(call::<ProjectCreate>(client, new)).unwrap()
}

fn title(id: &str, start: u32) -> Edit {
    let edit = json!({ "ops": [insert_title(id, start)] });
    serde_json::from_value(edit).unwrap()
}

fn titles_in(snapshot: &ProjectSnapshot) -> Vec<String> {
    titles(&serde_json::to_value(snapshot).unwrap())
}

#[test]
fn a_window_comes_back_to_its_project_after_the_server_was_away() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let first = service(&work);
    let listening = first.listen(access()).unwrap();
    let address = listening.address();
    let (client, statuses) = connect(&place(address, TOKEN));
    wait_for(&statuses, |status| *status == Status::Connected);
    create(&client, &work, "Film");
    let (tell, told) = channel();
    let _project = subscribe::<ProjectSubscribe>(&client, Nothing {}, move |event| {
        tell.send(event.unwrap()).unwrap();
    });
    wait(call::<ProjectEdit>(&client, title("a", 0))).unwrap();
    let is_edited = |project: &Option<ProjectSnapshot>| {
        project.as_ref().is_some_and(|it| titles_in(it) == ["a"])
    };
    wait_for(&told, is_edited);

    drop(listening);
    drop(first);
    let lost = wait_for(&statuses, |status| matches!(status, Status::Lost { .. }));
    assert!(matches!(lost, Status::Lost { why } if why.contains(&address.to_string())));
    let waiting = call::<ProjectEdit>(&client, title("b", 30));
    let again = service(&work);
    let access = Access {
        port: address.port(),
        ..access()
    };
    let _listening = again.listen(access).unwrap();
    wait_for(&statuses, |status| *status == Status::Connected);
    let back = wait_for(&told, Option::is_some).unwrap();
    assert!(back.dir.ends_with("Film.uncut"));
    assert_eq!(titles_in(&wait(waiting).unwrap()), ["a", "b"]);
}

#[test]
fn a_call_that_was_on_its_way_says_that_nobody_knows() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = listener.local_addr().unwrap();
    let server = Server::start();
    let real = server.listening.address();
    let streams = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&streams);
    thread::spawn(move || {
        for from in listener.incoming().flatten() {
            let to = TcpStream::connect(real).unwrap();
            kept.lock().unwrap().push(from.try_clone().unwrap());
            pass(from.try_clone().unwrap(), to.try_clone().unwrap(), u64::MAX);
            pass(to, from, u64::MAX);
        }
    });
    let (client, statuses) = connect(&place(proxy, TOKEN));
    wait_for(&statuses, |status| *status == Status::Connected);
    let (hold, held) = channel::<()>();
    let held = Mutex::new(held);
    let slow = subscribe::<ProjectSubscribe>(&client, Nothing {}, move |_| {
        let _ = held.lock().unwrap().recv_timeout(PATIENCE);
    });
    let asked = call::<ProjectGet>(&client, Nothing {});
    thread::sleep(Duration::from_millis(300));
    for stream in streams.lock().unwrap().drain(..) {
        let _ = stream.shutdown(Shutdown::Read);
        let _ = stream.shutdown(Shutdown::Both);
    }
    drop(hold);
    drop(slow);
    let reason = wait(asked).unwrap_err().reason;
    assert!(
        ["connection-lost", "no-project"].contains(&&*reason),
        "{reason}"
    );
    wait_for(&statuses, |status| *status == Status::Connected);
}

#[test]
fn a_server_that_cant_be_used_says_why() {
    let server = Server::start();
    let address = server.listening.address();
    let reachable = place(address, TOKEN).test().unwrap();
    assert!(reachable.starts_with("Reachable: "), "{reachable}");
    let wrong = place(address, "another-token-0123456789");
    let refused = wrong.test().unwrap_err();
    assert!(refused.contains("refused the token"), "{refused}");
    let (_client, statuses) = connect(&wrong);
    let lost = wait_for(&statuses, |status| *status != Status::Connecting);
    assert_eq!(lost, Status::Lost { why: refused });
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let nobody = place(nobody.unwrap(), TOKEN).test().unwrap_err();
    assert!(
        nobody.starts_with("Nothing is listening at 127.0.0.1:"),
        "{nobody}"
    );
}

/// Copies bytes until `most` went through, then cuts both.
fn pass(mut from: TcpStream, mut to: TcpStream, most: u64) {
    thread::spawn(move || {
        let _ = std::io::copy(&mut Read::by_ref(&mut from).take(most), &mut to);
        let _ = to.flush();
        let _ = to.shutdown(Shutdown::Both);
        let _ = from.shutdown(Shutdown::Both);
    });
}

/// A way to the server that breaks the first connections after so many bytes in each direction.
fn breaking(server: SocketAddr, broken: usize, after: u64) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for (number, from) in listener.incoming().flatten().enumerate() {
            let to = TcpStream::connect(server).unwrap();
            let most = if number < broken { after } else { u64::MAX };
            pass(from.try_clone().unwrap(), to.try_clone().unwrap(), most);
            pass(to, from, most);
        }
    });
    address
}

#[test]
fn files_go_over_a_line_that_breaks() {
    let server = Server::start();
    let mut frames = server.connect();
    let film = server.film(&mut frames);
    let line = place(breaking(server.listening.address(), 2, 3_000_000), TOKEN);
    let file = server.work().join("a long take.mov");
    let bytes: Vec<u8> = (0..20_000_000_u32).map(|at| (at / 7) as u8).collect();
    fs::write(&file, &bytes).unwrap();
    let told = AtomicU64::new(0);
    let mut tell = |share: f64| {
        told.fetch_max((share * 100.0) as u64, Ordering::Relaxed);
    };
    let mut send = || {
        let transfer = Transfer {
            place: &line,
            cancel: &Cancel::default(),
            tell: &mut tell,
        };
        upload_file(transfer, &file)
    };
    let sent = send();
    let there = film.join("media/uploads/a long take.mov");
    assert_eq!(sent.as_deref(), Ok(&*there.display().to_string()));
    assert!(fs::read(&there).unwrap() == bytes);
    assert!(told.load(Ordering::Relaxed) > 30);

    let media =
        json!({ "id": "m-take", "kind": "video", "name": "a long take.mov", "path": there });
    frames.ok(
        "project.edit",
        json!({ "ops": [{ "op": "add_media", "media": media }] }),
    );
    assert_eq!(send(), sent, "the project has it");
    let changed = [&bytes[1..], &[0]].concat();
    fs::write(&file, changed).unwrap();
    let another = film.join("media/uploads/a long take 2.mov");
    assert_eq!(send().as_deref(), Ok(&*another.display().to_string()));
}

#[test]
fn an_export_comes_to_this_mac_over_a_line_that_breaks() {
    let server = Server::start();
    let mut frames = server.connect();
    server.film(&mut frames);
    frames.ok("project.edit", json!({ "ops": [insert_title("a", 0)] }));
    let output = server.work().join("film.mp4");
    let asked = json!({ "output": output, "quality": "draft", "loudness": "off" });
    let started = frames.ok("export.start", asked);
    let job = started["jobId"].as_str().unwrap();
    let (client, _statuses) = connect(&place(server.listening.address(), TOKEN));
    let (tell, told) = channel();
    let _jobs = subscribe::<ExportJobs>(&client, Nothing {}, move |jobs| {
        let _ = tell.send(jobs.unwrap());
    });
    wait_for(&told, |jobs| {
        jobs.iter().any(|job| job.finished_at.is_some())
    });
    let video = fs::read(&output).unwrap();
    let after = video.len() as u64 / 2;
    let line = place(breaking(server.listening.address(), 1, after), TOKEN);
    let to = server.work().join("here.mp4");
    let transfer = || Transfer {
        place: &line,
        cancel: Box::leak(Box::default()),
        tell: Box::leak(Box::new(|_| {})),
    };
    assert_eq!(download_export(transfer(), job, &to), Ok(()));
    assert!(fs::read(&to).unwrap() == video);
    let gone = download_export(transfer(), "other", &server.work().join("x.mp4"));
    assert!(gone.unwrap_err().starts_with("No finished export"));
    let left = fs::read_dir(server.work()).unwrap().flatten();
    assert!(
        left.into_iter()
            .all(|it| !it.file_name().to_string_lossy().contains(".part"))
    );
}

#[test]
fn the_player_and_the_pictures_of_a_window_read_the_footage_on_the_server() {
    let server = Server::start();
    let (client, _statuses) = connect(&place(server.listening.address(), TOKEN));
    create(&client, &server.work(), "Film");
    let clip = server.work().join("clip.mp4");
    projects::clip(&clip, "red");
    let import = json!({ "paths": [clip] });
    wait(call::<MediaImport>(
        &client,
        serde_json::from_value(import).unwrap(),
    ))
    .unwrap();
    let start = Instant::now();
    let media = loop {
        let open = wait(call::<ProjectGet>(&client, Nothing {})).unwrap();
        if let Some(media) = open.project.media.first() {
            break media.id.clone();
        }
        assert!(start.elapsed() < PATIENCE);
        thread::sleep(Duration::from_millis(20));
    };
    fs::create_dir_all(server.work().join("Film.uncut/graphics")).unwrap();
    let graphic = server.work().join("Film.uncut/graphics/card.svg");
    fs::write(&graphic, "<svg/>").unwrap();

    let footage = place(server.listening.address(), TOKEN);
    let footage = RemoteFootage::new(footage, &client).unwrap();
    let original = loop {
        match footage.original(&media) {
            Some(original) => break original,
            None => thread::sleep(Duration::from_millis(10)),
        }
        assert!(start.elapsed() < PATIENCE);
    };
    let file = MediaFile::open(&original, &Tools::from_environment()).unwrap();
    assert_eq!(file.probe().width, Some(64));
    let poster = footage.poster(&media).unwrap();
    assert!(fs::read(poster).unwrap().starts_with(&[0xff, 0xd8]));
    assert!(footage.filmstrip(&media).unwrap().layout.count > 0);

    let (tell, changed) = channel();
    let tell = Mutex::new(tell);
    footage.when_changed(Box::new(move || {
        let _ = tell.lock().unwrap().send(());
    }));
    assert_eq!(footage.file("card.svg"), None);
    wait_for(&changed, |()| true);
    let card = footage.file("card.svg").unwrap();
    assert_eq!(card.extension().unwrap(), "svg");
    assert_eq!(fs::read_to_string(card).unwrap(), "<svg/>");
    assert_eq!(footage.waiting().file("../project.json"), None);
    assert_eq!(footage.waiting().file("gone.js"), None);
}
