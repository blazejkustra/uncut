use uncut_compat::text::{is_white_space, trim};

use crate::js::patterns;

patterns! {
    WORD = r#""((?:[^"\\]|\\.)*)"|'([^']*)'|((?:[^\s"'\\]|\\.)+)"#;
    ESCAPED = r"\\(.)";
    SYNTAX = r"[$`(){}<>|;&\n\r\\]|<<|\*\*|\bsudo\b";
    QUOTED = r#""[^"]*"|'[^']*'"#;
    PLAIN_WORD = r#""([^"]*)"|'([^']*)'|([^\s"']+)"#;
}

/// The commands of a line: split at `;`, `&&`, `||`, `|`, `&` and line ends, but not in quotes.
pub fn segments(line: &str) -> Vec<String> {
    let signs: Vec<char> = line.chars().collect();
    let mut found = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut at = 0;
    while at < signs.len() {
        let sign = signs[at];
        let next = signs.get(at + 1).copied();
        let is_escape = sign == '\\' && next.is_some() && quote != Some('\'');
        if is_escape {
            current.push(sign);
            current.extend(next);
            at += 2;
            continue;
        }
        if let Some(open) = quote {
            current.push(sign);
            if sign == open {
                quote = None;
            }
        } else if sign == '\'' || sign == '"' {
            quote = Some(sign);
            current.push(sign);
        } else if sign == '&' && is_of_redirect(&signs, at) {
            current.push(sign);
        } else if matches!(sign, ';' | '\n' | '|' | '&') {
            keep(&mut found, &mut current);
            if (sign == '|' || sign == '&') && next == Some(sign) {
                at += 1;
            }
        } else {
            current.push(sign);
        }
        at += 1;
    }
    keep(&mut found, &mut current);
    found
}

fn keep(found: &mut Vec<String>, current: &mut String) {
    let segment = trim(current);
    if !segment.is_empty() {
        found.push(segment.to_string());
    }
    current.clear();
}

/// Whether the `&` belongs to `2>&1`, `<&3` or `&>file`.
fn is_of_redirect(signs: &[char], at: usize) -> bool {
    let before = at.checked_sub(1).map(|at| signs[at]);
    matches!(before, Some('>' | '<')) || (signs.get(at + 1) == Some(&'>') && before != Some('&'))
}

/// The words of a command without their quotes: enough to read options and paths.
pub fn words(segment: &str) -> Vec<String> {
    let found = WORD.captures_iter(segment).map(|word| {
        let quoted = word
            .get(1)
            .or(word.get(2))
            .map(|it| it.as_str().to_string());
        quoted.unwrap_or_else(|| ESCAPED.replace_all(&word[0], "$1").into_owned())
    });
    found.collect()
}

/// The line with what quotes keep literal blanked out. In double quotes the shell still reads `$`,
/// `` ` `` and `\`.
pub(super) fn blanked(line: &str) -> String {
    let mut quote = None;
    let blank = |sign: char| match quote {
        Some(open) if sign == open => {
            quote = None;
            sign
        }
        Some('"') if matches!(sign, '$' | '`' | '\\') => sign,
        Some(_) => 'x',
        None => {
            if sign == '\'' || sign == '"' {
                quote = Some(sign);
            }
            sign
        }
    };
    line.chars().map(blank).collect()
}

/// The line without its quoted pieces.
pub(super) fn unquoted(line: &str) -> String {
    QUOTED.replace_all(line, "").into_owned()
}

/// Why a line is more than one simple command.
pub const USES_SYNTAX: &str = "it uses shell syntax ($, `, pipes, redirects, ; or &)";
const GLUES_QUOTES: &str = "it builds words out of quoted pieces";

/// The words of a line that is one simple command, or why it is none: shell syntax, or a quoted
/// piece glued to another one, which makes a word that nobody sees.
pub fn simple(line: &str) -> Result<Vec<String>, &'static str> {
    simple_words(line, trim(line))
}

/// The same when signs in quotes don't count as syntax.
pub(super) fn simple_with_quotes(line: &str) -> Result<Vec<String>, &'static str> {
    simple_words(line, &blanked(trim(line)))
}

pub fn is_simple(line: &str) -> bool {
    simple(line).is_ok()
}

fn simple_words(line: &str, judged: &str) -> Result<Vec<String>, &'static str> {
    let line = trim(line);
    if line.is_empty() {
        return Err("it's empty");
    }
    if SYNTAX.is_match(judged) {
        return Err(USES_SYNTAX);
    }
    let mut words = Vec::new();
    let mut end = 0;
    for word in PLAIN_WORD.captures_iter(line) {
        let Some(whole) = word.get(0) else { break };
        let between = &line[end..whole.start()];
        let is_apart = !between.is_empty() && between.chars().all(is_white_space);
        if whole.start() > 0 && !is_apart {
            return Err(GLUES_QUOTES);
        }
        let text = word.get(1).or(word.get(2)).or(word.get(3));
        words.push(text.map_or(String::new(), |it| it.as_str().to_string()));
        end = whole.end();
    }
    Ok(words)
}
