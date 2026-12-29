//! The planes of a pixel buffer as wgpu textures, without a copy.

use std::ptr::{self, NonNull};
use std::sync::Arc;

use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVMetalTexture, CVMetalTextureCache, CVMetalTextureGetTexture, CVPixelBufferGetHeightOfPlane,
    CVPixelBufferGetWidthOfPlane, CVPixelBufferIsPlanar,
};
use objc2_metal::{MTLPixelFormat, MTLTextureType};
use smallvec::SmallVec;
use uncut_media::PixelLayout;
use uncut_media::trouble;
use uncut_render::{Gpu, Planes, RenderError, plane_formats};
use wgpu::hal::{CopyExtent, api::Metal};
use wgpu::wgt::TextureUses;
use wgpu::{TextureFormat, TextureUsages, TextureView};

use crate::decode::NativePicture;

/// Turns planes of pixel buffers into textures, and remembers those it has seen.
pub(crate) struct TextureCache(CFRetained<CVMetalTextureCache>);

// SAFETY: a texture cache may be used from any thread, one at a time, and it isn't `Sync`.
unsafe impl Send for TextureCache {}

/// Keeps a plane's texture, and with it the memory of its pixels.
struct Holder {
    _texture: CFRetained<CVMetalTexture>,
    _picture: Arc<NativePicture>,
}

// SAFETY: it is only ever dropped, and Core Foundation counts references atomically.
unsafe impl Send for Holder {}
// SAFETY: as above, nothing in it can be reached.
unsafe impl Sync for Holder {}

/// What the textures are for.
#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    Read,
    Draw,
}

impl TextureCache {
    pub fn new(gpu: &Gpu) -> Result<Self, RenderError> {
        // SAFETY: the device is only used to make the cache, which retains it.
        let device = unsafe { gpu.device.as_hal::<Metal>() }
            .ok_or_else(|| RenderError::Unsupported("the device isn't Metal's".to_owned()))?;
        let mut cache = ptr::null_mut();
        // SAFETY: the pointer to write to is valid for the call, and no attributes are passed.
        let status = unsafe {
            CVMetalTextureCache::create(
                None,
                None,
                device.raw_device(),
                None,
                NonNull::from(&mut cache),
            )
        };
        let cache = NonNull::new(cache)
            .filter(|_| status == 0)
            .ok_or_else(|| refused("a texture cache", status))?;
        // SAFETY: a create function gives one reference to its caller.
        Ok(Self(unsafe { CFRetained::from_raw(cache) }))
    }

    pub fn flush(&self) {
        self.0.flush(0);
    }

    pub fn planes(
        &self,
        gpu: &Gpu,
        picture: &Arc<NativePicture>,
        layout: PixelLayout,
        purpose: Purpose,
    ) -> Result<Planes, RenderError> {
        let views = plane_formats(layout)
            .iter()
            .enumerate()
            .map(|(index, format)| self.plane(gpu, picture, index, *format, purpose))
            .collect::<Result<SmallVec<_>, _>>()?;
        Ok(Planes {
            layout,
            size: picture.size(),
            views,
            keep: None,
        })
    }

    fn plane(
        &self,
        gpu: &Gpu,
        picture: &Arc<NativePicture>,
        index: usize,
        format: TextureFormat,
        purpose: Purpose,
    ) -> Result<TextureView, RenderError> {
        let (width, height) = plane_size(picture, index);
        let mut texture = ptr::null_mut();
        // SAFETY: the buffer is alive, the size is that of its plane, and the pointer to write to is
        // valid for the call.
        let status = unsafe {
            CVMetalTextureCache::create_texture_from_image(
                None,
                &self.0,
                picture.buffer(),
                None,
                raw_format(format)?,
                width as usize,
                height as usize,
                index,
                NonNull::from(&mut texture),
            )
        };
        let texture = NonNull::new(texture)
            .filter(|_| status == 0)
            .ok_or_else(|| refused("the texture of a plane", status))?;
        // SAFETY: a create function gives one reference to its caller.
        let texture = unsafe { CFRetained::from_raw(texture) };
        let raw = CVMetalTextureGetTexture(&texture)
            .ok_or_else(|| refused("the texture of a plane", status))?;
        let holder = Holder {
            _texture: texture,
            _picture: Arc::clone(picture),
        };
        let (usage, state) = match purpose {
            Purpose::Read => (TextureUsages::TEXTURE_BINDING, TextureUses::RESOURCE),
            Purpose::Draw => (TextureUsages::RENDER_ATTACHMENT, TextureUses::COLOR_TARGET),
        };
        let descriptor = wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        };
        // SAFETY: the texture is of this device, with the format and size of the descriptor. The
        // holder keeps its memory until wgpu has no more use for it.
        let texture = unsafe {
            let texture = wgpu::hal::metal::Device::texture_from_raw(
                raw,
                format,
                MTLTextureType::Type2D,
                1,
                1,
                CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                Some(Box::new(move || drop(holder))),
            );
            gpu.device
                .create_texture_from_hal::<Metal>(texture, &descriptor, state)
        };
        Ok(texture.create_view(&wgpu::TextureViewDescriptor::default()))
    }
}

fn plane_size(picture: &NativePicture, index: usize) -> (u32, u32) {
    let buffer = picture.buffer();
    if !CVPixelBufferIsPlanar(buffer) {
        return picture.size();
    }
    let width = CVPixelBufferGetWidthOfPlane(buffer, index);
    let height = CVPixelBufferGetHeightOfPlane(buffer, index);
    (width as u32, height as u32)
}

fn raw_format(format: TextureFormat) -> Result<MTLPixelFormat, RenderError> {
    Ok(match format {
        TextureFormat::R8Unorm => MTLPixelFormat::R8Unorm,
        TextureFormat::Rg8Unorm => MTLPixelFormat::RG8Unorm,
        TextureFormat::R16Unorm => MTLPixelFormat::R16Unorm,
        TextureFormat::Rg16Unorm => MTLPixelFormat::RG16Unorm,
        TextureFormat::Rgba16Float => MTLPixelFormat::RGBA16Float,
        other => return Err(RenderError::Unsupported(format!("planes of {other:?}"))),
    })
}

fn refused(what: &str, status: i32) -> RenderError {
    RenderError::Unsupported(trouble::told(&format!("{what} can't be made"), status))
}
