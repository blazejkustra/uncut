//! The app.

#[cfg(target_os = "macos")]
mod app;
#[cfg(all(target_os = "macos", feature = "driver"))]
mod hands;
#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
mod keeper;
#[cfg(target_os = "macos")]
mod mock;

fn main() {
    #[cfg(target_os = "macos")]
    app::main();
}
