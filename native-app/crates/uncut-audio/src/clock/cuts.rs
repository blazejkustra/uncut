use std::sync::atomic::{AtomicU64, Ordering};

use crate::Cut;

/// The newest epoch, and the newest one that began with silence. Both in one number, so that
/// nobody sees one without the other.
#[derive(Debug, Default)]
pub struct Cuts(AtomicU64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Epochs {
    pub newest: u32,
    pub silenced: u32,
}

impl Epochs {
    fn packed(self) -> u64 {
        u64::from(self.newest) << 32 | u64::from(self.silenced)
    }

    fn unpacked(packed: u64) -> Self {
        Self {
            newest: (packed >> 32) as u32,
            silenced: packed as u32,
        }
    }

    fn after(self, cut: Cut) -> Self {
        let newest = self.newest + 1;
        let silenced = match cut {
            Cut::Silence => newest,
            Cut::Replace => self.silenced,
        };
        Self { newest, silenced }
    }
}

impl Cuts {
    pub fn now(&self) -> Epochs {
        Epochs::unpacked(self.0.load(Ordering::Acquire))
    }

    /// Gives the new epoch.
    pub fn raise(&self, cut: Cut) -> u32 {
        let next = |packed| Some(Epochs::unpacked(packed).after(cut).packed());
        let before = self.0.try_update(Ordering::AcqRel, Ordering::Acquire, next);
        let before = before.unwrap_or_else(|unchanged| unchanged);
        Epochs::unpacked(before).after(cut).newest
    }
}
