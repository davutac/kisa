#![allow(clippy::unwrap_used)]

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::test_support::http::Playback;

#[tokio::test]
async fn refuses_every_url_that_leads_off_this_computer() {
    let client = LoopbackClient::new().unwrap();
    for url in [
        "http://192.168.1.1/",
        "http://example.com/",
        "http://localhost.example.com/",
        "http://127.0.0.1.example.com/",
        "http://127.0.0.1@example.com/",
        "http://user:pass@127.0.0.1/",
        "http://0.0.0.0/",
        "https://127.0.0.1/",
        "file:///etc/hosts",
    ] {
        let sent = client.send(&HttpRequest::get(url)).await;
        assert_eq!(sent.err(), Some(HttpError::NotAllowed), "{url}");
    }
}

#[tokio::test]
async fn posts_json_and_returns_a_redirect_instead_of_following_it() {
    let redirect = "HTTP/1.1 307 Temporary Redirect\r\nlocation: http://example.com/\r\n\
                    content-length: 0\r\n\r\n";
    let server = Playback::start(None, vec![redirect.to_owned()]).await;
    let request = HttpRequest::post_json(
        &format!("http://localhost:{}/generate", server.port),
        &serde_json::json!({ "prompt": "Hi" }),
    )
    .unwrap()
    .follow_redirects(3);
    let client = LoopbackClient::new().unwrap();
    assert_eq!(client.send(&request).await.unwrap().status, 307);
    let sent = &server.requests()[0];
    assert!(sent.starts_with("POST /generate "));
    assert!(sent.ends_with(r#"{"prompt":"Hi"}"#));
}

#[tokio::test]
async fn hands_over_events_as_they_arrive() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
        stream.write_all(head).await.unwrap();
        stream.write_all(b"5\r\nfirst\r\n").await.unwrap();
        // The client has the first event while the answer is still open, and hangs up.
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest).await;
    });
    let client = LoopbackClient::new().unwrap();
    let request = HttpRequest::get(&format!("http://127.0.0.1:{port}/event"));
    let mut events = client.open(&request).await.unwrap();
    assert_eq!(events.status(), 200);
    assert_eq!(events.next().await.unwrap().unwrap(), b"first");
    drop(events);
    serving.await.unwrap();
}
