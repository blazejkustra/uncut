//! A skill or a brief: a name, a line about it, and what it tells the agent.

use gpui::{App, Entity, Window};
use uncut_protocol::{
    BrandDeleteSkill, BrandSaveSkill, BrandScope, BrandSkill, SaveSkill, SaveTemplate,
    TemplateInfo, TemplatesDelete, TemplatesFill, TemplatesSave, WhichBrand, WhichTemplate,
};

use crate::agent::{Chip, ChipKind};
use crate::kits::{Kits, ToChat};
use crate::parts::{Popups, Toast};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Skill,
    Template,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Template => "template",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub description: String,
    pub body: String,
    pub scope: BrandScope,
    /// Who brings it. None for the user's own, which can be changed.
    pub owner: Option<String>,
}

impl From<&BrandSkill> for Piece {
    fn from(skill: &BrandSkill) -> Self {
        let owner = skill.plugin_name.clone().or_else(|| skill.plugin.clone());
        Self {
            kind: Kind::Skill,
            id: skill.id.clone(),
            name: skill.name.clone(),
            description: skill.description.clone(),
            body: skill.body.clone(),
            scope: skill.scope,
            owner: match skill.builtin {
                Some(true) => Some("Uncut".to_string()),
                _ => owner,
            },
        }
    }
}

impl From<&TemplateInfo> for Piece {
    fn from(template: &TemplateInfo) -> Self {
        Self {
            kind: Kind::Template,
            id: template.id.clone(),
            name: template.name.clone(),
            description: template.description.clone(),
            body: template.body.clone(),
            scope: BrandScope::Global,
            owner: (template.builtin == Some(true)).then(|| "Uncut".to_string()),
        }
    }
}

pub fn skill_chip(id: &str, name: &str) -> Chip {
    Chip {
        kind: ChipKind::Skill(id.to_string()),
        label: name.to_string(),
        frame: None,
        picture: None,
    }
}

/// The filled brief goes into the message for the user to read and send.
pub fn brief_to_chat(kits: &Entity<Kits>, id: &str, window: &mut Window, cx: &mut App) {
    let which = WhichTemplate { id: id.to_string() };
    kits.update(cx, |kits, cx| {
        kits.ask::<TemplatesFill>(
            which,
            |_, filled, window, cx| {
                if !filled.missing.is_empty() {
                    let missing = filled.missing.join(", ");
                    let text = format!("The project has nothing yet for: {missing}.");
                    window.defer(cx, move |window, cx| {
                        Popups::toast(Toast::new(text), window, cx);
                    });
                }
                cx.emit(ToChat {
                    text: filled.text,
                    chips: Vec::new(),
                });
            },
            window,
            cx,
        );
    });
}

impl Piece {
    pub fn is_own(&self) -> bool {
        self.owner.is_none()
    }

    pub fn to_chat(&self, kits: &Entity<Kits>, window: &mut Window, cx: &mut App) {
        match self.kind {
            Kind::Template => brief_to_chat(kits, &self.id, window, cx),
            Kind::Skill => {
                let chips = vec![skill_chip(&self.id, &self.name)];
                let text = String::new();
                kits.update(cx, |_, cx| cx.emit(ToChat { text, chips }));
            }
        }
    }

    pub fn save(self, kits: &Entity<Kits>, window: &mut Window, cx: &mut App) {
        kits.update(cx, |kits, cx| match self.kind {
            Kind::Skill => {
                let skill = BrandSkill {
                    id: self.id,
                    name: self.name,
                    scope: self.scope,
                    description: self.description,
                    body: self.body,
                    ..BrandSkill::default()
                };
                kits.change::<BrandSaveSkill>(SaveSkill { skill }, window, cx);
            }
            Kind::Template => {
                let template = TemplateInfo {
                    id: self.id,
                    name: self.name,
                    description: self.description,
                    body: self.body,
                    ..TemplateInfo::default()
                };
                let asked = SaveTemplate { template };
                let take = |kits: &mut Kits, all, _: &mut Window, cx: &mut gpui::Context<Kits>| {
                    kits.take_templates(all, cx);
                };
                kits.ask::<TemplatesSave>(asked, take, window, cx);
            }
        });
    }

    pub fn delete(self, kits: &Entity<Kits>, window: &mut Window, cx: &mut App) {
        match self.kind {
            Kind::Skill => {
                let which = WhichBrand {
                    id: self.id,
                    scope: self.scope,
                };
                kits.update(cx, |kits, cx| {
                    kits.change::<BrandDeleteSkill>(which, window, cx);
                });
            }
            Kind::Template => delete_template(self.id, kits, window, cx),
        }
    }

    pub fn copy(&self, kits: &Kits) -> Self {
        let name = format!("{} copy", self.name);
        Self {
            id: kits.free_id(&name),
            name,
            owner: None,
            ..self.clone()
        }
    }
}

pub fn delete_template(id: String, kits: &Entity<Kits>, window: &mut Window, cx: &mut App) {
    kits.update(cx, |kits, cx| {
        let take = |kits: &mut Kits, all, _: &mut Window, cx: &mut gpui::Context<Kits>| {
            kits.take_templates(all, cx);
        };
        kits.ask::<TemplatesDelete>(WhichTemplate { id }, take, window, cx);
    });
}
