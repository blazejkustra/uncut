//! The accessibility tree of a window, read from inside the process the way VoiceOver gets it.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use super::GpuiView;

#[derive(Clone, Debug, PartialEq)]
pub struct AccessNode {
    pub depth: usize,
    pub role: String,
    pub name: String,
    pub value: String,
    pub help: String,
    pub enabled: bool,
    pub focused: bool,
    /// In window points, y down.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl GpuiView {
    pub fn access_tree(&self) -> Vec<AccessNode> {
        let mut nodes = Vec::new();
        let content = self.0.window().and_then(|window| window.contentView());
        if let Some(content) = content {
            walk(&content, 0, self.screen_rect(), &mut nodes);
        }
        nodes
    }

    fn screen_rect(&self) -> NSRect {
        let Some(window) = self.0.window() else {
            return NSRect::new(NSPoint::ZERO, NSSize::ZERO);
        };
        window.convertRectToScreen(self.0.convertRect_toView(self.0.bounds(), None))
    }
}

fn walk(object: &AnyObject, depth: usize, view: NSRect, nodes: &mut Vec<AccessNode>) {
    // SAFETY: every object of the tree answers the NSAccessibility protocol, whose getters take no
    // arguments and return the types named here.
    let children: Option<Retained<NSArray<AnyObject>>> = unsafe {
        let frame: NSRect = msg_send![object, accessibilityFrame];
        let label = text(msg_send![object, accessibilityLabel]);
        let title = text(msg_send![object, accessibilityTitle]);
        nodes.push(AccessNode {
            depth,
            role: text(msg_send![object, accessibilityRole]),
            name: if label.is_empty() { title } else { label },
            value: text(msg_send![object, accessibilityValue]),
            help: text(msg_send![object, accessibilityHelp]),
            enabled: msg_send![object, isAccessibilityEnabled],
            focused: msg_send![object, isAccessibilityFocused],
            x: frame.origin.x - view.origin.x,
            y: view.origin.y + view.size.height - frame.origin.y - frame.size.height,
            width: frame.size.width,
            height: frame.size.height,
        });
        msg_send![object, accessibilityChildren]
    };
    for child in children.iter().flat_map(|children| children.iter()) {
        walk(&child, depth + 1, view, nodes);
    }
}

fn text(object: Option<Retained<AnyObject>>) -> String {
    object.map_or(String::new(), |object| {
        // SAFETY: every Objective-C object has a description.
        let text: Retained<NSString> = unsafe { msg_send![&*object, description] };
        text.to_string()
    })
}
