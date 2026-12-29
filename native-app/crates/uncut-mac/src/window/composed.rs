//! A window as Core Animation puts its layers together, also on a Mac without a screen. For tests.

use std::cell::{OnceCell, RefCell};
use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_app_kit::NSWindow;
use objc2_core_foundation::CGAffineTransform;
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize};
use objc2_metal::{
    MTLCommandBuffer, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLOrigin,
    MTLPixelFormat, MTLRegion, MTLSize, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};
use objc2_quartz_core::{
    CACurrentMediaTime, CALayer, CARenderer, CATransaction, kCARendererMetalCommandQueue,
};

type Queue = ProtocolObject<dyn MTLCommandQueue>;
type Texture = ProtocolObject<dyn MTLTexture>;

pub struct Composed {
    pub width: usize,
    /// RGBA, from the top.
    pub rows: Vec<Vec<[u8; 4]>>,
}

/// Core Animation's renderer in place of the screen's. One for all pictures of a window: each new
/// one would keep a picture of the player's few.
pub struct Composer {
    queue: Retained<Queue>,
    renderer: OnceCell<Retained<CARenderer>>,
    /// What the renderer draws into. It doesn't keep it alive itself.
    texture: RefCell<Option<Retained<Texture>>>,
}

impl Composer {
    pub fn new() -> Option<Self> {
        Some(Self {
            queue: MTLCreateSystemDefaultDevice()?.newCommandQueue()?,
            renderer: OnceCell::new(),
            texture: RefCell::default(),
        })
    }

    /// What the screen would show, with `scale` pixels to a point. Takes the layers out of the
    /// window meanwhile. None for a window without layers.
    pub fn compose(&self, window: &NSWindow, scale: f64) -> Option<Composed> {
        let layer = window.contentView()?.layer()?;
        let NSSize { width, height } = layer.bounds().size;
        let size = NSSize::new((width * scale).round(), (height * scale).round());
        let texture = texture_of(&self.queue, size)?;
        let kept = (
            layer.anchorPoint(),
            layer.position(),
            layer.affineTransform(),
        );
        let larger = CGAffineTransform {
            a: scale,
            b: 0.0,
            c: 0.0,
            d: scale,
            tx: 0.0,
            ty: 0.0,
        };
        place(&layer, (NSPoint::ZERO, NSPoint::ZERO, larger));
        self.draw(&layer, &texture, size);
        place(&layer, kept);
        Some(read(&texture))
    }

    fn renderer(&self, texture: &Retained<Texture>) -> &CARenderer {
        // SAFETY: the option takes a command queue, and `self` keeps the texture.
        let renderer = self.renderer.get_or_init(|| unsafe {
            let queue: &AnyObject = (*self.queue).as_ref();
            let options = NSDictionary::from_slices(&[kCARendererMetalCommandQueue], &[queue]);
            CARenderer::rendererWithMTLTexture_options(texture, Some(options.cast_unchecked()))
        });
        // SAFETY: as above, and nothing draws into the one before any more.
        unsafe { renderer.setDestination(texture) };
        self.texture.replace(Some(Retained::clone(texture)));
        renderer
    }

    fn draw(&self, layer: &CALayer, texture: &Retained<Texture>, size: NSSize) {
        let bounds = NSRect::new(NSPoint::ZERO, size);
        let renderer = self.renderer(texture);
        renderer.setLayer(Some(layer));
        renderer.setBounds(bounds);
        CATransaction::flush();
        // SAFETY: no time stamp is passed.
        unsafe { renderer.beginFrameAtTime_timeStamp(CACurrentMediaTime(), ptr::null_mut()) };
        renderer.addUpdateRect(bounds);
        renderer.render();
        renderer.endFrame();
        renderer.setLayer(None);
        CATransaction::flush();
        if let Some(after) = self.queue.commandBuffer() {
            after.commit();
            after.waitUntilCompleted();
        }
    }
}

fn place(layer: &CALayer, (anchor, position, transform): (NSPoint, NSPoint, CGAffineTransform)) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    layer.setAnchorPoint(anchor);
    layer.setPosition(position);
    layer.setAffineTransform(transform);
    CATransaction::commit();
}

fn texture_of(queue: &Queue, size: NSSize) -> Option<Retained<Texture>> {
    // SAFETY: AppKit's windows aren't empty.
    let kind = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::BGRA8Unorm,
            size.width as usize,
            size.height as usize,
            false,
        )
    };
    kind.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
    kind.setStorageMode(MTLStorageMode::Shared);
    queue.device().newTextureWithDescriptor(&kind)
}

/// The renderer puts the lowest row first.
fn read(texture: &Texture) -> Composed {
    let (width, height) = (texture.width(), texture.height());
    let mut pixels = vec![[0_u8; 4]; width * height];
    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width,
            height,
            depth: 1,
        },
    };
    // SAFETY: the buffer holds every row of the region.
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            NonNull::from(&mut pixels[..]).cast(),
            width * 4,
            region,
            0,
        );
    }
    let rgba = |[blue, green, red, alpha]: &[u8; 4]| [*red, *green, *blue, *alpha];
    let rows = pixels.chunks(width).rev();
    Composed {
        width,
        rows: rows.map(|row| row.iter().map(rgba).collect()).collect(),
    }
}
