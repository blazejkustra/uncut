//! A new plugin to change, in a folder of its own.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rust_embed::RustEmbed;

use crate::manifest::MANIFEST_FILE;

#[derive(RustEmbed)]
#[folder = "starters"]
struct Starters;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Starter {
    /// A look, a component, a filter, an effect, a check and a skill. It runs no program.
    Pack,
    /// A program with a tool for the agents.
    Tool,
}

/// "Błażej's Titles" gives "blazej-s-titles".
fn part_of_id(name: &str) -> String {
    let plain = |letter: char| match letter {
        'ą' => 'a',
        'ć' => 'c',
        'ę' | 'é' | 'è' => 'e',
        'ł' => 'l',
        'ń' | 'ñ' => 'n',
        'ó' | 'ö' => 'o',
        'ś' => 's',
        'ü' => 'u',
        'ź' | 'ż' => 'z',
        letter if letter.is_ascii_alphanumeric() => letter,
        _ => ' ',
    };
    let letters: String = name.to_lowercase().chars().map(plain).collect();
    letters.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Every name in the manifest starts with it.
pub fn starter_id(author: &str, name: &str) -> Option<String> {
    let parts = [part_of_id(author), part_of_id(name)];
    (!parts.iter().any(String::is_empty)).then(|| parts.join("."))
}

/// Writes the files into a new folder below `into`, and never over one that is there.
pub fn write_starter(
    starter: Starter,
    author: &str,
    name: &str,
    into: &Path,
) -> io::Result<PathBuf> {
    let Some(id) = starter_id(author, name) else {
        let problem = "a plugin needs its maker's name and a name of its own, with letters in them";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    };
    let folder = into.join(id.replace('.', "-"));
    fs::create_dir(&folder)?;
    let quoted = |text: &str| serde_json::Value::from(text.trim()).to_string();
    let filled = |text: &str| {
        text.replace("%name%", &quoted(name))
            .replace("%author%", &quoted(author))
            .replace("%slug%", &id.replace('.', "-"))
            .replace("%tool%", &id.replace(['.', '-'], "_"))
            .replace("%id%", &id)
    };
    let badge = format!("{id}.badge.js");
    let files = match starter {
        Starter::Pack => vec![
            ("pack/uncut.module.json", MANIFEST_FILE),
            ("pack/badge.js", &badge),
        ],
        Starter::Tool => vec![
            ("tool/uncut.module.json", MANIFEST_FILE),
            ("tool/server.ts", "server.ts"),
        ],
    };
    for (from, to) in files.into_iter().chain([("icon.svg", "icon.svg")]) {
        let file = Starters::get(from).ok_or(io::ErrorKind::NotFound)?;
        fs::write(
            folder.join(to),
            filled(&String::from_utf8_lossy(&file.data)),
        )?;
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_made_of_plain_letters() {
        let id = starter_id("Błażej Kustra", "Titles & more!");
        assert_eq!(id.as_deref(), Some("blazej-kustra.titles-more"));
        assert_eq!(starter_id("Me", "???"), None);
    }
}
