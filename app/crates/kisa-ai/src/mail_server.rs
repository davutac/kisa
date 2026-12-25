//! Carries the calls of Codex and Claude Code to the [`Mailbox`] of one question, over the Model
//! Context Protocol.
//!
//! It listens on this computer only, answers whoever has the token of the question, and ends with
//! it. Its library may log what passes through, so the app keeps that out of its log.

use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hyper::body::Incoming;
use hyper::header::AUTHORIZATION;
use hyper::server::conn::http1;
use hyper::service::{Service, service_fn};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use kisa_contracts::Reply;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::mailbox::Mailbox;

/// What the tools call this server.
pub(crate) const SERVER: &str = "kisa";
pub(crate) const SEARCH: &str = "search_mail";
pub(crate) const READ: &str = "read_conversation";
/// The variable a tool finds the token in. A command line can be seen by every user of the computer.
pub(crate) const TOKEN_VARIABLE: &str = "KISA_MAILBOX_TOKEN";

const NOT_STARTED: &str = "Could not prepare the AI request";

/// Dropping it ends the server and every connection to it. Holds the token, so there is no `Debug`.
pub(crate) struct MailServer {
    pub url: String,
    pub token: String,
    _stop: DropGuard,
}

impl MailServer {
    /// The model reads `reminder` after each piece of mail.
    pub async fn start(mailbox: Arc<Mailbox>, reminder: String) -> Reply<Self> {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|_| NOT_STARTED)?;
        let token = URL_SAFE_NO_PAD.encode(secret);

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| NOT_STARTED)?;
        let address = listener.local_addr().map_err(|_| NOT_STARTED)?;

        let stop = CancellationToken::new();
        let tools = MailTools {
            mailbox,
            reminder: reminder.into(),
        };
        let serving = serve(listener, tools, format!("Bearer {token}"), stop.clone());
        let stopped = stop.clone();
        tokio::spawn(async move { stopped.run_until_cancelled(serving).await });

        Ok(Self {
            url: format!("http://{address}/mcp"),
            token,
            _stop: stop.drop_guard(),
        })
    }
}

/// Dropping the future closes the connections with it.
async fn serve(
    listener: TcpListener,
    tools: MailTools,
    authorization: String,
    stop: CancellationToken,
) {
    // Every call is a request with one answer, so there is no session to keep.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_cancellation_token(stop)
        .enforce_origin_validation();
    let tools = TowerToHyperService::new(StreamableHttpService::new(
        move || Ok(tools.clone()),
        LocalSessionManager::default().into(),
        config,
    ));
    let authorization: Arc<str> = authorization.into();
    let mut connections = JoinSet::new();

    loop {
        let stream = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => stream,
                Err(_) => continue,
            },
            Some(_) = connections.join_next() => continue,
        };
        let (tools, authorization) = (tools.clone(), authorization.clone());
        let answer = service_fn(move |request: Request<Incoming>| {
            let (tools, authorization) = (tools.clone(), authorization.clone());
            async move {
                let is_let_in = request
                    .headers()
                    .get(AUTHORIZATION)
                    .is_some_and(|given| given.as_bytes() == authorization.as_bytes());
                if is_let_in {
                    return tools.call(request).await;
                }
                let mut refusal = Response::new(Default::default());
                *refusal.status_mut() = StatusCode::UNAUTHORIZED;
                Ok::<_, Infallible>(refusal)
            }
        });
        connections.spawn(async move {
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), answer)
                .await;
        });
    }
}

#[derive(Clone)]
struct MailTools {
    mailbox: Arc<Mailbox>,
    /// Follows the mail in every result.
    reminder: Arc<str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    id: String,
}

impl ServerHandler for MailTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    async fn call_tool(
        &self,
        call: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        const WRONG_ARGUMENTS: &str = "The arguments do not fit the tool.";

        let given = call.arguments.unwrap_or_default();
        let told = match &*call.name {
            SEARCH => match arguments(given) {
                Some(search) => self.mailbox.search(&search).await,
                None => Err(WRONG_ARGUMENTS),
            },
            READ => match arguments::<Read>(given) {
                Some(read) => self.mailbox.read(&read.id).await,
                None => Err(WRONG_ARGUMENTS),
            },
            _ => return Err(ErrorData::invalid_params("There is no such tool.", None)),
        };
        // A refusal is for the model to read, so it is no error of the protocol.
        Ok(match told {
            Ok(json) => {
                let blocks = [json, self.reminder.to_string()].map(ContentBlock::text);
                CallToolResult::success(blocks.to_vec())
            }
            Err(refusal) => CallToolResult::error(vec![ContentBlock::text(refusal)]),
        }
        .into())
    }
}

fn arguments<T: DeserializeOwned>(given: Map<String, Value>) -> Option<T> {
    serde_json::from_value(Value::Object(given)).ok()
}

fn tools() -> Vec<Tool> {
    let tool = |name, description, schema: Value| {
        let Value::Object(schema) = schema else {
            unreachable!("the schemas are objects");
        };
        Tool::new(name, description, schema)
            .with_annotations(ToolAnnotations::new().read_only(true))
    };
    let text = |description: &str| json!({ "type": "string", "description": description });

    vec![
        tool(
            SEARCH,
            "Finds conversations in the user's mailbox. Every argument narrows the search; leave out \
             what does not apply. Without any it gives the newest mail.",
            json!({
                "type": "object",
                "properties": {
                    "text": text("One or two words the message must contain"),
                    "from": text("Part of the sender's name or address"),
                    "to": text("Part of a recipient's name or address"),
                    "after": text("The first day, as YYYY-MM-DD"),
                    "before": text("The first day that is too late, as YYYY-MM-DD"),
                },
                "additionalProperties": false,
            }),
        ),
        tool(
            READ,
            "Reads the messages of one conversation, oldest first.",
            json!({
                "type": "object",
                "properties": { "id": text("The id a search gave") },
                "required": ["id"],
                "additionalProperties": false,
            }),
        ),
    ]
}
