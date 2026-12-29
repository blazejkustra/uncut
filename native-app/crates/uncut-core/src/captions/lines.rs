use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::to_text;
use uncut_model::Object;

/// A setting of how words become cards, and what it may be.
struct Bound {
    name: &'static str,
    least: f64,
    most: f64,
    is_whole: bool,
}

const BOUNDS: [Bound; 5] = [
    Bound::new("maxChars", 4.0, 200.0, true),
    Bound::new("maxLines", 1.0, 2.0, true),
    Bound::new("maxSeconds", 0.1, 30.0, false),
    Bound::new("maxWords", 1.0, 1000.0, true),
    Bound::new("pause", 0.0, 10.0, false),
];

impl Bound {
    const fn new(name: &'static str, least: f64, most: f64, is_whole: bool) -> Self {
        Self {
            name,
            least,
            most,
            is_whole,
        }
    }

    fn holds(&self, value: &Value) -> bool {
        value.as_f64().is_some_and(|number| {
            let is_right_kind = !self.is_whole || number.fract() == 0.0;
            is_right_kind && (self.least..=self.most).contains(&number)
        })
    }

    fn problem(&self) -> String {
        if self.name == "maxLines" {
            return "lines.maxLines must be 1 or 2.".to_owned();
        }
        let number = if self.is_whole {
            "a whole number"
        } else {
            "a number"
        };
        let (least, most) = (to_text(self.least), to_text(self.most));
        format!(
            "lines.{} must be {number} from {least} to {most}.",
            self.name
        )
    }
}

/// Settings of the cards from outside, checked. A null, which goes back to the default, only when
/// `may_reset`.
pub(super) fn checked_lines(lines: &Value, may_reset: bool) -> Result<Object, String> {
    let names = "maxChars, maxLines, maxSeconds, maxWords, pause";
    let Value::Object(lines) = lines else {
        return Err(format!("lines must be an object: {names}."));
    };
    let mut checked = Object::new();
    for (name, value) in lines {
        let bound = BOUNDS.iter().find(|bound| bound.name == name);
        let bound = bound.ok_or_else(|| format!("lines has no setting {name} ({names})."))?;
        if !(value.is_null() && may_reset) && !bound.holds(value) {
            return Err(bound.problem());
        }
        json::insert(&mut checked, name, value.clone());
    }
    Ok(checked)
}

/// The settings of an item with others over them. A null removes one.
pub(super) fn with_lines(own: Object, changes: Object) -> Object {
    let mut lines = own;
    for (name, value) in changes {
        if value.is_null() {
            lines.shift_remove(&name);
        } else {
            json::insert(&mut lines, &name, value);
        }
    }
    lines
}
