use std::collections::HashSet;

use uncut_model::Project;

use crate::check::{Check, Severity};
use crate::context::Context;
use crate::evidence::{Evidence, Gap};
use crate::plugin::PluginRule;
use crate::registry::{BRAND, BUILT_IN, FONTS, LAYOUT, Rule, RuleSet};
use crate::rules::{Findings, brand, fonts};
use crate::sound::SoundProfile;

const HARD_SOUND_KEYS: [&str; 2] = ["sound:density:", "sound:loud:"];
/// Certain without a look at the frames, unlike the other layout rules.
const HARD_LAYOUT: [&str; 2] = ["layout-off-centre", "layout-round-text-box"];

/// What to run, besides what the project itself turned off.
#[derive(Clone, Copy, Debug, Default)]
pub struct Request<'a> {
    pub rules: RuleSet,
    pub sound: SoundProfile,
    /// Rules to leave out, by id.
    pub without: &'a [String],
    /// The rules plugins add. One with the id of a built-in rule takes its place.
    pub plugins: &'a [PluginRule],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Warnings first, then by frame. Those without a frame come last.
    pub checks: Vec<Check>,
    /// Rules that lacked something to look at.
    pub gaps: Vec<Gap>,
}

impl Report {
    fn take(&mut self, id: &str, severity: Severity, findings: Findings) {
        let checks = findings.found.into_iter().map(|finding| Check {
            rule: id.to_owned(),
            severity: finding.severity.unwrap_or(severity),
            finding,
        });
        self.checks.extend(checks);
        let gaps = findings.missing.into_iter().map(|missing| Gap {
            rule: id.to_owned(),
            missing,
        });
        self.gaps.extend(gaps);
    }
}

/// The rules a project turned off, by id.
pub fn disabled_rules(project: &Project) -> &[String] {
    let checks = project.checks.as_ref();
    let disabled = checks.and_then(|checks| checks.disabled.as_deref());
    disabled.unwrap_or_default()
}

/// Every rule asked for, but those turned off, over a project.
pub fn run(project: &Project, evidence: &dyn Evidence, request: Request) -> Report {
    let mut context = Context::new(project, evidence.speech_media(), request.sound);
    context.knows_speech &= evidence.unheard_media().is_none_or(HashSet::is_empty);
    let off = [disabled_rules(project), request.without];
    let is_off = |id: &str| off.iter().any(|ids| ids.iter().any(|other| other == id));
    let plugins = request.plugins.iter().filter(|rule| rule.is_ours_to_run());
    let mut report = Report::default();
    let mut look = |id: &str, severity: Severity, check: &dyn Fn(&mut Findings)| {
        if !is_off(id) {
            let mut findings = Findings::default();
            check(&mut findings);
            report.take(id, severity, findings);
        }
    };
    for built_in in &BUILT_IN {
        let Rule { id, severity, .. } = &built_in.rule;
        if !plugins.clone().any(|rule| rule.id == *id) {
            look(id, *severity, &|findings| {
                (built_in.check)(&context, findings)
            });
        }
    }
    for rule in plugins {
        look(&rule.id, rule.severity, &|findings| {
            rule.check(&context, findings)
        });
    }
    if request.rules == RuleSet::Agent {
        look(BRAND.id, BRAND.severity, &|findings| {
            brand::brand_colours(&context, evidence, findings);
        });
        for built_in in &LAYOUT {
            let Rule { id, severity, .. } = &built_in.rule;
            look(id, *severity, &|findings| {
                (built_in.check)(&context, findings)
            });
        }
        look(FONTS.id, FONTS.severity, &|findings| {
            fonts::missing_fonts(&context, evidence, findings);
        });
    }
    report.checks.sort_by(|a, b| {
        let frame = |check: &Check| check.finding.frame.unwrap_or(f64::INFINITY);
        let by_severity = a.severity.cmp(&b.severity);
        by_severity.then(frame(a).total_cmp(&frame(b)))
    });
    report
}

impl Check {
    /// Whether it is an error rather than advice: a font that isn't there.
    pub fn is_error(&self) -> bool {
        self.rule == FONTS.id
    }

    /// Whether it fails a round of the critic without a look at the frames.
    pub fn fails_review(&self, profile: SoundProfile) -> bool {
        let is_hard_sound = || {
            let mut keys = HARD_SOUND_KEYS.iter();
            profile == SoundProfile::Strict
                && self.rule == "sound"
                && keys.any(|key| self.finding.key.starts_with(key))
        };
        self.is_error() || HARD_LAYOUT.contains(&self.rule.as_str()) || is_hard_sound()
    }
}
