//! The media of the open project as the window reads them, on this Mac or from a server.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use uncut_core::Envelope;
use uncut_core::clip_box::Rect;
use uncut_core::effects::Cutout;
use uncut_core::source::ReversedRange;
use uncut_engine::MediaLibrary;
use uncut_media::{Filmstrip, Matte, MediaAddress, Peaks};
use uncut_model::Id;
use uncut_server::remote::RemoteFootage;
use uncut_server::{Footage, HeardSounds, LibraryPictures};

/// Every call blocks.
pub trait Material: MediaLibrary {
    fn poster(&self, media: &str) -> Option<PathBuf>;
    /// The frames along a video, when they were made before.
    fn filmstrip(&self, media: &str) -> Option<Filmstrip>;
    fn make_filmstrip(&self, media: &str) -> Option<Filmstrip>;
    fn peaks(&self, media: &str) -> Option<Peaks>;
    fn recent(&self, id: &str) -> Option<PathBuf>;
    /// A JPEG.
    fn moment(&self, fingerprint: &str, second: u32) -> Option<Vec<u8>>;
    fn sound(&self, id: &str) -> Result<PathBuf, String>;
    fn set_uses_proxies(&self, uses: bool);
    /// Whether project folders can be read here.
    fn is_here(&self) -> bool;
}

macro_rules! media_library {
    ($of:ty) => {
        impl MediaLibrary for $of {
            fn original(&self, media: &Id) -> Option<MediaAddress> {
                self.footage.original(media)
            }

            fn proxy(&self, media: &Id) -> Option<MediaAddress> {
                self.footage.proxy(media)
            }

            fn reversed(&self, media: &Id, part: ReversedRange) -> Option<MediaAddress> {
                self.footage.reversed(media, part)
            }

            fn matte(&self, media: &Id, cutout: &Cutout, seconds: f64) -> Option<Arc<Matte>> {
                self.footage.matte(media, cutout, seconds)
            }

            fn faces(&self, media: &Id, seconds: f64) -> Option<Vec<(u32, Rect)>> {
                self.footage.faces(media, seconds)
            }

            fn envelope(&self, media: &Id) -> Option<Arc<Envelope>> {
                self.footage.envelope(media)
            }

            fn file(&self, name: &str) -> Option<PathBuf> {
                self.footage.file(name)
            }

            fn brand_fonts(&self) -> Vec<PathBuf> {
                self.footage.brand_fonts()
            }
        }
    };
}

pub struct Here {
    pub footage: Footage,
    pub library: LibraryPictures,
    pub sounds: HeardSounds,
}

media_library!(Here);

impl Material for Here {
    fn poster(&self, media: &str) -> Option<PathBuf> {
        self.footage.poster(media)
    }

    fn filmstrip(&self, media: &str) -> Option<Filmstrip> {
        self.footage.filmstrip(media)
    }

    fn make_filmstrip(&self, media: &str) -> Option<Filmstrip> {
        self.footage.make_filmstrip(media)
    }

    fn peaks(&self, media: &str) -> Option<Peaks> {
        self.footage.peaks(media)
    }

    fn recent(&self, id: &str) -> Option<PathBuf> {
        self.library.recent(id)
    }

    fn moment(&self, fingerprint: &str, second: u32) -> Option<Vec<u8>> {
        self.library.moment(fingerprint, second)
    }

    fn sound(&self, id: &str) -> Result<PathBuf, String> {
        self.sounds.file(id)
    }

    fn set_uses_proxies(&self, uses: bool) {
        self.footage.set_uses_proxies(uses);
    }

    fn is_here(&self) -> bool {
        true
    }
}

/// The server makes a strip when it is asked for one, so those that came are remembered.
pub struct There {
    footage: RemoteFootage,
    strips: Mutex<HashMap<String, Filmstrip>>,
}

media_library!(There);

impl There {
    pub fn new(footage: RemoteFootage) -> Self {
        Self {
            footage,
            strips: Mutex::default(),
        }
    }

    fn strips(&self) -> MutexGuard<'_, HashMap<String, Filmstrip>> {
        self.strips.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Material for There {
    fn poster(&self, media: &str) -> Option<PathBuf> {
        self.footage.poster(media)
    }

    fn filmstrip(&self, media: &str) -> Option<Filmstrip> {
        let strip = self.strips().get(media).cloned();
        strip.filter(|strip| strip.picture.exists())
    }

    fn make_filmstrip(&self, media: &str) -> Option<Filmstrip> {
        let strip = self.footage.filmstrip(media)?;
        self.strips().insert(media.to_string(), strip.clone());
        Some(strip)
    }

    fn peaks(&self, media: &str) -> Option<Peaks> {
        self.footage.peaks(media)
    }

    fn recent(&self, id: &str) -> Option<PathBuf> {
        self.footage.recent(id)
    }

    fn moment(&self, fingerprint: &str, second: u32) -> Option<Vec<u8>> {
        std::fs::read(self.footage.moment(fingerprint, second)?).ok()
    }

    fn sound(&self, id: &str) -> Result<PathBuf, String> {
        let sound = self.footage.sound(id);
        sound.ok_or_else(|| "The sound couldn't be loaded from the server.".to_string())
    }

    fn set_uses_proxies(&self, uses: bool) {
        self.footage.set_uses_proxies(uses);
    }

    fn is_here(&self) -> bool {
        false
    }
}
