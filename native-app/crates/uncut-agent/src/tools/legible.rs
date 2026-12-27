//! Whether the words of the graphics on drawn frames can be read: told with every look, so that
//! small type is found before the video is watched.

use uncut_compat::number::{round, to_text};
use uncut_compat::text::utf16_len;

use crate::hosts::{ReadFrame, ShownWords};
use crate::js::{head, patterns_in_any_case};

/// Letters of words to read stand at least this share of the picture's height.
const SMALL: f64 = 0.03;
/// How tall a letter is in its font size.
const LETTER: f64 = 0.72;
const HIDDEN_UNDER: f64 = 0.02;
const FADED_UNDER: f64 = 0.35;
const BLURRED_OVER: f64 = 1.0;
/// Of the smallest size. Softer words smaller than this are only texture.
const SOFT_FROM: f64 = 0.6;
const LONGEST_WORDS: usize = 60;
const MOST_SMALL: usize = 40;
const MOST_SOFT: usize = 8;
const MOST_FRAMES: usize = 6;
const MOST_SOFT_FRAMES: usize = 3;

/// Sizes in a message that can be meant for text, and how rough the measure of letters is.
const SIZES: std::ops::RangeInclusive<f64> = 8.0..=400.0;
const ROUGH: f64 = 0.9;

patterns_in_any_case! {
    OF_TEXT = r"\b(?:text|font|fonts|type|typeface|letters?|words?|copy|titles?|headlines?|captions?|labels?|prompt|sized?|rows?|lines?)\b";
    PIXELS = r"\b(\d{2,3}(?:\.\d+)?)\s*px\b";
}

const UNREAD: &str =
    "text in an image, a video, footage or a shader isn't measured: judge it by eye";

/// How small the words of a film may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Floor {
    /// Of the letters, as a share of the picture's height.
    share: f64,
    height: f64,
    /// The smallest size that the user asked for, in pixels.
    asked: Option<f64>,
}

impl Floor {
    pub fn of(request: &str, height: f64) -> Self {
        let sentences = request.split(['.', ';', '!', '?', '\n']);
        let sizes = sentences.filter(|sentence| OF_TEXT.is_match(sentence));
        let sizes = sizes.flat_map(|sentence| PIXELS.captures_iter(sentence));
        let sizes = sizes.filter_map(|found| found[1].parse().ok());
        let asked = sizes
            .filter(|size| SIZES.contains(size))
            .min_by(f64::total_cmp);
        let share = asked.map_or(SMALL, |size| size * LETTER / height * ROUGH);
        Self {
            share: share.min(SMALL),
            height,
            asked,
        }
    }

    /// For the critic: what the user decided isn't too small.
    pub fn wish(&self) -> Option<String> {
        let size = to_text(self.asked?);
        Some(format!(
            "The user asked for text of {size} px: words of that size are as they want them. Never call them too small and never ask for larger ones."
        ))
    }
}

struct Words {
    text: String,
    /// Of the picture's height, in percent.
    share: f64,
    opacity: f64,
    blur: f64,
}

#[derive(Default)]
struct Census {
    small: Vec<Words>,
    soft: Vec<Words>,
}

fn is_word(text: &str) -> bool {
    utf16_len(text) >= 2 && text.chars().any(char::is_alphanumeric)
}

fn census_of(read: &ReadFrame, floor: &Floor) -> Census {
    let mut census = Census::default();
    for shown in &read.words {
        let ShownWords {
            text,
            font_size,
            opacity,
            blur,
        } = shown;
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let share = font_size * LETTER / floor.height;
        if !is_word(&text) || *opacity < HIDDEN_UNDER || !share.is_finite() || share <= 0.0 {
            continue;
        }
        let words = Words {
            text: head(&text, LONGEST_WORDS),
            share: round(share * 1000.0) / 10.0,
            opacity: *opacity,
            blur: *blur,
        };
        if *opacity < FADED_UNDER || *blur > BLURRED_OVER {
            if share >= floor.share * SOFT_FROM {
                put(&mut census.soft, words);
            }
        } else if share < floor.share {
            put(&mut census.small, words);
        }
    }
    for (list, most) in [
        (&mut census.small, MOST_SMALL),
        (&mut census.soft, MOST_SOFT),
    ] {
        list.sort_by(|a, b| b.share.total_cmp(&a.share));
        list.truncate(most);
    }
    census
}

/// The same words count once, as small as they are anywhere.
fn put(list: &mut Vec<Words>, words: Words) {
    match list.iter_mut().find(|known| known.text == words.text) {
        Some(known) if known.share <= words.share => {}
        Some(known) => *known = words,
        None => list.push(words),
    }
}

fn quoted(words: &Words) -> String {
    let text = match utf16_len(&words.text) > 40 {
        true => format!("{}…", head(&words.text, 39)),
        false => words.text.clone(),
    };
    format!("\"{text}\" {} %", to_text(words.share))
}

fn list_small(small: &[Words]) -> String {
    const SHOWN: usize = 4;
    let shown: Vec<_> = small.iter().take(SHOWN).map(quoted).collect();
    let rest = small.len().saturating_sub(SHOWN);
    let more = match (rest, small.len() >= MOST_SMALL) {
        (0, _) => String::new(),
        (_, true) => format!(" and {rest} more (at least)"),
        (_, false) => format!(" and {rest} more"),
    };
    format!("{}{more}", shown.join(", "))
}

fn how_soft(words: &Words) -> String {
    let blur = (words.blur > BLURRED_OVER)
        .then(|| format!("blurred {} px", to_text(round(words.blur * 10.0) / 10.0)));
    let faded = (words.opacity < 0.999)
        .then(|| format!("at {} % opacity", to_text(round(words.opacity * 100.0))));
    let how: Vec<_> = blur.into_iter().chain(faded).collect();
    format!("{} ({})", quoted(words), how.join(", "))
}

fn soft_note(frames: &[(i64, Census)]) -> Option<String> {
    let soft: Vec<_> = frames
        .iter()
        .filter(|(_, it)| !it.soft.is_empty())
        .collect();
    if soft.is_empty() {
        return None;
    }
    let shown = soft.iter().take(MOST_SOFT_FRAMES).map(|(frame, census)| {
        let words: Vec<_> = census.soft.iter().take(2).map(how_soft).collect();
        format!("frame {frame}: {}", words.join("; "))
    });
    let shown: Vec<_> = shown.collect();
    Some(format!(
        "Words big enough to read but softened (the measure of small text skips them): {}{}. Fine for a background or a passing change; on a frame where that word is the moment's subject, bring it to full opacity without blur.",
        shown.join("; "),
        more_frames(soft.len(), MOST_SOFT_FRAMES),
    ))
}

fn more_frames(count: usize, shown: usize) -> String {
    match count.saturating_sub(shown) {
        0 => String::new(),
        rest => format!("; {rest} more frames"),
    }
}

fn unread_note(frames: &[i64]) -> Option<String> {
    if frames.is_empty() {
        return None;
    }
    let shown: Vec<_> = frames
        .iter()
        .take(MOST_FRAMES)
        .map(i64::to_string)
        .collect();
    Some(format!(
        "On frame{} {}{}, {UNREAD}.",
        if frames.len() == 1 { "" } else { "s" },
        shown.join(", "),
        if frames.len() > MOST_FRAMES {
            " …"
        } else {
            ""
        },
    ))
}

impl Floor {
    /// None when there is nothing to say about the words.
    pub fn note(&self, frames: &[i64], read: &[ReadFrame]) -> Option<String> {
        let read_frames = || frames.iter().copied().zip(read);
        let censuses: Vec<_> = read_frames()
            .map(|(frame, read)| (frame, census_of(read, self)))
            .collect();
        let small: Vec<_> = censuses
            .iter()
            .filter(|(_, census)| !census.small.is_empty())
            .collect();
        let unread: Vec<_> = read_frames()
            .filter(|(_, read)| read.has_unread)
            .map(|(frame, _)| frame)
            .collect();
        let mut notes = Vec::new();
        if !small.is_empty() {
            let shown = small.iter().take(MOST_FRAMES);
            let shown: Vec<_> = shown
                .map(|(frame, census)| format!("frame {frame}: {}", list_small(&census.small)))
                .collect();
            let floor = to_text(round(self.share * 1000.0) / 10.0);
            let least = (self.share / LETTER * self.height).ceil();
            notes.push(format!(
                "Small text, measured on the graphics' words (letters' height as % of the frame's height; words a viewer must read need {floor} %): {}{}. Set the line the moment is about in type of at least {least} px on this {} px tall canvas, or bring it closer until it is that tall. Labels around it may stay small.",
                shown.join("; "),
                more_frames(small.len(), MOST_FRAMES),
                to_text(self.height),
            ));
        }
        notes.extend(unread_note(&unread));
        notes.extend(soft_note(&censuses));
        (!notes.is_empty()).then(|| notes.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, font_size: f64, opacity: f64, blur: f64) -> ShownWords {
        ShownWords {
            text: text.into(),
            font_size,
            opacity,
            blur,
        }
    }

    fn frame(words: Vec<ShownWords>) -> ReadFrame {
        ReadFrame {
            words,
            ..ReadFrame::default()
        }
    }

    #[test]
    fn small_words_are_told_and_large_ones_are_not() {
        let read = frame(vec![
            words("A title", 90.0, 1.0, 0.0),
            words("a small label", 20.0, 1.0, 0.0),
            words("•", 10.0, 1.0, 0.0),
            words("gone", 10.0, 0.01, 0.0),
        ]);
        let usual = Floor::of("Make a film", 1080.0);
        let note = usual.note(&[12], &[read]).unwrap();
        assert!(
            note.contains("frame 12: \"a small label\" 1.3 %. Set"),
            "{note}"
        );
        assert!(note.contains("at least 45 px on this 1080 px"), "{note}");
        assert!(!note.contains("title") && !note.contains("gone"), "{note}");
        let large = frame(vec![words("A title", 90.0, 1.0, 0.0)]);
        assert_eq!(usual.note(&[0], &[large]), None);
    }

    #[test]
    fn soft_words_and_unread_pictures_are_told() {
        let mut read = frame(vec![
            words("Export", 90.0, 0.2, 0.0),
            words("Blurred", 90.0, 1.0, 6.04),
            words("texture", 12.0, 0.2, 0.0),
        ]);
        read.has_unread = true;
        let note = Floor::of("", 1080.0).note(&[3], &[read]).unwrap();
        assert!(note.starts_with("On frame 3, text in an image"), "{note}");
        assert!(note.contains("\"Export\" 6 % (at 20 % opacity)"), "{note}");
        assert!(note.contains("(blurred 6 px)"), "{note}");
        assert!(!note.contains("texture"), "{note}");
    }

    #[test]
    fn a_size_that_the_user_asked_for_is_large_enough() {
        let read = [frame(vec![words("a small label", 24.0, 1.0, 0.0)])];
        let is_small = |request: &str| Floor::of(request, 1080.0).note(&[0], &read).is_some();
        assert!(is_small("Labels, please"));
        assert!(!is_small("Set the labels in 24 px. Use a 12 px gap."));
        assert!(is_small("Set the text in 60px"));
        let wish = Floor::of("24px text", 1080.0).wish().unwrap();
        assert!(wish.contains("text of 24 px"), "{wish}");
    }
}
