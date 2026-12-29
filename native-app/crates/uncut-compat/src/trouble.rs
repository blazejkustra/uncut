//! Why something failed, in words for people. What the system said goes to the log.

use std::io::{Error, ErrorKind};

pub const CRASHED: &str = "it stopped after an error of its own";
/// The same as a whole sentence.
pub const STOPPED: &str = "This stopped after an error of its own. Try again.";

const OF_SYSTEM: &str = "os error";

/// The end of a sentence: "the disk is full". Words that Uncut gave the error itself stay.
pub fn reason(error: &Error) -> String {
    let said = error.to_string();
    if error.get_ref().is_some() && !said.contains(OF_SYSTEM) {
        return said;
    }
    tracing::warn!("the system said: {said}");
    reason_of_kind(error.kind()).to_owned()
}

fn reason_of_kind(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotFound => "it isn't there any more",
        ErrorKind::PermissionDenied => "Uncut isn't allowed to use that file or folder",
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "the disk is full",
        ErrorKind::ReadOnlyFilesystem => "the disk can only be read",
        ErrorKind::AlreadyExists => "something with that name is there already",
        ErrorKind::NotADirectory => "a file is where a folder should be",
        ErrorKind::IsADirectory => "a folder is where a file should be",
        ErrorKind::InvalidFilename => "the name is too long or has letters the disk doesn't take",
        ErrorKind::TimedOut => "it took too long",
        ErrorKind::ConnectionRefused => "nothing answers there",
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => {
            "it can't be reached. Check your connection"
        }
        ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe
        | ErrorKind::NotConnected
        | ErrorKind::UnexpectedEof => "it broke off halfway",
        ErrorKind::OutOfMemory => "there isn't enough memory",
        _ => "the disk or the system refused it",
    }
}

/// The same as a sentence of its own, with what helps.
pub fn sentence(error: &Error) -> String {
    let help = match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => " Free some space, then try again.",
        ErrorKind::PermissionDenied => " Check its permissions in Finder, then try again.",
        _ => "",
    };
    let reason = reason(error);
    let mut letters = reason.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    let end = if reason.ends_with('.') { "" } else { "." };
    format!(
        "{}{}{end}{help}",
        first.unwrap_or_default(),
        letters.as_str()
    )
}

/// What a server that sent no file or answer did, after its name: "OpenAI has trouble of its own".
pub fn answered(status: u16) -> &'static str {
    tracing::warn!("a server answered {status}");
    match status {
        401 | 403 => "doesn't allow it",
        404 | 410 => "doesn't have it any more",
        408 => "took too long. Try again",
        429 => "asks to wait. Try again in a few minutes",
        500.. => "has trouble of its own. Try again later",
        _ => "refused it",
    }
}

/// The words for the user, with what a program or the system said in the log.
pub fn told(words: &str, said: impl std::fmt::Display) -> String {
    tracing::warn!("{words}: {said}");
    words.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_the_system_says_comes_through() {
        for code in 1..=106 {
            let error = Error::from_raw_os_error(code);
            assert!(!reason(&error).contains("error"), "{code}");
            let wrapped = Error::new(error.kind(), format!("{error} at /tmp/a"));
            assert_eq!(reason(&wrapped), reason(&error));
        }
    }

    #[test]
    fn a_full_disk_says_what_to_do() {
        let full = Error::from_raw_os_error(28);
        assert_eq!(reason(&full), "the disk is full");
        let expected = "The disk is full. Free some space, then try again.";
        assert_eq!(sentence(&full), expected);
    }

    #[test]
    fn our_own_words_stay() {
        let own = Error::other("\"a\" leads out of the project.");
        assert_eq!(sentence(&own), "\"a\" leads out of the project.");
    }
}
