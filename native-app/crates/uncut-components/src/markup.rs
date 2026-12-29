//! The markup of a text, [[accent]], **bold** and `mono`, turned into marked letters.

/// How a letter is marked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub accent: bool,
    pub bold: bool,
    pub mono: bool,
}

/// A piece of a text with the same marks throughout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub marks: Marks,
}

struct Mark {
    open: &'static str,
    close: &'static str,
    /// Whether nothing at all may stand between the two.
    may_be_empty: bool,
    set: fn(&mut Marks, bool),
    /// Stand for the mark's ends while other marks are looked for. No text holds these.
    ends: [char; 2],
}

/// In this order, so that a later mark may span an earlier one.
const MARKS: [Mark; 3] = [
    Mark {
        open: "[[",
        close: "]]",
        may_be_empty: true,
        set: |marks, is_on| marks.accent = is_on,
        ends: ['\u{fdd0}', '\u{fdd1}'],
    },
    Mark {
        open: "**",
        close: "**",
        may_be_empty: false,
        set: |marks, is_on| marks.bold = is_on,
        ends: ['\u{fdd2}', '\u{fdd3}'],
    },
    Mark {
        open: "`",
        close: "`",
        may_be_empty: false,
        set: |marks, is_on| marks.mono = is_on,
        ends: ['\u{fdd4}', '\u{fdd5}'],
    },
];

/// The text with one letter for each start and end of a mark.
fn with_ends(text: &str) -> String {
    let is_end = |letter: char| ('\u{fdd0}'..='\u{fdd5}').contains(&letter);
    let plain = text.replace(is_end, "");
    MARKS.iter().fold(plain, |text, mark| mark.replace(&text))
}

pub fn pieces(text: &str) -> Vec<Piece> {
    let ended = with_ends(text);
    let mut pieces: Vec<Piece> = Vec::new();
    let mut marks = Marks::default();
    for letter in ended.chars() {
        if let Some((mark, is_on)) = end_of(letter) {
            (mark.set)(&mut marks, is_on);
            continue;
        }
        match pieces.last_mut().filter(|piece| piece.marks == marks) {
            Some(piece) => piece.text.push(letter),
            None => pieces.push(Piece {
                text: letter.into(),
                marks,
            }),
        }
    }
    pieces
}

/// The bytes at which the letters that show start, and the end of the text.
pub fn places(text: &str) -> Vec<usize> {
    let ended = with_ends(text);
    let mut at = 0;
    let mut places = Vec::new();
    for letter in ended.chars() {
        match end_of(letter) {
            Some((mark, true)) => at += mark.open.len(),
            Some((mark, false)) => at += mark.close.len(),
            None => {
                places.push(at);
                at += letter.len_utf8();
            }
        }
    }
    places.push(text.len());
    places
}

fn end_of(letter: char) -> Option<(&'static Mark, bool)> {
    let mark = MARKS.iter().find(|mark| mark.ends.contains(&letter))?;
    Some((mark, letter == mark.ends[0]))
}

impl Mark {
    /// Each mark goes from its start to the nearest end.
    fn replace(&self, text: &str) -> String {
        let mut done = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(self.open) {
            let inside = &rest[at + self.open.len()..];
            let Some(length) = self.length_inside(inside) else {
                let next = at + 1;
                done.push_str(&rest[..next]);
                rest = &rest[next..];
                continue;
            };
            done.push_str(&rest[..at]);
            done.push(self.ends[0]);
            done.push_str(&inside[..length]);
            done.push(self.ends[1]);
            rest = &inside[length + self.close.len()..];
        }
        done.push_str(rest);
        done
    }

    fn length_inside(&self, inside: &str) -> Option<usize> {
        let first = if self.may_be_empty {
            0
        } else {
            inside.chars().next()?.len_utf8()
        };
        let length = first + inside[first..].find(self.close)?;
        // A lone backtick can't stand inside a pair of them.
        let is_whole = self.open.len() > 1 || !inside.starts_with(self.open);
        is_whole.then_some(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> Vec<(String, &'static str)> {
        let name = |marks: Marks| match (marks.accent, marks.bold, marks.mono) {
            (false, false, false) => "",
            (true, false, false) => "a",
            (false, true, false) => "b",
            (false, false, true) => "m",
            (true, true, false) => "ab",
            _ => "other",
        };
        let pieces = pieces(text).into_iter();
        pieces
            .map(|piece| (piece.text, name(piece.marks)))
            .collect()
    }

    #[test]
    fn marks_go_to_their_nearest_end() {
        let expected = [
            ("a ", ""),
            ("b", "a"),
            (" ", ""),
            ("c", "b"),
            (" ", ""),
            ("d", "m"),
        ];
        let expected = expected.map(|(text, marks)| (text.to_owned(), marks));
        assert_eq!(shown("a [[b]] **c** `d`"), expected);
        let nested = [("x", "a"), ("y", "ab")].map(|(text, marks)| (text.to_owned(), marks));
        assert_eq!(shown("[[x**y**]]"), nested);
    }

    #[test]
    fn marks_without_an_end_are_letters() {
        for text in ["[[a", "**", "****", "a ` b", "``"] {
            assert_eq!(shown(text), [(text.to_owned(), "")]);
        }
        assert_eq!(shown("[[]]"), []);
        let odd = [("`", ""), ("a", "m")].map(|(text, marks)| (text.to_owned(), marks));
        assert_eq!(shown("``a`"), odd);
    }
}
