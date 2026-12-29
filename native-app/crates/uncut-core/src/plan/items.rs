use uncut_compat::text::trim;
use uncut_model::{MediaKind, Op, UpdateMedia};

use super::desk::Desk;
use super::fields::Fields;
use super::{GONE, Plan, Planned};
use crate::edit::fields_ending_at;
use crate::source::known_length;

/// What the head of an item switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemSwitch {
    Mute,
    Locked,
}

impl ItemSwitch {
    fn key(self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::Locked => "locked",
        }
    }
}

impl Desk {
    /// Gives an item a name of its own. Without letters it goes by its media's again.
    pub fn rename_item(&self, item: &str, name: &str) -> Plan {
        let name = trim(name);
        let (set, summary) = if name.is_empty() {
            let set = Fields::new().null("name");
            (set, format!("Reset the name of {item}"))
        } else {
            let set = Fields::new().text("name", name);
            (set, format!("Rename {item} to {name}"))
        };
        Plan::new(vec![set.update(item)], summary)
    }

    /// Changes what a media is called. None without letters. Its file keeps its name.
    pub fn rename_media(&self, media: &str, name: &str) -> Option<Plan> {
        let name = trim(name);
        if name.is_empty() {
            return None;
        }
        let set = Fields::new().text("name", name).into_object();
        let op: Op = UpdateMedia::new(media.to_owned(), set).into();
        Some(Plan::new(vec![op], format!("Rename media to {name}")))
    }

    pub fn switch_item(&self, item: &str, switch: ItemSwitch) -> Planned {
        let spot = self.find(item).ok_or(GONE)?;
        let was = match switch {
            ItemSwitch::Mute => spot.item.mute,
            ItemSwitch::Locked => spot.item.locked,
        };
        let on = was != Some(true);
        let what = match (switch, on) {
            (ItemSwitch::Mute, true) => "Mute",
            (ItemSwitch::Mute, false) => "Unmute",
            (ItemSwitch::Locked, true) => "Lock",
            (ItemSwitch::Locked, false) => "Unlock",
        };
        let set = if on {
            Fields::new().flag(switch.key(), true)
        } else {
            Fields::new().null(switch.key())
        };
        let name = spot.item.name.as_deref().unwrap_or(item);
        Ok(Plan::new(vec![set.update(item)], format!("{what} {name}")))
    }

    /// Plays another media from its start in an item, for as long as before or as the media lasts.
    pub fn replace_media(&self, item: &str, media: &str) -> Planned {
        let found = self.find(item).zip(self.media(media));
        let (spot, media) = found.ok_or("That media isn't in the project any more.")?;
        let is_picture = media.kind == MediaKind::Image;
        let length = known_length(media);
        let length = length.filter(|_| !is_picture && spot.item.loops != Some(true));
        let duration = length.map_or(spot.item.duration, |length| {
            let lasts = (length / spot.item.speed.unwrap_or(1.0)).floor();
            spot.item.duration.min(lasts).max(1.0)
        });
        let set = Fields::new()
            .text("media", &media.id)
            .when(is_picture, |fields| fields.null("in"))
            .when(!is_picture, |fields| fields.number("in", 0.0))
            .number("duration", duration)
            .when(is_picture, |fields| fields.null("speed"))
            .and(fields_ending_at(spot.item, duration, self.fps()));
        let summary = format!("Replace the media of {item} with {}", media.name);
        Ok(Plan::new(vec![set.update(item)], summary))
    }
}
