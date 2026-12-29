//! The answers about taste checks, in the judge's shape.

use std::collections::HashSet;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use uncut_checks::{
    BrandPalette, Check, Evidence, Gap, GraphicFonts, Missing, PluginAnswer, PluginRule, Report,
    Request, RoledSound, Rule, RuleSet, RuleSpec, Severity, SoundProfile, SoundRole,
};
use uncut_compat::json::number;
use uncut_model::{Id, JsonField, Project};

/// What a case says that others found out. It leaves nothing open but graphics it doesn't name.
struct GivenEvidence {
    speech: HashSet<Id>,
    brand: Option<BrandPalette>,
    fonts: Value,
}

impl Evidence for GivenEvidence {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        Some(&self.speech)
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        Some(self.brand.as_ref())
    }

    fn has_font(&self, family: &str) -> Option<bool> {
        let available = texts(&self.fonts["available"]);
        Some(available.contains(&family.to_lowercase()))
    }

    fn graphic_fonts(&self, src: &str) -> Option<GraphicFonts> {
        let fonts = self.fonts["graphics"].get(src)?;
        Some(GraphicFonts {
            asked: texts(&fonts["asked"]),
            own: texts(&fonts["own"]),
        })
    }
}

fn texts(list: &Value) -> Vec<String> {
    let texts = list.as_array().into_iter().flatten();
    let texts = texts.filter_map(Value::as_str).map(str::to_owned);
    texts.collect()
}

fn text(value: &Value, key: &str) -> Result<String> {
    let text = value[key].as_str();
    Ok(text.with_context(|| format!("{key} is a text"))?.to_owned())
}

fn speech_of(input: &Value) -> HashSet<Id> {
    texts(&input["speechMedia"]).into_iter().collect()
}

fn profile_of(input: &Value) -> Result<SoundProfile> {
    match input["sound"].as_str() {
        Some(name) => SoundProfile::parse(name).context("a sound profile"),
        None => Ok(SoundProfile::default()),
    }
}

fn set_of(input: &Value) -> Result<RuleSet> {
    match input["set"].as_str() {
        Some("editor") => Ok(RuleSet::Editor),
        Some("agent") => Ok(RuleSet::Agent),
        _ => bail!("set is editor or agent"),
    }
}

fn plugin_rules(list: &Value) -> Result<Vec<PluginRule>> {
    let rules = list.as_array().into_iter().flatten();
    rules.map(plugin_rule).collect()
}

fn plugin_rule(rule: &Value) -> Result<PluginRule> {
    let severity = rule["severity"].as_str().and_then(Severity::parse);
    let spec = &rule["rule"];
    let amount = |key: &str| spec[key].as_f64();
    Ok(PluginRule {
        id: text(rule, "id")?,
        title: text(rule, "title")?,
        description: text(rule, "description")?,
        severity: severity.context("a severity")?,
        hint: rule["hint"].as_str().map(str::to_owned),
        plugin: text(rule, "pluginName")?,
        spec: match spec["type"].as_str() {
            Some("max-words") => RuleSpec::MaxWords(amount("max").context("max")?),
            Some("banned-phrases") => RuleSpec::BannedPhrases(texts(&spec["phrases"])),
            Some("min-text-size") => RuleSpec::MinTextSize(amount("px").context("px")?),
            Some("end-card") => RuleSpec::EndCard(amount("seconds")),
            Some("process") => RuleSpec::Process,
            _ => bail!("no such rule of a plugin"),
        },
    })
}

pub fn run(input: &Value, project: &Value) -> Result<Value> {
    let project = Project::from_value(project.clone())?;
    let brand = input.get("kit").map(|kit| {
        let colours = texts(&kit["colors"]);
        text(kit, "name").map(|kit| BrandPalette { kit, colours })
    });
    let evidence = GivenEvidence {
        speech: speech_of(input),
        brand: brand.transpose()?,
        fonts: input["fonts"].clone(),
    };
    let without = texts(&input["without"]);
    let plugins = plugin_rules(&input["plugins"])?;
    let request = Request {
        rules: set_of(input)?,
        sound: profile_of(input)?,
        without: &without,
        plugins: &plugins,
    };
    let Report { checks, gaps } = uncut_checks::run(&project, &evidence, request);
    refuse_gaps(&gaps)?;
    let hard = checks
        .iter()
        .filter(|check| check.fails_review(request.sound));
    let hard: Vec<_> = hard.map(|check| check.finding.key.as_str()).collect();
    Ok(json!({ "checks": values(&checks), "hard": hard }))
}

/// The TypeScript app passes over a graphic whose file it couldn't read. Everything else is there.
fn refuse_gaps(gaps: &[Gap]) -> Result<()> {
    let is_expected = |gap: &&Gap| matches!(gap.missing, Missing::GraphicFonts(_));
    match gaps.iter().find(|gap| !is_expected(gap)) {
        Some(gap) => bail!("{} asked for evidence it had: {}", gap.rule, gap.missing),
        None => Ok(()),
    }
}

fn values(checks: &[Check]) -> Value {
    checks.iter().map(Check::to_value).collect()
}

pub fn sound_sheet(input: &Value, project: &Value) -> Result<Value> {
    let project = Project::from_value(project.clone())?;
    let speech = speech_of(input);
    let lines = uncut_checks::sound_sheet(&project, Some(&speech), profile_of(input)?);
    Ok(lines.into())
}

pub fn sound_roles(input: &Value, project: &Value) -> Result<Value> {
    let project = Project::from_value(project.clone())?;
    let sounds = uncut_checks::sound_roles(&project, Some(&speech_of(input)));
    Ok(sounds.iter().map(roled_sound).collect())
}

fn roled_sound(sound: &RoledSound) -> Value {
    let mut value = json!({
        "item": sound.item,
        "role": SoundRole::as_str(sound.role),
        "start": number(sound.start),
        "label": sound.label,
    });
    if let Some(kind) = sound.kind {
        value["kind"] = kind.as_str().into();
    }
    value
}

pub fn rules(input: &Value) -> Result<Value> {
    let rules = set_of(input)?.rules(input["kit"].as_str());
    let value = |rule: &Rule| {
        json!({
            "id": rule.id,
            "title": rule.title,
            "description": rule.description,
            "severity": rule.severity.as_str(),
        })
    };
    let profiles = SoundProfile::ALL.map(SoundProfile::describe);
    Ok(json!({ "rules": rules.iter().map(value).collect::<Vec<_>>(), "profiles": profiles }))
}

pub fn switch(input: &Value, project: &Value) -> Result<Value> {
    let project = Project::from_value(project.clone())?;
    let is_on = input["on"].as_bool().context("on is true or false")?;
    let fix = uncut_checks::switch_rule(&project, &text(input, "id")?, is_on);
    Ok(fix.to_value())
}

pub fn plugin_findings(input: &Value) -> Result<Value> {
    let answer = &input["answer"];
    let answer = PluginAnswer {
        is_error: answer["isError"] == true,
        text: answer["text"].as_str().unwrap_or_default().to_owned(),
        structured: answer.get("structured").cloned(),
    };
    let rules = plugin_rules(&input["rules"])?;
    let found = uncut_checks::plugin_findings(&text(input, "plugin")?, &rules, &answer);
    Ok(json!({ "checks": values(&found.checks), "notes": found.notes }))
}
