//! What ffmpeg says while it works.

use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::number;
use uncut_compat::text::first_units;

/// A pattern that compiles when it's first used.
macro_rules! pattern {
    ($text:expr) => {
        std::sync::LazyLock::new(|| regex::Regex::new($text).expect("a fixed pattern compiles"))
    };
}
pub(crate) use pattern;

static DURATION: LazyLock<Regex> = pattern!(r"^\s*Duration:\s*([0-9]+):([0-9]+):([0-9.]+)");
static NO_STREAM: LazyLock<Regex> = pattern!(
    r"(?i)matches no streams|does not contain any stream|Failed to set value '0:[av]:0' for option 'map'"
);
static CHATTER: LazyLock<Regex> =
    pattern!(r"^(size=|frame=|Press \[q\]|\[Parsed_metadata|[a-z_]+=)");

const MOST_LETTERS: usize = 400;

/// The length of the input, in seconds.
pub(crate) fn duration_in(line: &str) -> Option<f64> {
    let parts = DURATION.captures(line)?;
    let part = |index: usize| number::parse(&parts[index]);
    Some(part(1) * 3600.0 + part(2) * 60.0 + part(3))
}

/// How far the output is, in seconds.
pub(crate) fn out_time_in(line: &str) -> Option<f64> {
    let digits = line.strip_prefix("out_time_us=")?;
    let end = digits.find(|digit: char| !digit.is_ascii_digit());
    let digits = &digits[..end.unwrap_or(digits.len())];
    Some(digits.parse::<f64>().ok()? / 1e6)
}

/// Whether the file has no such stream.
pub(crate) fn is_no_stream(messages: &str) -> bool {
    NO_STREAM.is_match(messages)
}

/// The last lines that aren't about progress.
pub(crate) fn last_lines(messages: &str) -> String {
    let lines = messages.lines().map(str::trim);
    let lines: Vec<_> = lines
        .filter(|line| !line.is_empty() && !CHATTER.is_match(line))
        .collect();
    let last = &lines[lines.len().saturating_sub(3)..];
    first_units(&last.join(" "), MOST_LETTERS)
}

/// Why ffmpeg couldn't read the sound or the picture.
pub(crate) fn unreadable(what: &str, code: i32, messages: &str) -> String {
    tracing::warn!("ffmpeg ended with {code}: {}", last_lines(messages));
    format!("The {what} of this file couldn't be read. It may be damaged or not finished.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_streams_and_reasons_are_read() {
        let header = "  Duration: 01:02:03.50, start: 0.000000, bitrate: 1 kb/s";
        assert_eq!(duration_in(header), Some(3723.5));
        assert_eq!(out_time_in("out_time_us=1500000"), Some(1.5));
        assert_eq!(out_time_in("out_time_us=N/A"), None);
        assert!(is_no_stream("Stream map '0:a:0' matches no streams."));
        let messages = "size= 1\nfirst\n\n a.mp4: Invalid data \nprogress=end\n";
        assert_eq!(last_lines(messages), "first a.mp4: Invalid data");
        assert_eq!(
            unreadable("sound", 8, "frame=1"),
            "The sound of this file couldn't be read. It may be damaged or not finished."
        );
    }
}
