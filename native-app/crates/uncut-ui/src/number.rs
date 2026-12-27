//! Times and values as the interface writes them, and what people type into fields.

/// Frames as hours, minutes, seconds and frames. A second starts at the first frame at or after it.
pub fn timecode(frame: f64, fps: f64) -> [u32; 4] {
    let frame = frame.max(0.0).floor();
    let second = (frame / fps).floor();
    let first = (second * fps - 1e-9).ceil();
    let total = second as u32;
    [
        total / 3600,
        total / 60 % 60,
        total % 60,
        (frame - first).max(0.0) as u32,
    ]
}

pub fn timecode_text(frame: f64, fps: f64) -> String {
    let [hours, minutes, seconds, frames] = timecode(frame, fps);
    format!("{hours:02}:{minutes:02}:{seconds:02}:{frames:02}")
}

/// How much of a timecode's start is zeros and colons that say nothing.
pub fn leading_zeros(text: &str) -> usize {
    let first = text.find(|letter: char| !matches!(letter, '0' | ':'));
    let length = text.len();
    let start_of_pair = |at: usize| at - at % 3;
    first.map_or(length.saturating_sub(1), start_of_pair)
}

/// "0:46", "1:02:08". For people, so fractions are dropped.
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn seconds(value: f64) -> String {
    format!("{value:.2} s")
}

pub fn decibels(value: f64) -> String {
    let sign = if value < -0.049 { "\u{2212}" } else { "" };
    format!("{sign}{:.1} dB", value.abs())
}

pub fn percent(value: f64) -> String {
    format!("{} %", (value * 100.0).round())
}

pub fn speed(value: f64) -> String {
    format!("{}×", (value * 100.0).round() / 100.0)
}

/// How loud a film is as a whole.
pub fn lufs(value: f64) -> String {
    let step = if value.fract() == 0.0 { 1.0 } else { 0.1 };
    with_unit(value, step, "LUFS")
}

/// With as many digits as its step has.
pub fn with_unit(value: f64, step: f64, unit: &str) -> String {
    let digits = [1.0, 0.1, 0.01].iter().position(|it| step >= *it - 1e-9);
    let digits = digits.unwrap_or(3);
    let written = format!("{:.digits$}", value.abs());
    let is_zero = written.bytes().all(|byte| matches!(byte, b'0' | b'.'));
    let sign = if value < 0.0 && !is_zero {
        "\u{2212}"
    } else {
        ""
    };
    let space = if matches!(unit, "" | "°") { "" } else { " " };
    format!("{sign}{written}{space}{unit}")
}

/// "+12 f", "−3 f".
pub fn frames_change(frames: f64) -> String {
    format!("{} f", whole_change(frames))
}

/// "+12", "−3".
pub fn whole_change(value: f64) -> String {
    let sign = if value < 0.0 { "\u{2212}" } else { "+" };
    format!("{sign}{}", value.abs())
}

/// What was typed into a number field: a number with any unit, a sum, or a change such as "+10".
pub fn typed(text: &str, current: f64) -> Option<f64> {
    let text = text.replace('\u{2212}', "-").replace(',', ".");
    let kept: String = text
        .chars()
        .filter(|letter| letter.is_ascii_digit() || "+-*/.()".contains(*letter))
        .collect();
    let is_change = kept.starts_with('+') || kept.starts_with("*") || kept.starts_with('/');
    let sum = if is_change {
        format!("{current}{kept}")
    } else {
        kept
    };
    let mut reader = Sum {
        text: sum.as_bytes(),
        at: 0,
    };
    let value = reader.added()?;
    (reader.at == sum.len() && value.is_finite()).then_some(value)
}

struct Sum<'a> {
    text: &'a [u8],
    at: usize,
}

impl Sum<'_> {
    fn next_is(&mut self, wanted: u8) -> bool {
        let found = self.text.get(self.at) == Some(&wanted);
        self.at += usize::from(found);
        found
    }

    fn added(&mut self) -> Option<f64> {
        let mut value = self.multiplied()?;
        loop {
            if self.next_is(b'+') {
                value += self.multiplied()?;
            } else if self.next_is(b'-') {
                value -= self.multiplied()?;
            } else {
                return Some(value);
            }
        }
    }

    fn multiplied(&mut self) -> Option<f64> {
        let mut value = self.signed()?;
        loop {
            if self.next_is(b'*') {
                value *= self.signed()?;
            } else if self.next_is(b'/') {
                value /= self.signed()?;
            } else {
                return Some(value);
            }
        }
    }

    fn signed(&mut self) -> Option<f64> {
        if self.next_is(b'-') {
            return self.signed().map(|value| -value);
        }
        if self.next_is(b'(') {
            let value = self.added()?;
            return self.next_is(b')').then_some(value);
        }
        let start = self.at;
        while matches!(self.text.get(self.at), Some(b'0'..=b'9' | b'.')) {
            self.at += 1;
        }
        std::str::from_utf8(&self.text[start..self.at])
            .ok()?
            .parse()
            .ok()
    }
}

/// A time as typed: "1:20", "00:00:12:06" with frames last, "80" and "3.5 s" in seconds.
pub fn typed_time(text: &str, fps: f64) -> Option<f64> {
    let parts: Option<Vec<f64>> = text
        .trim()
        .trim_end_matches('s')
        .trim()
        .split(':')
        .map(|part| part.trim().replace(',', ".").parse().ok())
        .collect();
    let parts = parts.filter(|parts| parts.iter().all(|part| *part >= 0.0))?;
    let (clock, frames) = match parts.as_slice() {
        [clock @ .., frames] if clock.len() == 3 => (clock, *frames),
        [..] if parts.len() <= 3 => (parts.as_slice(), 0.0),
        _ => return None,
    };
    let total = clock.iter().fold(0.0, |total, part| total * 60.0 + part);
    Some((total * fps).ceil() + frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timecode_counts_frames_from_the_start_of_the_second() {
        assert_eq!(timecode_text(366.0, 30.0), "00:00:12:06");
        assert_eq!(timecode_text(30.0, 29.97), "00:00:01:00");
        assert_eq!(timecode_text(-5.0, 30.0), "00:00:00:00");
        assert_eq!(timecode_text(108_000.0, 30.0), "01:00:00:00");
    }

    #[test]
    fn leading_zeros_end_at_a_pair() {
        assert_eq!(leading_zeros("00:00:12:06"), 6);
        assert_eq!(leading_zeros("00:00:02:06"), 6);
        assert_eq!(leading_zeros("00:00:00:06"), 9);
        assert_eq!(leading_zeros("00:00:00:00"), 10);
        assert_eq!(leading_zeros("10:00:00:00"), 0);
    }

    #[test]
    fn a_field_takes_sums_units_and_changes() {
        assert_eq!(typed("1920/2", 0.0), Some(960.0));
        assert_eq!(typed("+10", 90.0), Some(100.0));
        assert_eq!(typed("*2", 1.5), Some(3.0));
        assert_eq!(typed("104 %", 0.0), Some(104.0));
        assert_eq!(typed("\u{2212}6.0 dB", 0.0), Some(-6.0));
        assert_eq!(typed("2+3*(4-1)", 0.0), Some(11.0));
        assert_eq!(typed("3,5 s", 0.0), Some(3.5));
        assert_eq!(typed("", 1.0), None);
        assert_eq!(typed("1/0", 1.0), None);
        assert_eq!(typed("2*", 1.0), None);
    }

    #[test]
    fn a_typed_time_is_seconds_unless_it_has_colons() {
        assert_eq!(typed_time("1:20", 30.0), Some(2400.0));
        assert_eq!(typed_time("00:00:12:06", 30.0), Some(366.0));
        assert_eq!(typed_time("3.5 s", 30.0), Some(105.0));
        assert_eq!(typed_time("-1", 30.0), None);
        assert_eq!(typed_time("abc", 30.0), None);
    }

    #[test]
    fn values_are_written_with_a_real_minus() {
        assert_eq!(decibels(-6.0), "\u{2212}6.0 dB");
        assert_eq!(decibels(-0.01), "0.0 dB");
        assert_eq!(frames_change(-3.0), "\u{2212}3 f");
        assert_eq!(clock(248.4), "4:08");
        assert_eq!(speed(1.0), "1×");
        assert_eq!(percent(1.04), "104 %");
    }
}
