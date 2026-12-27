//! What a window works with when its projects are on a server.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use uncut_media::Cancel;
use uncut_protocol::{Client, SaveMulti};
use uncut_server::remote::{
    Place, RemoteClient, RemoteFootage, Status, Transfer, download_export, upload_file,
};
use uncut_ui::away::{Elsewhere, Line, Step};
use uncut_ui::host::TakeFolders;

type TellLine = Box<dyn Fn(Line) + Send + Sync>;

/// The connection of a window to its server. It ends with the window.
pub struct Server {
    name: String,
    place: Place,
    pub client: Arc<dyn Client>,
    pub footage: RemoteFootage,
    news: Arc<News>,
}

struct News {
    line: Mutex<Line>,
    tell: Mutex<Option<TellLine>>,
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl News {
    fn take(&self, status: Status) {
        let line = match status {
            Status::Connecting => Line::Connecting,
            Status::Connected => Line::Connected,
            Status::Lost { why } => Line::Lost(why),
        };
        let mut now = locked(&self.line);
        // It tries again and again: that isn't news while nothing came of it.
        if line == Line::Connecting && matches!(*now, Line::Lost(_)) {
            return;
        }
        *now = line.clone();
        if let Some(tell) = &*locked(&self.tell) {
            tell(line);
        }
    }
}

impl Server {
    pub fn connect(name: String, place: Place) -> io::Result<Arc<Self>> {
        let news = Arc::new(News {
            line: Mutex::new(Line::Connecting),
            tell: Mutex::default(),
        });
        let told = Arc::clone(&news);
        let tell = Box::new(move |status| told.take(status));
        let app = concat!("Uncut ", env!("CARGO_PKG_VERSION"));
        let client: Arc<dyn Client> = Arc::new(RemoteClient::connect(place.clone(), app, tell)?);
        Ok(Arc::new(Self {
            footage: RemoteFootage::new(place.clone(), &client)?,
            name,
            place,
            client,
            news,
        }))
    }
}

fn on_the_way(work: impl FnOnce() + Send + 'static) {
    let started = thread::Builder::new()
        .name("uncut-transfer".into())
        .spawn(work);
    if let Err(error) = started {
        tracing::error!("a file can't be moved: {error}");
    }
}

impl Elsewhere for Server {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn watch(&self, tell: TellLine) {
        let now = locked(&self.news.line);
        tell(now.clone());
        *locked(&self.news.tell) = Some(tell);
    }

    fn upload(&self, file: &Path, cancel: Cancel, tell: Box<dyn Fn(Step) + Send>) {
        let (place, file) = (self.place.clone(), file.to_path_buf());
        on_the_way(move || {
            let transfer = Transfer {
                place: &place,
                cancel: &cancel,
                tell: &mut |part| tell(Step::Part(part)),
            };
            let sent = upload_file(transfer, &file);
            tell(sent.map_or_else(Step::Failed, Step::Done));
        });
    }

    fn download(&self, job: &str, to: &Path, cancel: Cancel, tell: Box<dyn Fn(Step) + Send>) {
        let (place, job, to) = (self.place.clone(), job.to_string(), to.to_path_buf());
        on_the_way(move || {
            let transfer = Transfer {
                place: &place,
                cancel: &cancel,
                tell: &mut |part| tell(Step::Part(part)),
            };
            let saved = download_export(transfer, &job, &to);
            let saved = saved.map(|()| to.display().to_string());
            tell(saved.map_or_else(Step::Failed, Step::Done));
        });
    }
}

/// Takes are recorded into the folder of a project, which isn't on this Mac.
pub struct NoTakes;

impl TakeFolders for NoTakes {
    fn make(&self, _: &Path, _: Option<&str>) -> Result<PathBuf, String> {
        Err(
            "This project is on another computer. Record in a project of this Mac, then drop the \
             take here."
                .to_string(),
        )
    }

    fn voice(&self) -> Result<PathBuf, String> {
        Err(
            "Voices stay on the computer that has the project. Work on this Mac to record one."
                .to_string(),
        )
    }

    fn note(&self, _: &Path, _: &SaveMulti) {}

    fn remove(&self, _: &Path) {}
}
