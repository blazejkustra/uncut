//! The rules a plugin declares as data.

use uncut_compat::number::{round, to_text};
use uncut_core::component::SOLID;
use uncut_core::text::word_count;
use uncut_model::{Frame, Item, ItemType, TrackKind};

use crate::check::{Finding, Severity};
use crate::context::{Context, ShownText};
use crate::rules::Findings;
use crate::text::{Phrases, single_spaced};

const END_CARD_SECONDS: f64 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub enum RuleSpec {
    /// The most words on screen at once.
    MaxWords(f64),
    BannedPhrases(Vec<String>),
    /// In pixels of a canvas whose shorter side has 1080.
    MinTextSize(f64),
    /// How many seconds it lasts at least.
    EndCard(Option<f64>),
    /// The plugin's own program checks it: see `plugin_findings`.
    Process,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginRule {
    pub id: String,
    pub title: String,
    pub description: String,
    pub severity: Severity,
    pub hint: Option<String>,
    /// The plugin's name.
    pub plugin: String,
    pub spec: RuleSpec,
}

impl PluginRule {
    pub(crate) fn is_ours_to_run(&self) -> bool {
        self.spec != RuleSpec::Process
    }

    pub(crate) fn check(&self, context: &Context, findings: &mut Findings) {
        match &self.spec {
            RuleSpec::MaxWords(most) => self.max_words(context, *most, findings),
            RuleSpec::BannedPhrases(phrases) => self.banned_phrases(context, phrases, findings),
            RuleSpec::MinTextSize(size) => self.min_text_size(context, *size, findings),
            RuleSpec::EndCard(seconds) => {
                let seconds = seconds.unwrap_or(END_CARD_SECONDS);
                findings.found.extend(self.end_card(context, seconds));
            }
            RuleSpec::Process => {}
        }
    }

    fn hint(&self, otherwise: &str) -> String {
        let own = self.hint.as_ref().filter(|hint| !hint.is_empty());
        own.map_or(otherwise, String::as_str).to_owned()
    }

    fn finding_on(&self, text: &ShownText, message: String) -> Finding {
        Finding::new(format!("{}:{}", self.id, text.item.id), message)
            .item(&text.item.id)
            .at(text.start)
    }

    fn max_words(&self, context: &Context, most: f64, findings: &mut Findings) {
        let counts = context.texts.iter().map(|text| word_count(text.text()));
        let counted: Vec<_> = context.texts.iter().zip(counts).collect();
        for text in context.texts.iter().filter(|text| !text.label.is_empty()) {
            let started = counted.partition_point(|(other, _)| other.start <= text.start);
            let showing = counted[..started].iter();
            let showing = showing.filter(|(other, _)| text.start < other.end());
            let words: usize = showing.clone().map(|(_, words)| words).sum();
            if words as f64 <= most {
                continue;
            }
            let message = format!(
                "{words} words are on screen when \"{}\" comes in; {} keeps it to {}.",
                text.label,
                self.plugin,
                to_text(most)
            );
            findings.add(
                self.finding_on(text, message)
                    .items(showing.map(|(other, _)| other.item.id.clone()).collect())
                    .over(text.start, text.end())
                    .hint(self.hint("Cut words, or show the texts one after the other.")),
            );
        }
    }

    fn banned_phrases(&self, context: &Context, phrases: &[String], findings: &mut Findings) {
        let phrases = Phrases::new(phrases);
        for text in &context.texts {
            let Some(phrase) = phrases.first_in(text.text()) else {
                continue;
            };
            let message = format!(
                "\"{}\" says \"{}\", a phrase {} asks to leave out.",
                text.label,
                single_spaced(phrase),
                self.plugin
            );
            findings.add(
                self.finding_on(text, message)
                    .over(text.start, text.end())
                    .hint(self.hint("Say it plainly in other words.")),
            );
        }
    }

    fn min_text_size(&self, context: &Context, smallest: f64, findings: &mut Findings) {
        for text in context.texts.iter().filter(|text| !text.label.is_empty()) {
            let size = text.placement.size / context.scale;
            if size + 0.5 >= smallest {
                continue;
            }
            let message = format!(
                "\"{}\" is {} px tall; {} asks for at least {} px.",
                text.label,
                to_text(round(size)),
                self.plugin,
                to_text(smallest)
            );
            findings.add(
                self.finding_on(text, message)
                    .hint(self.hint("Make it bigger in the Inspector's Style tab.")),
            );
        }
    }

    fn end_card(&self, context: &Context, seconds: f64) -> Option<Finding> {
        let needed = round(seconds * context.fps);
        let last = context.end - 1.0;
        let ends_here = |item: &Item, start: Frame| {
            start <= last && last < start + item.duration && context.end - start >= needed
        };
        let has_card = context
            .shown_items()
            .filter(|(track, ..)| track.kind == TrackKind::Video)
            .any(|(_, item, start)| is_card(item) && ends_here(item, start));
        if context.end <= 0.0 || has_card {
            return None;
        }
        let message = format!(
            "The video doesn't end on an end card; {} asks for one over the last {}.",
            self.plugin,
            context.seconds(needed)
        );
        Some(
            Finding::new(self.id.clone(), message)
                .at(f64::max(0.0, context.end - needed))
                .hint(self.hint("Add an end card from the Elements tab at the end.")),
        )
    }
}

/// A background alone is no end card.
fn is_card(item: &Item) -> bool {
    match item.item_type {
        ItemType::Graphic => true,
        ItemType::Component => item.component.as_deref() != Some(SOLID),
        _ => false,
    }
}
