use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use kisa_contracts::Zeroizing;
use kisa_mail::Fut;
use kisa_net::HttpError;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, oneshot};

use crate::microsoft::oauth::{TokenAnswer, TokenEndpoint};

type Answer = Result<(u16, String), HttpError>;

/// Microsoft's token endpoint. It answers what it was told to, in order, and otherwise with
/// `access-1`, `access-2` and so on beside the refresh token `refresh-new`.
#[derive(Default)]
pub struct FakeEndpoint {
    pub requests: Mutex<Vec<HashMap<String, String>>>,
    answers: Mutex<VecDeque<Answer>>,
    held: AsyncMutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

/// A token request that has arrived and is not answered yet.
pub struct HeldRequest {
    arrived: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

impl HeldRequest {
    pub async fn arrived(&mut self) {
        (&mut self.arrived).await.unwrap();
    }

    pub fn release(self) {
        let _ = self.release.send(());
    }
}

impl FakeEndpoint {
    pub fn answer(&self, status: u16, body: Value) {
        self.answer_text(status, &body.to_string());
    }

    pub fn answer_text(&self, status: u16, body: &str) {
        self.push(Ok((status, body.to_owned())));
    }

    pub fn fail(&self, error: HttpError) {
        self.push(Err(error));
    }

    fn push(&self, answer: Answer) {
        self.answers.lock().unwrap().push_back(answer);
    }

    /// Keeps the next request waiting.
    pub async fn hold(&self) -> HeldRequest {
        let (arrive, arrived) = oneshot::channel();
        let (release, released) = oneshot::channel();
        *self.held.lock().await = Some((arrive, released));

        HeldRequest { arrived, release }
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn last(&self) -> HashMap<String, String> {
        self.requests.lock().unwrap().last().unwrap().clone()
    }
}

impl TokenEndpoint for FakeEndpoint {
    fn post<'a>(
        &'a self,
        fields: &'a [(&'a str, &'a str)],
    ) -> Fut<'a, Result<TokenAnswer, HttpError>> {
        Box::pin(async move {
            let fields = fields
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            let count = {
                let mut requests = self.requests.lock().unwrap();
                requests.push(fields);
                requests.len()
            };
            let answer = self.answers.lock().unwrap().pop_front();
            let held = self.held.lock().await.take();

            if let Some((arrive, released)) = held {
                let _ = arrive.send(());
                let _ = released.await;
            }

            let (status, body) = answer.unwrap_or_else(|| {
                let body = json!({
                    "access_token": format!("access-{count}"),
                    "expires_in": 3600,
                    "refresh_token": "refresh-new",
                });
                Ok((200, body.to_string()))
            })?;

            Ok(TokenAnswer {
                status,
                body: Zeroizing::new(body.into_bytes()),
            })
        })
    }
}
