use std::sync::atomic::{AtomicU32, Ordering};

/// How loud the output plays, 0 to 1. Set from any thread, read inside the callback.
#[derive(Debug)]
pub struct Volume(AtomicU32);

impl Default for Volume {
    fn default() -> Self {
        Self(AtomicU32::new(1.0_f32.to_bits()))
    }
}

impl Volume {
    pub fn set(&self, volume: f32) {
        let volume = if volume.is_nan() { 1.0 } else { volume };
        self.0
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}
