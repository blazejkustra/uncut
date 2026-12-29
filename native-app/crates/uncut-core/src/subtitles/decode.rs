/// The letters of Windows-1252 from 0x80 to 0x9F, as browsers read them.
const WINDOWS_1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

pub(super) const BYTE_ORDER_MARK: char = '\u{FEFF}';

/// The text of a subtitle file: UTF-8, UTF-16 with a byte order mark, or Windows-1252 as older files
/// have it.
pub fn decode(bytes: &[u8]) -> String {
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => from_utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => from_utf16(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => return bytes.iter().map(|byte| from_windows_1252(*byte)).collect(),
        },
    };
    match text.strip_prefix(BYTE_ORDER_MARK) {
        Some(text) => text.to_owned(),
        None => text,
    }
}

fn from_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let (pairs, rest) = bytes.as_chunks::<2>();
    let units: Vec<_> = pairs.iter().map(|pair| unit(*pair)).collect();
    let mut text = String::from_utf16_lossy(&units);
    let ends_in_half_a_pair = units
        .last()
        .is_some_and(|last| (0xD800..0xDC00).contains(last));
    if !rest.is_empty() && !ends_in_half_a_pair {
        text.push(char::REPLACEMENT_CHARACTER);
    }
    text
}

fn from_windows_1252(byte: u8) -> char {
    let index = usize::from(byte).checked_sub(0x80);
    let letter = index.and_then(|index| WINDOWS_1252.get(index));
    letter.copied().unwrap_or(char::from(byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_of_older_and_newer_files_is_read() {
        assert_eq!(decode("Zażółć".as_bytes()), "Zażółć");
        assert_eq!(decode(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(decode(b"\xFF\xFEh\0i\0"), "hi");
        assert_eq!(decode(b"\xFE\xFF\0h\0i"), "hi");
        assert_eq!(decode(b"caf\xE9 \x93ok\x94 \x80"), "café “ok” €");
        assert_eq!(decode(b"\xFF\xFEh\0i"), "h\u{FFFD}");
    }
}
