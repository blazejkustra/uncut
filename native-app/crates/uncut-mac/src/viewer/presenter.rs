//! The drawables of a `CAMetalLayer`.

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLDrawable, MTLTextureType};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer, CATransaction};
use uncut_render::{Gpu, Presenter};
use wgpu::hal::{CopyExtent, api::Metal};
use wgpu::wgt::TextureUses;
use wgpu::{TextureFormat, TextureUsages, TextureView};

pub struct LayerPresenter {
    layer: Retained<CAMetalLayer>,
    has_device: bool,
    /// Something takes the pictures that are presented without a transaction.
    has_display: bool,
}

// SAFETY: Core Animation lets a Metal layer be drawn into from one thread other than the main one.
unsafe impl Send for LayerPresenter {}

/// One picture of the layer.
pub struct LayerDrawable {
    drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    view: TextureView,
}

// SAFETY: a drawable may be presented from any thread, and only one has it at a time.
unsafe impl Send for LayerDrawable {}

impl LayerDrawable {
    /// In the transaction the caller is in, when the layer presents with transactions.
    pub fn show_now(&self) {
        self.drawable.present();
    }
}

impl LayerPresenter {
    pub(super) fn new(layer: Retained<CAMetalLayer>, has_display: bool) -> Self {
        Self {
            layer,
            has_device: false,
            has_display,
        }
    }

    fn use_device(&mut self, gpu: &Gpu) -> Option<()> {
        if !self.has_device {
            // SAFETY: the device is only handed to the layer, which retains it.
            let device = unsafe { gpu.device.as_hal::<Metal>() }?;
            in_a_transaction(|| self.layer.setDevice(Some(device.raw_device())));
            self.has_device = true;
        }
        Some(())
    }

    fn next(&mut self, gpu: &Gpu, size: (u32, u32)) -> Option<LayerDrawable> {
        self.use_device(gpu)?;
        let wanted = CGSize::new(f64::from(size.0), f64::from(size.1));
        if self.layer.drawableSize() != wanted {
            in_a_transaction(|| self.layer.setDrawableSize(wanted));
        }
        let drawable = self.layer.nextDrawable()?;
        let view = view_of(gpu, &drawable, size);
        Some(LayerDrawable { drawable, view })
    }
}

impl Presenter for LayerPresenter {
    type Drawable = LayerDrawable;
    const FORMAT: TextureFormat = TextureFormat::Bgra8Unorm;

    fn acquire(&mut self, gpu: &Gpu, size: (u32, u32)) -> Option<LayerDrawable> {
        autoreleasepool(|_| self.next(gpu, size))
    }

    fn view<'a>(&self, drawable: &'a LayerDrawable) -> &'a TextureView {
        &drawable.view
    }

    fn present(&mut self, gpu: &Gpu, drawable: LayerDrawable) {
        if !self.has_display {
            self.present_in_transaction(gpu, drawable);
            return;
        }
        in_a_transaction(|| self.layer.setPresentsWithTransaction(false));
        after_the_work(gpu, |buffer| {
            buffer.presentDrawable(ProtocolObject::from_ref(&*drawable.drawable));
            buffer.commit();
        });
    }

    fn present_in_transaction(&mut self, gpu: &Gpu, drawable: LayerDrawable) {
        let drawable = self.ready_for_main(gpu, drawable);
        autoreleasepool(|_| {
            in_a_transaction(|| drawable.show_now());
            CATransaction::flush();
        });
    }

    fn ready_for_main(&mut self, gpu: &Gpu, drawable: LayerDrawable) -> LayerDrawable {
        after_the_work(gpu, |buffer| {
            buffer.commit();
            buffer.waitUntilScheduled();
        });
        in_a_transaction(|| self.layer.setPresentsWithTransaction(true));
        drawable
    }
}

/// A change of a layer outside of one opens a transaction that only a run loop ends. The render
/// thread has none, so everything it changes later would wait too.
fn in_a_transaction(change: impl FnOnce()) {
    CATransaction::begin();
    change();
    CATransaction::commit();
}

/// Gives a command buffer that runs after everything submitted before.
fn after_the_work(gpu: &Gpu, command: impl FnOnce(&ProtocolObject<dyn MTLCommandBuffer>)) {
    autoreleasepool(|_| {
        // SAFETY: wgpu's queue isn't changed, it only gets one more command buffer.
        let queue = unsafe { gpu.queue.as_hal::<Metal>() };
        let buffer = queue.and_then(|queue| queue.as_raw().commandBuffer());
        if let Some(buffer) = buffer {
            command(&buffer);
        }
    });
}

fn view_of(
    gpu: &Gpu,
    drawable: &ProtocolObject<dyn CAMetalDrawable>,
    size: (u32, u32),
) -> TextureView {
    let (width, height) = size;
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
        format: LayerPresenter::FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    };
    let extent = CopyExtent {
        width,
        height,
        depth: 1,
    };
    // SAFETY: the texture is of this device, with the format and size of the descriptor, and what it
    // holds doesn't matter.
    let texture = unsafe {
        let texture = wgpu::hal::metal::Device::texture_from_raw(
            drawable.texture(),
            LayerPresenter::FORMAT,
            MTLTextureType::Type2D,
            1,
            1,
            extent,
            None,
        );
        gpu.device.create_texture_from_hal::<Metal>(
            texture,
            &descriptor,
            TextureUses::UNINITIALIZED,
        )
    };
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}
