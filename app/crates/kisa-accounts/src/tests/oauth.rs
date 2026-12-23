//! The browser sign-in, and whatever else comes to its listener.

use std::net::Ipv6Addr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kisa_net::test_support::{TestAuthority, TestCertificate};
use kisa_net::{HttpError, HttpsClient};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use super::browser::{SignInPage, read_answer};
use super::shell::FakeShell;
use super::token_endpoint::FakeEndpoint;
use super::world::{CLIENT_ID, NOW, client_id};
use crate::microsoft::oauth::{
    HttpsTokenEndpoint, MicrosoftSignInError, MicrosoftTokens, TokenEndpoint, describe_failure,
    read_signed_in_address,
};
use crate::microsoft::{MicrosoftClientId, MicrosoftOauth};

type Outcome = Result<MicrosoftTokens, MicrosoftSignInError>;

struct Attempt {
    shell: Arc<FakeShell>,
    endpoint: Arc<FakeEndpoint>,
    running: JoinHandle<Outcome>,
    page: SignInPage,
}

fn oauth(endpoint: Arc<dyn TokenEndpoint>) -> MicrosoftOauth {
    MicrosoftOauth::with_endpoint(client_id(), endpoint, Arc::new(|| NOW))
}

/// Starts a sign-in and waits until the browser is asked to open its page.
async fn start() -> Attempt {
    let shell = Arc::new(FakeShell::new());
    let endpoint = Arc::new(FakeEndpoint::default());
    let running = {
        let shell = Arc::clone(&shell);
        let oauth = oauth(endpoint.clone());
        tokio::spawn(async move { oauth.sign_in(&*shell, "Person@Outlook.com").await })
    };
    let page = SignInPage::read(&shell.next_page().await);

    Attempt {
        shell,
        endpoint,
        running,
        page,
    }
}

#[tokio::test]
async fn asks_for_mail_access_with_pkce_and_exchanges_the_code() {
    let attempt = start().await;
    let page = &attempt.page;

    assert!(
        page.url
            .as_str()
            .starts_with("https://login.microsoftonline.com/common/oauth2/v2.0/authorize?")
    );
    assert_eq!(page.query["client_id"], CLIENT_ID);
    assert_eq!(page.query["login_hint"], "Person@Outlook.com");
    assert_eq!(page.query["response_type"], "code");
    assert_eq!(page.query["code_challenge_method"], "S256");
    // The least that reads and sends mail, and says who signed in.
    let scope = "https://outlook.office.com/IMAP.AccessAsUser.All \
                 https://outlook.office.com/SMTP.Send offline_access openid email";
    assert_eq!(page.query["scope"], scope);
    assert_eq!(
        page.query["redirect_uri"],
        format!("http://localhost:{}", page.port)
    );

    let answer = page.redirect("code=the-code").await;
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"));
    for header in [
        "cache-control: no-store",
        "content-security-policy: default-src 'none';",
        "referrer-policy: no-referrer",
        "x-content-type-options: nosniff",
    ] {
        assert!(answer.contains(header), "{header}");
    }
    assert!(answer.contains("Return to Kisa"));
    assert!(!answer.contains("the-code"));

    let tokens = attempt.running.await.unwrap().unwrap();
    assert_eq!(tokens.access_token.expose_secret(), "access-1");
    assert_eq!(tokens.expires_at, NOW + 3_600_000 - 60_000);

    let request = attempt.endpoint.last();
    assert_eq!(request["code"], "the-code");
    assert_eq!(request["grant_type"], "authorization_code");
    assert_eq!(request["client_id"], CLIENT_ID);
    assert_eq!(request["scope"], scope);
    assert_eq!(request["redirect_uri"], page.query["redirect_uri"]);
    // Only this process knows what the challenge was made from.
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&request["code_verifier"]));
    assert_eq!(page.query["code_challenge"], challenge);
    assert!(!page.url.as_str().contains(&request["code_verifier"]));
}

#[tokio::test]
async fn two_sign_ins_share_no_state_verifier_or_port() {
    let (first, second) = (start().await, start().await);

    for name in ["state", "code_challenge", "redirect_uri"] {
        assert_ne!(first.page.query[name], second.page.query[name], "{name}");
    }

    // One attempt's redirect is nothing to the other.
    let crossed = format!("/?code=crossed&state={}", first.page.state());
    assert!(second.page.get(&crossed).await.starts_with("HTTP/1.1 404"));
    second.page.redirect("code=own").await;
    assert!(second.running.await.unwrap().is_ok());
    assert_eq!(second.endpoint.last()["code"], "own");
    assert!(first.page.is_listening().await);
    first.running.abort();
}

#[tokio::test]
async fn other_requests_are_told_404_and_do_not_end_the_wait() {
    let attempt = start().await;
    let page = &attempt.page;
    let state = page.state();

    let strays = [
        "GET /favicon.ico HTTP/1.1\r\n\r\n".to_owned(),
        "GET /?code=stolen&state=guess HTTP/1.1\r\n\r\n".to_owned(),
        "GET /?code=stolen HTTP/1.1\r\n\r\n".to_owned(),
        "GET /?error=access_denied HTTP/1.1\r\n\r\n".to_owned(),
        // The first `state` counts, so a right one cannot be added to a wrong one.
        format!("GET /?state=guess&code=stolen&state={state} HTTP/1.1\r\n\r\n"),
        format!("GET /other?code=stolen&state={state} HTTP/1.1\r\n\r\n"),
        format!("POST /?code=stolen&state={state} HTTP/1.1\r\ncontent-length: 0\r\n\r\n"),
        format!("GET /?code=stolen&state={state}\r\n\r\n"),
        format!("GET /?code=stolen&state={state} HTTP/1.1 more\r\n\r\n"),
        "not http at all\r\n\r\n".to_owned(),
        "\r\n\r\n".to_owned(),
    ];
    for stray in strays {
        let answer = page.send(&stray).await;
        assert_eq!(
            answer, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            "{stray:?}"
        );
    }
    assert_eq!(attempt.endpoint.count(), 0);

    page.redirect("code=real").await;
    attempt.running.await.unwrap().unwrap();
    assert_eq!(attempt.endpoint.last()["code"], "real");
}

#[tokio::test]
async fn an_endless_request_is_cut_off() {
    let attempt = start().await;
    let mut stream = attempt.page.connect().await.unwrap();
    let endless = vec![b'a'; 64 * 1024];

    // Either end of this can fail once the other has hung up.
    let _ = stream.write_all(b"GET /").await;
    let _ = stream.write_all(&endless).await;
    read_answer(&mut stream).await;

    attempt.page.redirect("code=real").await;
    assert!(attempt.running.await.unwrap().is_ok());
}

#[tokio::test]
async fn silent_connections_cannot_hold_up_the_redirect() {
    let attempt = start().await;
    let mut silent = Vec::new();
    for _ in 0..100 {
        silent.push(attempt.page.connect().await.unwrap());
    }

    attempt.page.redirect("code=real").await;

    assert!(attempt.running.await.unwrap().is_ok());
    // They are closed with the listener, not left behind.
    for stream in &mut silent {
        read_answer(stream).await;
    }
}

#[tokio::test]
async fn a_redirect_that_arrives_in_pieces_counts() {
    let attempt = start().await;
    let mut stream = attempt.page.connect().await.unwrap();
    stream.set_nodelay(true).unwrap();
    let request = format!(
        "GET /?code=real&state={} HTTP/1.1\r\nhost: localhost\r\n\r\n",
        attempt.page.state()
    );

    for piece in request.as_bytes().chunks(7) {
        stream.write_all(piece).await.unwrap();
        tokio::task::yield_now().await;
    }

    assert!(read_answer(&mut stream).await.contains("Return to Kisa"));
    assert!(attempt.running.await.unwrap().is_ok());
}

#[tokio::test]
async fn listens_on_the_ipv4_loopback_address_only() {
    let attempt = start().await;

    assert!(attempt.page.is_listening().await);
    assert!(
        TcpStream::connect((Ipv6Addr::LOCALHOST, attempt.page.port))
            .await
            .is_err()
    );
    attempt.running.abort();
}

#[tokio::test]
async fn stops_listening_once_the_redirect_has_arrived() {
    let attempt = start().await;
    // The code is being exchanged, which can take a while.
    let mut exchange = attempt.endpoint.hold().await;

    attempt.page.redirect("code=first").await;
    exchange.arrived().await;
    assert!(!attempt.page.is_listening().await);

    exchange.release();
    assert!(attempt.running.await.unwrap().is_ok());
    assert_eq!(attempt.endpoint.count(), 1);
}

#[tokio::test]
async fn an_error_in_the_redirect_ends_the_sign_in_without_a_token_request() {
    for (outcome, error, title) in [
        (
            "error=access_denied&error_description=%3Cscript%3E",
            MicrosoftSignInError::Cancelled,
            "Sign-in canceled",
        ),
        (
            "error=server_error",
            MicrosoftSignInError::Refused,
            "Sign-in failed",
        ),
        ("code=", MicrosoftSignInError::Refused, "Sign-in failed"),
    ] {
        let attempt = start().await;
        let answer = attempt.page.redirect(outcome).await;

        assert!(answer.starts_with("HTTP/1.1 400 "), "{outcome}");
        assert!(answer.contains(title), "{outcome}");
        assert!(!answer.contains("script"), "{outcome}");
        assert_eq!(attempt.running.await.unwrap().unwrap_err(), error);
        assert_eq!(attempt.endpoint.count(), 0);
        assert!(!attempt.page.is_listening().await);
    }
}

#[tokio::test]
async fn cancelling_closes_the_listener() {
    let attempt = start().await;
    let mut waiting = attempt.page.connect().await.unwrap();

    attempt.running.abort();
    assert!(attempt.running.await.unwrap_err().is_cancelled());

    assert!(!attempt.page.is_listening().await);
    // So is a connection that had not said anything yet.
    assert_eq!(read_answer(&mut waiting).await, "");
}

#[tokio::test(start_paused = true)]
async fn gives_up_after_ten_minutes_and_closes_the_listener() {
    let started = tokio::time::Instant::now();
    let attempt = start().await;

    assert_eq!(
        attempt.running.await.unwrap().unwrap_err(),
        MicrosoftSignInError::Timeout
    );
    assert_eq!(started.elapsed().as_secs(), 600);
    assert!(!attempt.page.is_listening().await);
}

#[tokio::test]
async fn reports_a_browser_that_cannot_be_opened() {
    let shell = FakeShell::new();
    shell.refuses_browser.store(true, Ordering::SeqCst);

    let outcome = oauth(Arc::new(FakeEndpoint::default()))
        .sign_in(&shell, "person@outlook.com")
        .await;

    assert_eq!(outcome.unwrap_err(), MicrosoftSignInError::Local);
}

async fn renew(prepare: impl FnOnce(&FakeEndpoint)) -> (Outcome, Arc<FakeEndpoint>) {
    let endpoint = Arc::new(FakeEndpoint::default());
    prepare(&endpoint);
    let outcome = oauth(endpoint.clone())
        .renew(&SecretString::from("refresh-old"))
        .await;

    (outcome, endpoint)
}

#[tokio::test]
async fn renews_with_the_mail_permissions_named_again() {
    let (outcome, endpoint) = renew(|_| {}).await;
    let mut request: Vec<_> = endpoint.last().into_iter().collect();
    request.sort();

    // Without the scope a personal account's renewed token reads mail but is refused for sending.
    let expected = [
        ("client_id", CLIENT_ID),
        ("grant_type", "refresh_token"),
        ("refresh_token", "refresh-old"),
        (
            "scope",
            "https://outlook.office.com/IMAP.AccessAsUser.All \
             https://outlook.office.com/SMTP.Send offline_access",
        ),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()));
    assert_eq!(request, expected);

    let tokens = outcome.unwrap();
    assert_eq!(tokens.access_token.expose_secret(), "access-1");
    assert_eq!(tokens.refresh_token.unwrap().expose_secret(), "refresh-new");
}

#[tokio::test]
async fn only_microsoft_saying_no_is_a_refusal() {
    use MicrosoftSignInError::{Refused, Unavailable};

    let answers: [(u16, &str, MicrosoftSignInError); 11] = [
        (400, r#"{"error":"invalid_grant"}"#, Refused),
        (401, r#"{"error":"invalid_client"}"#, Refused),
        (400, r#"{"error":"temporarily_unavailable"}"#, Unavailable),
        (400, r#"{"error":"server_error"}"#, Unavailable),
        (500, r#"{"error":"invalid_grant"}"#, Unavailable),
        (429, r#"{"error":"slow_down"}"#, Unavailable),
        (502, "<html>gateway</html>", Unavailable),
        // A captive portal, or a proxy that wants a sign-in of its own.
        (200, "<html>welcome</html>", Unavailable),
        (403, "<html>proxy</html>", Unavailable),
        (200, r#"{"token_type":"Bearer"}"#, Unavailable),
        (200, r#"{"access_token":""}"#, Unavailable),
    ];
    for (status, body, expected) in answers {
        let (outcome, _) = renew(|endpoint| endpoint.answer_text(status, body)).await;
        assert_eq!(outcome.unwrap_err(), expected, "{status} {body}");
    }

    for error in [
        HttpError::NotAllowed,
        HttpError::TimedOut,
        HttpError::TooLarge,
        HttpError::TooManyRedirects,
        HttpError::Interrupted,
    ] {
        let (outcome, _) = renew(|endpoint| endpoint.fail(error)).await;
        assert_eq!(outcome.unwrap_err(), Unavailable, "{error}");
    }
}

#[tokio::test]
async fn keeps_a_token_no_longer_than_a_day_and_no_shorter_than_its_margin() {
    for (lifetime, seconds) in [
        (json!(null), 3600),
        (json!(7200), 7200),
        (json!(-5), 60),
        (json!(1e300), 86_400),
    ] {
        let body = json!({ "access_token": "access", "expires_in": lifetime });
        let (outcome, _) = renew(|endpoint| endpoint.answer(200, body)).await;

        assert_eq!(
            outcome.unwrap().expires_at,
            NOW + seconds * 1000 - 60_000,
            "{lifetime}"
        );
    }
}

#[tokio::test]
async fn neither_tokens_nor_a_failure_print_a_secret() {
    let (tokens, _) = renew(|endpoint| {
        endpoint.answer(
            200,
            json!({
                "access_token": "secret-access",
                "refresh_token": "secret-refresh",
                "id_token": id_token(&json!({ "email": "secret@outlook.com" })),
            }),
        );
    })
    .await;
    let (failure, _) = renew(|endpoint| {
        endpoint.answer(
            400,
            json!({ "error": "invalid_grant", "error_description": "secret-refresh" }),
        );
    })
    .await;

    let printed = format!("{:?} {:?}", tokens.unwrap(), failure.unwrap_err());
    assert!(!printed.contains("secret"), "{printed}");
}

#[test]
fn a_log_line_holds_only_names_and_numbers() {
    assert_eq!(
        describe_failure("invalid_grant", &[70008.0, 1.0, 2.0, 3.0, 4.0]),
        "invalid_grant AADSTS70008 AADSTS1 AADSTS2 AADSTS3"
    );
    // An error can be anything when a stray request made it up.
    for error in ["", "person@outlook.com", "refresh token", "a\nb"] {
        assert_eq!(describe_failure(error, &[]), "unrecognized error");
    }
}

/// The real endpoint over TLS on this computer: what it sends, and that an answer comes back.
#[tokio::test]
async fn posts_a_form_over_tls() {
    let authority = TestAuthority::new(9);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = authority.server("127.0.0.1", TestCertificate::Valid);
    let serving = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = server.accept(stream).await.unwrap();
        let mut request = Vec::new();
        let mut piece = [0; 1024];
        while !request.ends_with(b"refresh_token=a%26b") {
            let count = stream.read(&mut piece).await.unwrap();
            assert_ne!(count, 0, "the request ended early");
            request.extend_from_slice(&piece[..count]);
        }
        let answer = "HTTP/1.1 400 Bad Request\r\ncontent-length: 2\r\n\r\n{}";
        stream.write_all(answer.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();

        String::from_utf8(request).unwrap()
    });

    let answer = HttpsTokenEndpoint {
        client: HttpsClient::new(&authority.client()).unwrap(),
        url: format!("https://127.0.0.1:{port}/token"),
    }
    .post(&[("grant_type", "refresh_token"), ("refresh_token", "a&b")])
    .await
    .unwrap();

    assert_eq!((answer.status, answer.body.as_slice()), (400, &b"{}"[..]));
    let request = serving.await.unwrap().to_lowercase();
    assert!(request.starts_with("post /token http/1.1\r\n"), "{request}");
    assert!(request.contains("accept: application/json\r\n"));
    assert!(request.contains("content-type: application/x-www-form-urlencoded"));
}

fn id_token(claims: &Value) -> String {
    format!(
        "header.{}.signature",
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

#[test]
fn reads_the_address_from_an_id_tokens_claims() {
    let read = |claims: Value| read_signed_in_address(&id_token(&claims));

    assert_eq!(
        read(json!({ "email": " a@outlook.com " })).unwrap(),
        "a@outlook.com"
    );
    assert_eq!(
        read(json!({ "preferred_username": "b@contoso.example" })).unwrap(),
        "b@contoso.example"
    );
    assert_eq!(read(json!({ "email": "not an address" })), None);
    assert_eq!(
        read(json!({ "email": format!("{}@x", "a".repeat(400)) })),
        None
    );
    assert_eq!(read_signed_in_address("not-a-jwt"), None);
    assert_eq!(read_signed_in_address("a.!!!.c"), None);
}

#[test]
fn a_client_id_is_a_guid() {
    assert!(MicrosoftClientId::parse(Some(&format!(" {CLIENT_ID} "))).is_some());
    for wrong in [
        "",
        "client",
        "11111111-2222-3333-4444-55555555555g",
        "11111111-2222-3333-4444-555555555555&x=1",
    ] {
        assert_eq!(MicrosoftClientId::parse(Some(wrong)), None, "{wrong}");
    }
    assert_eq!(MicrosoftClientId::parse(None), None);
}

#[tokio::test]
async fn never_opens_more_than_one_page() {
    let attempt = start().await;
    attempt.page.redirect("code=real").await;
    attempt.running.await.unwrap().unwrap();

    assert_eq!(attempt.shell.pages_waiting(), 0);
}
