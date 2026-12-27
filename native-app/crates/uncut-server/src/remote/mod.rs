//! A service on another computer, for a window on this one: the same methods over a WebSocket, and
//! the files of its projects over HTTP.

mod address;
mod connection;
mod environments;
mod library;
mod line;
mod mirror;
mod problems;
mod ssh;
mod transfer;

use std::time::Duration;

use axum::http::StatusCode;
use reqwest::Client as Http;
use serde_json::Value;
use sha1::{Digest, Sha1};
use uncut_compat::trouble;
use uncut_media::Token;

pub use address::{NOT_ENCRYPTED, ServerAddress, pairing_in};
pub use connection::{RemoteClient, Status};
pub use environments::{Environment, Environments, LOCAL};
pub use library::RemoteFootage;
pub use ssh::SshCommands;
pub use transfer::{Transfer, download_export, upload_file};

const TIME_TO_ANSWER: Duration = Duration::from_secs(5);

pub(crate) fn digest(text: &str) -> String {
    let hash = Sha1::digest(text.as_bytes());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A server and what lets this Mac in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub address: ServerAddress,
    pub token: Token,
}

impl Place {
    fn http() -> Result<Http, String> {
        let http = Http::builder()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(TIME_TO_ANSWER)
            .no_proxy();
        http.build().map_err(|error| {
            tracing::warn!("no client for the line: {error}");
            "A connection can't be made from this Mac. Restart Uncut, then try again.".to_owned()
        })
    }

    /// Asks whether an Uncut server is there and lets this Mac in, and says who it is.
    pub fn test(&self) -> Result<String, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        runtime
            .map_err(|error| trouble::sentence(&error))?
            .block_on(async {
                self.address.check().await?;
                let asked = Self::http()?.get(self.address.at("/api/ping"));
                let asked = asked.bearer_auth(&self.token.0).timeout(TIME_TO_ANSWER);
                let answer = asked.send().await;
                let answer = answer.map_err(|error| problems::of_request(self, &error))?;
                if answer.status() != StatusCode::OK {
                    return Err(problems::of_status(answer.status()));
                }
                let text = answer.bytes().await.unwrap_or_default();
                let about: Value = serde_json::from_slice(&text).unwrap_or_default();
                match (about["hostname"].as_str(), about["version"].as_str()) {
                    (Some(name), Some(version)) if about["ok"] == true => {
                        Ok(format!("Reachable: {name}, server v{version}"))
                    }
                    _ => Err(problems::NOT_UNCUT.to_string()),
                }
            })
    }
}
