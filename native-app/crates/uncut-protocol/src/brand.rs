//! Brand kits and skills: the user's own, a project's, and those the user has in Claude Code.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrandScope {
    /// Of the user, for every project.
    #[default]
    Global,
    Project,
}

/// Names of files in the kit's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrandLogos {
    /// For light backgrounds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandColour {
    pub hex: String,
    #[serde(default)]
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandFont {
    pub family: String,
    #[serde(default)]
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    /// Its font file in the kit's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleColour {
    pub hex: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// What an agent read out of a reference.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BrandStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub palette: Vec<StyleColour>,
    #[serde(rename = "type")]
    pub typography: String,
    pub shot_lengths: String,
    pub transitions: String,
    pub camera: String,
    pub grain: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BrandKit {
    pub id: String,
    pub name: String,
    pub scope: BrandScope,
    pub logos: BrandLogos,
    pub colors: Vec<BrandColour>,
    pub fonts: Vec<BrandFont>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    pub tone: String,
    pub taglines: Vec<String>,
    pub urls: Vec<String>,
    pub dos: Vec<String>,
    pub donts: Vec<String>,
    /// Names of files in the kit's folder.
    pub examples: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<BrandStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BrandSkill {
    /// What `/id` calls.
    pub id: String,
    pub name: String,
    pub scope: BrandScope,
    pub description: String,
    pub body: String,
    /// The plugin that brings it. Such a skill can't be changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_name: Option<String>,
    /// Comes with Uncut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builtin: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// What a project uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrandActive {
    pub kit: Option<String>,
    pub skills: Vec<String>,
}

/// A skill of the user's Claude Code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeCodeSkill {
    pub id: String,
    pub plugin: String,
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillFile {
    /// From the skill's folder.
    pub path: String,
    pub bytes: u64,
}

/// A skill that came with the project, as the user has to see it before it may load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskedSkill {
    pub name: String,
    pub description: String,
    pub folder: String,
    /// What its `SKILL.md` tells the agent, shortened when it is long.
    pub instructions: String,
    pub files: Vec<SkillFile>,
    /// Links in the folder, which aren't followed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// Why it can't load whatever the answer is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSkillsAsk {
    /// Of the skills as they are now. Another file makes another key.
    pub key: String,
    pub names: Vec<String>,
    #[serde(default)]
    pub skills: Vec<AskedSkill>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BrandState {
    pub kits: Vec<BrandKit>,
    pub skills: Vec<BrandSkill>,
    pub active: BrandActive,
    /// The path of each file, by kit and name.
    pub files: BTreeMap<String, BTreeMap<String, String>>,
    pub claude_skills: Vec<ClaudeCodeSkill>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_skills_ask: Option<ProjectSkillsAsk>,
}

impl BrandState {
    pub fn active_kit(&self) -> Option<&BrandKit> {
        let id = self.active.kit.as_ref()?;
        self.kits.iter().find(|kit| kit.id == *id)
    }
}

/// A kit or a skill.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichBrand {
    pub id: String,
    pub scope: BrandScope,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveKit {
    pub kit: BrandKit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSkill {
    pub skill: BrandSkill,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustSkills {
    pub key: String,
    pub load: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddBrandFile {
    pub kit: String,
    pub scope: BrandScope,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandFileAdded {
    pub name: String,
    pub state: BrandState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportBrand {
    pub kit: String,
    pub scope: BrandScope,
    /// A file, a folder, or an https address of a file or a page.
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoSlot {
    Light,
    Dark,
    Mark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrandFileKind {
    Logo,
    Font,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandFile {
    /// Its name in the kit's folder.
    pub name: String,
    pub kind: BrandFileKind,
    /// Where a logo belongs, by its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<LogoSlot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
}

/// What a page shows of a brand besides its files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrandPage {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    pub colors: Vec<BrandColour>,
    /// Names of its typefaces. Their files stay with the page.
    pub fonts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandImported {
    pub files: Vec<BrandFile>,
    /// What else a page says, when the address was one of a page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<BrandPage>,
    pub state: BrandState,
}

impl BrandKit {
    /// Logos go where nothing is yet, fonts to their family or a line of their own, and what a page
    /// says goes where the kit says nothing.
    pub fn take(&mut self, files: &[BrandFile], page: Option<&BrandPage>) {
        for file in files {
            match file.kind {
                BrandFileKind::Logo => self.take_logo(file),
                BrandFileKind::Font => self.take_font(file),
            }
        }
        if let Some(page) = page {
            self.take_page(page);
        }
    }

    fn take_page(&mut self, page: &BrandPage) {
        for colour in &page.colors {
            if !self.colors.iter().any(|known| known.hex == colour.hex) {
                self.colors.push(colour.clone());
            }
        }
        for family in &page.fonts {
            let is_known = self.fonts.iter().any(|font| font.family == *family);
            if !is_known {
                self.add_font(family.clone(), None);
            }
        }
        if self.about.is_none() {
            self.about = page.about.clone();
        }
        if !page.url.is_empty() && !self.urls.contains(&page.url) {
            self.urls.push(page.url.clone());
        }
    }

    pub fn add_font(&mut self, family: String, file: Option<String>) {
        let role = match self.fonts.is_empty() {
            true => "headline",
            false => "body",
        };
        self.fonts.push(BrandFont {
            family,
            role: role.to_string(),
            weight: None,
            file,
        });
    }

    pub fn logo(&mut self, slot: LogoSlot) -> &mut Option<String> {
        match slot {
            LogoSlot::Light => &mut self.logos.light,
            LogoSlot::Dark => &mut self.logos.dark,
            LogoSlot::Mark => &mut self.logos.mark,
        }
    }

    fn take_logo(&mut self, file: &BrandFile) {
        if let Some(slot) = file.slot {
            self.logo(slot).get_or_insert_with(|| file.name.clone());
        }
    }

    fn take_font(&mut self, file: &BrandFile) {
        let family = file.family.clone().unwrap_or_else(|| file.name.clone());
        let is_same = |font: &BrandFont| font.family.trim().eq_ignore_ascii_case(&family);
        let mut fonts = self.fonts.iter_mut();
        if let Some(font) = fonts.find(|font| font.file.is_none() && is_same(font)) {
            font.file = Some(file.name.clone());
            return;
        }
        self.add_font(family, Some(file.name.clone()));
    }
}
