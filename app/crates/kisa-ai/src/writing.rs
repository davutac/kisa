//! Writing replies and new emails, and cleaning up drafts.

use jiff::ZonedDateTime;
use kisa_contracts::{
    AiCleanupRequest, AiEmailRequest, AiReplyRequest, AiWrittenDraft, MAX_SUBJECT_LENGTH, Reply,
};
use kisa_shared::ai_instructions::{
    DEFAULT_CLEANUP_INSTRUCTIONS, DEFAULT_EMAIL_INSTRUCTIONS, DEFAULT_REPLY_INSTRUCTIONS,
};
use kisa_text::{utf16, whitespace};

use crate::context::load_context;
use crate::generation::{DraftAnswer, ReplyAnswer, choose_model, generate};
use crate::host::AiHost;
use crate::prompts::{
    CLEANUP_SYSTEM, EMAIL_SYSTEM, Instructions, REPLY_SYSTEM, RuntimeContext, cleanup_prompt,
    email_prompt, reply_prompt,
};
use crate::providers::Providers;

pub(crate) async fn write_reply(
    host: &dyn AiHost,
    providers: &Providers,
    request: AiReplyRequest,
) -> Reply<String> {
    let (settings, thread) = tokio::try_join!(host.settings(), load_context(host, &request.key))?;
    let model = choose_model(&settings, request.model)?;
    let instructions = Instructions {
        standing: or_default(
            &settings.reply_user_instructions,
            DEFAULT_REPLY_INSTRUCTIONS,
        ),
        request: request.instructions.as_deref(),
        tone: request.tone,
    };
    let prompt = reply_prompt(
        request.key.account_id.as_str(),
        &thread,
        instructions,
        &runtime_context(),
    );

    let answer: ReplyAnswer = generate(providers, &model, REPLY_SYSTEM, &prompt).await?;
    Ok(whitespace::trim(&answer.body).to_owned())
}

pub(crate) async fn write_email(
    host: &dyn AiHost,
    providers: &Providers,
    request: AiEmailRequest,
) -> Reply<AiWrittenDraft> {
    let settings = host.settings().await?;
    let model = choose_model(&settings, request.model)?;
    let instructions = Instructions {
        standing: DEFAULT_EMAIL_INSTRUCTIONS,
        request: Some(&request.notes),
        tone: request.tone,
    };
    let prompt = email_prompt(&request.subject, instructions, &runtime_context());

    let answer = generate(providers, &model, EMAIL_SYSTEM, &prompt).await?;
    Ok(written(&answer))
}

pub(crate) async fn clean_up_draft(
    host: &dyn AiHost,
    providers: &Providers,
    request: AiCleanupRequest,
) -> Reply<AiWrittenDraft> {
    let settings = host.settings().await?;
    let model = choose_model(&settings, request.model)?;
    let instructions = Instructions {
        standing: or_default(
            &settings.cleanup_user_instructions,
            DEFAULT_CLEANUP_INSTRUCTIONS,
        ),
        request: request.instructions.as_deref(),
        tone: None,
    };
    let prompt = cleanup_prompt(
        &request.body,
        &request.subject,
        instructions,
        &runtime_context(),
    );

    let answer = generate(providers, &model, CLEANUP_SYSTEM, &prompt).await?;
    Ok(written(&answer))
}

fn written(answer: &DraftAnswer) -> AiWrittenDraft {
    AiWrittenDraft {
        body: whitespace::trim(&answer.body).to_owned(),
        subject: single_line(&answer.subject),
    }
}

fn or_default<'a>(instructions: &'a str, default: &'a str) -> &'a str {
    match whitespace::trim(instructions) {
        "" => default,
        instructions => instructions,
    }
}

pub(crate) fn runtime_context() -> RuntimeContext {
    let now = ZonedDateTime::now();

    RuntimeContext {
        current_date: now.date().to_string(),
        device_time_zone: now.time_zone().iana_name().unwrap_or("UTC").to_owned(),
    }
}

/// A subject is a header, so nothing after a line break may stay in it.
fn single_line(subject: &str) -> String {
    let line = whitespace::trim(subject)
        .split('\n')
        .next()
        .unwrap_or_default();
    utf16::prefix(whitespace::trim(line), MAX_SUBJECT_LENGTH).to_owned()
}
