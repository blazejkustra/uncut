//! Claude keeps what a chat said for an hour. After that the next message pays for all of it again.

use std::time::{Duration, Instant};

use jiff::Timestamp;
use uncut_protocol::agent::{ContextUse, model};
use uncut_ui::agent::Cooling;

const KEPT_FOR_MS: i64 = 60 * 60_000;
const LARGE: f64 = 200_000.0;

/// None while the chat is short, and for agents that don't say when they answered.
pub fn cooling(context: &ContextUse, now: Timestamp) -> Option<Cooling> {
    let answer = context.answered_at.clone()?;
    let answered: Timestamp = answer.parse().ok()?;
    if context.used <= LARGE {
        return None;
    }
    let end = answered.as_millisecond() + KEPT_FOR_MS;
    let left = u64::try_from(end - now.as_millisecond()).unwrap_or(0);
    let pays = context.billed_to_key == Some(true);
    let model = context.model.as_deref().filter(|_| pays);
    let price = model.and_then(price);
    Some(Cooling {
        answer,
        forgotten_at: Instant::now() + Duration::from_millis(left),
        tokens: context.used,
        dollars: price.map(|price| context.used * price / 1_000_000.0),
    })
}

/// Of a million tokens, for a model as Claude Code names it: with its window behind it.
fn price(named: &str) -> Option<f64> {
    let id = named.split('[').next().unwrap_or(named);
    model(id)?.dollars_to_remember
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWERED: &str = "2026-10-31T11:00:00.000Z";

    fn after(minutes: i64) -> Timestamp {
        let answered: Timestamp = ANSWERED.parse().unwrap();
        Timestamp::from_millisecond(answered.as_millisecond() + minutes * 60_000).unwrap()
    }

    fn context(used: f64) -> ContextUse {
        ContextUse {
            used,
            window: None,
            system_tools: 0.0,
            conversation: used,
            message: 0.0,
            model: Some("claude-opus-5-5[1m]".into()),
            fresh: None,
            cache_read: None,
            cache_write: None,
            output: None,
            compact_at: None,
            answered_at: Some(ANSWERED.into()),
            billed_to_key: None,
        }
    }

    #[test]
    fn a_long_chat_is_forgotten_after_an_hour() {
        let early = cooling(&context(450_000.0), after(30)).unwrap();
        let left = early.forgotten_at - Instant::now();
        assert!((1790..=1800).contains(&left.as_secs()), "{left:?}");
        let late = cooling(&context(450_000.0), after(61)).unwrap();
        assert!(late.forgotten_at <= Instant::now());
        assert_eq!(cooling(&context(200_000.0), after(61)), None);
        let unknown = ContextUse {
            answered_at: None,
            ..context(450_000.0)
        };
        assert_eq!(cooling(&unknown, after(61)), None);
    }

    #[test]
    fn dollars_are_told_when_a_key_pays_and_the_rate_is_known() {
        let dollars = |billed: Option<bool>, model: &str| {
            let context = ContextUse {
                billed_to_key: billed,
                model: Some(model.into()),
                ..context(450_000.0)
            };
            cooling(&context, after(61)).unwrap().dollars
        };
        assert_eq!(dollars(Some(true), "claude-opus-5-6[1m]"), Some(3.6));
        assert_eq!(dollars(Some(true), "claude-haiku-5"), None);
        assert_eq!(dollars(None, "claude-opus-5-5"), None);
    }
}
