//! AppKit takes views on the main thread only, so this program has no test harness.

#[cfg(target_os = "macos")]
mod playhead;
#[cfg(target_os = "macos")]
mod viewer;
#[cfg(target_os = "macos")]
mod windows;

fn main() {
    #[cfg(target_os = "macos")]
    {
        let main = objc2::MainThreadMarker::new().expect("the main thread");
        playhead::check(main);
        viewer::check(main);
    }
}
