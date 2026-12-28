//! Taste checks: what a project does against the practices of short product videos. Each rule says
//! one plain sentence per finding, some with the ops that fix it. Nothing here blocks an export, reads
//! a file or measures a picture or a sound: what others found out comes in through `Evidence`, and a
//! check that lacks its evidence says so in `Report::gaps`.

mod check;
mod context;
mod evidence;
mod plugin;
mod plugin_answer;
mod registry;
mod rules;
mod run;
mod sound;
mod switch;
mod text;

pub use check::{Check, Finding, Fix, FrameSpan, Severity};
pub use evidence::{
    BrandPalette, Evidence, Gap, GraphicFonts, Machine, Missing, NoEvidence, StandIn,
};
pub use plugin::{PluginRule, RuleSpec};
pub use plugin_answer::{PluginAnswer, PluginFindings, plugin_findings};
pub use registry::{Rule, RuleSet};
pub use rules::fonts::place_theme_fonts;
pub use run::{Report, Request, disabled_rules, run};
pub use sound::{RoledSound, SfxKind, SoundProfile, SoundRole, sound_roles, sound_sheet};
pub use switch::switch_rule;
