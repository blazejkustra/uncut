//! What the Titles section has, in its groups, and how it is searched.

use std::sync::{Arc, LazyLock};

use gpui::SharedString;
use serde_json::{Value, json};
use uncut_components::{STICKER_GROUPS, Sticker, search_stickers, stickers};
use uncut_core::component::{DRAWN_COMPONENTS, SOLID};
use uncut_core::plan::{NewComponent, PluginLooks, TextPreset, text_presets};
use uncut_model::Object;
use uncut_protocol::{ContributedComponent, PluginContributions};

use crate::timeline::plan::New;

pub const STICKER: &str = "component.sticker";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Styles,
    Titles,
    Social,
    Info,
    Shapes,
    Stickers,
    Demos,
    Plugins,
}

impl Group {
    pub const ALL: [Self; 8] = [
        Self::Styles,
        Self::Titles,
        Self::Social,
        Self::Info,
        Self::Shapes,
        Self::Stickers,
        Self::Demos,
        Self::Plugins,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Styles => "Text styles",
            Self::Titles => "Titles and cards",
            Self::Social => "Social",
            Self::Info => "Info",
            Self::Shapes => "Shapes and backgrounds",
            Self::Stickers => "Stickers",
            Self::Demos => "Product demos",
            Self::Plugins => "From plugins",
        }
    }
}

/// What a press of a tile puts on the timeline.
#[derive(Clone, Debug)]
pub enum Adds {
    New(Arc<New>),
    /// The component of a plugin with this id. Its script comes into the project first.
    Script(String),
}

#[derive(Debug)]
pub struct Tile {
    pub id: SharedString,
    pub name: SharedString,
    pub group: Group,
    pub adds: Adds,
    /// Whose it is when it isn't Uncut's.
    pub plugin: Option<SharedString>,
    /// What it is found by.
    words: Vec<String>,
}

/// The group and the search words of a component, by its id without "component.".
const PLACES: [(&str, Group, &str); 24] = [
    (
        "lower-third",
        Group::Titles,
        "title caption person speaker intro",
    ),
    (
        "callout",
        Group::Titles,
        "label pointer arrow annotation look here",
    ),
    ("quote", Group::Titles, "testimonial review saying words"),
    (
        "before-after",
        Group::Titles,
        "comparison split side by side",
    ),
    ("end-card", Group::Titles, "outro logo website ending"),
    ("subscribe", Group::Social, "youtube channel button bell"),
    (
        "social-button",
        Group::Social,
        "like bell follow share comment save heart",
    ),
    (
        "follow",
        Group::Social,
        "handle username account logo youtube instagram tiktok x twitter linkedin facebook threads bluesky mastodon reddit snapchat pinterest twitch kick discord whatsapp telegram github spotify soundcloud podcast vimeo patreon substack medium website email",
    ),
    (
        "follow-card",
        Group::Social,
        "handle end outro logo avatar channel account profile youtube instagram tiktok x twitter linkedin twitch github",
    ),
    ("progress-bar", Group::Info, "loading timer percent"),
    ("countdown", Group::Info, "timer clock seconds"),
    ("checklist", Group::Info, "list todo steps tick tasks"),
    (
        "steps",
        Group::Info,
        "numbered list how to tutorial guide process instructions sequence recipe",
    ),
    ("rating", Group::Info, "stars review score"),
    ("price-tag", Group::Info, "sale cost discount shop deal"),
    ("map-pin", Group::Info, "location place travel city"),
    ("chart", Group::Info, "bars graph data numbers"),
    (
        "shape",
        Group::Shapes,
        "rectangle circle line arrow star triangle box media",
    ),
    ("image-frame", Group::Shapes, "picture photo logo media"),
    ("device-frame", Group::Demos, "phone laptop mockup screen"),
    ("code-block", Group::Demos, "snippet programming"),
    ("terminal", Group::Demos, "command line shell"),
    ("agent-log", Group::Demos, "ai model"),
    ("compare-table", Group::Demos, "benchmark"),
];

fn words_of(text: &str) -> impl Iterator<Item = String> + '_ {
    let words = text.split(|letter: char| !letter.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    words.map(str::to_lowercase)
}

impl From<New> for Adds {
    fn from(new: New) -> Self {
        Self::New(Arc::new(new))
    }
}

impl Tile {
    fn new(id: &str, name: &str, group: Group, keywords: &str, adds: Adds) -> Self {
        let words = words_of(name)
            .chain(words_of(group.name()))
            .chain(words_of(keywords));
        Self {
            id: id.to_string().into(),
            name: name.to_string().into(),
            group,
            adds,
            plugin: None,
            words: words.collect(),
        }
    }

    fn of_component(manifest: &Value) -> Option<Self> {
        let id = manifest["id"].as_str()?;
        let known = id.trim_start_matches("component.");
        let (_, group, keywords) = PLACES.iter().find(|(place, ..)| *place == known)?;
        let new = New::Component(NewComponent {
            component: id.to_string(),
            ..NewComponent::default()
        });
        Some(Self::new(
            id,
            manifest["name"].as_str()?,
            *group,
            keywords,
            new.into(),
        ))
    }

    fn of_sticker(sticker: &Sticker) -> Self {
        let props = sticker.props();
        let name = props.contains_key("art").then(|| sticker.name.clone());
        let new = New::Component(NewComponent {
            component: STICKER.to_string(),
            props,
            name,
        });
        let id = format!("sticker-{}", sticker.key);
        Self::new(&id, &sticker.name, Group::Stickers, "", new.into())
    }

    fn of_plugin(mut self, plugin: &str) -> Self {
        self.words.extend(words_of(plugin));
        self.plugin = Some(plugin.to_string().into());
        self
    }

    fn of_look(look: &Value) -> Option<Self> {
        let (id, name) = (look["id"].as_str()?, look["name"].as_str()?);
        let preset = TextPreset {
            id: id.to_string(),
            look: id.to_string(),
            label: name.to_string(),
            text: look["text"].as_str().unwrap_or(name).to_string(),
            is_from_plugin: true,
        };
        let tile = Self::new(id, name, Group::Styles, "words", New::Text(preset).into());
        Some(tile.of_plugin(look["pluginName"].as_str()?))
    }

    fn of_script(component: &ContributedComponent) -> Self {
        let (id, name) = (&component.id, &component.name);
        let adds = Adds::Script(id.clone());
        Self::new(id, name, Group::Plugins, "", adds).of_plugin(&component.plugin_name)
    }

    /// Every word of the query starts one of its words.
    pub fn fits(&self, query: &str) -> bool {
        words_of(query).all(|wanted| self.words.iter().any(|word| word.starts_with(&wanted)))
    }

    /// Texts and stickers are always there.
    pub fn can_be_hidden(&self) -> bool {
        !matches!(self.group, Group::Styles | Group::Stickers)
    }

    /// The frame that shows it best, of `SAMPLE_FRAMES`, and the props it shows with.
    pub fn sample(&self) -> (f64, Object) {
        let known = self.id.trim_start_matches("component.");
        let frame = match known {
            _ if self.group == Group::Stickers => 30.0,
            "callout" => 30.0,
            "subscribe" => 20.0,
            "terminal" | "lower-third" => 45.0,
            "compare-table" => 75.0,
            "agent-log" | "checklist" => 150.0,
            "progress-bar" => 200.0,
            _ => 60.0,
        };
        let props = match known {
            "subscribe" | "social-button" => json!({ "cursor": false }),
            "device-frame" => json!({ "color": "#6b6b73" }),
            _ => json!({}),
        };
        (frame, props.as_object().cloned().unwrap_or_default())
    }
}

/// Everything but the stickers.
pub static TILES: LazyLock<Vec<Arc<Tile>>> = LazyLock::new(|| {
    let texts = text_presets().into_iter().map(|preset| {
        let (id, label) = (format!("text-{}", preset.id), preset.label.clone());
        Tile::new(
            &id,
            &label,
            Group::Styles,
            "words",
            New::Text(preset).into(),
        )
    });
    let components = DRAWN_COMPONENTS.iter().filter_map(Tile::of_component);
    let background = Tile::new(
        SOLID,
        "Background",
        Group::Shapes,
        "colour color gradient fill backdrop media",
        New::Background.into(),
    );
    let all = texts.chain(components).chain([background]);
    all.map(Arc::new).collect()
});

/// A group of stickers by its name.
type Sheet = (&'static str, Vec<Arc<Tile>>);

pub static STICKERS: LazyLock<Vec<Sheet>> = LazyLock::new(|| {
    let group = |name: &'static str| {
        let own = stickers().iter().filter(|sticker| sticker.group == name);
        (name, own.map(Tile::of_sticker).map(Arc::new).collect())
    };
    STICKER_GROUPS.map(group).into()
});

/// What the allowed plugins add: their text styles and their components.
pub fn of_plugins(added: &PluginContributions) -> Vec<Arc<Tile>> {
    let looks = added.looks.iter().filter_map(Tile::of_look);
    let components = added.components.iter().map(Tile::of_script);
    looks.chain(components).map(Arc::new).collect()
}

pub fn looks_of(added: &PluginContributions) -> PluginLooks {
    let looks = added.looks.iter();
    looks
        .filter_map(|look| Some((look["id"].as_str()?.to_string(), look.clone())))
        .collect()
}

/// The best first.
pub fn found_stickers(query: &str) -> Vec<Arc<Tile>> {
    let all = || STICKERS.iter().flat_map(|(_, tiles)| tiles);
    let found = search_stickers(query).into_iter().filter_map(|sticker| {
        let id = format!("sticker-{}", sticker.key);
        all().find(|tile| tile.id == id).cloned()
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(query: &str) -> Vec<&'static str> {
        let found = TILES.iter().filter(|tile| tile.fits(query));
        found.map(|tile| tile.name.as_ref()).collect()
    }

    #[test]
    fn every_drawn_component_has_its_place() {
        let placed: Vec<&str> = TILES.iter().map(|tile| tile.id.as_ref()).collect();
        let drawn = DRAWN_COMPONENTS.iter().filter_map(|it| it["id"].as_str());
        let missing: Vec<&str> = drawn.filter(|id| !placed.contains(id)).collect();
        assert_eq!(missing, [STICKER]);
        let stickers: usize = STICKERS.iter().map(|(_, tiles)| tiles.len()).sum();
        assert_eq!(stickers, 193);
    }

    #[test]
    fn every_word_of_a_search_starts_a_word_of_the_tile() {
        assert_eq!(names("gradient"), ["Background"]);
        assert_eq!(names("lower th"), ["Lower third", "Lower third"]);
        assert_eq!(names("youtube subscribe"), ["Subscribe button"]);
        assert!(names("gradient phone").is_empty());
    }

    #[test]
    fn a_plugin_adds_its_looks_and_components() {
        let added: PluginContributions = serde_json::from_value(json!({
            "looks": [{
                "id": "taste.soft-card", "name": "Soft card", "text": "Hello",
                "pluginName": "Good taste", "size": 0.1,
            }],
            "components": [{
                "id": "taste.sticker", "name": "Label", "description": "", "plugin": "taste",
                "pluginName": "Good taste", "params": {}, "defaults": {},
            }],
            "rules": [],
        }))
        .unwrap();
        let tiles = of_plugins(&added);
        assert!(tiles.iter().all(|tile| tile.fits("good taste")));
        let groups: Vec<Group> = tiles.iter().map(|tile| tile.group).collect();
        assert_eq!(groups, [Group::Styles, Group::Plugins]);
        let Adds::New(new) = &tiles[0].adds else {
            panic!("a look adds a text")
        };
        assert!(matches!(&**new, New::Text(preset) if preset.text == "Hello"));
        assert!(looks_of(&added).contains_key("taste.soft-card"));
    }
}
