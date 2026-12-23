//! An HTTP server that plays back fixed answers.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

use super::TestTlsServer;

pub(crate) struct Playback {
    pub(crate) port: u16,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Playback {
    /// Gives one connection each answer in turn, over TLS when `tls` is given.
    pub(crate) async fn start(tls: Option<TestTlsServer>, answers: Vec<String>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
        let port = listener.local_addr().expect("bound").port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        tokio::spawn(async move {
            for answer in answers {
                let Ok((tcp, _)) = listener.accept().await else {
                    return;
                };
                match &tls {
                    Some(tls) => {
                        // Fails when the client refuses the certificate.
                        if let Ok(stream) = tls.accept(tcp).await {
                            exchange(stream, &answer, &seen).await;
                        }
                    }
                    None => exchange(tcp, &answer, &seen).await,
                }
            }
        });
        Self { port, requests }
    }

    /// Everything received so far, one entry per answered request, header names in lower case.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests.lock().expect("not poisoned").clone()
    }
}

/// Reads one request, records it, then answers and closes.
async fn exchange(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    answer: &str,
    seen: &Mutex<Vec<String>>,
) {
    let mut request = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let read = stream.read(&mut buffer).await.unwrap_or(0);
        request.extend(&buffer[..read]);
        let text = String::from_utf8_lossy(&request);
        if read == 0 || is_complete(&text) {
            break;
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    seen.lock().expect("not poisoned").push(request);
    // The client may have hung up, having read enough.
    let _ = stream.write_all(answer.as_bytes()).await;
    let _ = stream.shutdown().await;
}

fn is_complete(request: &str) -> bool {
    let Some((head, body)) = request.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .and_then(|length| length.parse().ok())
        .unwrap_or(0);
    body.len() >= length
}
