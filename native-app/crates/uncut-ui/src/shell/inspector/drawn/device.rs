//! A device frame: which device, and the footage on its screen.

use gpui::{AnyElement, IntoElement as _, ParentElement as _, Styled as _, div, px};
use uncut_model::{Media, MediaKind};

use super::super::rows::{Items, row};
use super::super::section::Section;
use crate::parts::{Button, Select};
use crate::theme;
use crate::timeline::plan::{align_screen, set_device, set_screen};

pub(super) const DEVICE_FRAME: &str = "component.device-frame";
const DEVICES: [(&str, &str); 3] = [
    ("phone", "Phone"),
    ("android", "Android"),
    ("browser", "Browser"),
];
const EMPTY: &str = "Empty, shows what is under it";

impl Items<'_> {
    pub(super) fn device(&self) -> AnyElement {
        self.select(
            "Device",
            DEVICES.map(|(_, name)| name),
            |clip| {
                let props = clip.item.props.as_ref();
                let device = props.and_then(|props| props.get("device")?.as_str());
                let device = device.unwrap_or(DEVICES[0].0);
                DEVICES.iter().position(|(id, _)| *id == device)
            },
            |board, id, index| set_device(board, id, DEVICES[index].0),
        )
    }

    /// The footage under a frame, on its screen.
    pub(super) fn screen(&self) -> Section {
        let desk = self.board.desk();
        let clip = desk.screen_clip(&self.item().id);
        let now = clip.as_ref().and_then(|clip| clip.item.media.clone());
        let media = self.board.project.media.iter();
        let footage: Vec<&Media> = media
            .map(|media| &**media)
            .filter(|media| media.kind != MediaKind::Audio)
            .collect();
        let names = footage.iter().map(|media| media.name.clone());
        let names = std::iter::once(EMPTY.to_string()).chain(names);
        let chosen = footage
            .iter()
            .position(|media| Some(&media.id) == now.as_ref());
        let ids: Vec<_> = footage.iter().map(|media| media.id.clone()).collect();
        let (pick, align) = (self.models.clone(), self.edit(align_screen));
        let frame = self.item().id.clone();
        let select = Select::new(
            "Footage",
            "Footage",
            names.collect::<Vec<_>>(),
            Some(chosen.map_or(0, |index| index + 1)),
            move |index, window, cx| {
                let media = index.checked_sub(1).map(|index| ids[index].as_str());
                let planned = |board: &_, _| set_screen(board, &frame, media);
                crate::values::apply(&pick, crate::values::Keep::Edit, planned, window, cx);
            },
        );
        let select = select.disabled(self.locked.clone());
        let mut rows = vec![row("Footage", select)];
        if now.is_some() {
            let fit = Button::quiet("align-screen", "Fit footage to the screen")
                .size(theme::SMALL)
                .disabled(self.locked.clone())
                .on_press(move |_, window, cx| align(window, cx));
            rows.push(div().flex().pt(px(2.0)).child(fit).into_any_element());
        }
        Section::new("Screen", rows)
    }
}
