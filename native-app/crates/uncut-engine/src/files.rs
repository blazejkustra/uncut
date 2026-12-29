//! The media files that are open, shared by pictures and sound. Opening one reads its tables, which
//! may take long, so it happens on a thread of its own.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use uncut_media::tools::Tools;
use uncut_media::trouble;
use uncut_media::{MediaAddress, MediaError, MediaFile};

/// A file that couldn't be opened is tried again after this long, when somebody asks.
const RETRY_AFTER: Duration = Duration::from_secs(2);

pub struct Files {
    tools: Tools,
    known: Mutex<HashMap<MediaAddress, Entry>>,
    news: Condvar,
}

enum Entry {
    Opening,
    Open(Arc<MediaFile>),
    Failed(MediaError, Instant),
}

pub enum Asked {
    /// `tell` is called once it is known.
    Opening,
    Open(Arc<MediaFile>),
    Failed(MediaError),
}

impl Files {
    pub fn new(tools: Tools) -> Arc<Self> {
        Arc::new(Self {
            tools,
            known: Mutex::default(),
            news: Condvar::new(),
        })
    }

    /// Returns at once.
    pub fn ask(
        self: &Arc<Self>,
        address: &MediaAddress,
        tell: impl FnOnce() + Send + 'static,
    ) -> Asked {
        let mut known = self.lock();
        match known.get(address) {
            Some(Entry::Opening) => return Asked::Opening,
            Some(Entry::Open(file)) => return Asked::Open(Arc::clone(file)),
            Some(Entry::Failed(error, at)) if at.elapsed() < RETRY_AFTER => {
                return Asked::Failed(error.clone());
            }
            Some(Entry::Failed(..)) | None => {}
        }
        known.insert(address.clone(), Entry::Opening);
        drop(known);
        let (files, wanted) = (Arc::clone(self), address.clone());
        let opener = thread::Builder::new().name("uncut-open".into());
        let started = opener.spawn(move || {
            // Whoever is told asks again, and gets the file or the failure.
            let _ = files.open_now(&wanted);
            tell();
        });
        if let Err(error) = started {
            let error =
                MediaError::Decoder(format!("this Mac is too busy: {}", trouble::reason(&error)));
            let failed = Entry::Failed(error.clone(), Instant::now());
            self.lock().insert(address.clone(), failed);
            return Asked::Failed(error);
        }
        Asked::Opening
    }

    /// Blocks until it is open.
    pub fn open(&self, address: &MediaAddress) -> Result<Arc<MediaFile>, MediaError> {
        let mut known = self.lock();
        loop {
            match known.get(address) {
                Some(Entry::Opening) => {
                    known = self
                        .news
                        .wait(known)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                Some(Entry::Open(file)) => return Ok(Arc::clone(file)),
                Some(Entry::Failed(error, at)) if at.elapsed() < RETRY_AFTER => {
                    return Err(error.clone());
                }
                Some(Entry::Failed(..)) | None => {
                    known.insert(address.clone(), Entry::Opening);
                    drop(known);
                    return self.open_now(address);
                }
            }
        }
    }

    fn open_now(&self, address: &MediaAddress) -> Result<Arc<MediaFile>, MediaError> {
        let opened = MediaFile::open(address, &self.tools);
        let entry = match &opened {
            Ok(file) => Entry::Open(Arc::clone(file)),
            Err(error) => Entry::Failed(error.clone(), Instant::now()),
        };
        self.lock().insert(address.clone(), entry);
        self.news.notify_all();
        opened
    }

    /// The next one who asks opens it anew.
    pub fn forget(&self, address: &MediaAddress) {
        let mut known = self.lock();
        if matches!(known.get(address), Some(Entry::Open(_))) {
            known.remove(address);
        }
    }

    /// Closes every other file.
    pub fn keep_only(&self, wanted: &HashSet<MediaAddress>) {
        self.lock()
            .retain(|address, entry| wanted.contains(address) || matches!(entry, Entry::Opening));
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<MediaAddress, Entry>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
