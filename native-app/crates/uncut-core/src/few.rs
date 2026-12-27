//! Names in a sentence that has room for a few of them.

const MOST_LETTERS: usize = 32;

/// "a.mp4, b.mp4, c.mp4 and 2 more", with the middle of a long name left out.
pub fn first_few(names: &[impl AsRef<str>], most: usize) -> String {
    let shown = names.iter().take(most).map(|name| shortened(name.as_ref()));
    let shown = shown.collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(most) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

fn shortened(name: &str) -> String {
    let letters: Vec<char> = name.chars().collect();
    if letters.len() <= MOST_LETTERS {
        return name.to_string();
    }
    let end = MOST_LETTERS / 2;
    let start = MOST_LETTERS - end - 1;
    let (first, last) = (&letters[..start], &letters[letters.len() - end..]);
    first.iter().chain(&['…']).chain(last).collect()
}

#[cfg(test)]
mod tests {
    use super::first_few;

    #[test]
    fn a_sentence_names_the_first_and_counts_the_others() {
        let names = ["a.mp4", "b.mp4", "c.mp4", "d.mp4"];
        assert_eq!(first_few(&names[..1], 2), "a.mp4");
        assert_eq!(first_few(&names, 4), "a.mp4, b.mp4, c.mp4, d.mp4");
        assert_eq!(first_few(&names, 2), "a.mp4, b.mp4 and 2 more");
        let long = format!("{}end of it.mp4", "very long ".repeat(9));
        let short = first_few(&[long], 1);
        assert_eq!(short, "very long very …ng end of it.mp4");
    }
}
