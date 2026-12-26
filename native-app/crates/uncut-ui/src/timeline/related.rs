//! Which items belong together: linked ones, and those that play the same media.

use std::collections::HashMap;

use uncut_model::Id;

use super::board::{At, Lane};

#[derive(Clone, Debug, Default)]
pub struct Related {
    by_link: HashMap<Id, Vec<At>>,
    followers: HashMap<Id, Vec<At>>,
    by_media: HashMap<Id, Vec<At>>,
}

impl Related {
    pub fn new(lanes: &[Lane]) -> Self {
        let mut related = Self::default();
        for (lane, row) in lanes.iter().enumerate() {
            for (clip, it) in row.clips.iter().enumerate() {
                let at = At { lane, clip };
                let mut put = |map: fn(&mut Self) -> &mut HashMap<Id, Vec<At>>, id: &Option<Id>| {
                    if let Some(id) = id {
                        map(&mut related).entry(id.clone()).or_default().push(at);
                    }
                };
                put(|it| &mut it.by_link, &it.item.link);
                put(|it| &mut it.followers, &it.item.linked_to);
                put(|it| &mut it.by_media, &it.item.media);
            }
        }
        related
    }

    pub fn of_link(&self, link: &str) -> &[At] {
        self.by_link.get(link).map_or(&[], Vec::as_slice)
    }

    pub fn followers(&self, id: &str) -> &[At] {
        self.followers.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn of_media(&self, media: &str) -> &[At] {
        self.by_media.get(media).map_or(&[], Vec::as_slice)
    }
}
