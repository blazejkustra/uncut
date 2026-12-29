//! macOS closes a program that opens a camera or a microphone and has no words for the question.

fn main() {
    let words = concat!(env!("CARGO_MANIFEST_DIR"), "/Info.plist");
    println!("cargo:rerun-if-changed={words}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{words}");
    }
}
