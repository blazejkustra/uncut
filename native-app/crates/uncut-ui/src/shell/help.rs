//! The Help menu. Its pages open in the browser, and nothing is sent before the user sends it there.

use gpui::{Action, App, MenuItem};
use uncut_core::release::VERSION;
use url::Url;

use super::menus::SetUp;
use crate::app::host_of_app;

const PROJECT: &str = "https://github.com/blazejkustra/uncut";

#[derive(Clone, PartialEq, Action)]
#[action(namespace = uncut, no_json)]
struct OpenPage {
    address: String,
}

/// The form for a bug with the version and the Mac filled in. The user writes the rest.
fn feedback(system: Option<String>) -> String {
    let mac = system.map_or("macOS".to_string(), |version| format!("macOS {version}"));
    let mac = format!("{mac}, Apple silicon").replace(',', "%2C");
    format!(
        "{PROJECT}/issues/new?template=bug.yml&version={}&macos={}",
        VERSION,
        mac.replace(' ', "+")
    )
}

/// The address of a text that came with the packaged app.
fn shipped(file: &str) -> Option<String> {
    let program = std::env::current_exe().ok()?;
    let resources = program.parent()?.parent()?.join("Resources");
    let text = resources.join(format!("{file}.txt"));
    let address = text.is_file().then(|| Url::from_file_path(text))?;
    Some(address.ok()?.to_string())
}

pub fn install(cx: &mut App) {
    cx.on_action(|page: &OpenPage, cx| cx.open_url(&page.address));
}

pub fn items(shortcuts: MenuItem, cx: &App) -> Vec<MenuItem> {
    let page = |name: &'static str, address: String| MenuItem::action(name, OpenPage { address });
    let of_project = |name, path: &str| page(name, format!("{PROJECT}{path}"));
    let own_text = |name, file: &str| match shipped(file) {
        Some(address) => page(name, address),
        None => of_project(name, &format!("/blob/main/{file}")),
    };
    let line = MenuItem::separator;
    vec![
        MenuItem::action("Set Up Uncut…", SetUp),
        shortcuts,
        line(),
        of_project("Uncut on GitHub", ""),
        page("Send Feedback…", feedback(host_of_app(cx).system_version())),
        of_project("Report an Issue…", "/issues/new/choose"),
        line(),
        of_project("Privacy", "#privacy"),
        own_text("Licence", "LICENSE"),
        own_text("Third-Party Notices", "THIRD_PARTY_NOTICES"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_tells_the_version_and_the_mac() {
        let address = feedback(Some("27.2".to_string()));
        assert!(
            address.ends_with("&macos=macOS+27.2%2C+Apple+silicon"),
            "{address}"
        );
    }
}
