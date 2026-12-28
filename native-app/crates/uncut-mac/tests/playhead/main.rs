//! AppKit takes views on the main thread only, so this program has no test harness.

#[cfg(target_os = "macos")]
mod composed;

fn main() {
    #[cfg(target_os = "macos")]
    composed::check();
}
