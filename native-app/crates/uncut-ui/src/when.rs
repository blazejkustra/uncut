//! When something happened, in the words people use.

use jiff::civil::Date;
use jiff::{Timestamp, ZonedDateTime};

/// "12 minutes ago", for the project one comes back to.
pub fn ago(then: &str, now: &ZonedDateTime) -> Option<String> {
    let then: Timestamp = then.parse().ok()?;
    let seconds = now.timestamp().as_second() - then.as_second();
    let counted = |count: i64, unit: &str| {
        let plural = if count == 1 { "" } else { "s" };
        format!("{count} {unit}{plural} ago")
    };
    Some(match seconds {
        ..60 => "just now".to_string(),
        60..3600 => counted(seconds / 60, "minute"),
        3600..86_400 => counted(seconds / 3600, "hour"),
        _ => match on_day(&then.to_string(), now)?.as_str() {
            "Yesterday" => "yesterday".to_string(),
            day => format!("on {day}"),
        },
    })
}

/// "Today", "Yesterday", "Monday", "12 December", for a list.
pub fn on_day(then: &str, now: &ZonedDateTime) -> Option<String> {
    let then: Timestamp = then.parse().ok()?;
    Some(day(
        then.to_zoned_datetime(now.time_zone().clone()).date(),
        now.date(),
    ))
}

/// "14:03" today, "Yesterday, 14:03" before.
pub fn at_time(then: &str, now: &ZonedDateTime) -> Option<String> {
    let then: Timestamp = then.parse().ok()?;
    let then = then.to_zoned_datetime(now.time_zone().clone());
    let time = then.strftime("%H:%M");
    Some(match day(then.date(), now.date()).as_str() {
        "Today" => time.to_string(),
        day => format!("{day}, {time}"),
    })
}

fn day(then: Date, today: Date) -> String {
    let days = (today - then).get_days();
    let form = match days {
        ..=0 => return "Today".to_string(),
        1 => return "Yesterday".to_string(),
        2..7 => "%A",
        _ if then.year() == today.year() => "%-d %B",
        _ => "%-d %B %Y",
    };
    then.strftime(form).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> ZonedDateTime {
        "2026-12-26T09:00:00+01:00[Europe/Warsaw]".parse().unwrap()
    }

    #[test]
    fn days_have_the_names_people_use() {
        let day = |then| on_day(then, &now()).unwrap();
        assert_eq!(day("2026-12-26T00:30:00Z"), "Today");
        assert_eq!(day("2026-12-25T10:00:00Z"), "Yesterday");
        assert_eq!(day("2026-12-21T10:00:00Z"), "Monday");
        assert_eq!(day("2026-12-12T10:00:00Z"), "12 December");
        assert_eq!(day("2025-12-03T10:00:00Z"), "3 December 2025");
        assert_eq!(on_day("soon", &now()), None);
    }

    #[test]
    fn a_time_of_today_has_no_day() {
        let at = |then| at_time(then, &now()).unwrap();
        assert_eq!(at("2026-12-26T07:03:00Z"), "08:03");
        assert_eq!(at("2026-12-25T12:30:00Z"), "Yesterday, 13:30");
    }

    #[test]
    fn the_last_day_is_counted() {
        let ago = |then| ago(then, &now()).unwrap();
        assert_eq!(ago("2026-12-26T07:48:00Z"), "12 minutes ago");
        assert_eq!(ago("2026-12-26T06:59:00Z"), "1 hour ago");
        assert_eq!(ago("2026-12-24T07:00:00Z"), "on Thursday");
    }
}
