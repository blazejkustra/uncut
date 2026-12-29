//! A server on this computer that plays OpenAI, Google and ElevenLabs.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, Response, StatusCode, header};
use axum::routing::any;
use serde_json::Value;
use tokio::net::TcpListener;
use uncut_media::remote::Reach;
use uncut_plugins::generators::Addresses;

#[derive(Clone, Debug)]
pub struct Asked {
    pub method: String,
    /// With its query.
    pub path: String,
    pub headers: HeaderMap,
    pub body: String,
}

impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }

    pub fn has(&self, secret: &str) -> bool {
        let mut values = self.headers.values();
        self.path.contains(secret)
            || self.body.contains(secret)
            || values.any(|value| String::from_utf8_lossy(value.as_bytes()).contains(secret))
    }
}

type Answer = Arc<dyn Fn(&Asked) -> Response<Body> + Send + Sync>;

pub struct Service {
    pub address: String,
    asked: Arc<Mutex<Vec<Asked>>>,
    answer: Arc<Mutex<Answer>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Service {
    pub async fn new(answer: impl Fn(&Asked) -> Response<Body> + Send + Sync + 'static) -> Self {
        let asked: Arc<Mutex<Vec<Asked>>> = Arc::default();
        let answer: Arc<Mutex<Answer>> = Arc::new(Mutex::new(Arc::new(answer)));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (log, answers) = (Arc::clone(&asked), Arc::clone(&answer));
        let serve = move |request: Request| {
            let (log, answers) = (Arc::clone(&log), Arc::clone(&answers));
            async move {
                let asked = read(request).await;
                log.lock().unwrap().push(asked.clone());
                let answer = Arc::clone(&answers.lock().unwrap());
                answer(&asked)
            }
        };
        let router = axum::Router::new().fallback(any(serve));
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            address,
            asked,
            answer,
            task,
        }
    }

    pub fn answers(&self, answer: impl Fn(&Asked) -> Response<Body> + Send + Sync + 'static) {
        *self.answer.lock().unwrap() = Arc::new(answer);
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    pub fn last(&self) -> Asked {
        self.asked().pop().unwrap()
    }

    pub fn host(&self) -> &str {
        self.address.trim_start_matches("http://")
    }

    /// Every service here.
    pub fn addresses(&self) -> Addresses {
        Addresses {
            openai: self.address.clone(),
            google: self.address.clone(),
            elevenlabs: self.address.clone(),
            reach: Reach::LoopbackAsPublic,
            look_again: Duration::from_millis(10),
        }
    }
}

async fn read(request: Request) -> Asked {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();
    Asked {
        method: parts.method.to_string(),
        path: parts.uri.to_string(),
        headers: parts.headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    }
}

pub fn answer(status: u16, kind: &str, body: impl Into<Body>) -> Response<Body> {
    let response = Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header(header::CONTENT_TYPE, kind);
    response.body(body.into()).unwrap()
}

pub fn json_answer(status: u16, body: &Value) -> Response<Body> {
    answer(status, "application/json", body.to_string())
}

pub fn redirect(to: &str) -> Response<Body> {
    let response = Response::builder().status(302).header(header::LOCATION, to);
    response.body(Body::empty()).unwrap()
}
