use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
        pollster::block_on(Self::open())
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
                // Decoders give 10-bit pictures as planes of 16 bits.
                required_features: Features::TEXTURE_FORMAT_16BIT_NORM,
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

    pub fn is_software(&self) -> bool {
        self.is_software
    }

    /// Waits until a submission is done, or all of them.
    pub fn wait(&self, submission: Option<SubmissionIndex>) -> Result<(), RenderError> {
        let waited = self.device.poll(PollType::Wait {
            submission_index: submission,
            timeout: None,
        });
        if waited.is_err() || self.is_lost.load(Ordering::Relaxed) {
            return Err(RenderError::DeviceLost);
        }
        Ok(())
    }
}
