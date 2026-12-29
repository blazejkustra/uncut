//! The copies of the open project's footage that are played in its place.

use std::path::PathBuf;
use std::sync::Arc;

use axum::http::HeaderMap;
use axum::response::Response;
use uncut_core::source::ReversedRange;

use super::files::{id_in, not_found, send, with_cors};
use crate::service::Core;

pub(super) const COPY_PATH: &str = "/media/proxy/";

#[derive(Clone, Debug, PartialEq)]
struct Asked {
    media: String,
    /// Asks for the backwards copy of this part, and not for the small copy.
    part: Option<ReversedRange>,
}

/// A copy, once it is made from the file as it is now.
pub(super) async fn copy(core: &Core, path: &str, request: &HeaderMap) -> Response {
    let found = asked_in(path).map(|asked| {
        let copies = Arc::clone(&core.copies);
        core.runtime.spawn_blocking(move || -> Option<PathBuf> {
            match asked.part {
                Some(part) => copies.backwards(&asked.media, part),
                None => copies.small(&asked.media),
            }
        })
    });
    let found = match found {
        Some(finding) => finding.await.ok().flatten(),
        None => None,
    };
    match found {
        Some(file) => send(&file, request).await,
        None => with_cors(not_found()),
    }
}

/// `<media>` or `<media>/<from>-<to>`.
fn asked_in(path: &str) -> Option<Asked> {
    let rest = path.strip_prefix(COPY_PATH)?;
    let (media, part) = match rest.split_once('/') {
        Some((media, part)) => (media, Some(part_in(part)?)),
        None => (rest, None),
    };
    Some(Asked {
        media: id_in(media, "")?,
        part,
    })
}

fn part_in(text: &str) -> Option<ReversedRange> {
    let (from, to) = text.split_once('-')?;
    let frame = |digits: &str| {
        let is_number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| digits.parse().ok()).flatten()
    };
    Some(ReversedRange {
        from: frame(from)?,
        to: frame(to)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_media_and_a_part_of_it_are_looked_up() {
        let small = Asked {
            media: "m-a".into(),
            part: None,
        };
        let backwards = Asked {
            part: Some(ReversedRange {
                from: 0.0,
                to: 60.0,
            }),
            ..small.clone()
        };
        assert_eq!(asked_in("/media/proxy/m-a"), Some(small));
        assert_eq!(asked_in("/media/proxy/m-a/0-60"), Some(backwards));
        for path in [
            "",
            "..",
            "m-a/",
            "m-a/0-",
            "m-a/-1-5",
            "m-a/0-60/x",
            "m-a/0-1e3",
            "m-a/vision/a.mp4",
            "%2e%2e%2fproject.json",
        ] {
            assert_eq!(asked_in(&format!("/media/proxy/{path}")), None, "{path}");
        }
    }
}
