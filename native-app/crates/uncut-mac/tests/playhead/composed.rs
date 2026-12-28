//! The playhead's line as Core Animation draws it, in a real window.

use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSView, NSWindow, NSWindowStyleMask,
};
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
use uncut_mac::window::{GpuiView, Line};

const SIZE: (f64, f64) = (200.0, 100.0);
const LARGER: (f64, f64) = (260.0, 170.0);
const PLACE: [f64; 4] = [60.0, 20.0, 1.0, 30.0];
const LOWER: [f64; 4] = [60.0, 90.0, 1.0, 40.0];
const CAP: f64 = 11.0;

define_class!(
    // SAFETY: NSView may be subclassed, and the class has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    fn new(main: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // SAFETY: NSView's init takes a frame.
        unsafe { msg_send![Self::alloc(main), initWithFrame: frame] }
    }
}

pub fn check() {
    let main = MainThreadMarker::new().expect("the main thread");
    let mut wrong = Vec::new();
    for is_flipped in [false, true] {
        for scale in [1.0, 2.0] {
            let mut check = |what: &str, place: [f64; 4], change: &dyn Fn(&Scene)| {
                let scene = Scene::open(main, is_flipped);
                scene.line.place(Some(PLACE));
                CATransaction::flush();
                change(&scene);
                if let Err(seen) = scene.picture(scale).check(place, scale) {
                    wrong.push(format!(
                        "{what}, flipped host: {is_flipped}, scale {scale}: {seen}"
                    ));
                }
            };
            check("placed", PLACE, &|_| ());
            check("after a resize", PLACE, &|scene| scene.resize(LARGER));
            check("placed after a resize", LOWER, &|scene| {
                scene.resize(LARGER);
                scene.line.place(Some(LOWER));
            });
            check("after the host turned", PLACE, &|scene| {
                let host = scene.host.layer().expect("a layer");
                host.setGeometryFlipped(!is_flipped);
                scene.line.place(Some(PLACE));
            });
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    a_resize_animates_nothing(main);
    a_dropped_line_leaves_nothing(main);
}

fn a_resize_animates_nothing(main: MainThreadMarker) {
    let scene = Scene::open(main, false);
    scene.line.place(Some(PLACE));
    CATransaction::flush();
    scene.resize(LARGER);
    let host = scene.host.layer().expect("a layer");
    // SAFETY: nobody changes the list meanwhile.
    let layers = unsafe { host.sublayers() }.expect("the line's layers");
    let moving = layers.iter().filter_map(|layer| layer.animationKeys());
    assert_eq!(moving.count(), 0);
}

fn a_dropped_line_leaves_nothing(main: MainThreadMarker) {
    let Scene { host, line, .. } = Scene::open(main, false);
    let layer = host.layer().expect("a layer");
    // SAFETY: nobody changes the list meanwhile.
    let count = || unsafe { layer.sublayers() }.map_or(0, |layers| layers.len());
    assert_eq!(count(), 1);
    drop(line);
    assert_eq!(count(), 0);
}

struct Scene {
    window: Retained<NSWindow>,
    content: Retained<NSView>,
    host: Retained<NSView>,
    line: Line,
}

impl Scene {
    fn open(main: MainThreadMarker, is_flipped: bool) -> Self {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(SIZE.0, SIZE.1));
        // SAFETY: a window made here, and not released when it closes.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(main),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        let content = window.contentView().expect("a view");
        content.setWantsLayer(true);
        let host = match is_flipped {
            false => NSView::initWithFrame(NSView::alloc(main), frame),
            true => Retained::into_super(FlippedView::new(main, frame)),
        };
        host.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        host.setWantsLayer(true);
        content.addSubview(&host);
        // SAFETY: a live view, on the main thread.
        let view = unsafe { GpuiView::new(NonNull::from(&*host).cast()) }.expect("a view");
        let line = Line::open(&view, [0.0, 1.0, 0.0, 1.0]).expect("a line");
        Self {
            window,
            content,
            host,
            line,
        }
    }

    fn resize(&self, (width, height): (f64, f64)) {
        self.window.setContentSize(NSSize::new(width, height));
        CATransaction::flush();
    }

    /// Takes the layers out of the window.
    fn picture(self, scale: f64) -> Picture {
        let layer = self.content.layer().expect("a layer");
        let size = layer.bounds().size;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        layer.setAnchorPoint(NSPoint::ZERO);
        layer.setPosition(NSPoint::ZERO);
        layer.setAffineTransform(CGAffineTransform {
            a: scale,
            b: 0.0,
            c: 0.0,
            d: scale,
            tx: 0.0,
            ty: 0.0,
        });
        CATransaction::commit();
        composed(&layer, NSSize::new(size.width * scale, size.height * scale))
    }
}

/// How many pixels each row has of the line, from the top.
struct Picture(Vec<usize>);

impl Picture {
    fn check(&self, [_, y, _, height]: [f64; 4], scale: f64) -> Result<(), String> {
        let rows = || self.0.iter().enumerate().filter(|(_, count)| **count > 0);
        let first = rows().next().map(|(row, _)| row);
        let last = rows().next_back().map(|(row, _)| row + 1);
        let widths = first
            .zip(last)
            .map(|(first, last)| (self.0[first], self.0[last - 1]));
        let pixels = |points: f64| (points * scale) as usize;
        let seen = (first, last, widths);
        let asked = (
            Some(pixels(y)),
            Some(pixels(y + height)),
            Some((pixels(CAP), pixels(1.0))),
        );
        (seen == asked).then_some(()).ok_or(format!(
            "first row, end and the widths there are {seen:?}, not {asked:?}"
        ))
    }
}

/// Core Animation's renderer puts the lowest row first.
fn composed(layer: &CALayer, size: NSSize) -> Picture {
    let device = MTLCreateSystemDefaultDevice().expect("a graphics processor");
    let queue = device.newCommandQueue().expect("a queue");
    let (width, height) = (size.width as usize, size.height as usize);
    // SAFETY: a size above zero.
    let kind = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::BGRA8Unorm,
            width,
            height,
            false,
        )
    };
    kind.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
    kind.setStorageMode(MTLStorageMode::Shared);
    let texture = device.newTextureWithDescriptor(&kind).expect("a texture");
    let bounds = NSRect::new(NSPoint::ZERO, size);
    // SAFETY: the option takes a command queue, and the texture lives until the end.
    let renderer = unsafe {
        let queue: &AnyObject = (*queue).as_ref();
        let options = NSDictionary::from_slices(&[kCARendererMetalCommandQueue], &[queue]);
        CARenderer::rendererWithMTLTexture_options(&texture, Some(options.cast_unchecked()))
    };
    renderer.setLayer(Some(layer));
    renderer.setBounds(bounds);
    CATransaction::flush();
    // SAFETY: no time stamp is passed.
    unsafe { renderer.beginFrameAtTime_timeStamp(CACurrentMediaTime(), ptr::null_mut()) };
    renderer.addUpdateRect(bounds);
    renderer.render();
    renderer.endFrame();
    let after = queue.commandBuffer().expect("a command buffer");
    after.commit();
    after.waitUntilCompleted();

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
    let is_line = |[_, green, red, _]: &&[u8; 4]| *green > 120 && *red < 120;
    let rows = pixels.chunks(width).rev();
    Picture(rows.map(|row| row.iter().filter(is_line).count()).collect())
}
