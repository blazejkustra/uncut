//! Links dragged from a browser. GPUI's window takes nothing but files.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSDragOperation, NSDraggingDestination, NSDraggingInfo,
    NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypeString, NSPasteboardTypeURL, NSView,
};
use objc2_foundation::{NSArray, NSObjectProtocol, NSPoint};

/// The places are in points from the top left of the window's content.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkDrag {
    Entered { link: String, at: (f64, f64) },
    Moved { at: (f64, f64) },
    Dropped { at: (f64, f64) },
    Left,
}

/// Answers whether the link can be let go here.
pub type TellLink = Box<dyn Fn(LinkDrag) -> bool>;

define_class!(
    // SAFETY: NSView may be subclassed, and the class has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TellLink]
    struct LinkCatcher;

    // SAFETY: NSView is an NSObject.
    unsafe impl NSObjectProtocol for LinkCatcher {}

    impl LinkCatcher {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// The pointer goes through to what is below.
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }
    }

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl NSDraggingDestination for LinkCatcher {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            let at = self.place(info);
            let link = link_on(&info.draggingPasteboard());
            answer(link.is_some_and(|link| self.tell(LinkDrag::Entered { link, at })))
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            let at = self.place(info);
            answer(self.tell(LinkDrag::Moved { at }))
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.tell(LinkDrag::Left);
        }

        #[unsafe(method(performDragOperation:))]
        fn perform(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let at = self.place(info);
            self.tell(LinkDrag::Dropped { at })
        }

        #[unsafe(method(concludeDragOperation:))]
        fn conclude(&self, _: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.tell(LinkDrag::Left);
        }
    }
);

impl LinkCatcher {
    fn tell(&self, drag: LinkDrag) -> bool {
        (self.ivars())(drag)
    }

    fn place(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> (f64, f64) {
        let at = self.convertPoint_fromView(info.draggingLocation(), None);
        (at.x, at.y)
    }
}

fn answer(is_taken: bool) -> NSDragOperation {
    match is_taken {
        true => NSDragOperation::Copy,
        false => NSDragOperation::None,
    }
}

/// Lies over the whole view.
pub fn catch(view: &NSView, main: MainThreadMarker, tell: TellLink) {
    let catcher = LinkCatcher::alloc(main).set_ivars(tell);
    // SAFETY: NSView's init takes a frame.
    let catcher: Retained<LinkCatcher> =
        unsafe { msg_send![super(catcher), initWithFrame: view.bounds()] };
    catcher.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    // SAFETY: AppKit's constants are there for the life of the app.
    let types = unsafe { [NSPasteboardTypeURL, NSPasteboardTypeString] };
    catcher.registerForDraggedTypes(&NSArray::from_slice(&types));
    view.addSubview(&catcher);
}

fn link_on(board: &NSPasteboard) -> Option<String> {
    // SAFETY: as above.
    let (file, url, text) = unsafe {
        (
            NSPasteboardTypeFileURL,
            NSPasteboardTypeURL,
            NSPasteboardTypeString,
        )
    };
    if board.stringForType(file).is_some() {
        return None;
    }
    let found = board
        .stringForType(url)
        .or_else(|| board.stringForType(text))?;
    link_in(&found.to_string())
}

fn link_in(text: &str) -> Option<String> {
    let link = text.trim();
    let is_web = link.starts_with("https://") || link.starts_with("http://");
    (is_web && !link.contains(char::is_whitespace)).then(|| link.to_string())
}

#[cfg(test)]
mod tests {
    use objc2_foundation::NSString;

    use super::*;

    fn dragged(kinds: &[(&NSString, &str)]) -> Option<String> {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let types: Vec<&NSString> = kinds.iter().map(|(kind, _)| *kind).collect();
        // SAFETY: nobody owns what is put on this board.
        unsafe { board.declareTypes_owner(&NSArray::from_slice(&types), None) };
        for (kind, text) in kinds {
            board.setString_forType(&NSString::from_str(text), kind);
        }
        let link = link_on(&board);
        board.clearContents();
        link
    }

    #[test]
    fn a_browser_drags_a_link_and_the_finder_does_not() {
        // SAFETY: AppKit's constants are there for the life of the app.
        let (file, url, text) = unsafe {
            (
                NSPasteboardTypeFileURL,
                NSPasteboardTypeURL,
                NSPasteboardTypeString,
            )
        };
        let link = "https://example.com/watch?v=1";
        assert_eq!(
            dragged(&[(url, link), (text, "A video")]).as_deref(),
            Some(link)
        );
        assert_eq!(dragged(&[(text, link)]).as_deref(), Some(link));
        assert_eq!(dragged(&[(text, "see https://example.com")]), None);
        assert_eq!(dragged(&[(file, "file:///a.mp4"), (url, link)]), None);
    }
}
