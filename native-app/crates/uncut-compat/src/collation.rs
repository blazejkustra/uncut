//! The order of `a.localeCompare(b)` for names in Latin letters. Other scripts come after them, by
//! code point.

use std::cmp::Ordering;

use crate::text;

const PUNCTUATION: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

/// The accents, from the one that sorts first.
const MARKS: &[u16] = &[
    0x34f, 0x332, 0x313, 0x343, 0x314, 0x301, 0x341, 0x300, 0x340, 0x306, 0x302, 0x30c, 0x30a,
    0x342, 0x308, 0x344, 0x30b, 0x303, 0x307, 0x338, 0x327, 0x328, 0x304,
];

const SYMBOLS: u32 = 1_000;
const DIGITS: u32 = 2_000_000;
const LETTERS: u32 = 2_001_000;
const OTHER_LETTERS: u32 = 3_000_000;
const STROKE: char = '\u{338}';

/// The letters count first, then their accents, then small before capital.
#[derive(Default)]
struct Key {
    letters: Vec<u32>,
    accents: Vec<u32>,
    capitals: Vec<bool>,
}

impl Key {
    fn of(name: &str) -> Self {
        let mut key = Self::default();
        text::decomposed(name)
            .chars()
            .for_each(|character| key.add(character));
        key
    }

    fn add(&mut self, character: char) {
        match character {
            'ß' => self.add_all("ss"),
            'æ' => self.add_all("ae"),
            'Æ' => self.add_all("AE"),
            'œ' => self.add_all("oe"),
            'Œ' => self.add_all("OE"),
            'ł' => self.add_struck('l'),
            'Ł' => self.add_struck('L'),
            'ø' => self.add_struck('o'),
            'Ø' => self.add_struck('O'),
            'đ' => self.add_struck('d'),
            'Đ' => self.add_struck('D'),
            '\u{300}'..='\u{36f}' => self.accents.push(accent(character)),
            _ => self.add_letter(character),
        }
    }

    fn add_all(&mut self, letters: &str) {
        letters.chars().for_each(|letter| self.add_letter(letter));
    }

    fn add_struck(&mut self, letter: char) {
        self.add_letter(letter);
        self.accents.push(accent(STROKE));
    }

    fn add_letter(&mut self, character: char) {
        let small = character.to_lowercase().next().unwrap_or(character);
        let Some(letter) = letter(small) else { return };
        self.letters.push(letter);
        self.accents.push(0);
        self.capitals.push(small != character);
    }
}

/// None for what has no place in the order, such as control characters.
fn letter(small: char) -> Option<u32> {
    let code = u32::from(small);
    Some(match small {
        '\t'..='\r' => code,
        '\u{85}' => 14,
        '\u{2028}' | '\u{2029}' => code - 0x2028 + 15,
        'a'..='z' => LETTERS + (code - u32::from('a')) * 2,
        'ı' => LETTERS + 17,
        'þ' => LETTERS + 51,
        '0'..='9' => DIGITS + code,
        ' '..='~' => 100 + PUNCTUATION.find(small)? as u32,
        _ if small.is_control() || is_unseen(small) => return None,
        _ if small.is_alphabetic() => OTHER_LETTERS + code,
        _ => SYMBOLS + code,
    })
}

fn is_unseen(character: char) -> bool {
    matches!(character, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

fn accent(mark: char) -> u32 {
    let code = u32::from(mark);
    let place = MARKS.iter().position(|known| u32::from(*known) == code);
    place.map_or(code, |place| place as u32 + 1)
}

pub fn compare(a: &str, b: &str) -> Ordering {
    let (first, second) = (Key::of(a), Key::of(b));
    let letters = first.letters.cmp(&second.letters);
    letters
        .then_with(|| first.accents.cmp(&second.accents))
        .then_with(|| first.capitals.cmp(&second.capitals))
}
