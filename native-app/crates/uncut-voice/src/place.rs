use candle_core::{DType, Device};

use crate::error::Result;

/// Where a model computes, and how exact its large part is there.
#[derive(Clone, Debug)]
pub struct Place {
    pub(crate) device: Device,
    pub(crate) dtype: DType,
}

impl Place {
    /// The Mac's GPU, with half precision.
    #[cfg(target_os = "macos")]
    pub fn gpu() -> Result<Self> {
        Ok(Self {
            device: Device::new_metal(0)?,
            dtype: DType::F16,
        })
    }

    pub fn processor() -> Self {
        Self {
            device: Device::Cpu,
            dtype: DType::F32,
        }
    }

    pub(crate) fn exact(&self) -> Self {
        Self {
            device: self.device.clone(),
            dtype: DType::F32,
        }
    }
}
