//! What a browser, or anything else on this computer, does with the sign-in page.

use std::collections::HashMap;
use std::net::Ipv4Addr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use url::Url;

/// Microsoft's page as Kisa asked for it.
pub struct SignInPage {
    pub url: Url,
    pub query: HashMap<String, String>,
    pub port: u16,
}

impl SignInPage {
    pub fn read(page: &str) -> Self {
        let url = Url::parse(page).unwrap();
        let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
        let port = Url::parse(&query["redirect_uri"]).unwrap().port().unwrap();

        Self { url, query, port }
    }

    pub fn state(&self) -> &str {
        &self.query["state"]
    }

    pub async fn connect(&self) -> std::io::Result<TcpStream> {
        TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await
    }

    /// Whether anything still listens where the redirect would go.
    pub async fn is_listening(&self) -> bool {
        self.connect().await.is_ok()
    }

    /// Microsoft's redirect, with this in place of a code.
    pub async fn redirect(&self, outcome: &str) -> String {
        self.get(&format!("/?{outcome}&state={}", self.state()))
            .await
    }

    pub async fn get(&self, target: &str) -> String {
        self.send(&format!("GET {target} HTTP/1.1\r\nhost: localhost\r\n\r\n"))
            .await
    }

    /// The whole answer to a request written as it is.
    pub async fn send(&self, request: &str) -> String {
        let mut stream = self.connect().await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();

        read_answer(&mut stream).await
    }
}

pub async fn read_answer(stream: &mut TcpStream) -> String {
    let mut answer = String::new();
    // A connection closed with bytes unread is reset, which says as much as an end.
    let _ = stream.read_to_string(&mut answer).await;

    answer
}
