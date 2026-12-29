//! The socket: JSON lines in, JSON lines out, one client after the other.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc as answers;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

type Line = (String, answers::Sender<String>);

/// Panics when the socket can't be made, as a test run without it is of no use.
pub fn open(path: &Path) -> UnboundedReceiver<Line> {
    std::fs::remove_file(path).ok();
    let listener = UnixListener::bind(path).expect("the driver's socket opens");
    let (send, receive) = unbounded_channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream, &send).ok();
        }
    });
    receive
}

fn serve(stream: UnixStream, orders: &UnboundedSender<Line>) -> std::io::Result<()> {
    let mut out = stream.try_clone()?;
    for line in BufReader::new(stream).lines() {
        let (send, answer) = answers::channel();
        if orders.send((line?, send)).is_err() {
            break;
        }
        let Ok(answer) = answer.recv() else { break };
        writeln!(out, "{answer}")?;
    }
    Ok(())
}
