//! Why a server can't be used, in sentences.

use std::error::Error;
use std::io::ErrorKind;
use uncut_media::trouble;

use axum::http::StatusCode;

use super::Place;

pub(super) const OTHER_VERSION: &str = "The server runs another version of Uncut than this Mac. \
     Install the same version on both.";
pub(super) const NOT_UNCUT: &str = "That address answered, but it isn't an Uncut server.";

pub(super) fn of_status(status: StatusCode) -> String {
    match status {
        StatusCode::UNAUTHORIZED => {
            "The server refused the token. Check it in Settings, Environments.".to_string()
        }
        StatusCode::TOO_MANY_REQUESTS => {
            "The server is refusing this Mac for a minute after too many wrong tokens.".to_string()
        }
        StatusCode::FORBIDDEN => "The server refused the connection.".to_string(),
        status => format!("The server {}.", trouble::answered(status.as_u16())),
    }
}

pub(super) fn of_request(place: &Place, error: &reqwest::Error) -> String {
    let host = place.address.host();
    if error.is_timeout() {
        return no_answer(&host);
    }
    let mut causes = std::iter::successors(error.source(), |cause| (*cause).source());
    let io = causes.find_map(|cause| cause.downcast_ref::<std::io::Error>());
    if io.is_some_and(|error| error.kind() == ErrorKind::ConnectionRefused) {
        return format!("Nothing is listening at {host}. Is uncut-server running there?");
    }
    let mut causes = std::iter::successors(error.source(), |cause| (*cause).source());
    if causes.any(|cause| cause.to_string().contains("dns error")) {
        return format!("Can't find that server at {host}.");
    }
    no_answer(&host)
}

pub(super) fn no_answer(host: &str) -> String {
    format!("No answer from the server at {host}.")
}
