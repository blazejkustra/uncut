use serde_json::Value;
use uncut_compat::json::{number, to_text};
use uncut_model::Project;
use uncut_protocol::agent::UiPanel;

use super::outline::end_of;
use super::{Arguments, Call, ToolAnswer};

const PANELS: [(&str, UiPanel); 7] = [
    ("media", UiPanel::Media),
    ("text", UiPanel::Text),
    ("elements", UiPanel::Elements),
    ("audio", UiPanel::Audio),
    ("inspector", UiPanel::Inspector),
    ("agent", UiPanel::Agent),
    ("checks", UiPanel::Checks),
];

/// What the user is pointed at. Their playhead and selection stay.
#[derive(Debug, Default)]
pub struct Shown {
    pub frame: Option<f64>,
    pub select: Option<String>,
    pub panel: Option<UiPanel>,
}

pub async fn show(call: Call) -> ToolAnswer {
    match what(&call.arguments, &call.view.project) {
        Ok((shown, words)) => {
            call.caller.show(shown, call.view.revision).await;
            ToolAnswer::text(format!("Shown: {}.", words.join(", ")))
        }
        Err(problem) => ToolAnswer::refused(problem),
    }
}

fn what(arguments: &Arguments, project: &Project) -> Result<(Shown, Vec<String>), String> {
    let mut shown = Shown::default();
    let mut at = Vec::new();
    if let Some(asked) = arguments.get("frame") {
        let frame = asked
            .as_f64()
            .filter(|frame| frame.fract() == 0.0 && *frame >= 0.0);
        let frame = frame.ok_or("frame must be a whole frame number from 0.")?;
        let end = end_of(project);
        shown.frame = Some(frame.min(end));
        at.push(match frame <= end {
            true => format!("frame {}", to_text(&number(frame))),
            false => format!("frame {}, where the project ends", to_text(&number(end))),
        });
    }
    if let Some(asked) = arguments.get("select") {
        let id = one_item(asked).ok_or(
            "select takes one item id, e.g. [\"clip-1\"] (the editor selects one item at a time).",
        )?;
        let mut items = project.tracks.iter().flat_map(|track| &track.items);
        if !items.any(|item| item.id == id) {
            return Err(format!(
                "There's no timeline item \"{id}\". project_read lists the items."
            ));
        }
        shown.select = Some(id.to_string());
        at.push(id.to_string());
    }
    let mut words = Vec::new();
    if !at.is_empty() {
        words.push(format!(
            "a pill over the preview points the user at {} (a click jumps there; their playhead and selection stay put)",
            at.join(" and ")
        ));
    }
    if let Some(asked) = arguments.get("panel") {
        let panel = PANELS.iter().find(|(name, _)| asked == name);
        let names = PANELS.map(|(name, _)| name).join(", ");
        let (name, panel) = panel.ok_or(format!("panel must be one of {names}."))?;
        shown.panel = Some(*panel);
        words.push(format!("the {name} panel is open"));
    }
    if words.is_empty() {
        return Err("Pass frame, select or panel.".to_string());
    }
    Ok((shown, words))
}

fn one_item(asked: &Value) -> Option<&str> {
    match asked {
        Value::String(id) => Some(id),
        Value::Array(ids) if ids.len() == 1 => ids[0].as_str(),
        _ => None,
    }
}
