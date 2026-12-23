//! OpenCode's background service, as far as Kisa uses it.

use std::fs;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use super::toolbox::Toolbox;

const PID: u32 = 4242;
const PASSWORD: &str = "test-password";

pub struct OpenCode {
    shared: Arc<Shared>,
}

struct Shared {
    /// The status and body of the answer to a generation.
    generation: (u16, Value),
    pid: u32,
    requests: Mutex<Vec<Request>>,
    location_opened: Notify,
    evicted: Notify,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// Method and path, with the query left out.
    pub target: String,
    pub query: String,
    pub is_authorized: bool,
    pub body: Value,
}

impl OpenCode {
    /// Starts the service and registers it in the toolbox's home folder.
    pub async fn start(toolbox: &Toolbox, status: u16, generation: Value) -> Self {
        Self::start_as(PID, toolbox, status, generation).await
    }

    /// `pid` is what the service says of itself. It registers as [`PID`].
    pub async fn start_as(pid: u32, toolbox: &Toolbox, status: u16, generation: Value) -> Self {
        toolbox.install("opencode", "echo 2.5.1");
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("binds");
        let port = listener.local_addr().expect("is bound").port();
        let folder = toolbox.path(".local/state/opencode");
        fs::create_dir_all(&folder).expect("a state folder");
        let registration = json!({
            "id": "x",
            "password": PASSWORD,
            "pid": PID,
            "url": format!("http://127.0.0.1:{port}"),
            "version": "2.5.1",
        });
        fs::write(folder.join("service.json"), registration.to_string()).expect("registers");

        let shared = Arc::new(Shared {
            generation: (status, generation),
            pid,
            requests: Mutex::default(),
            location_opened: Notify::new(),
            evicted: Notify::new(),
        });
        let serving = shared.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serving.clone().answer(stream));
            }
        });
        Self { shared }
    }

    pub fn requests(&self) -> Vec<Request> {
        self.shared.requests.lock().expect("not poisoned").clone()
    }

    pub async fn wait_until_evicted(&self) {
        self.shared.evicted.notified().await;
    }
}

impl Shared {
    async fn answer(self: Arc<Self>, mut stream: TcpStream) {
        let request = read_request(&mut stream).await;
        let target = request.target.clone();
        self.requests.lock().expect("not poisoned").push(request);

        let (status, body) = match target.as_str() {
            "GET /api/info" => (200, json!({ "pid": self.pid, "version": "2.5.1" })),
            "GET /api/event" => return self.send_events(stream).await,
            "GET /api/location" => {
                self.location_opened.notify_one();
                (200, json!({ "directory": "/resolved" }))
            }
            "GET /api/model" => (200, json!({ "data": models() })),
            "GET /api/provider" => (
                200,
                json!({ "data": [
                    { "activation": "auto", "id": "openai" },
                    { "activation": "disabled", "id": "google" },
                ] }),
            ),
            "DELETE /api/debug/location" => {
                self.evicted.notify_one();
                (204, Value::Null)
            }
            "POST /api/experimental/generate/text" => self.generation.clone(),
            _ => (404, json!({})),
        };
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let answer = format!(
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(answer.as_bytes()).await;
    }

    /// Plugins are ready only after someone opened the location, and other locations have news too.
    async fn send_events(&self, mut stream: TcpStream) {
        let head =
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
        let connected = "data: {\"type\":\"server.connected\"}\n\n";
        let _ = stream
            .write_all(format!("{head}{connected}").as_bytes())
            .await;
        self.location_opened.notified().await;
        for directory in ["/elsewhere", "/resolved"] {
            let event = json!({ "type": "plugin.updated", "location": { "directory": directory } });
            let _ = stream
                .write_all(format!("data: {event}\n\n").as_bytes())
                .await;
        }
        // Stays open until Kisa hangs up.
        let _ = stream.read(&mut [0]).await;
    }
}

fn models() -> Value {
    json!([
        { "enabled": true, "id": "gpt-5", "name": "GPT-5", "providerID": "openai",
          "variants": [{ "id": "low" }, { "id": "medium" }] },
        { "enabled": false, "id": "old", "name": "Old", "providerID": "openai", "variants": [] },
        { "enabled": true, "id": "gemini", "name": "Gemini", "providerID": "google", "variants": [] },
    ])
}

async fn read_request(stream: &mut TcpStream) -> Request {
    let mut bytes = Vec::new();
    loop {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let header = |name: &str| {
                head.lines().find_map(|line| {
                    let (key, value) = line.split_once(": ")?;
                    key.eq_ignore_ascii_case(name).then_some(value)
                })
            };
            let length =
                header("content-length").map_or(0, |length| length.parse().expect("a number"));
            if body.len() >= length {
                let mut line = head.split(' ');
                let method = line.next().expect("a method");
                let target = line.next().expect("a target");
                let (path, query) = target.split_once('?').unwrap_or((target, ""));
                return Request {
                    target: format!("{method} {path}"),
                    query: query.into(),
                    // "opencode:test-password"
                    is_authorized: header("authorization")
                        == Some("Basic b3BlbmNvZGU6dGVzdC1wYXNzd29yZA=="),
                    body: serde_json::from_str(body).unwrap_or(Value::Null),
                };
            }
        }
        if stream.read_buf(&mut bytes).await.unwrap_or(0) == 0 {
            panic!("the request was cut short");
        }
    }
}
