//! As much XML as an FCPXML file needs. A DOCTYPE is skipped, so that its entities are never
//! expanded, and nothing a file names is opened.

use std::borrow::Cow;

use uncut_compat::text::is_white_space;

/// Final Cut nests about 20 elements.
const DEEPEST: usize = 200;
const MOST_ELEMENTS: usize = 400_000;

const SKIPPED: [(&str, &str); 3] = [("<!--", "-->"), ("<?", "?>"), ("<!DOCTYPE", ">")];

#[derive(Debug, Default)]
pub(super) struct Element<'a> {
    pub name: &'a str,
    attributes: Vec<(&'a str, Cow<'a, str>)>,
    pub children: Vec<Element<'a>>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum XmlError {
    /// Tags or marks that don't end.
    Malformed,
    TooDeep,
    TooLong,
}

enum Token<'a> {
    Skipped,
    Closing(&'a str),
    Opening {
        element: Element<'a>,
        is_closed: bool,
    },
}

impl<'a> Element<'a> {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter().rev();
        let found = attributes.find(|(known, _)| *known == name);
        found.map(|(_, value)| value.as_ref())
    }

    pub fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.name == name)
    }

    /// The first element of this name inside, in the order of the file.
    pub fn find(&self, name: &str) -> Option<&Self> {
        self.children.iter().find_map(|child| {
            if child.name == name {
                Some(child)
            } else {
                child.find(name)
            }
        })
    }
}

/// The root of a document. A piece of text that is no XML is passed over.
pub(super) fn parse(source: &str) -> Result<Element<'_>, XmlError> {
    if SKIPPED
        .iter()
        .any(|(from, to)| is_left_open(source, from, to))
    {
        return Err(XmlError::Malformed);
    }
    let mut open = vec![Element::default()];
    let mut count = 0;
    let mut rest = source;
    while !rest.is_empty() {
        let inside = open.last_mut().ok_or(XmlError::Malformed)?;
        let text_end = rest.find('<').unwrap_or(rest.len());
        if text_end > 0 {
            inside.text.push_str(&unescaped(&rest[..text_end]));
            rest = &rest[text_end..];
            continue;
        }
        let Some((token, length)) = token_of(rest) else {
            rest = &rest[1..];
            continue;
        };
        rest = &rest[length..];
        match token {
            Token::Skipped => {}
            Token::Closing(name) => {
                if inside.name != name {
                    return Err(XmlError::Malformed);
                }
                close(&mut open);
            }
            Token::Opening { element, is_closed } => {
                count += 1;
                if count > MOST_ELEMENTS {
                    return Err(XmlError::TooLong);
                }
                open.push(element);
                if open.len() > DEEPEST {
                    return Err(XmlError::TooDeep);
                }
                if is_closed {
                    close(&mut open);
                }
            }
        }
    }
    let (Some(document), true) = (open.pop(), open.is_empty()) else {
        return Err(XmlError::Malformed);
    };
    let mut roots = document.children.into_iter();
    roots.next().ok_or(XmlError::Malformed)
}

fn close(open: &mut Vec<Element<'_>>) {
    if let Some(done) = open.pop()
        && let Some(outer) = open.last_mut()
    {
        outer.children.push(done);
    }
}

fn is_left_open(source: &str, from: &str, to: &str) -> bool {
    let last = source.rfind(from);
    last.is_some_and(|last| !source[last + from.len()..].contains(to))
}

/// What starts at a `<`, and how long it is.
fn token_of(rest: &str) -> Option<(Token<'_>, usize)> {
    for (from, to) in SKIPPED {
        if let Some(inside) = rest.strip_prefix(from)
            && let Some(length) = inside.find(to)
        {
            return Some((Token::Skipped, from.len() + length + to.len()));
        }
    }
    let length_until = |left: &str| rest.len() - left.len();
    if let Some(closing) = rest.strip_prefix("</") {
        let (name, left) = name_at(closing)?;
        let left = without_space(left).strip_prefix('>')?;
        return Some((Token::Closing(name), length_until(left)));
    }
    let (name, mut left) = name_at(&rest[1..])?;
    let mut attributes = Vec::new();
    while let Some((attribute, after)) = attribute_at(left) {
        attributes.push(attribute);
        left = after;
    }
    let left = without_space(left);
    let (is_closed, left) = match left.strip_prefix('/') {
        Some(left) => (true, left),
        None => (false, left),
    };
    let left = left.strip_prefix('>')?;
    let element = Element {
        name,
        attributes,
        ..Element::default()
    };
    Some((Token::Opening { element, is_closed }, length_until(left)))
}

fn attribute_at(text: &str) -> Option<((&str, Cow<'_, str>), &str)> {
    let spaced = without_space(text);
    if spaced.len() == text.len() {
        return None;
    }
    let (name, left) = name_at(spaced)?;
    let left = without_space(without_space(left).strip_prefix('=')?);
    let quote = left.chars().next().filter(|it| matches!(it, '"' | '\''))?;
    let (value, left) = left[1..].split_once(quote)?;
    Some(((name, unescaped(value)), left))
}

fn name_at(text: &str) -> Option<(&str, &str)> {
    let is_in_name =
        |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | ':' | '.' | '-');
    let end = text.find(|letter| !is_in_name(letter));
    let (name, left) = text.split_at(end.unwrap_or(text.len()));
    (!name.is_empty()).then_some((name, left))
}

fn without_space(text: &str) -> &str {
    text.trim_start_matches(is_white_space)
}

fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        let length = match entity_at(&rest[1..]) {
            Some((letter, length)) => {
                plain.push(letter);
                1 + length
            }
            None => {
                plain.push('&');
                1
            }
        };
        rest = &rest[length..];
    }
    plain.push_str(rest);
    Cow::Owned(plain)
}

/// The letter behind a `&`, and how long its name is with the semicolon.
fn entity_at(text: &str) -> Option<(char, usize)> {
    let is_in_entity = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '#');
    let end = text.find(|letter| !is_in_entity(letter))?;
    if !text[end..].starts_with(';') {
        return None;
    }
    let letter = match &text[..end] {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        name => letter_of_number(name.strip_prefix('#')?)?,
    };
    Some((letter, end + 1))
}

fn letter_of_number(number: &str) -> Option<char> {
    let (digits, base) = match number.strip_prefix(['x', 'X']) {
        Some(digits) => (digits, 16),
        None => (number, 10),
    };
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(base)) {
        return None;
    }
    let code = u32::from_str_radix(digits, base).unwrap_or(u32::MAX);
    Some(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
}

pub(super) fn escaped(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => written.push_str("&amp;"),
            '<' => written.push_str("&lt;"),
            '>' => written.push_str("&gt;"),
            '"' => written.push_str("&quot;"),
            letter => written.push(letter),
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_made_to_break_the_reader_is_refused_quickly() {
        let begun = std::time::Instant::now();
        let mega = |piece: &str| piece.repeat(1_000_000 / piece.len());
        for piece in [
            "<?",
            "<!DOCTYPE",
            "<!--",
            "<a>",
            "<a b=\"",
            "<a b='1' ",
            "&#x",
            "<",
        ] {
            assert!(parse(&mega(piece)).is_err(), "{piece}");
        }
        assert_eq!(parse(&mega("<a>")).unwrap_err(), XmlError::TooDeep);
        let many = format!("<b>{}</b>", mega("<a/>").repeat(2));
        assert_eq!(parse(&many).unwrap_err(), XmlError::TooLong);
        assert!(begun.elapsed().as_secs() < 5);
    }

    #[test]
    fn entities_of_the_file_and_other_files_are_never_expanded() {
        let source = r#"<!DOCTYPE a [<!ENTITY mine SYSTEM "file:///etc/passwd"><!ENTITY two "&mine;&mine;">]><a b="&two;">&mine;</a>"#;
        let root = parse(source).unwrap();
        assert_eq!((root.name, root.attribute("b")), ("a", Some("&two;")));
        assert_eq!(root.text, "&mine;");
    }
}
