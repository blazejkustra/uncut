//! Fonts and icons, inside the binary. Their licences lie beside them.

use std::borrow::Cow;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD as BASE64;
use gpui::{App, AssetSource, Result, SharedString};

#[derive(rust_embed::RustEmbed)]
#[folder = "assets"]
struct Files;

/// The icon of a plugin comes in its address.
const DATA_SVG: &str = "data:image/svg+xml;base64,";

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(picture) = path.strip_prefix(DATA_SVG) {
            return Ok(Some(BASE64.decode(picture)?.into()));
        }
        Ok(Files::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let names = Files::iter().filter(|name| name.starts_with(path));
        Ok(names.map(|name| name.to_string().into()).collect())
    }
}

/// The fonts that films bring along, for their names in the list of fonts.
const OF_FILMS: [&[u8]; 2] = [
    include_bytes!("../../../assets/fonts/DMSans-Variable.ttf"),
    include_bytes!("../../../assets/fonts/DMMono-Regular.ttf"),
];

pub fn load_fonts(cx: &App) -> Result<()> {
    let fonts = Files::iter().filter(|name| name.ends_with(".ttf"));
    let fonts = fonts
        .filter_map(|name| Files::get(&name))
        .map(|file| file.data)
        .chain(OF_FILMS.map(Cow::Borrowed));
    cx.text_system().add_fonts(fonts.collect())
}

macro_rules! icons {
    ($($icon:ident = $file:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon {
            $($icon,)*
        }

        impl Icon {
            pub fn path(self) -> &'static str {
                match self {
                    $(Self::$icon => concat!("icons/", $file, ".svg"),)*
                }
            }

            #[cfg(test)]
            const ALL: &'static [Self] = &[$(Self::$icon,)*];
        }
    };
}

icons! {
    Library = "panel-left",
    LibraryOpen = "panel-left-open",
    Chat = "message-square",
    Note = "sticky-note",
    Undo = "undo-2",
    Redo = "redo-2",
    ChevronDown = "chevron-down",
    ChevronRight = "chevron-right",
    Media = "film",
    Transcript = "text-quote",
    Titles = "type",
    Effects = "blend",
    Sound = "music",
    Record = "circle-dot",
    Camera = "video",
    Phone = "smartphone",
    Generate = "image-plus",
    Brand = "swatch-book",
    Search = "search",
    Sort = "arrow-up-down",
    Plus = "plus",
    Minus = "minus",
    Folder = "folder",
    FolderOpen = "folder-open",
    Play = "play-fill",
    Pause = "pause-fill",
    ToStart = "chevron-first",
    ToEnd = "chevron-last",
    PreviousEdit = "skip-back",
    NextEdit = "skip-forward",
    FullScreen = "maximize",
    LeaveFullScreen = "minimize",
    Select = "mouse-pointer-2",
    Blade = "scissors-line-dashed",
    Slip = "move-horizontal",
    Roll = "fold-horizontal",
    Hand = "hand",
    Snap = "magnet",
    Skim = "scan-eye",
    Link = "link-2",
    Lanes = "rows-3",
    Mixer = "audio-lines",
    More = "ellipsis",
    Inspector = "sliders-horizontal",
    Compose = "square-pen",
    Send = "arrow-up",
    Close = "x",
    Check = "check",
    Settings = "settings",
    Lock = "lock",
    Unlock = "lock-open",
    Shown = "eye",
    Hidden = "eye-off",
    Heard = "volume-2",
    Muted = "volume-x",
    Solo = "headphones",
    Warning = "triangle-alert",
    Info = "info",
    Trash = "trash",
    General = "settings-2",
    Labs = "flask-conical",
    Privacy = "shield",
    Machines = "monitor",
    Keyboard = "keyboard",
    Plugins = "blocks",
    Curve = "spline",
    Keys = "diamond",
    Copy = "copy",
    ArrowDown = "arrow-down",
    ArrowUp = "arrow-up",
    History = "history",
    File = "file",
    Attach = "paperclip",
    Stop = "square",
    Back = "arrow-left",
    ChevronLeft = "chevron-left",
    AtBottom = "align-end-horizontal",
    AtMiddle = "align-center-horizontal",
    AtTop = "align-start-horizontal",
    AtRight = "align-end-vertical",
    AtCenter = "align-center-vertical",
    AtLeft = "align-start-vertical",
    AlignRight = "align-right",
    AlignCenter = "align-center",
    AlignLeft = "align-left",
    Italic = "italic",
    Reset = "rotate-ccw",
    Area = "square-dashed-mouse-pointer",
    ZoomPart = "scan-search",
    Follow = "locate-fixed",
    Mention = "at-sign",
    Accent = "highlighter",
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_in_the_binary_with_the_design_stroke() {
        for icon in Icon::ALL {
            let file = Files::get(icon.path()).unwrap_or_else(|| panic!("no file for {icon:?}"));
            let text = String::from_utf8(file.data.into_owned()).unwrap();
            assert!(text.contains(r#"stroke-width="2.25""#), "{icon:?}");
        }
    }
}
