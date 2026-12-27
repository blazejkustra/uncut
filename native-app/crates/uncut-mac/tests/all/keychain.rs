#![cfg(target_os = "macos")]

use uncut_mac::Keychain;
use uncut_store::{Secret, SecretPlace, SecretStore};

const NAMES: [&str; 2] = ["openai", "google"];

/// Removes what the test made, also when it fails.
struct OwnEntries(Keychain);

impl Drop for OwnEntries {
    fn drop(&mut self) {
        for name in NAMES {
            let _ = self.0.remove(name);
        }
    }
}

#[test]
fn the_keychain_keeps_secrets_under_their_service() {
    let service = format!("Uncut test {}", uuid::Uuid::new_v4());
    let entries = OwnEntries(Keychain::named(&service));
    let store = &entries.0;
    assert_eq!(store.place(), SecretPlace::Keychain);
    assert_eq!(store.has("openai"), Ok(false));
    assert_eq!(store.get("openai"), Ok(None));
    store.remove("openai").unwrap();

    store.set("openai", &Secret::new("not-a-key-1")).unwrap();
    store.set("openai", &Secret::new("not-a-key-2")).unwrap();
    store.set("google", &Secret::new("not-a-key-3")).unwrap();
    assert_eq!(store.has("openai"), Ok(true));
    assert_eq!(store.get("openai"), Ok(Some(Secret::new("not-a-key-2"))));
    let other = Keychain::named(format!("{service} other"));
    assert_eq!(other.has("openai"), Ok(false));

    store.remove("openai").unwrap();
    assert_eq!(store.has("openai"), Ok(false));
    assert_eq!(store.get("google"), Ok(Some(Secret::new("not-a-key-3"))));
}
