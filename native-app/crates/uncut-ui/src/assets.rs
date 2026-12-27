//! Fonts and icons, inside the binary. Their licences lie beside them.

use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

#[derive(rust_embed::RustEmbed)]
#[folder = "assets"]
struct Files;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Files::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let names = Files::iter().filter(|name| name.starts_with(path));
        Ok(names.map(|name| name.to_string().into()).collect())
    }
}

pub fn load_fonts(cx: &App) -> Result<()> {
    let fonts = Files::iter().filter(|name| name.ends_with(".ttf"));
    let fonts = fonts
        .filter_map(|name| Files::get(&name))
        .map(|file| file.data);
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
