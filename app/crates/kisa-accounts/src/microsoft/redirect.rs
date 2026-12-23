//! The browser's half of the sign-in: Microsoft's page, and the listener its redirect comes to.
//!
//! The listener is bound to the loopback interface on a port the operating system picks. It lives
//! only as long as [`await_redirect`]'s future: finishing, failing, timing out and dropping the
//! future all close it, with every connection it accepted.
//!
//! Anything on this computer can connect to it, and any web page can make the browser do so. Only
//! a request that carries this attempt's `state` counts. Everything else is told 404 and cannot
//! end the wait, and a connection that says nothing cannot hold up the one that matters.
//!
//! The redirect names `localhost`, so a browser may try the same port on `::1` first, where
//! another process could be listening. It would get the code and no more: without the PKCE
//! verifier, which never leaves this process, Microsoft gives nothing for it.

use std::collections::VecDeque;
use std::io;
use std::net::Ipv4Addr;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kisa_contracts::ShellPort;
use regex::Regex;
use secrecy::SecretString;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::task::AbortOnDropHandle;
use url::Url;
use zeroize::Zeroizing;

use super::callback_page::{BrowserOutcome, render};
use super::oauth::{MicrosoftSignInError, SIGN_IN_SCOPE, describe_failure};

const AUTHORIZE_URL: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";

/// How long the user has to finish in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// For one connection to send its request, and for the page to be written.
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_HEAD: usize = 16 * 1024;
const MAX_CONNECTIONS: usize = 32;

const PAGE_HEADERS: &str = "cache-control: no-store\r\n\
    content-security-policy: default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\
    content-type: text/html; charset=utf-8\r\n\
    referrer-policy: no-referrer\r\n\
    x-content-type-options: nosniff\r\n\
    connection: close\r\n";
const NOT_FOUND: &str = "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";

/// What the code is exchanged with. The verifier has not left this process.
pub(super) struct Redirect {
    pub(super) code: SecretString,
    pub(super) redirect_uri: String,
    pub(super) verifier: Zeroizing<String>,
}

/// What Microsoft's redirect brought.
type Returned = Result<SecretString, MicrosoftSignInError>;

/// Opens Microsoft's sign-in page and waits for its redirect. `login_hint` is the address the page
/// starts with.
pub(super) async fn await_redirect(
    client_id: &str,
    shell: &dyn ShellPort,
    login_hint: &str,
) -> Result<Redirect, MicrosoftSignInError> {
    timeout(SIGN_IN_TIMEOUT, listen(client_id, shell, login_hint))
        .await
        .unwrap_or(Err(MicrosoftSignInError::Timeout))
}

async fn listen(
    client_id: &str,
    shell: &dyn ShellPort,
    login_hint: &str,
) -> Result<Redirect, MicrosoftSignInError> {
    let state = random_text::<32>()?;
    let verifier = random_text::<48>()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(local)?;
    let port = listener.local_addr().map_err(local)?.port();
    // `localhost` is the one host whose port Microsoft does not compare with the registration.
    let redirect_uri = format!("http://localhost:{port}");
    let page = Url::parse_with_params(
        AUTHORIZE_URL,
        [
            ("client_id", client_id),
            ("code_challenge", &code_challenge(&verifier)),
            ("code_challenge_method", "S256"),
            ("login_hint", login_hint),
            ("redirect_uri", &redirect_uri),
            ("response_type", "code"),
            ("scope", SIGN_IN_SCOPE),
            ("state", &state),
        ],
    )
    .map_err(|_| MicrosoftSignInError::Local)?;

    // Connections are taken from here on: the listener queues them until they are accepted.
    if !shell.open_external(page.as_str()) {
        return Err(MicrosoftSignInError::Local);
    }

    let (returned, browser) = receive(listener, state).await?;
    show_page(browser, &returned).await;

    Ok(Redirect {
        code: returned?,
        redirect_uri,
        verifier,
    })
}

/// Reads connections side by side until one of them is the redirect.
async fn receive(
    listener: TcpListener,
    state: Zeroizing<String>,
) -> Result<(Returned, TcpStream), MicrosoftSignInError> {
    let state = Arc::new(state);
    let (found, mut arrivals) = mpsc::unbounded_channel();
    let mut readers = VecDeque::new();

    loop {
        tokio::select! {
            biased;
            Some(arrival) = arrivals.recv() => return Ok(arrival),
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    readers.retain(|reader: &AbortOnDropHandle<()>| !reader.is_finished());
                    // The browser sends its request at once, so the oldest is the least likely to
                    // be the redirect.
                    if readers.len() == MAX_CONNECTIONS {
                        readers.pop_front();
                    }

                    let reading = read(stream, Arc::clone(&state), found.clone());
                    readers.push_back(AbortOnDropHandle::new(tokio::spawn(reading)));
                }
                Err(error) if is_one_connections(&error) => {}
                Err(error) => return Err(local(error)),
            },
        }
    }
}

/// Reads one request. The redirect goes to `found` with its connection, which still waits for an
/// answer; any other is told that there is nothing here.
async fn read(
    mut stream: TcpStream,
    state: Arc<Zeroizing<String>>,
    found: mpsc::UnboundedSender<(Returned, TcpStream)>,
) {
    let answering = async {
        let returned = read_target(&mut stream)
            .await
            .and_then(|target| read_redirect(&target, &state));

        match returned {
            Some(returned) => Some(returned),
            None => {
                let _ = stream.write_all(NOT_FOUND.as_bytes()).await;
                let _ = stream.shutdown().await;
                None
            }
        }
    };

    if let Ok(Some(returned)) = timeout(CONNECTION_TIMEOUT, answering).await {
        let _ = found.send((returned, stream));
    }
}

/// The path and query of a GET request, once its whole head has arrived: answering earlier would
/// reset the connection under the answer. `None` for anything else.
async fn read_target(stream: &mut TcpStream) -> Option<Zeroizing<String>> {
    const END: &[u8] = b"\r\n\r\n";

    // It holds the code, so it is wiped, and never grows, which would leave a copy behind.
    let mut head = Zeroizing::new(vec![0; MAX_REQUEST_HEAD]);
    let mut length = 0;

    loop {
        let count = stream.read(&mut head[length..]).await.ok()?;
        // Closed, or the head is full.
        if count == 0 {
            return None;
        }

        let unchecked = length.saturating_sub(END.len() - 1);
        length += count;
        if head[unchecked..length]
            .windows(END.len())
            .any(|bytes| bytes == END)
        {
            break;
        }
    }

    let line = head[..length].split(|byte| *byte == b'\r').next()?;
    let mut words = std::str::from_utf8(line).ok()?.split(' ');

    match (words.next(), words.next(), words.next(), words.next()) {
        (Some("GET"), Some(target), Some(version), None) if version.starts_with("HTTP/1.") => {
            Some(Zeroizing::new(target.to_owned()))
        }
        _ => None,
    }
}

/// `None` unless the request is this attempt's redirect.
fn read_redirect(target: &str, state: &str) -> Option<Returned> {
    let url = Url::parse("http://localhost").ok()?.join(target).ok()?;
    let parameter = |name: &str| {
        url.query_pairs()
            .find(|(given, _)| given == name)
            .map(|(_, value)| value)
            .unwrap_or_default()
    };

    // Digests, so that how long a wrong guess takes to refuse says nothing about the state.
    let is_ours = url.path() == "/"
        && Sha256::digest(parameter("state").as_bytes()) == Sha256::digest(state.as_bytes());
    if !is_ours {
        return None;
    }

    let code = parameter("code");
    if !code.is_empty() {
        return Some(Ok(SecretString::from(code.into_owned())));
    }

    let error = parameter("error");
    let error = if error.is_empty() {
        "invalid_request"
    } else {
        &*error
    };
    tracing::warn!(
        "Microsoft sign-in came back refused: {}",
        describe_failure(
            error,
            entra_code(&parameter("error_description")).as_slice()
        )
    );

    Some(Err(if error == "access_denied" {
        MicrosoftSignInError::Cancelled
    } else {
        MicrosoftSignInError::Refused
    }))
}

/// The number of an `AADSTS…` code, all that is read of Microsoft's description.
fn entra_code(description: &str) -> Option<f64> {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?-u:\b)AADSTS([0-9]{1,9})(?-u:\b)").expect("a fixed pattern compiles")
    });

    CODE.captures(description)?.get(1)?.as_str().parse().ok()
}

/// Tells the browser its part is over. How that goes changes nothing about the sign-in.
async fn show_page(mut browser: TcpStream, returned: &Returned) {
    let (status, outcome) = match returned {
        Ok(_) => ("200 OK", BrowserOutcome::Returned),
        Err(MicrosoftSignInError::Cancelled) => ("400 Bad Request", BrowserOutcome::Declined),
        Err(_) => ("400 Bad Request", BrowserOutcome::Failed),
    };
    let page = render(outcome);
    let answer = format!(
        "HTTP/1.1 {status}\r\n{PAGE_HEADERS}content-length: {}\r\n\r\n{page}",
        page.len()
    );

    let _ = timeout(CONNECTION_TIMEOUT, async {
        browser.write_all(answer.as_bytes()).await?;
        browser.shutdown().await
    })
    .await;
}

fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn random_text<const BYTES: usize>() -> Result<Zeroizing<String>, MicrosoftSignInError> {
    let mut bytes = Zeroizing::new([0; BYTES]);
    getrandom::fill(&mut *bytes).map_err(|_| MicrosoftSignInError::Local)?;

    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(*bytes)))
}

/// Whether accepting failed for the connection's own sake, which leaves the listener working.
fn is_one_connections(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::Interrupted
    )
}

fn local(error: io::Error) -> MicrosoftSignInError {
    tracing::warn!(kind = ?error.kind(), "the Microsoft sign-in's listener failed");
    MicrosoftSignInError::Local
}
