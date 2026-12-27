//! Files on a server, read by byte ranges, and servers that try to do something else with it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use uncut_media::remote::{Reach, RemoteBytes};
use uncut_media::test_support::{VIDEOS, media_set, open, tools};
use uncut_media::{ByteSource, MediaError, MediaFile, Token};

const REACH: Reach = Reach::LoopbackAsPublic;
const BLOCK: u64 = 512 * 1024;

#[derive(Clone, Debug)]
struct Asked {
    path: String,
    headers: HashMap<String, String>,
}

impl Asked {
    fn range(&self) -> Range<u64> {
        let range = self.headers["range"].strip_prefix("bytes=").unwrap();
        let (first, last) = range.split_once('-').unwrap();
        first.parse().unwrap()..last.parse::<u64>().unwrap() + 1
    }
}

struct Server {
    address: String,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Server {
    fn new(answer: impl Fn(&Asked, &mut TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<Asked>>> = Arc::default();
        let (log, answer) = (Arc::clone(&asked), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (log, answer) = (Arc::clone(&log), Arc::clone(&answer));
                std::thread::spawn(move || serve(stream, &log, &*answer));
            }
        });
        Self { address, asked }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.address)
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn open(&self, path: &str) -> Result<RemoteBytes, MediaError> {
        RemoteBytes::open(&self.url(path), None, REACH)
    }

    fn refusal(&self, path: &str) -> String {
        self.open(path).err().unwrap().to_string()
    }
}

fn serve(
    mut stream: TcpStream,
    log: &Mutex<Vec<Asked>>,
    answer: &(dyn Fn(&Asked, &mut TcpStream) + Send + Sync),
) {
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
    let Some(Ok(first)) = lines.next() else {
        return;
    };
    let headers = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty());
    let headers = headers.filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        Some((name.to_ascii_lowercase(), value.trim().to_string()))
    });
    let asked = Asked {
        path: first.split(' ').nth(1).unwrap_or_default().to_string(),
        headers: headers.collect(),
    };
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(asked.clone());
    answer(&asked, &mut stream);
}

/// Closes the connection after the answer. The client may be gone already.
fn send(stream: &mut TcpStream, status: &str, headers: &[(&str, String)], body: &[u8]) {
    let headers = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"));
    let head = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\n{}\r\n",
        headers.collect::<String>()
    );
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body));
}

fn redirect(stream: &mut TcpStream, to: &str) {
    let headers = [("Location", to.to_string()), ("Content-Length", "0".into())];
    send(stream, "302 Found", &headers, b"");
}

fn part(stream: &mut TcpStream, range: &Range<u64>, file: &[u8], tag: &str) {
    let end = range.end.min(file.len() as u64);
    let bytes = &file[range.start as usize..end as usize];
    send_part(
        stream,
        (range.start, end - 1, file.len() as u64),
        tag,
        bytes,
        bytes.len(),
    );
}

fn send_part(
    stream: &mut TcpStream,
    (first, last, total): (u64, u64, u64),
    tag: &str,
    bytes: &[u8],
    length: usize,
) {
    let headers = [
        ("Content-Range", format!("bytes {first}-{last}/{total}")),
        ("Content-Length", length.to_string()),
        ("ETag", tag.to_string()),
    ];
    send(stream, "206 Partial Content", &headers, bytes);
}

fn counted(length: u64) -> Vec<u8> {
    (0..length).map(|at| (at % 251) as u8).collect()
}

fn read(bytes: &dyn ByteSource, offset: u64, length: usize) -> std::io::Result<Vec<u8>> {
    let mut read = vec![0; length];
    let mut at = 0;
    while at < length {
        let count = bytes.read_at(offset + at as u64, &mut read[at..])?;
        if count == 0 {
            break;
        }
        at += count;
    }
    read.truncate(at);
    Ok(read)
}

#[test]
fn any_part_of_a_file_is_read_with_few_requests() {
    let file = counted(5 * BLOCK + 77);
    let served = file.clone();
    let server = Server::new(move |asked, stream| part(stream, &asked.range(), &served, "\"1\""));
    let remote = server.open("a.bin").unwrap();
    assert_eq!(remote.len(), file.len() as u64);
    assert_eq!(server.asked().len(), 1);
    for (offset, length) in [
        (0, 100),
        (BLOCK - 5, 10),
        (4 * BLOCK + 70, 500),
        (5 * BLOCK + 70, 100),
    ] {
        let start = offset as usize;
        let end = (start + length).min(file.len());
        assert_eq!(read(&remote, offset, length).unwrap(), file[start..end]);
    }
    assert_eq!(read(&remote, file.len() as u64, 10).unwrap(), b"");
    let before = server.asked().len();
    assert_eq!(read(&remote, 0, 100).unwrap(), file[..100]);
    assert_eq!(
        server.asked().len(),
        before,
        "kept parts aren't asked for again"
    );
    assert_eq!(std::fs::read(remote.copy().unwrap().path()).unwrap(), file);
    let later = &server.asked()[1];
    assert_eq!(
        later.headers.get("if-range").map(String::as_str),
        Some("\"1\"")
    );
    assert_eq!(
        later.headers.get("accept-encoding").map(String::as_str),
        Some("identity")
    );
}

#[test]
fn a_video_on_a_server_has_the_index_of_the_file() {
    for name in VIDEOS {
        let folder = media_set();
        let server = Server::new(move |asked, stream| {
            let file = std::fs::read(folder.join(asked.path.trim_start_matches('/'))).unwrap();
            part(stream, &asked.range(), &file, "\"1\"");
        });
        let remote = MediaFile::open_for_test(&server.url(name), &tools()).unwrap();
        let local = open(name);
        let samples = |file: &MediaFile| {
            let samples = file.index().map(|index| format!("{:?}", index.samples()));
            (samples, format!("{:?}", file.info()))
        };
        assert_eq!(samples(&remote), samples(&local), "{name}");
        assert_eq!(remote.probe().kind, local.probe().kind, "{name}");
    }
}

#[test]
fn addresses_that_lead_into_this_computer_are_refused() {
    let private = "is a private or local address";
    for (url, words) in [
        ("file:///etc/passwd", "the file's address isn't https"),
        ("ftp://example.com/a.mp4", "the file's address isn't https"),
        (
            "data:video/mp4;base64,AAAA",
            "the file's address isn't https",
        ),
        ("http://example.com/a.mp4", "the file's address isn't https"),
        (
            "https://user:pass@example.com/a.mp4",
            "the file's address has a password in it",
        ),
        ("https://127.0.0.1/a.mp4", private),
        ("https://2130706433/a.mp4", private),
        ("https://0x7f.1/a.mp4", private),
        ("https://017700000001/a.mp4", private),
        ("https://169.254.169.254/latest/meta-data", private),
        ("https://10.1.2.3/a.mp4", private),
        ("https://[::1]/a.mp4", private),
        ("https://[::ffff:192.168.0.1]/a.mp4", private),
        ("https://[64:ff9b::a00:1]/a.mp4", private),
        (
            "https://localhost/a.mp4",
            "points at a private or local address",
        ),
        ("not an address", "the file's address isn't a URL"),
    ] {
        let refusal = RemoteBytes::open(url, None, Reach::Public).err().unwrap();
        assert!(refusal.to_string().contains(words), "{url}: {refusal}");
        assert!(!refusal.to_string().contains("pass@"), "{refusal}");
    }
}

#[test]
fn redirects_are_checked_like_the_first_address() {
    for (to, words) in [
        ("file:///etc/passwd", "isn't https"),
        (
            "https://192.168.0.10/a.mp4",
            "is a private or local address",
        ),
        (
            "http://169.254.169.254/latest",
            "is a private or local address",
        ),
        ("//10.0.0.1/a.mp4", "is a private or local address"),
        ("http://a:b@127.0.0.1/a.mp4", "has a password in it"),
    ] {
        let server = Server::new(move |_, stream| redirect(stream, to));
        let refusal = server.refusal("a.mp4");
        assert!(refusal.contains(words), "{to}: {refusal}");
        assert_eq!(server.asked().len(), 1);
    }
    let round = Server::new(|_, stream| redirect(stream, "/again"));
    assert_eq!(
        round.refusal("a.mp4"),
        "the server redirected more than 5 times"
    );
    assert_eq!(round.asked().len(), 6);
    let nowhere = Server::new(|_, stream| send(stream, "302 Found", &[], b""));
    assert_eq!(
        nowhere.refusal("a.mp4"),
        "the server redirected without saying where"
    );
}

#[test]
fn a_redirect_is_followed_and_asked_again_when_it_runs_out() {
    let file = counted(3 * BLOCK);
    let served = file.clone();
    let storage = Server::new(move |asked, stream| {
        let is_old = asked.path == "/signed?1" && asked.range().start > 0;
        if is_old {
            return send(
                stream,
                "403 Forbidden",
                &[("Content-Length", "0".into())],
                b"",
            );
        }
        part(stream, &asked.range(), &served, "\"1\"");
    });
    let signed = storage.url("signed");
    let count = Mutex::new(0);
    let front = Server::new(move |_, stream| {
        let mut count = count.lock().unwrap();
        *count += 1;
        redirect(stream, &format!("{signed}?{count}"));
    });
    let remote = front.open("a.mp4").unwrap();
    assert_eq!(
        read(&remote, 2 * BLOCK, 9).unwrap(),
        file[2 * BLOCK as usize..][..9]
    );
    assert_eq!(front.asked().len(), 2);
}

#[test]
fn the_token_goes_to_its_own_server_alone() {
    let elsewhere = Server::new(|asked, stream| part(stream, &asked.range(), b"file", "\"1\""));
    let to = elsewhere.url("a.mp4");
    let own = Server::new(move |asked, stream| match asked.path.as_str() {
        "/moved.mp4" => redirect(stream, &to),
        "/here.mp4" => redirect(stream, "/a.mp4"),
        _ => part(stream, &asked.range(), b"file", "\"1\""),
    });
    let with_token = |path: &str| {
        let token = Token("secret-token".into());
        RemoteBytes::open(&own.url(path), Some(token), Reach::OwnServer)
    };
    let refusal = with_token("moved.mp4").err().unwrap().to_string();
    assert_eq!(refusal, "the server points at another server");
    assert!(elsewhere.asked().is_empty());
    with_token("here.mp4").unwrap();
    let last = own.asked().pop().unwrap();
    assert_eq!(
        last.headers.get("authorization").map(String::as_str),
        Some("Bearer secret-token")
    );
    own.open("a.mp4").unwrap();
    assert!(
        !own.asked()
            .pop()
            .unwrap()
            .headers
            .contains_key("authorization")
    );
}

type Trick = fn(&Range<u64>, &mut TcpStream);

#[test]
fn a_part_that_is_not_the_asked_one_is_refused() {
    let total = 4 * BLOCK;
    let another = "the server sent another part of the file than the one it was asked for";
    let tricks: [(&str, Trick, &str); 8] = [
        (
            "moved range",
            |range, stream| {
                send_part(
                    stream,
                    (range.start + 1, range.end, 4 * BLOCK),
                    "\"1\"",
                    &[0; 9],
                    9,
                );
            },
            another,
        ),
        (
            "too short a range",
            |range, stream| {
                send_part(
                    stream,
                    (range.start, range.start + 8, 4 * BLOCK),
                    "\"1\"",
                    &[0; 9],
                    9,
                );
            },
            another,
        ),
        (
            "more bytes than it says",
            |range, stream| {
                let bytes = vec![0; (range.end - range.start) as usize + 1000];
                send_part(
                    stream,
                    (range.start, range.end - 1, 4 * BLOCK),
                    "\"1\"",
                    &bytes,
                    bytes.len(),
                );
            },
            another,
        ),
        (
            "fewer bytes than it says",
            |range, stream| {
                send_part(
                    stream,
                    (range.start, range.end - 1, 4 * BLOCK),
                    "\"1\"",
                    &[0; 9],
                    9,
                );
            },
            another,
        ),
        (
            "breaks off",
            |range, stream| {
                let length = (range.end - range.start) as usize;
                send_part(
                    stream,
                    (range.start, range.end - 1, 4 * BLOCK),
                    "\"1\"",
                    &[0; 9],
                    length,
                );
            },
            "the server's answer broke off",
        ),
        (
            "no range",
            |_, stream| {
                send(
                    stream,
                    "206 Partial Content",
                    &[("Content-Length", "9".into())],
                    &[0; 9],
                );
            },
            another,
        ),
        (
            "unknown length",
            |range, stream| {
                let range = format!("bytes {}-{}/*", range.start, range.end - 1);
                send(
                    stream,
                    "206 Partial Content",
                    &[("Content-Range", range)],
                    &[0; 9],
                );
            },
            another,
        ),
        (
            "packed",
            |range, stream| {
                let range = format!("bytes {}-{}/9999999", range.start, range.end - 1);
                let headers = [
                    ("Content-Range", range),
                    ("Content-Encoding", "gzip".into()),
                ];
                send(stream, "206 Partial Content", &headers, &[0; 9]);
            },
            "the server packs its files",
        ),
    ];
    for (name, trick, words) in tricks {
        let server = Server::new(move |asked, stream| trick(&asked.range(), stream));
        let refusal = server.refusal("a.mp4");
        assert!(refusal.starts_with(words), "{name}: {refusal}");
        let later = Server::new(move |asked, stream| match asked.range() {
            range if range == (0..BLOCK) => part(stream, &range, &counted(total), "\"1\""),
            range => trick(&range, stream),
        });
        let remote = later.open("a.mp4").unwrap();
        let problem = read(&remote, 2 * BLOCK, 9).unwrap_err().to_string();
        assert!(problem.starts_with(words), "{name}, later: {problem}");
        assert!(remote.copy().is_err(), "{name}, copied");
    }
}

#[test]
fn a_file_that_changes_is_noticed() {
    for (tag, total, status) in [
        ("\"2\"", 4 * BLOCK, "206"),
        ("\"1\"", 4 * BLOCK + 1, "206"),
        ("\"1\"", 4 * BLOCK, "200"),
    ] {
        let server = Server::new(move |asked, stream| match asked.range() {
            range if range == (0..BLOCK) => part(stream, &range, &counted(4 * BLOCK), "\"1\""),
            _ if status == "200" => send(stream, "200 OK", &[], &counted(4 * BLOCK)),
            range => part(stream, &range, &counted(total), tag),
        });
        let remote = server.open("a.mp4").unwrap();
        let problem = read(&remote, 2 * BLOCK, 9).unwrap_err().to_string();
        assert_eq!(
            problem, "the file changed on the server",
            "{tag} {total} {status}"
        );
    }
}

#[test]
fn an_endless_answer_is_not_read_to_its_end() {
    let endless = |stream: &mut TcpStream, head: &str| {
        let _ = stream.write_all(head.as_bytes());
        while stream.write_all(&[0; 65536]).is_ok() {}
    };
    let start = Instant::now();
    let whole = Server::new(move |_, stream| endless(stream, "HTTP/1.1 200 OK\r\n\r\n"));
    assert_eq!(
        whole.refusal("a.mp4"),
        "the server doesn't send parts of files"
    );
    let within = Server::new(move |asked, stream| {
        let range = asked.range();
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{}\r\n\r\n",
            range.end - 1,
            u64::MAX
        );
        endless(stream, &head);
    });
    assert!(within.open("a.mp4").is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_huge_file_is_not_copied() {
    let total = 1024 * 1024 * 1024 + 1;
    let server = Server::new(move |asked, stream| {
        let range = asked.range();
        let bytes = vec![0; (range.end - range.start) as usize];
        send_part(
            stream,
            (range.start, range.end - 1, total),
            "\"1\"",
            &bytes,
            bytes.len(),
        );
    });
    let remote = server.open("a.mkv").unwrap();
    let refusal = remote.copy().err().unwrap().to_string();
    assert!(refusal.contains("over 1 GB"), "{refusal}");
    assert_eq!(server.asked().len(), 1);
}

#[test]
fn what_a_server_refuses_is_said() {
    for (status, words) in [
        ("404 Not Found", "no such file on the server"),
        ("410 Gone", "no such file on the server"),
        ("403 Forbidden", "the server doesn't allow it"),
        (
            "500 Oops",
            "the server has trouble of its own. Try again later",
        ),
    ] {
        let server = Server::new(move |_, stream| {
            send(stream, status, &[("Content-Length", "0".into())], b"");
        });
        assert_eq!(server.refusal("a.mp4"), words);
    }
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let refusal = RemoteBytes::open(&format!("http://{closed}/a"), None, REACH);
    let refusal = refusal.err().unwrap().to_string();
    assert!(
        refusal.starts_with("couldn't reach the server: "),
        "{refusal}"
    );
}

#[test]
fn an_empty_file_is_empty() {
    let server = Server::new(|_, stream| {
        let headers = [
            ("Content-Range", "bytes */0".into()),
            ("Content-Length", "0".into()),
        ];
        send(stream, "416 Range Not Satisfiable", &headers, b"");
    });
    assert_eq!(server.open("a.bin").unwrap().len(), 0);
}
