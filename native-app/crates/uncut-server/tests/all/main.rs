//! One program for the tests of this crate: each program more takes over 100 MB and its own linking.

mod agent_brand;
mod agent_copies;
mod agent_critic;
mod agent_graphics;
mod agent_languages;
mod agent_plans;
mod agent_processes;
mod agent_reads;
mod agent_tools;
mod analysis;
mod attacks;
mod brand;
mod copies;
mod drawn_copies;
mod exports;
mod footage_search;
mod headless;
mod heard_sounds;
mod history;
mod library;
mod link_imports;
mod loudness;
mod mcp_alone;
mod mcp_alone_cancels;
mod mcp_alone_cards;
mod mcp_alone_exports;
mod mix_levels;
mod people;
mod plugins;
mod recent_media;
mod relink;
mod remote;
mod remote_client;
mod same_sound;
mod seen;
mod setup;
mod subtitles;
mod telemetry;
mod templates;
#[cfg(target_os = "macos")]
mod voices;
mod watcher;

#[path = "../support/mod.rs"]
mod support;

/// `.cargo/local-only.sh` sees to it, so no test sends a key or a file away. The address is one for
/// documentation that nobody has.
#[test]
fn a_test_reaches_only_this_computer() {
    let address = std::net::SocketAddr::from(([192, 0, 2, 1], 443));
    let tried = std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(1));
    let refused = tried.unwrap_err().kind();
    assert_eq!(refused, std::io::ErrorKind::PermissionDenied);
}
