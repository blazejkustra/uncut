use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use wgpu::{Device, DeviceDescriptor, DeviceType, Features, PollType, Queue, SubmissionIndex};

use crate::RenderError;

/// One per process that draws. The viewer, thumbnails and the Mac's importers share it.
pub struct Gpu {
    pub device: Device,
    pub queue: Queue,
    is_software: bool,
    is_lost: Arc<AtomicBool>,
}

impl Gpu {
    /// Metal on the Mac, Vulkan on Linux, a software adapter when there is nothing else.
    pub fn new() -> Result<Arc<Self>, RenderError> {
        if cfg!(target_os = "linux") {
            return Self::kept();
        }
        pollster::block_on(Self::open())
    }

    /// The one this process has, until it is lost. Vulkan's loader looks devices up in a list without
    /// a lock, and crashes when another thread opens or closes one at that moment.
    fn kept() -> Result<Arc<Self>, RenderError> {
        static KEPT: Mutex<Option<Arc<Gpu>>> = Mutex::new(None);
        let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(gpu) = kept.as_ref().filter(|gpu| !gpu.is_lost()) {
            return Ok(Arc::clone(gpu));
        }
        let gpu = pollster::block_on(Self::open())?;
        *kept = Some(Arc::clone(&gpu));
        Ok(gpu)
    }

    fn is_lost(&self) -> bool {
        self.is_lost.load(Ordering::Relaxed)
    }

    async fn open() -> Result<Arc<Self>, RenderError> {
        let no_adapter = |error: &dyn std::fmt::Display| RenderError::NoAdapter(error.to_string());
        let mut wanted = wgpu::InstanceDescriptor::new_without_display_handle();
        wanted.backends = wgpu::Backends::METAL | wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(wanted);
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let adapter = instance
            .request_adapter(&options)
            .await
            .map_err(|error| no_adapter(&error))?;
        let (device, queue) = adapter
            .request_device(&DeviceDescriptor {
                label: Some("uncut"),
                required_features: features_of(&adapter),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .map_err(|error| no_adapter(&error))?;
        let is_lost = Arc::new(AtomicBool::new(false));
        let lost = Arc::clone(&is_lost);
        device.set_device_lost_callback(move |_, _| lost.store(true, Ordering::Relaxed));
        Ok(Arc::new(Self {
            is_software: adapter.get_info().device_type == DeviceType::Cpu,
            device,
            queue,
            is_lost,
        }))
    }

    /// A software adapter does the work on the CPU.
    pub fn is_software(&self) -> bool {
        self.is_software
    }

    /// Waits until a submission is done, or all of them.
    pub fn wait(&self, submission: Option<SubmissionIndex>) -> Result<(), RenderError> {
        let waited = self.device.poll(PollType::Wait {
            submission_index: submission,
            timeout: None,
        });
        if waited.is_err() || self.is_lost() {
            return Err(RenderError::DeviceLost);
        }
        Ok(())
    }
}

/// Decoders give 10-bit pictures as planes of 16 bits, and encoders take them. That such a plane can
/// also be drawn into isn't promised everywhere, so it is asked for where it is.
fn features_of(adapter: &wgpu::Adapter) -> Features {
    let drawn_into = Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
    Features::TEXTURE_FORMAT_16BIT_NORM | (adapter.features() & drawn_into)
}
