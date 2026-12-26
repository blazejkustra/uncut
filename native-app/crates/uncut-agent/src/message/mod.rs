//! What an agent is told with a message of the user.

pub mod brand;
pub mod calls;
pub mod directions;
pub mod folders;
pub mod lines;
pub mod mentions;
pub mod names;
pub mod nudge;
pub mod plan;

use crate::js::patterns;

use brand::Brand;
use uncut_protocol::agent::AgentPlan;

patterns! {
    COMPACT = r"^/compact(\s|$)";
}

/// Claude Code's own `/compact`, with or without words on what to keep.
pub fn is_compact(text: &str) -> bool {
    COMPACT.is_match(text)
}

/// The blocks an agent has to be told only when they changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    brand: String,
    /// Empty when nothing is planned.
    plan: String,
}

impl Known {
    pub fn new(brand: &Brand, plan: &AgentPlan) -> Self {
        Self {
            brand: brand.block(),
            plan: plan::block(plan),
        }
    }

    pub fn whole(&self) -> String {
        join([self.brand.as_str(), &self.plan])
    }

    /// With a line for each block that is as it was when the conversation last had it.
    pub fn since(&self, last: &Self) -> String {
        let brand = match self.brand == last.brand {
            true => {
                "<brand>\nUnchanged since your last message (brand_read reads the kit again).\n</brand>"
            }
            false => &self.brand,
        };
        let plan = match (self.plan.is_empty(), self.plan == last.plan) {
            (true, true) => "",
            (true, false) => {
                "<plan>\nThe brief, storyboard and reviews are gone: nothing is planned now.\n</plan>"
            }
            (false, true) => {
                "<plan>\nUnchanged since your last message: the same brief, storyboard and last review (plan_read reads them again).\n</plan>"
            }
            (false, false) => &self.plan,
        };
        join([brand, plan])
    }
}

/// The parts of a message with something in them, one after another.
pub fn join<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join("\n\n")
}

/// The project as the user has it in front of them.
pub fn editor_context(lines: &[String]) -> String {
    let lines: Vec<_> = lines
        .iter()
        .map(String::as_str)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("<editor-context>\n{}\n</editor-context>", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(brand: &str, plan: &str) -> Known {
        Known {
            brand: brand.to_string(),
            plan: plan.to_string(),
        }
    }

    #[test]
    fn a_block_goes_whole_only_when_it_changed() {
        let now = known("<brand>\nKit\n</brand>", "<plan>\nBrief\n</plan>");
        let same = now.since(&now);
        assert!(!same.contains("Kit") && !same.contains("Brief"));
        assert_eq!(same.matches("Unchanged since").count(), 2);
        let replanned = now.since(&known(&now.brand, "<plan>\nOther\n</plan>"));
        assert!(replanned.contains("Brief") && !replanned.contains("Kit"));
    }

    #[test]
    fn a_plan_that_is_gone_is_said_once() {
        let now = known("<brand>\nKit\n</brand>", "");
        assert!(
            now.since(&known(&now.brand, "<plan>\nBrief\n</plan>"))
                .contains("nothing is planned now")
        );
        assert!(!now.since(&now).contains("<plan>"));
    }

    #[test]
    fn only_the_command_itself_compacts() {
        assert!(is_compact("/compact") && is_compact("/compact keep the storyboard"));
        assert!(!is_compact("/compactor") && !is_compact("use /compact"));
    }
}
