//! Layers beside GPUI's own drawing: the playhead's line above it and a picture beneath it.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::{
    CGBitmapInfo, CGColor, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage,
    CGImageAlphaInfo, CGMutablePath, CGPath,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{
    CAAutoresizingMask, CALayer, CAShapeLayer, CATransaction, kCAGravityResizeAspect,
};

use super::GpuiView;

/// A line with an 11 point cap, above everything GPUI draws.
pub struct Line {
    /// As large as the window, with y down.
    sheet: Retained<CALayer>,
    line: Retained<CALayer>,
}

// SAFETY: Core Animation layers may be changed from any thread inside a transaction, and `place`
// makes one of its own.
unsafe impl Send for Line {}
// SAFETY: as above.
unsafe impl Sync for Line {}

const CAP: f64 = 11.0;

impl Line {
    pub fn open(view: &GpuiView, colour: [f64; 4]) -> Option<Self> {
        let host = view.0.layer()?;
        let [red, green, blue, alpha] = colour;
        let paint = CGColor::new_generic_rgb(red, green, blue, alpha);
        let line = CALayer::new();
        line.setAnchorPoint(NSPoint::ZERO);
        line.setHidden(true);
        line.setBackgroundColor(Some(&paint));
        let cap = CAShapeLayer::new();
        cap.setAnchorPoint(NSPoint::ZERO);
        cap.setFillColor(Some(&paint));
        cap.setPath(Some(&cap_shape()));
        line.addSublayer(&cap);
        let sheet = CALayer::new();
        sheet.setZPosition(1.0);
        sheet.setFrame(host.bounds());
        sheet.setAutoresizingMask(
            CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
        );
        sheet.addSublayer(&line);
        host.addSublayer(&sheet);
        Some(Self { sheet, line })
    }

    /// Points of the window, y down. `None` hides it.
    pub fn place(&self, line: Option<[f64; 4]>) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        match line {
            None => self.line.setHidden(true),
            Some([x, y, width, height]) => {
                self.turn_down();
                self.line.setHidden(false);
                self.line.setPosition(NSPoint::new(x, y));
                self.line
                    .setBounds(NSRect::new(NSPoint::ZERO, NSSize::new(width, height)));
            }
        }
        CATransaction::commit();
    }

    /// Whether y goes up in the window's layer is up to AppKit.
    fn turn_down(&self) {
        if !self.sheet.contentsAreFlipped() {
            self.sheet
                .setGeometryFlipped(!self.sheet.isGeometryFlipped());
        }
    }
}

/// Its tip points down along the line, and its middle is the middle of a line of one point.
fn cap_shape() -> CFRetained<CGPath> {
    let (left, right) = (0.5 - CAP / 2.0, 0.5 + CAP / 2.0);
    let corners = [(right, 0.0), (right, 6.0), (0.5, 12.0), (left, 6.0)];
    let path = CGMutablePath::new();
    // SAFETY: a null transform means none.
    unsafe {
        CGMutablePath::move_to_point(Some(&path), std::ptr::null(), left, 0.0);
        for (x, y) in corners {
            CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), x, y);
        }
    }
    CGMutablePath::close_subpath(Some(&path));
    CFRetained::<CGPath>::from(&path)
}

impl Drop for Line {
    fn drop(&mut self) {
        self.sheet.removeFromSuperlayer();
    }
}

/// A view that shows one picture. Main thread only.
pub struct PictureView {
    view: Retained<NSView>,
}

impl PictureView {
    pub fn new() -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let view = NSView::new(main);
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            // SAFETY: a constant string of the framework.
            layer.setContentsGravity(unsafe { kCAGravityResizeAspect });
        }
        Some(Self { view })
    }

    pub fn as_ptr(&self) -> NonNull<c_void> {
        NonNull::from(&*self.view).cast()
    }

    pub fn surface(&self) -> Option<PictureSurface> {
        self.view.layer().map(PictureSurface)
    }
}

/// The layer of a `PictureView`.
pub struct PictureSurface(Retained<CALayer>);

// SAFETY: Core Animation layers may be changed from any thread inside a transaction, and `show`
// makes one of its own.
unsafe impl Send for PictureSurface {}

impl PictureSurface {
    /// `pixels` are RGBA, row by row without padding.
    pub fn show(&self, width: usize, height: usize, pixels: &[u8]) {
        let image = image_of(width, height, pixels);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        // SAFETY: a CGImage is a valid content of a layer.
        unsafe {
            self.0
                .setContents(image.as_ref().map(|image| image.as_ref()))
        };
        CATransaction::commit();
    }
}

fn image_of(width: usize, height: usize, pixels: &[u8]) -> Option<CFRetained<CGImage>> {
    let data = CFData::from_bytes(pixels);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let space = CGColorSpace::new_device_rgb()?;
    let layout = CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0);
    // SAFETY: the provider holds `width * height * 4` bytes, and no decode table is passed.
    unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            Some(&space),
            layout,
            Some(&provider),
            std::ptr::null(),
            true,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}
