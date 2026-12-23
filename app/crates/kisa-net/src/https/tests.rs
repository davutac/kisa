#![allow(clippy::unwrap_used)]

use std::time::Duration;

use tokio::net::TcpListener;

use super::*;
use crate::error::{CertificateProblem, ConnectError};
use crate::test_support::http::Playback;
use crate::test_support::{TestAuthority, TestCertificate};

fn client() -> HttpsClient {
    HttpsClient::new(&TestAuthority::new(1).client()).unwrap()
}

async fn serve(answers: Vec<String>) -> Playback {
    let tls = TestAuthority::new(1).server("127.0.0.1", TestCertificate::Valid);
    Playback::start(Some(tls), answers).await
}

fn answer(status: &str, headers: &str, body: &str) -> String {
    let length = body.len();
    format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\n{headers}\r\n{body}")
}

fn redirect_to(location: &str) -> String {
    answer("302 Found", &format!("location: {location}\r\n"), "")
}

#[tokio::test]
async fn posts_a_form_and_reads_a_refusal_as_an_answer() {
    let body = r#"{"error":"invalid_grant"}"#;
    let server = serve(vec![answer("400 Bad Request", "", body)]).await;
    let request = HttpRequest::post_form(
        &format!("https://127.0.0.1:{}/token", server.port),
        &[("refresh_token", "a+b&c =é"), ("scope", "x y")],
    )
    .header("accept", "application/json");

    let response = client().send(&request).await.unwrap();

    assert_eq!(response.status, 400);
    let json: serde_json::Value = response.json().unwrap();
    assert_eq!(json["error"], "invalid_grant");
    let sent = &server.requests()[0];
    assert!(sent.starts_with("POST /token HTTP/1.1\r\n"), "{sent}");
    assert!(sent.ends_with("\r\n\r\nrefresh_token=a%2Bb%26c+%3D%C3%A9&scope=x+y"));
    assert!(sent.contains("content-type: application/x-www-form-urlencoded\r\n"));
    for unasked in ["user-agent", "cookie", "referer"] {
        assert!(!sent.contains(unasked), "{sent}");
    }
}

/// A token request that followed one would hand the refresh token to another server.
#[tokio::test]
async fn never_follows_a_redirect_of_a_post_or_one_not_asked_for() {
    let server = serve(vec![redirect_to("/elsewhere"), redirect_to("/elsewhere")]).await;
    let url = format!("https://127.0.0.1:{}/token", server.port);

    let post = HttpRequest::post_form(&url, &[("code", "secret")]).follow_redirects(3);
    assert_eq!(client().send(&post).await.unwrap().status, 302);
    let get = HttpRequest::get(&url);
    assert_eq!(client().send(&get).await.unwrap().status, 302);
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn follows_as_many_redirects_as_asked_without_the_credentials() {
    let server = serve(vec![redirect_to("/logo.svg"), answer("200 OK", "", "logo")]).await;
    let url = format!("https://127.0.0.1:{}/", server.port);
    let request = HttpRequest::get(&url)
        .header("authorization", "Bearer secret")
        .follow_redirects(1);

    let response = client().send(&request).await.unwrap();

    assert_eq!(response.body.as_slice(), b"logo");
    let requests = server.requests();
    assert!(requests[0].contains("Bearer secret"));
    assert!(requests[1].starts_with("GET /logo.svg "));
    assert!(!requests[1].contains("secret"));

    let server = serve(vec![redirect_to("/a"), redirect_to("/b")]).await;
    let request =
        HttpRequest::get(&format!("https://127.0.0.1:{}/", server.port)).follow_redirects(1);
    let endless = client().send(&request).await;
    assert_eq!(endless.err(), Some(HttpError::TooManyRedirects));
}

#[tokio::test]
async fn asks_only_https_urls_without_credentials() {
    let server = serve(vec![redirect_to("http://127.0.0.1/plain")]).await;
    for url in [
        "http://127.0.0.1/".to_owned(),
        "https://user:pass@127.0.0.1/".to_owned(),
        "not a url".to_owned(),
        format!("https://127.0.0.1:{}/", server.port),
    ] {
        let sent = client()
            .send(&HttpRequest::get(&url).follow_redirects(2))
            .await;
        assert_eq!(sent.err(), Some(HttpError::NotAllowed), "{url}");
    }
}

/// A sender's DNS record names the URL of their logo, so it may not lead into the user's own
/// network, however it is written.
#[tokio::test]
async fn keeps_a_strangers_url_away_from_private_addresses() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    for host in [
        "127.0.0.1",
        "0x7f.1",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "localhost",
    ] {
        let request = HttpRequest::get(&format!("https://{host}:{port}/")).public_addresses_only();
        let sent = client().send(&request).await;
        assert_eq!(sent.err(), Some(HttpError::NotAllowed), "{host}");
    }
    let nobody_came = tokio::time::timeout(Duration::ZERO, listener.accept()).await;
    assert!(nobody_came.is_err());
}

#[tokio::test]
async fn stops_reading_an_answer_that_is_too_large() {
    let endless = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n40\r\n".to_owned()
        + &"x".repeat(64)
        + "\r\n0\r\n\r\n";
    let server = serve(vec![
        answer("200 OK", "", &"x".repeat(64)),
        endless,
        answer("200 OK", "", &"x".repeat(63)),
    ])
    .await;
    let request = HttpRequest::get(&format!("https://127.0.0.1:{}/", server.port)).max_bytes(63);
    let client = client();
    let announced = client.send(&request).await;
    assert_eq!(announced.err(), Some(HttpError::TooLarge));
    let unannounced = client.send(&request).await;
    assert_eq!(unannounced.err(), Some(HttpError::TooLarge));
    assert_eq!(client.send(&request).await.unwrap().body.len(), 63);
}

#[tokio::test]
async fn an_answer_cut_short_is_not_an_answer() {
    let cut = "HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{}".to_owned();
    let server = serve(vec![cut]).await;
    let request = HttpRequest::get(&format!("https://127.0.0.1:{}/", server.port));
    let sent = client().send(&request).await;
    assert_eq!(sent.err(), Some(HttpError::Interrupted));
}

#[tokio::test]
async fn tells_a_refused_certificate_from_an_unreachable_server() {
    let tls = TestAuthority::new(1).server("127.0.0.1", TestCertificate::Expired);
    let server = Playback::start(Some(tls), vec![answer("200 OK", "", "")]).await;
    let request = HttpRequest::get(&format!("https://127.0.0.1:{}/", server.port));
    assert_eq!(
        client().send(&request).await.err(),
        Some(HttpError::Connect(ConnectError::Certificate(
            CertificateProblem::Expired
        )))
    );
    assert!(server.requests().is_empty());

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let request = HttpRequest::get(&format!("https://127.0.0.1:{port}/"));
    assert_eq!(
        client().send(&request).await.err(),
        Some(HttpError::Connect(ConnectError::Unreachable))
    );
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_silent_server() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let request = HttpRequest::get(&format!("https://127.0.0.1:{port}/"));
    let sent = client().send(&request).await;
    assert_eq!(sent.err(), Some(HttpError::TimedOut));
}

#[tokio::test]
async fn debug_output_and_errors_hold_no_secret() {
    let server = serve(vec![answer("200 OK", "x-token: secret\r\n", "secret")]).await;
    let request = HttpRequest::post_form(
        &format!("https://127.0.0.1:{}/?token=secret", server.port),
        &[("password", "secret")],
    )
    .header("authorization", "Bearer secret");
    let response = client().send(&request).await.unwrap();
    assert_eq!(response.header("x-token"), Some("secret"));
    let shown = format!("{request:?} {response:?}");
    assert!(!shown.contains("secret"), "{shown}");
}
