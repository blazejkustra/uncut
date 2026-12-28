//! The servers that this Mac knows, in `environments.json` of the data folder. Their tokens are in
//! the Keychain.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uncut_compat::trouble;
use uncut_media::Token;
use uncut_store::{Secret, SecretStore, write_atomic};
use uuid::Uuid;

use super::{Place, ServerAddress, pairing_in};
use crate::KeyPlace;

/// The id of this Mac among the environments.
pub const LOCAL: &str = "local";
const FILE: &str = "environments.json";
const LONGEST_NAME: usize = 60;
const TOKEN_LENGTHS: std::ops::RangeInclusive<usize> = 16..=256;
const NO_TOKEN: &str =
    "Paste the token the server printed when it started (letters, digits, - and _).";
const TOKEN_GONE: &str =
    "The token of this server isn't in the Keychain any more. Remove the server and add it again.";
const GONE: &str = "That server isn't in the list any more.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    active: String,
    #[serde(default)]
    remotes: Vec<Remote>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Remote {
    #[serde(flatten)]
    known: Environment,
    /// The older app keeps its tokens here, and shares the file.
    #[serde(flatten)]
    of_others: Map<String, Value>,
}

#[derive(Clone)]
pub struct Environments {
    file: PathBuf,
    tokens: Arc<dyn SecretStore>,
}

impl Environments {
    pub fn in_folder(data_folder: &std::path::Path, tokens: KeyPlace) -> Self {
        Self {
            file: data_folder.join(FILE),
            tokens: tokens.store(),
        }
    }

    /// The servers in the order they were added.
    pub fn all(&self) -> Vec<Environment> {
        let remotes = self.read().remotes;
        remotes.into_iter().map(|it| it.known).collect()
    }

    /// The one that windows open in, unless it is this Mac.
    pub fn active(&self) -> Option<Environment> {
        let active = self.read().active;
        self.all().into_iter().find(|it| it.id == active)
    }

    /// `LOCAL` for this Mac.
    pub fn set_active(&self, id: &str) -> Result<(), String> {
        let mut stored = self.read();
        if id != LOCAL && !stored.remotes.iter().any(|it| it.known.id == id) {
            return Err(GONE.to_string());
        }
        stored.active = id.to_string();
        self.write(&stored)
    }

    /// May wait for the user, whom the Keychain asks.
    pub fn place(&self, id: &str) -> Result<Place, String> {
        let known = self.all().into_iter().find(|it| it.id == id).ok_or(GONE)?;
        let token = self.tokens.get(&secret_of(id));
        let token = token.map_err(|problem| problem.0)?.ok_or(TOKEN_GONE)?;
        Ok(Place {
            address: ServerAddress::parse(&known.url)?,
            token: Token(token.reveal().to_string()),
        })
    }

    /// What someone typed, or the line of a server in place of the address.
    pub fn read_place(address: &str, token: &str) -> Result<Place, String> {
        let (address, token) =
            pairing_in(address).unwrap_or_else(|| (address.to_string(), token.to_string()));
        let address = ServerAddress::parse(&address)?;
        let token = token.trim();
        let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        if !TOKEN_LENGTHS.contains(&token.len()) || !token.bytes().all(is_part) {
            return Err(NO_TOKEN.to_string());
        }
        Ok(Place {
            address,
            token: Token(token.to_string()),
        })
    }

    pub fn add(&self, name: &str, place: &Place) -> Result<Environment, String> {
        let name = Some(tidy(name)).filter(|name| !name.is_empty());
        let added = Environment {
            id: format!("env-{}", &Uuid::new_v4().simple().to_string()[..12]),
            name: name.unwrap_or_else(|| place.address.host_name().to_string()),
            url: place.address.shown(),
        };
        let token = Secret::new(place.token.0.clone());
        let kept = self.tokens.set(&secret_of(&added.id), &token);
        kept.map_err(|problem| problem.0)?;
        let mut stored = self.read();
        stored.remotes.push(Remote {
            known: added.clone(),
            of_others: Map::new(),
        });
        self.write(&stored)?;
        Ok(added)
    }

    /// Nothing happens with an empty name.
    pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        let name = tidy(name);
        let mut stored = self.read();
        let remote = stored.remotes.iter_mut().find(|it| it.known.id == id);
        if let Some(remote) = remote.filter(|_| !name.is_empty()) {
            remote.known.name = name;
            self.write(&stored)?;
        }
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut stored = self.read();
        stored.remotes.retain(|it| it.known.id != id);
        if stored.active == id {
            stored.active = LOCAL.to_string();
        }
        self.write(&stored)?;
        let removed = self.tokens.remove(&secret_of(id));
        removed.map_err(|problem| problem.0)
    }

    fn read(&self) -> Stored {
        let text = fs::read(&self.file).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    fn write(&self, stored: &Stored) -> Result<(), String> {
        let text = serde_json::to_string_pretty(stored).map_err(|error| error.to_string())?;
        let written = fs::create_dir_all(self.file.parent().unwrap_or(&self.file))
            .and_then(|()| write_atomic(&self.file, &format!("{text}\n")));
        written.map_err(|error| {
            format!(
                "The list of servers can't be saved: {}.",
                trouble::reason(&error)
            )
        })
    }
}

fn secret_of(id: &str) -> String {
    format!("server-{id}")
}

fn tidy(name: &str) -> String {
    let words: Vec<_> = name.split_whitespace().collect();
    words.join(" ").chars().take(LONGEST_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "a-token-of-the-right-length-1234";

    #[test]
    fn servers_are_added_renamed_chosen_and_removed_and_no_token_is_in_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let known = Environments::in_folder(folder.path(), KeyPlace::Memory);
        assert_eq!((known.all(), known.active()), (Vec::new(), None));
        let line = format!("uncut://pair?url=http%3A%2F%2Fstudio.local%3A8790&token={TOKEN}");
        let place = Environments::read_place(&line, "").unwrap();
        let added = known.add("  ", &place).unwrap();
        let shown = (&*added.name, &*added.url);
        assert_eq!(shown, ("studio.local", "http://studio.local:8790"));
        assert_eq!(known.place(&added.id).unwrap(), place);
        known.rename(&added.id, " The   studio ").unwrap();
        known.set_active(&added.id).unwrap();
        assert_eq!(known.active().unwrap().name, "The studio");
        let text = fs::read_to_string(folder.path().join(FILE)).unwrap();
        assert!(!text.contains(TOKEN), "{text}");
        known.remove(&added.id).unwrap();
        assert_eq!((known.all(), known.active()), (Vec::new(), None));
        assert!(known.set_active(&added.id).is_err());
        assert_eq!(
            Environments::read_place("studio.local", "short"),
            Err(NO_TOKEN.to_string())
        );
    }

    #[test]
    fn the_token_that_the_older_app_keeps_in_the_file_stays() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(FILE);
        let old = r#"{"active":"local","remotes":[{"id":"env-1","name":"Studio","url":"http://studio.local:8790","token":"djEw"}]}"#;
        fs::write(&file, old).unwrap();
        let known = Environments::in_folder(folder.path(), KeyPlace::Memory);
        known.set_active("env-1").unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(r#""token": "djEw""#), "{text}");
        assert_eq!(known.active().unwrap().name, "Studio");
    }
}
