//! The tokens of the design: colours, type, sizes and times. Greys are exactly neutral.

use std::time::Duration;

use gpui::{App, FontWeight, Pixels, Rgba, px};
use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode};

const fn hex(rgb: u32) -> Rgba {
    faded(rgb, 1.0)
}

pub const fn faded(rgb: u32, alpha: f32) -> Rgba {
    Rgba {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: alpha,
    }
}

pub const STAGE: Rgba = hex(0x0a0a0a);
pub const LANE: Rgba = hex(0x0e0e0e);
pub const PANEL: Rgba = hex(0x121212);
pub const SHEET: Rgba = hex(0x161616);
pub const RAISED: Rgba = hex(0x1b1b1b);
pub const POPOVER: Rgba = hex(0x1f1f1f);
pub const HOVER: Rgba = hex(0x232323);
pub const ACTIVE: Rgba = hex(0x2c2c2c);
/// The active segment lies on `RAISED`, where `ACTIVE` is hard to see.
pub const SEGMENT: Rgba = hex(0x343434);
pub const HAIRLINE: Rgba = faded(0xffffff, 0.07);
pub const BORDER: Rgba = faded(0xffffff, 0.09);
pub const BORDER_STRONG: Rgba = faded(0xffffff, 0.14);
pub const SCRIM: Rgba = faded(0x000000, 0.55);
pub const CLEAR: Rgba = faded(0x000000, 0.0);

pub const TEXT: Rgba = hex(0xededed);
pub const TEXT_2: Rgba = hex(0xa6a6a6);
pub const TEXT_3: Rgba = hex(0x8c8c8c);
pub const DISABLED: Rgba = hex(0x5c5c5c);
pub const CONTROL_OUTLINE: Rgba = hex(0x6e6e6e);
pub const WHITE: Rgba = hex(0xffffff);
pub const ON_PRIMARY: Rgba = hex(0x0a0a0a);
pub const PRIMARY_HOVER: Rgba = hex(0xffffff);
pub const PRIMARY_PRESSED: Rgba = hex(0xd4d4d4);

pub const PLAYHEAD_LINE: [f32; 4] = [1.0; 4];
pub const ACCENT: Rgba = hex(0x4a9eff);
/// An item that isn't there yet.
pub const GHOST: Rgba = faded(0x4a9eff, 0.16);
/// The first agent, and what it did.
pub const AGENT: Rgba = hex(0xe6b84a);
const FURTHER_AGENTS: [Rgba; 5] = [
    hex(0xc08ae6),
    hex(0x4bb3c4),
    hex(0xe58fb1),
    hex(0x8fbf5a),
    hex(0xededed),
];
pub const BLACK: Rgba = hex(0x000000);
/// Your messages.
pub const BUBBLE: Rgba = hex(0x242424);
/// A block of the main track that stayed as it was.
pub const STRIP_BLOCK: Rgba = hex(0x8c8c8c);
pub const OK: Rgba = hex(0x4cc38a);
pub const WARNING: Rgba = hex(0xf2994a);
pub const ERROR: Rgba = hex(0xf2716b);

pub const REGULAR: FontWeight = FontWeight::NORMAL;
pub const MEDIUM: FontWeight = FontWeight::MEDIUM;
pub const SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;
pub const FONT: &str = "Inter";
pub const MONO: &str = "JetBrains Mono";

/// Size and line height.
#[derive(Clone, Copy)]
pub struct Type(pub f32, pub f32);

pub const TINY: Type = Type(11.0, 14.0);
pub const SMALL: Type = Type(12.0, 16.0);
pub const BODY: Type = Type(13.0, 18.0);
pub const CHAT: Type = Type(14.0, 21.0);
pub const TITLE: Type = Type(15.0, 20.0);
pub const DISPLAY: Type = Type(18.0, 24.0);

pub const RADIUS_CLIP: Pixels = px(4.0);
pub const RADIUS_CONTROL: Pixels = px(6.0);
pub const RADIUS_ROW: Pixels = px(8.0);
pub const RADIUS_BLOCK: Pixels = px(10.0);
pub const RADIUS_SHEET: Pixels = px(14.0);

pub const DENSE: f32 = 24.0;
pub const CONTROL: f32 = 28.0;
pub const MAIN: f32 = 32.0;
/// The first row of a panel, so that neighbours stand on one line.
pub const HEAD: f32 = 44.0;

pub const MENU_IN: Duration = Duration::from_millis(120);
pub const PANELS: Duration = Duration::from_millis(180);
pub const SHEET_IN: Duration = Duration::from_millis(200);
pub const TOOLTIP_AFTER: Duration = Duration::from_millis(500);
const CARET: Duration = Duration::from_millis(500);
/// A caret nobody types at stops blinking, and with it every redraw.
const CARET_RESTS_AFTER: Duration = Duration::from_secs(8);
pub const TOAST_FOR: Duration = Duration::from_secs(5);
pub const TOAST_WITH_CHOICE: Duration = Duration::from_secs(10);
pub const TOAST_MOST: Duration = Duration::from_secs(15);

/// cubic-bezier(0.2, 0, 0, 1), the curve of everything that moves.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let bezier = |a: f32, b: f32, s: f32| {
        let rest = 1.0 - s;
        3.0 * rest * rest * s * a + 3.0 * rest * s * s * b + s * s * s
    };
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..16 {
        let middle = (low + high) / 2.0;
        if bezier(0.2, 0.0, middle) < t {
            low = middle;
        } else {
            high = middle;
        }
    }
    bezier(0.0, 1.0, (low + high) / 2.0)
}

/// The colour of an agent by its place in the project's list.
pub fn agent(place: usize) -> Rgba {
    match place.checked_sub(1) {
        None => AGENT,
        Some(further) => FURTHER_AGENTS[further % FURTHER_AGENTS.len()],
    }
}

/// The kit's inputs take their colours from its own theme.
pub fn install(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.font_family = FONT.into();
    theme.mono_font_family = MONO.into();
    theme.background = CLEAR.into();
    theme.foreground = TEXT.into();
    theme.muted_foreground = TEXT_3.into();
    theme.caret = ACCENT.into();
    theme.cursor_blink = CursorBlink::blinking(CARET).with_idle_timeout(CARET_RESTS_AFTER);
    theme.selection = faded(0x4a9eff, 0.35).into();
    theme.link = ACCENT.into();
    theme.link_hover = ACCENT.into();
    theme.muted = RAISED.into();
    theme.border = BORDER.into();
    theme.ring = ACCENT.into();
    theme.scrollbar_thumb = faded(0xffffff, 0.18).into();
    theme.scrollbar_thumb_hover = faded(0xffffff, 0.3).into();
    Theme::sync_base(cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(colour: Rgba) -> f32 {
        let channel = |value: f32| {
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(colour.r) + 0.7152 * channel(colour.g) + 0.0722 * channel(colour.b)
    }

    fn contrast(over: Rgba, under: Rgba) -> f32 {
        let (a, b) = (luminance(over) + 0.05, luminance(under) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_is_readable_on_every_ground_it_is_used_on() {
        for ground in [PANEL, RAISED, HOVER, POPOVER, SHEET, BUBBLE] {
            assert!(contrast(TEXT, ground) >= 4.5);
            assert!(contrast(TEXT_2, ground) >= 4.5);
            assert!(contrast(TEXT_3, ground) >= 4.5);
        }
        assert!(contrast(TEXT_2, ACTIVE) >= 4.5);
        assert!(contrast(ON_PRIMARY, TEXT) >= 4.5);
    }

    #[test]
    fn outlines_and_rings_can_be_told_from_their_ground() {
        for ground in [PANEL, RAISED, HOVER, POPOVER, SHEET] {
            assert!(contrast(CONTROL_OUTLINE, ground) >= 3.0);
            assert!(contrast(ACCENT, ground) >= 3.0);
        }
    }

    #[test]
    fn the_curve_starts_and_ends_at_rest_and_never_turns_back() {
        assert!(ease(0.0) < 0.001 && ease(1.0) > 0.999);
        let steps: Vec<f32> = (0..=50).map(|step| ease(step as f32 / 50.0)).collect();
        assert!(steps.windows(2).all(|pair| pair[1] >= pair[0]));
    }
}
