use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

const CLOCK_SLACK_MS: i64 = 1000;
const DAY_MS: i64 = 86_400_000;
const ID_FROM_PATH_LENGTH: usize = 16;
/// Before the id of a sound in one of the user's folders.
const IN_FOLDER: &str = "folder:";

/// Compares answers. What is different in every run has to be right in its own way: an id stands for
/// the same thing all through the session, a process id is that of the first server, a time is now,
/// what took time took no longer than the run, and a limit ends within a day.
#[derive(Clone)]
pub struct Comparer {
    ids: HashMap<String, String>,
    pid: u32,
    started: i64,
}

impl Comparer {
    pub fn new(pid: u32) -> Self {
        Self {
            ids: HashMap::new(),
            pid,
            started: now(),
        }
    }

    /// The id the server gave to what has this id in the recording.
    pub fn own_id(&self, recorded: &str) -> String {
        if let Some(id) = recorded.strip_prefix(IN_FOLDER) {
            return format!("{IN_FOLDER}{}", self.own_id(id));
        }
        let own = self.ids.get(recorded);
        own.cloned().unwrap_or_else(|| recorded.to_owned())
    }

    /// Where two answers differ first.
    pub fn difference(&mut self, expected: &Value, actual: &Value) -> Option<String> {
        self.at("", "", expected, actual)
    }

    fn at(&mut self, path: &str, key: &str, expected: &Value, actual: &Value) -> Option<String> {
        match (expected, actual) {
            (Value::Object(expected), Value::Object(actual)) => {
                self.objects(path, expected, actual)
            }
            (Value::Array(expected), Value::Array(actual)) if expected.len() == actual.len() => {
                let mut pairs = expected.iter().zip(actual).enumerate();
                pairs.find_map(|(at, (one, other))| {
                    self.at(&format!("{path}/{at}"), key, one, other)
                })
            }
            _ if self.is_same(key, expected, actual) => None,
            _ => Some(format!("{path}: expected {expected}, got {actual}")),
        }
    }

    fn objects(
        &mut self,
        path: &str,
        expected: &Map<String, Value>,
        actual: &Map<String, Value>,
    ) -> Option<String> {
        if let Some(extra) = actual.keys().find(|key| !expected.contains_key(*key)) {
            return Some(format!("{path}/{extra}: not in the recording"));
        }
        expected.iter().find_map(|(key, expected)| {
            let path = format!("{path}/{key}");
            match actual.get(key) {
                Some(actual) => self.at(&path, key, expected, actual),
                None => Some(format!("{path}: missing")),
            }
        })
    }

    fn is_same(&mut self, key: &str, expected: &Value, actual: &Value) -> bool {
        match (expected, actual) {
            (Value::Number(expected), Value::Number(actual)) => match key {
                "pid" | "holderPid" => actual.as_u64() == Some(self.pid.into()),
                "elapsedSeconds" => actual
                    .as_f64()
                    .is_some_and(|taken| self.can_have_taken(taken)),
                // A new project's own fonts are the ones that ship with the native app.
                "textLooks" if actual.as_f64() == Some(2.0) => expected.as_f64() == Some(1.0),
                _ => expected.as_f64() == actual.as_f64(),
            },
            (Value::String(expected), Value::String(actual)) if expected.starts_with(IN_FOLDER) => {
                self.own_id(expected) == *actual
            }
            (Value::String(expected), Value::String(actual)) if is_id(expected) => {
                self.is_same_id(expected, actual)
            }
            (Value::String(expected), Value::String(actual)) if time_of(expected).is_some() => {
                let latest = if key == "until" {
                    DAY_MS
                } else {
                    CLOCK_SLACK_MS
                };
                let allowed = self.started - CLOCK_SLACK_MS..=now() + latest;
                expected == actual || time_of(actual).is_some_and(|time| allowed.contains(&time))
            }
            _ => expected == actual,
        }
    }

    fn can_have_taken(&self, seconds: f64) -> bool {
        let longest = (now() - self.started + CLOCK_SLACK_MS) as f64 / 1000.0;
        (0.0..=longest).contains(&seconds)
    }

    fn is_same_id(&mut self, expected: &str, actual: &str) -> bool {
        if let Some(known) = self.ids.get(expected) {
            return known == actual;
        }
        let is_new = is_id(actual) && !self.ids.values().any(|known| known == actual);
        self.ids.insert(expected.to_string(), actual.to_string());
        is_new
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

fn is_id(text: &str) -> bool {
    is_uuid(text) || is_made_from_path(text)
}

/// Such an id is the start of the hash of a path, and every run has folders of its own.
fn is_made_from_path(text: &str) -> bool {
    text.len() == ID_FROM_PATH_LENGTH
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// The milliseconds of a time as JavaScript writes it, "2026-12-26T00:14:02.943Z".
fn time_of(text: &str) -> Option<i64> {
    const SHAPE: &[u8] = b"0000-00-00T00:00:00.000Z";
    let has_shape = text.len() == SHAPE.len()
        && text.bytes().zip(SHAPE).all(|(byte, shape)| match shape {
            b'0' => byte.is_ascii_digit(),
            _ => byte == *shape,
        });
    if !has_shape {
        return None;
    }
    let part = |from: usize, to: usize| text[from..to].parse::<i64>().ok();
    let days = days_since_1970(part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let seconds = (part(11, 13)? * 60 + part(14, 16)?) * 60 + part(17, 19)?;
    Some(days * DAY_MS + seconds * 1000 + part(20, 23)?)
}

fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + day_of_year
        - 719_468
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ONE: &str = "7ec9353b-afc2-49d4-92e9-39010a99ac72";
    const OTHER: &str = "f3134363-ef17-4e23-90e3-3848193c14f7";

    #[test]
    fn times_are_read() {
        assert_eq!(time_of("1970-01-02T00:00:01.005Z"), Some(86_401_005));
        assert_eq!(time_of("2026-12-26T00:14:02.943Z"), Some(1_798_244_042_943));
        assert_eq!(time_of("2026-12-26"), None);
    }

    #[test]
    fn an_id_stands_for_one_thing() {
        let mut comparer = Comparer::new(1);
        assert_eq!(comparer.difference(&json!(ONE), &json!(OTHER)), None);
        assert_eq!(comparer.difference(&json!(ONE), &json!(OTHER)), None);
        assert!(comparer.difference(&json!(ONE), &json!(ONE)).is_some());
        assert!(comparer.difference(&json!(OTHER), &json!(OTHER)).is_some());
        assert!(
            Comparer::new(1)
                .difference(&json!(ONE), &json!("x"))
                .is_some()
        );
    }

    #[test]
    fn what_changes_in_every_run_is_still_checked() {
        let mut comparer = Comparer::new(7);
        let expected = json!({ "pid": 1, "openedAt": "2026-12-26T00:14:02.943Z" });
        let old = json!({ "pid": 7, "openedAt": "2026-01-01T00:00:00.000Z" });
        let found = comparer.difference(&expected, &old).unwrap();
        assert!(found.starts_with("/openedAt"), "{found}");
        assert!(
            comparer
                .difference(&json!({ "pid": 1 }), &json!({ "pid": 1 }))
                .is_some()
        );
    }

    #[test]
    fn a_job_took_no_longer_than_the_run() {
        let mut comparer = Comparer::new(1);
        let mut differs = |recorded: f64, own: f64| {
            let taken = |seconds: f64| json!({ "elapsedSeconds": seconds });
            comparer.difference(&taken(recorded), &taken(own)).is_some()
        };
        assert!(!differs(0.8, 0.3));
        assert!(!differs(0.0, 0.3));
        assert!(differs(0.8, 60.0));
        assert!(differs(0.8, -0.1));
    }

    #[test]
    fn keys_and_lengths_count() {
        let mut comparer = Comparer::new(1);
        let mut differs = |one: Value, other: Value| comparer.difference(&one, &other).is_some();
        assert!(differs(json!({ "a": null }), json!({})));
        assert!(differs(json!({}), json!({ "a": null })));
        assert!(differs(json!([1]), json!([1, 1])));
        assert!(differs(json!(1), json!("1")));
        assert!(!differs(json!(1), json!(1.0)));
    }
}
