use super::reads::{ESCAPED_SPACE, has_glob_or_home};
use super::words::{simple_with_quotes, unquoted};
use crate::js::{Pattern, patterns};

patterns! {
    COUNT = r"^\d{1,9}$";
    SIGNED_COUNT = r"^\+?\d{1,9}$";
    LINES_AROUND = r"^\d{1,4}$";
    SORT_KEY = r"^\d{1,3}(,\d{1,3})?$";
    COUNT_OPTION = r"^-\d{1,9}$";
    JQ_PATH = r"^\.(?:[A-Za-z0-9_.]|\[\d{0,6}\])*$";
}

/// What the word after an option looks like.
#[derive(Clone, Copy)]
enum Given {
    Count,
    SignedCount,
    LinesAround,
    SortKey,
}

impl Given {
    fn allows(self, word: &str) -> bool {
        let pattern: &Pattern = match self {
            Self::Count => &COUNT,
            Self::SignedCount => &SIGNED_COUNT,
            Self::LinesAround => &LINES_AROUND,
            Self::SortKey => &SORT_KEY,
        };
        pattern.is_match(word)
    }
}

/// A program that only reads its input and writes to the pipe.
#[derive(Default)]
struct Filter {
    options: &'static [&'static str],
    /// Options with a value.
    valued: &'static [(&'static str, Given)],
    /// How many patterns or jq paths it needs. A file is never one.
    others: usize,
}

const GREP: Filter = Filter {
    options: &[
        "-i", "-v", "-n", "-c", "-w", "-x", "-E", "-F", "-o", "-in", "-ni", "-iv", "-vi", "-io",
        "-oi",
    ],
    valued: &[
        ("-m", Given::Count),
        ("-A", Given::LinesAround),
        ("-B", Given::LinesAround),
        ("-C", Given::LinesAround),
    ],
    others: 1,
};

fn filter(name: &str) -> Option<Filter> {
    let options = |options| Filter {
        options,
        ..Filter::default()
    };
    let valued = |valued| Filter {
        valued,
        ..Filter::default()
    };
    Some(match name {
        "head" => valued(&[("-n", Given::Count), ("-c", Given::Count)]),
        "tail" => valued(&[("-n", Given::SignedCount), ("-c", Given::SignedCount)]),
        "wc" => options(&["-l", "-w", "-c", "-m"]),
        "sort" => Filter {
            valued: &[("-k", Given::SortKey)],
            ..options(&["-n", "-r", "-u", "-f", "-h", "-V", "-nr", "-rn"])
        },
        "uniq" => options(&["-c", "-d", "-u", "-i"]),
        "grep" => GREP,
        "jq" => Filter {
            others: 1,
            ..options(&[
                "-r",
                "-c",
                "-S",
                "--raw-output",
                "--compact-output",
                "--sort-keys",
            ])
        },
        _ => return None,
    })
}

/// Whether a stage of a pipe after the first one is a pure filter. `stage` still has its quotes.
pub(super) fn is_pure_filter(stage: &str) -> bool {
    if has_glob_or_home(&unquoted(stage)) {
        return false;
    }
    let Ok(words) = simple_with_quotes(stage) else {
        return false;
    };
    let words: Vec<String> = words
        .iter()
        .map(|word| word.replace(ESCAPED_SPACE, " "))
        .collect();
    let Some((name, args)) = words.split_first() else {
        return false;
    };
    let Some(others) = filter(name).and_then(|filter| filter.others_of(name, args)) else {
        return false;
    };
    name != "jq" || JQ_PATH.is_match(others[0])
}

impl Filter {
    /// The words that are no options, or none when one of the options isn't allowed.
    fn others_of<'a>(&self, name: &str, args: &'a [String]) -> Option<Vec<&'a str>> {
        let mut others = Vec::new();
        let mut args = args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            if !arg.starts_with('-') || arg == "-" {
                others.push(arg);
                continue;
            }
            let is_count = matches!(name, "head" | "tail") && COUNT_OPTION.is_match(arg);
            if is_count || self.options.contains(&arg) {
                continue;
            }
            let (_, given) = self.valued.iter().find(|(known, _)| *known == arg)?;
            if !given.allows(args.next().unwrap_or_default()) {
                return None;
            }
        }
        (others.len() == self.others).then_some(others)
    }
}
