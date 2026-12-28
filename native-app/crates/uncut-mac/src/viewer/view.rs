//! The view whose layer shows the pictures. A new size gets its picture in the same transaction, so
//! that the edges of the window and of the picture move together.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSView, NSViewLayerContentsPlacement};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_foundation::{NSRect, NSSize};
use objc2_metal::MTLPixelFormat;
use objc2_quartz_core::{CALayer, CAMetalLayer};
use uncut_engine::{EngineError, Pacer, Player, Surface};

use super::pacer::DisplayPacer;
use super::presenter::LayerPresenter;

/// Main thread only. Dropping it detaches the player.
pub struct VideoView(Retained<LayerView>);

impl VideoView {
    /// `scale` is how many pixels a point of the window has.
    pub fn open(scale: f64) -> Result<Self, EngineError> {
        let main = MainThreadMarker::new();
        let main = main.ok_or_else(|| super::refused("The viewer needs the main thread."))?;
        Ok(Self(LayerView::new(main, scale)))
    }

    pub fn as_ptr(&self) -> NonNull<c_void> {
        NonNull::from(&*self.0).cast()
    }

    /// The rhythm of the display the view is on.
    pub fn display_pacer(&self) -> Box<dyn Pacer> {
        Box::new(DisplayPacer::new(&self.0))
    }

    pub fn attach(&self, player: &Player, pacer: Box<dyn Pacer>) {
        self.attach_to(player, pacer, true);
    }

    /// For a Mac whose display is off or locked.
    pub fn attach_in_the_dark(&self, player: &Player, pacer: Box<dyn Pacer>) {
        self.attach_to(player, pacer, false);
    }

    fn attach_to(&self, player: &Player, pacer: Box<dyn Pacer>, has_display: bool) {
        let presenter = LayerPresenter::new(self.0.metal_layer(), has_display);
        let surface = player.attach(presenter, pacer);
        self.0.ivars().surface.replace(Some(surface));
        self.0.fill();
    }

    pub fn set_frame(&self, frame: NSRect) {
        self.0.setFrame(frame);
    }
}

impl Drop for VideoView {
    fn drop(&mut self) {
        self.0.ivars().surface.take();
    }
}

#[derive(Default)]
struct State {
    layer: OnceCell<Retained<CAMetalLayer>>,
    surface: RefCell<Option<Surface<LayerPresenter>>>,
    /// In pixels.
    filled: Cell<(u32, u32)>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and the class has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct LayerView;

    impl LayerView {
        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<CALayer> {
            Retained::into_super(self.metal_layer())
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: the superclass has this method with this argument.
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.fill();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn did_change_scale(&self) {
            // SAFETY: the superclass has this method.
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            if let Some(window) = self.window() {
                self.metal_layer()
                    .setContentsScale(window.backingScaleFactor());
                self.fill();
            }
        }

        #[unsafe(method(viewDidUnhide))]
        fn did_unhide(&self) {
            // SAFETY: the superclass has this method.
            let _: () = unsafe { msg_send![super(self), viewDidUnhide] };
            self.draw_again();
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn did_move_to_window(&self) {
            // SAFETY: the superclass has this method.
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            if self.window().is_some() {
                self.draw_again();
            }
        }
    }
);

impl LayerView {
    fn new(main: MainThreadMarker, scale: f64) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(State::default());
        // SAFETY: NSView's init takes a frame.
        let this: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: NSRect::default()] };
        this.metal_layer().setContentsScale(scale);
        this.setWantsLayer(true);
        this.setLayerContentsPlacement(NSViewLayerContentsPlacement::TopLeft);
        this.setClipsToBounds(true);
        this
    }

    fn metal_layer(&self) -> Retained<CAMetalLayer> {
        self.ivars().layer.get_or_init(new_layer).clone()
    }

    fn draw_again(&self) {
        if let Some(surface) = &*self.ivars().surface.borrow() {
            surface.redraw();
        }
    }

    /// Shows a picture of the view's size, in the transaction AppKit has open.
    fn fill(&self) {
        let state = self.ivars();
        let surface = state.surface.borrow();
        let Some(surface) = &*surface else {
            return;
        };
        let layer = self.metal_layer();
        let (size, scale) = (self.frame().size, layer.contentsScale());
        let pixels = |points: f64| (points * scale).round() as u32;
        let size = (pixels(size.width), pixels(size.height));
        if size == state.filled.get() || size.0 == 0 || size.1 == 0 {
            return;
        }
        state.filled.set(size);
        if let Some(drawable) = surface.resize(size) {
            drawable.show_now();
        }
    }
}

fn new_layer() -> Retained<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    // SAFETY: a constant string of the framework.
    let space = unsafe { CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) };
    layer.setColorspace(space.as_deref());
    layer.setOpaque(true);
    layer.setMaximumDrawableCount(3);
    layer
}
