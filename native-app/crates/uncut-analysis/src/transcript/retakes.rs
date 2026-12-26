//! Lines that are said again.

use std::collections::BTreeMap;

use super::guard::plain;

/// A phrase is compared with this many after it.
const PHRASES_AHEAD: usize = 3;
/// How many of its words have to open the later one.
const LEAST_SHARE: f64 = 0.8;

/// The phrases whose words open one of the next: a false start, or an earlier take of the line. Each
/// with the phrase where it's said the last time. `phrases` have their first word and the one after
/// their last.
pub fn retakes_of(phrases: &[(usize, usize)], words: &[&str]) -> BTreeMap<usize, usize> {
    let texts: Vec<Vec<String>> = phrases
        .iter()
        .map(|&(first, end)| {
            let end = end.min(words.len());
            let texts = words[first.min(end)..end].iter().map(|word| plain(word));
            texts.filter(|text| !text.is_empty()).collect()
        })
        .collect();
    let mut last = BTreeMap::new();
    for index in (0..texts.len()).rev() {
        let next = texts.iter().enumerate().skip(index + 1).take(PHRASES_AHEAD);
        let mut again = next.filter(|(_, later)| opens_with(later, &texts[index]));
        if let Some((later, _)) = again.next() {
            last.insert(index, last.get(&later).copied().unwrap_or(later));
        }
    }
    last
}

fn opens_with(later: &[String], earlier: &[String]) -> bool {
    let opening = &later[..later.len().min(earlier.len() + 2)];
    let common = common_words(earlier, opening);
    earlier.len() >= 2 && common >= 2 && common as f64 >= LEAST_SHARE * earlier.len() as f64
}

/// How many words are in both, in the same order.
fn common_words(a: &[String], b: &[String]) -> usize {
    let mut last = vec![0; b.len() + 1];
    for word in a {
        let mut row = vec![0; b.len() + 1];
        for (index, other) in b.iter().enumerate() {
            row[index + 1] = if word == other {
                last[index] + 1
            } else {
                last[index + 1].max(row[index])
            };
        }
        last = row;
    }
    last[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_said_again_points_at_its_last_time() {
        let text = "this is the. This is the first, this is the first part next";
        let words: Vec<&str> = text.split(' ').collect();
        let phrases = [(0, 3), (3, 7), (7, 12), (12, 13)];
        let expected = BTreeMap::from([(0, 2), (1, 2)]);
        assert_eq!(retakes_of(&phrases, &words), expected);
    }
}
