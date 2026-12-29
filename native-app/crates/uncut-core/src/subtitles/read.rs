use std::sync::LazyLock;

use uncut_compat::pattern::{self, Captures, Regex};
use uncut_compat::text::{first_units, is_white_space, trim};

use super::SubtitleFormat;
use super::decode::BYTE_ORDER_MARK;
use crate::captions::on_one_line;

/// A file with more isn't read.
pub const MOST_CUES: usize = 20_000;

static HEADER: LazyLock<Regex> = LazyLock::new(|| compiled(r"^WEBVTT(?:[ \t].*)?(?:\n|$)"));
static TIME: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"^(?:([0-9]+):)?([0-9]{1,2}):([0-9]{1,2})(?:[,.]([0-9]{1,3}))?$"));
static TAG: LazyLock<Regex> = LazyLock::new(|| compiled(r"<[^>]*>"));
static OVERRIDE: LazyLock<Regex> = LazyLock::new(|| compiled(r"\{\\[^}]*\}"));
static ENTITY: LazyLock<Regex> = LazyLock::new(|| compiled(r"&(#[xX]?[0-9a-fA-F]+|[a-zA-Z]+);"));

/// A text of a file, over seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct TimedText {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// What a subtitle file holds.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadSubtitles {
    /// In the order of their starts.
    pub cues: Vec<TimedText>,
    pub format: SubtitleFormat,
    /// Those without a text, or that end before they start.
    pub skipped: usize,
}

/// A line of a file and its number, from 1.
type Line<'a> = (usize, &'a str);

/// The cues of a file, or a sentence that says why it can't be read. `name` is the file's.
pub fn read_subtitles(text: &str, name: &str) -> Result<ReadSubtitles, String> {
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let has_header = HEADER.is_match(&text);
    if SubtitleFormat::of_name(name) == Some(SubtitleFormat::Vtt) && !has_header {
        return Err(format!(
            "{name} isn't a WebVTT file: it has to start with \"WEBVTT\"."
        ));
    }
    if trim(&text).is_empty() {
        return Err(format!("{name} is empty."));
    }
    let lines: Vec<Line> = text
        .split('\n')
        .enumerate()
        .map(|(index, line)| (index + 1, line))
        .collect();
    let blocks = lines
        .split(|(_, line)| trim(line).is_empty())
        .filter(|block| !block.is_empty());
    let mut cues = Vec::new();
    let mut skipped = 0;
    for block in blocks.skip(usize::from(has_header)) {
        match read_block(block, name)? {
            Block::Cue(cue) => cues.push(cue),
            Block::Empty => skipped += 1,
            Block::Other => {}
        }
        if cues.len() > MOST_CUES {
            return Err(format!(
                "{name} has more than {MOST_CUES} cues: Uncut reads at most that many."
            ));
        }
    }
    if cues.is_empty() {
        return Err(if skipped > 0 {
            format!("{name} has no cues with text and a time that ends after it starts.")
        } else {
            format!("{name} has no subtitle cues: it isn't a .srt or .vtt file Uncut can read.")
        });
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(ReadSubtitles {
        cues,
        format: if has_header {
            SubtitleFormat::Vtt
        } else {
            SubtitleFormat::Srt
        },
        skipped,
    })
}

enum Block {
    Cue(TimedText),
    /// A cue that shows nothing.
    Empty,
    /// A note, a style or a stray number.
    Other,
}

fn read_block(block: &[Line], name: &str) -> Result<Block, String> {
    let Some(place) = block.iter().position(|(_, line)| line.contains("-->")) else {
        return Ok(Block::Other);
    };
    let (number, line) = block[place];
    if place > 1 {
        return Err(format!(
            "{name} has a cue Uncut can't read at line {number}: the time should come right after \
             the cue's number."
        ));
    }
    let mut sides = line.split("-->");
    let start = sides.next().and_then(seconds);
    let end = trim(sides.next().unwrap_or_default());
    let end = end.split(is_white_space).next().and_then(seconds);
    let Some((start, end)) = start.zip(end) else {
        let line = first_units(trim(line), 60);
        return Err(format!(
            "{name} has a time Uncut can't read at line {number}: \"{line}\"."
        ));
    };
    let lines = block[place + 1..].iter().map(|(_, line)| plain(line));
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    if lines.is_empty() || end <= start {
        return Ok(Block::Empty);
    }
    let text = lines.join("\n");
    Ok(Block::Cue(TimedText { start, end, text }))
}

fn compiled(pattern: &str) -> Regex {
    pattern::compile(pattern).expect("a fixed pattern compiles")
}

fn seconds(time: &str) -> Option<f64> {
    let parts = TIME.captures(trim(time))?;
    let part = |index: usize| parts.get(index).map(|part| part.as_str());
    let number = |index: usize| part(index).and_then(|digits| digits.parse::<f64>().ok());
    let (hours, minutes, seconds) = (number(1), number(2)?, number(3)?);
    if seconds > 59.0 || (hours.is_some() && minutes > 59.0) {
        return None;
    }
    let milliseconds = part(4).map(|digits| format!("{digits:0<3}"));
    let milliseconds = milliseconds.and_then(|digits| digits.parse::<f64>().ok());
    let fraction = milliseconds.map_or(0.0, |milliseconds| milliseconds / 1000.0);
    Some(hours.unwrap_or(0.0) * 3600.0 + minutes * 60.0 + seconds + fraction)
}

/// A line without its tags and styles, with its entities as letters.
fn plain(line: &str) -> String {
    let line = TAG.replace_all(line, "");
    let line = OVERRIDE.replace_all(&line, "");
    let line = ENTITY.replace_all(&line, |entity: &Captures| letter(&entity[1], &entity[0]));
    on_one_line(&line)
}

fn letter(name: &str, all: &str) -> String {
    if let Some(number) = name.strip_prefix('#') {
        return numbered_letter(number);
    }
    let known = match name.to_ascii_lowercase().as_str() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "nbsp" => " ",
        "quot" => "\"",
        "apos" => "'",
        "lrm" | "rlm" => "",
        _ => all,
    };
    known.to_owned()
}

/// By its number in the Unicode table, `x41` or `65`. Nothing for a number that is no letter.
fn numbered_letter(number: &str) -> String {
    let code = match number.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => {
            let end = number.find(|digit: char| !digit.is_ascii_digit());
            number[..end.unwrap_or(number.len())].parse().ok()
        }
    };
    let code = code.filter(|code| (1..0x11_0000).contains(code));
    let letter = code.map(|code| char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
    letter.map(String::from).unwrap_or_default()
}
