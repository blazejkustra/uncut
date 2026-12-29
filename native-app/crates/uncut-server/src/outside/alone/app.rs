//! The way to the app, when it has the project: the door that the user opens to outside agents.

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::{Client, Response, StatusCode, redirect};
use serde_json::{Value, json};
use tokio::time::timeout;

use super::words;
use crate::outside::route::{ask_for, folder_in, is_not_open_here, port};
use crate::outside::{OutsideDoor, ROUTE};

const TIME_TO_CONNECT: Duration = Duration::from_secs(2);

pub(super) struct App {
    door: OutsideDoor,
}

pub(super) enum Answered {
    Here(Value),
    /// It doesn't have the project, or not any more.
    NotOpen,
}

impl App {
    pub fn new(data_folder: &Path) -> Self {
        Self {
            door: OutsideDoor::in_folder(data_folder),
        }
    }

    /// Whether calls about the project get through.
    pub async fn has(&self, folder: &Path) -> Result<bool, String> {
        let answered = self.ask(folder, &ping()).await?;
        Ok(matches!(answered, Answered::Here(_)))
    }

    /// The project of the window that the user works in, when agents are let in.
    pub async fn project_in_front(&self) -> Option<PathBuf> {
        if !self.door.is_open() {
            return None;
        }
        let token = self.door.token().ok()?;
        let asked = async {
            let answer = send(&ping(), &token).await?.error_for_status()?;
            answer.bytes().await
        };
        let answer = timeout(TIME_TO_CONNECT, asked).await.ok()?.ok()?;
        folder_in(&serde_json::from_slice(&answer).ok()?)
    }

    /// Has the window answer that has the project. It may wait there for the user.
    pub async fn ask(&self, folder: &Path, message: &Value) -> Result<Answered, String> {
        if !self.door.is_open() {
            return Err(words::door_is_shut(folder));
        }
        let token = self.door.token().map_err(|_| words::door_is_shut(folder))?;
        let mut message = message.clone();
        ask_for(&mut message, folder);
        let answer = match send(&message, &token).await {
            Ok(answer) if answer.status() == StatusCode::OK => answer,
            Ok(answer) => {
                tracing::warn!("the app answered {}", answer.status());
                return Err(words::no_answer(folder));
            }
            Err(error) if error.is_connect() => return Ok(Answered::NotOpen),
            Err(_) => return Err(words::LOST.to_string()),
        };
        let text = answer.bytes().await.map_err(|_| words::LOST)?;
        let answer: Value = serde_json::from_slice(&text).map_err(|_| words::LOST)?;
        match is_not_open_here(&answer) {
            true => Ok(Answered::NotOpen),
            false => Ok(Answered::Here(answer)),
        }
    }
}

fn ping() -> Value {
    json!({ "jsonrpc": "2.0", "id": 0, "method": "ping" })
}

async fn send(message: &Value, token: &str) -> reqwest::Result<Response> {
    let client = Client::builder()
        .http1_only()
        .redirect(redirect::Policy::none())
        .connect_timeout(TIME_TO_CONNECT)
        .no_proxy()
        .build()?;
    let asked = client
        .post(format!("http://127.0.0.1:{}{ROUTE}", port()))
        .bearer_auth(token)
        .header("content-type", "application/json")
        .body(message.to_string());
    asked.send().await
}
