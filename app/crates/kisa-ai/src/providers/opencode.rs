//! OpenCode: its service generates text without a session, tools or a folder to work in.

use std::time::Duration;

use kisa_contracts::{AiProvider, Reply, UserError};
use kisa_net::{HttpError, HttpRequest, HttpResponse};
use serde::Deserialize;
use serde_json::json;
use tokio::time::sleep;

use super::opencode_service::Service;
use super::{GENERATION_TIMEOUT, Providers};
use crate::generation::{Answer, Prompt, parse_answer};

const NOT_GENERATED: &str = "OpenCode could not answer";
const CATALOG_WAIT: Duration = Duration::from_millis(500);
const MAX_CATALOG_WAITS: usize = 20;

impl Providers {
    pub(crate) async fn generate_with_opencode<A: Answer>(&self, prompt: &Prompt<'_>) -> Reply<A> {
        let (provider_id, model_id) = prompt
            .model
            .split_once('/')
            .filter(|(provider, model)| !provider.is_empty() && !model.is_empty())
            .ok_or("OpenCode models must use the provider/model format")?;

        let service = self.connect_opencode().await?;

        let mut model = json!({ "id": model_id, "providerID": provider_id });
        if let Some(variant) = prompt.reasoning {
            model["variant"] = variant.into();
        }
        // The service takes one text, so the schema and Kisa's instructions go in front of it.
        let text = format!(
            "<system_instructions>\n{}\nReturn only JSON matching this schema:\n{}\n</system_instructions>\n\n{}",
            prompt.system,
            A::SCHEMA,
            prompt.user
        );
        let url = service.url("api/experimental/generate/text");
        let request =
            HttpRequest::post_json(url.as_str(), &json!({ "prompt": text, "model": model }))
                .map_err(|_| NOT_GENERATED)?
                .timeout(GENERATION_TIMEOUT);

        let request = service.authorize(request);

        // OpenCode cannot hold a model to the schema, and now and then one writes broken JSON, such
        // as a quotation mark that is not escaped. Asked again, it rarely does so twice.
        let text = generate_text(&service, &request).await?;
        if let Ok(answer) = parse_answer(AiProvider::Opencode, first_json_object(&text)) {
            return Ok(answer);
        }
        let text = generate_text(&service, &request).await?;
        parse_answer(AiProvider::Opencode, first_json_object(&text))
    }
}

async fn generate_text(service: &Service, request: &HttpRequest) -> Reply<String> {
    let mut waits = 0;
    let answer = loop {
        let answer = service
            .client
            .send(request)
            .await
            .map_err(|error| match error {
                HttpError::TimedOut => "OpenCode AI request timed out",
                _ => NOT_GENERATED,
            })?;
        if !is_unknown_model(&answer) {
            break answer;
        }
        // The service reads its models only once it is asked for one, and until then it knows
        // none.
        if waits == MAX_CATALOG_WAITS {
            return Err("OpenCode does not know this model. Choose another in AI settings".into());
        }
        waits += 1;
        sleep(CATALOG_WAIT).await;
    };

    if answer.status != 200 {
        return Err(answer
            .json::<ProviderRequestError>()
            .filter(|error| error.tag == "ProviderRequestError")
            .map_or_else(|| NOT_GENERATED.into(), |error| error.describe()));
    }

    let generated: Generated = answer
        .json()
        .ok_or("OpenCode returned an invalid response")?;
    let text = kisa_text::whitespace::trim(&generated.data.text);
    if text.is_empty() {
        return Err("OpenCode returned no answer".into());
    }

    Ok(text.to_owned())
}

fn is_unknown_model(answer: &HttpResponse) -> bool {
    #[derive(Deserialize)]
    struct Refusal {
        #[serde(rename = "_tag")]
        tag: String,
    }

    answer.status != 200
        && answer
            .json::<Refusal>()
            .is_some_and(|refusal| refusal.tag == "ModelNotFoundError")
}

#[derive(Deserialize)]
struct Generated {
    data: GeneratedText,
}

#[derive(Deserialize)]
struct GeneratedText {
    text: String,
}

/// Why the provider behind OpenCode refused. Its own message is left out: it may carry links or
/// account details, and the reason already says what to do.
#[derive(Deserialize)]
struct ProviderRequestError {
    #[serde(rename = "_tag")]
    tag: String,
    #[serde(rename = "providerID")]
    provider_id: String,
    reason: String,
    #[serde(rename = "retryAfterMs")]
    retry_after_ms: Option<f64>,
}

impl ProviderRequestError {
    fn describe(&self) -> UserError {
        let source = format!("OpenCode ({})", self.provider_id);

        UserError::new(match self.reason.as_str() {
            "authentication" => {
                format!("{source} sign-in expired or was refused. Sign in again in OpenCode")
            }
            "rate_limit" => match self.retry_after_ms {
                Some(delay) => format!(
                    "{source} usage limit reached. Try again in about {}",
                    describe_delay(delay)
                ),
                None => format!("{source} usage limit reached. Try again later"),
            },
            "content_filter" => format!("{source} refused this text"),
            "invalid_request" => {
                format!("{source} rejected the request. Check the model in AI settings")
            }
            "overloaded" => format!("{source} is overloaded. Try again shortly"),
            _ => format!("{source} could not answer"),
        })
    }
}

fn describe_delay(milliseconds: f64) -> String {
    let minutes = (milliseconds / 60_000.0).ceil();
    let hours = (minutes / 60.0).round();

    if minutes <= 1.0 {
        "a minute".into()
    } else if minutes < 60.0 {
        format!("{minutes} minutes")
    } else if hours <= 1.0 {
        "an hour".into()
    } else {
        format!("{hours} hours")
    }
}

/// The first `{...}` in a text, since a model may talk around its answer.
fn first_json_object(text: &str) -> &str {
    let Some(start) = text.find('{') else {
        return text;
    };
    let mut depth = 0_usize;
    let mut in_string = false;
    let mut is_escaped = false;

    for (index, byte) in text.bytes().enumerate().skip(start) {
        if in_string {
            match byte {
                _ if is_escaped => is_escaped = false,
                b'\\' => is_escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[start..=index];
                }
            }
            _ => {}
        }
    }

    &text[start..]
}
