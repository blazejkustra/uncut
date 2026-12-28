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

/// How many times larger.
pub fn times(value: f64) -> String {
    format!("{}×", (value * 10.0).round() / 10.0)
}

pub fn speed(value: f64) -> String {
    format!("{}×", (value * 100.0).round() / 100.0)
}

/// Whether a speed reads as another one than 1×. What makes up for the clock of a recorder doesn't.
pub fn is_other_speed(value: f64) -> bool {
    (value - 1.0).abs() >= 0.005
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
    Some(whole_frames(total * fps) + frames)
}

/// A place in the film as typed: a time, or a length from its start such as "30f".
pub fn typed_moment(text: &str, fps: f64) -> Option<f64> {
    typed_time(text, fps).or_else(|| typed_length(text, fps))
}

/// The first frame at or after a time.
fn whole_frames(frames: f64) -> f64 {
    (frames - 1e-6).ceil().max(0.0)
}

/// A length as typed, in frames: "2 s", "58f", "1m 20s", "1:20" with seconds last, "1:02:10" with
/// frames last. A bare number counts seconds.
pub fn typed_length(text: &str, fps: f64) -> Option<f64> {
    match text.matches(':').count() {
        0 => with_units(&text.to_lowercase().replace(',', "."), fps),
        2 => typed_time(&format!("0:{}", text.trim()), fps),
        _ => typed_time(text, fps),
    }
}

fn with_units(text: &str, fps: f64) -> Option<f64> {
    let mut rest = text.trim();
    let mut seconds = 0.0;
    let mut frames = 0.0;
    while !rest.is_empty() {
        let is_number = |letter: char| letter.is_ascii_digit() || letter == '.';
        let (number, after) = rest.split_at(rest.find(|it| !is_number(it)).unwrap_or(rest.len()));
        let after = after.trim_start();
        let (unit, after) = after.split_at(
            after
                .find(|it: char| !it.is_alphabetic())
                .unwrap_or(after.len()),
        );
        let number: f64 = number.parse().ok()?;
        match unit {
            "" | "s" | "sec" | "secs" | "second" | "seconds" => seconds += number,
            "ms" => seconds += number / 1000.0,
            "m" | "min" | "mins" | "minute" | "minutes" => seconds += number * 60.0,
            "h" | "hour" | "hours" => seconds += number * 3600.0,
            "f" | "fr" | "frame" | "frames" => frames += number,
            _ => return None,
        }
        rest = after.trim_start();
    }
    (!text.trim().is_empty()).then(|| whole_frames(seconds * fps) + frames)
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
        assert_eq!(typed_moment("30f", 30.0), Some(30.0));
        assert_eq!(typed_moment("1:02:10", 30.0), typed_time("1:02:10", 30.0));
        assert_eq!(typed_moment("abc", 30.0), None);
    }

    #[test]
    fn a_typed_length_takes_units_and_a_timecode() {
        let read = |text| typed_length(text, 30.0);
        assert_eq!(read("58f"), Some(58.0));
        assert_eq!(read("2s"), Some(60.0));
        assert_eq!(read("2.53 s"), Some(76.0));
        assert_eq!(read("1,5"), Some(45.0));
        assert_eq!(read("1m 2 s 10 frames"), Some(1870.0));
        assert_eq!(read("1:02:10"), Some(1870.0));
        assert_eq!(read("1:02"), Some(1860.0));
        assert_eq!(read("00:00:12:06"), Some(366.0));
        for nonsense in ["", "soon", "5 x", "f", "-2 s", "1:x"] {
            assert_eq!(read(nonsense), None, "{nonsense}");
        }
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
