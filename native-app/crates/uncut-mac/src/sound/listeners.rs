use std::ffi::c_void;
use std::ptr::{NonNull, without_provenance_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crossbeam_channel::Sender;
use objc2_core_audio::{
    AudioObjectAddPropertyListener, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectRemovePropertyListener, kAudioObjectPropertyScopeWildcard,
};

use super::hardware::Property;

/// Who wants to know, by number. The system may still call a listener while it is taken away, so it
/// gets a number to look up here and never a pointer that could be gone.
static ASKING: Mutex<Vec<(usize, Sender<()>)>> = Mutex::new(Vec::new());
static NEXT: AtomicUsize = AtomicUsize::new(1);

fn asking() -> MutexGuard<'static, Vec<(usize, Sender<()>)>> {
    ASKING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends a note whenever one of some properties changes, until it is dropped. In any scope, as the
/// system doesn't always tell in the one they are read in.
pub struct Listeners {
    number: usize,
    properties: Vec<Property>,
}

impl Listeners {
    pub fn new(mut properties: Vec<Property>, notes: Sender<()>) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        asking().push((number, notes));
        for property in &mut properties {
            property.scope = kAudioObjectPropertyScopeWildcard;
        }
        properties.retain(|property| {
            let mut address = property.address();
            // SAFETY: the address lives through the call, and `tell` never follows its pointer.
            let status = unsafe {
                AudioObjectAddPropertyListener(
                    property.of,
                    NonNull::from(&mut address),
                    Some(tell),
                    without_provenance_mut(number),
                )
            };
            status == 0
        });
        Self { number, properties }
    }
}

impl Drop for Listeners {
    fn drop(&mut self) {
        for property in &self.properties {
            let mut address = property.address();
            // SAFETY: as above. For a device that is gone it does nothing.
            unsafe {
                AudioObjectRemovePropertyListener(
                    property.of,
                    NonNull::from(&mut address),
                    Some(tell),
                    without_provenance_mut(self.number),
                )
            };
        }
        asking().retain(|(number, _)| *number != self.number);
    }
}

unsafe extern "C-unwind" fn tell(
    _object: AudioObjectID,
    _count: u32,
    _addresses: NonNull<AudioObjectPropertyAddress>,
    number: *mut c_void,
) -> i32 {
    let asking = asking();
    if let Some((_, notes)) = asking.iter().find(|(own, _)| *own == number.addr()) {
        // A full channel already holds a note.
        let _ = notes.try_send(());
    }
    0
}
