//! The page broken into rows for a width. Every row knows its height before it is drawn, so only
//! those in sight have to be.

use std::ops::Range;

use crate::words::Page;

pub const LINE: f32 = 24.0;
pub const HEAD: f32 = 32.0;
/// Between one source and the next.
const AFTER: f32 = 12.0;
pub const NOTE: f32 = 28.0;
/// The space between two words.
const SPACE: f32 = 5.0;
/// The time of a pause, with the space around it.
pub const PAUSE: f32 = 36.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Head,
    Line,
    /// Something to say about the items instead of their words.
    Note,
    After,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub block: usize,
    pub top: f32,
    pub height: f32,
    pub words: Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    pub rows: Vec<Row>,
    /// The left edge and the width of each word.
    pub spots: Vec<(f32, f32)>,
    pub height: f32,
}

impl Rows {
    /// `note` says how high the note of an item without words is, `measure` how wide a word is.
    pub fn new(
        page: &Page,
        width: f32,
        note: impl Fn(usize) -> f32,
        mut measure: impl FnMut(&gpui::SharedString) -> f32,
    ) -> Self {
        let mut this = Self {
            spots: Vec::with_capacity(page.words.len()),
            ..Self::default()
        };
        for run in page.runs() {
            let (index, words) = (run.start, page.said_in(&run));
            let (start, end) = (words.start, words.end);
            this.add(Kind::Head, index, HEAD, start..start);
            if words.is_empty() {
                this.add(Kind::Note, index, note(index), start..start);
            } else {
                this.break_lines(page, index, words, width, &mut measure);
            }
            this.add(Kind::After, index, AFTER, end..end);
        }
        this
    }

    fn add(&mut self, kind: Kind, block: usize, height: f32, words: Range<usize>) {
        self.rows.push(Row {
            kind,
            block,
            top: self.height,
            height,
            words,
        });
        self.height += height;
    }

    fn break_lines(
        &mut self,
        page: &Page,
        block: usize,
        words: Range<usize>,
        width: f32,
        measure: &mut impl FnMut(&gpui::SharedString) -> f32,
    ) {
        let (mut first, mut x) = (words.start, 0.0);
        for place in words.clone() {
            let word = &page.words[place];
            let own = measure(&word.text);
            let pause = if word.pause.is_some() { PAUSE } else { 0.0 };
            if x > 0.0 && x + own + pause > width {
                self.add(Kind::Line, block, LINE, first..place);
                (first, x) = (place, 0.0);
            }
            self.spots.push((x, own));
            x += own + pause.max(SPACE);
        }
        self.add(Kind::Line, block, LINE, first..words.end);
    }

    /// The rows that show between two heights.
    pub fn between(&self, top: f32, bottom: f32) -> Range<usize> {
        let first = self.rows.partition_point(|row| row.top + row.height <= top);
        let last = self.rows.partition_point(|row| row.top < bottom);
        first..last.max(first)
    }

    pub fn row_of(&self, word: usize) -> Option<usize> {
        let after = self.rows.partition_point(|row| row.words.start <= word);
        let mut before = self.rows[..after].iter();
        before.rposition(|row| row.words.contains(&word))
    }

    /// The word at a point, or the nearest one of its line with `is_near`.
    pub fn word_at(&self, x: f32, y: f32, is_near: bool) -> Option<usize> {
        let index = self.rows.partition_point(|row| row.top + row.height <= y);
        let index = match is_near {
            true => index.min(self.rows.len().checked_sub(1)?),
            false => index,
        };
        let row = self.rows.get(index)?;
        if row.kind != Kind::Line {
            return is_near.then(|| self.nearest_line(index, y))?;
        }
        let ends = |place: &usize| self.spots[*place].0 + self.spots[*place].1 + SPACE / 2.0;
        let mut words = row.words.clone();
        let hit = words.find(|place| x < ends(place));
        let starts = |place: usize| self.spots[place].0 - SPACE / 2.0;
        match hit {
            Some(place) if x >= starts(place) || is_near => Some(place),
            None if is_near => row.words.clone().last(),
            _ => None,
        }
    }

    /// The last word above, or the first one below, for a drag that leaves the lines.
    fn nearest_line(&self, index: usize, y: f32) -> Option<usize> {
        let above = self.rows[..index]
            .iter()
            .rev()
            .find(|row| row.kind == Kind::Line);
        let below = self.rows[index..].iter().find(|row| row.kind == Kind::Line);
        match (above, below) {
            (Some(above), Some(below)) if y - above.top - above.height > below.top - y => {
                Some(below.words.start)
            }
            (Some(above), _) => Some(above.words.end - 1),
            (None, below) => below.map(|row| row.words.start),
        }
    }

    /// The word above or below another one.
    pub fn beside(&self, word: usize, is_down: bool) -> Option<usize> {
        let row = self.row_of(word)?;
        let middle = self.spots[word].0 + self.spots[word].1 / 2.0;
        let mut lines: Box<dyn Iterator<Item = &Row>> = match is_down {
            true => Box::new(self.rows[row + 1..].iter()),
            false => Box::new(self.rows[..row].iter().rev()),
        };
        let line = lines.find(|row| row.kind == Kind::Line)?;
        self.word_at(middle, line.top + LINE / 2.0, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::{Block, Key, Word};

    fn page(blocks: &[usize]) -> Page {
        let mut page = Page::default();
        for (index, count) in blocks.iter().enumerate() {
            let first = page.words.len();
            for number in 0..*count {
                let from = (first + number) as f64 * 10.0;
                page.words.push(Word {
                    block: index,
                    via: None,
                    index: number,
                    from,
                    to: from + 8.0,
                    text: format!("w{number}").into(),
                    filler: None,
                    pause: None,
                });
            }
            page.blocks.push(Block {
                item: format!("i{index}"),
                name: "Shot".into(),
                track: None,
                start: 0.0,
                media: format!("m{index}"),
                media_name: "Shot".into(),
                words: first..page.words.len(),
                is_repeat: false,
            });
        }
        page
    }

    fn rows(blocks: &[usize]) -> Rows {
        Rows::new(&page(blocks), 100.0, |_| 50.0, |_| 20.0)
    }

    #[test]
    fn words_go_to_the_next_line_when_they_dont_fit() {
        let rows = rows(&[10]);
        let lines = rows.rows.iter().filter(|row| row.kind == Kind::Line);
        let words: Vec<_> = lines.map(|row| row.words.clone()).collect();
        assert_eq!(words, [0..4, 4..8, 8..10]);
        assert_eq!(rows.spots[5], (25.0, 20.0));
        assert_eq!(rows.height, HEAD + 3.0 * LINE + AFTER);
    }

    #[test]
    fn pieces_of_one_source_read_on_under_one_heading() {
        let mut page = page(&[2, 0, 3, 2]);
        for (block, media) in page.blocks.iter_mut().zip(["a", "a", "a", "b"]) {
            block.media = media.to_string();
        }
        let rows = Rows::new(&page, 100.0, |_| 50.0, |_| 20.0).rows;
        let kinds: Vec<_> = rows
            .iter()
            .map(|row| (row.kind, row.words.clone()))
            .collect();
        let of_a = [(Kind::Head, 0..0), (Kind::Line, 0..4), (Kind::Line, 4..5)];
        assert_eq!(kinds[..3], of_a);
        assert_eq!(kinds[4..6], [(Kind::Head, 5..5), (Kind::Line, 5..7)]);
    }

    #[test]
    fn a_word_goes_to_the_next_line_with_its_pause() {
        let mut page = page(&[6]);
        page.words[3].pause = Some(1.2);
        let rows = Rows::new(&page, 100.0, |_| 50.0, |_| 20.0);
        let lines = rows.rows.iter().filter(|row| row.kind == Kind::Line);
        let words: Vec<_> = lines.map(|row| row.words.clone()).collect();
        assert_eq!(words, [0..3, 3..5, 5..6]);
    }

    #[test]
    fn a_word_is_found_under_the_pointer_and_nothing_between_the_lines() {
        let rows = rows(&[10, 0, 3]);
        assert_eq!(rows.word_at(30.0, HEAD + LINE + 3.0, false), Some(5));
        assert_eq!(rows.word_at(99.0, HEAD + 2.0 * LINE + 3.0, false), None);
        assert_eq!(rows.word_at(99.0, HEAD + 2.0 * LINE + 3.0, true), Some(9));
        assert_eq!(rows.word_at(5.0, 3.0, false), None);
        assert_eq!(rows.word_at(5.0, 3.0, true), Some(0));
        assert_eq!(rows.word_at(5.0, 9000.0, true), Some(12));
        assert_eq!(rows.word_at(5.0, 9000.0, false), None);
    }

    #[test]
    fn every_word_has_its_row() {
        let rows = rows(&[10, 0, 3]);
        for word in 0..13 {
            let row = &rows.rows[rows.row_of(word).unwrap()];
            assert!(row.words.contains(&word));
        }
        assert_eq!(rows.row_of(13), None);
        assert_eq!(rows.beside(5, true), Some(9));
        assert_eq!(rows.beside(9, true), Some(11));
        assert_eq!(rows.beside(1, false), None);
    }

    #[test]
    fn only_rows_in_sight_are_drawn() {
        let rows = rows(&[400]);
        let seen = rows.between(HEAD + 10.0 * LINE + 1.0, HEAD + 12.0 * LINE);
        assert_eq!(seen, 11..13);
        assert_eq!(rows.between(0.0, 0.0), 0..0);
    }

    #[test]
    fn an_empty_page_has_nothing_to_point_at() {
        let rows = rows(&[]);
        assert_eq!(rows.word_at(5.0, 5.0, true), None);
        assert_eq!(rows.between(0.0, 500.0), 0..0);
    }

    #[test]
    fn the_page_knows_what_is_heard_and_when_that_changes() {
        let page = page(&[3]);
        assert_eq!(page.heard_at(0.0), Some(0));
        assert_eq!(page.heard_at(9.0), None);
        assert_eq!(page.heard_at(10.0), Some(1));
        assert_eq!(page.next_change(9.0), Some(10.0));
        assert_eq!(page.next_change(3.0), Some(8.0));
        assert_eq!(page.next_change(28.0), None);
        let (one, other) = (page.key(2).unwrap(), page.key(1).unwrap());
        assert_eq!(page.between(&(one.clone(), other)), 1..3);
        assert_eq!(
            page.between(&(
                one,
                Key {
                    item: "gone".into(),
                    index: 0
                }
            )),
            0..0
        );
    }
}
