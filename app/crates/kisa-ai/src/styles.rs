//! Learning how the user writes from the mail they sent, and showing it to a model that writes for them.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use kisa_contracts::{
    AccountId, LearnStylesRequest, MAX_STYLE_EMAILS, MAX_STYLE_EXAMPLES,
    MAX_STYLE_INSTRUCTIONS_LENGTH, MAX_STYLE_NAME_LENGTH, Reply, StyleLesson, StyleLessonId,
    WritingStyle, WritingStyleId,
};
use kisa_text::{utf16, whitespace};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::generation::{LearnedAnswer, StylesAnswer, choose_model, generate};
use crate::host::AiHost;
use crate::prompts::{LEARN_SYSTEM, LessonStyle, SampleEmail, learn_prompt};
use crate::providers::Providers;
use crate::sent_mail::{OwnEmail, own_emails};

/// Fewer that fit say little about how someone writes.
const MIN_FITTING: usize = 3;
const MAX_EXAMPLE_CHARACTERS: usize = 700;
/// Of the examples of all styles that a model chooses from.
const MAX_ALL_EXAMPLE_CHARACTERS: usize = 12_000;

const NO_MAIL: &str = "There are not enough sent emails here yet to learn from";
const NONE_FITS: &str = "Too few of your sent emails are like that. Describe it in other words, or choose more accounts";
const NOTHING_LEARNED: &str =
    "Too few of your sent emails fit these styles, so they stay as they are";
const STYLE_GONE: &str = "This writing style no longer exists. Choose another one";

const STOPPED: &str = "Learning was stopped";

/// What is being learned, so that it can be ended.
#[derive(Default)]
pub(crate) struct Lessons(Mutex<Current>);

#[derive(Default)]
struct Current {
    lesson: Option<Lesson>,
    /// The latest that was stopped. That can be heard before the learning itself.
    stopped: Option<StyleLessonId>,
}

struct Lesson {
    account_ids: Vec<AccountId>,
    id: StyleLessonId,
    stop: CancellationToken,
}

impl Lessons {
    /// Ends the one before. The work is given what says that it was stopped, for what cannot be ended
    /// by dropping it.
    pub async fn run<T, W: Future<Output = Reply<T>>>(
        &self,
        id: StyleLessonId,
        account_ids: Vec<AccountId>,
        work: impl FnOnce(CancellationToken) -> W,
    ) -> Reply<T> {
        let stop = CancellationToken::new();
        {
            let mut current = self.lock();
            let is_late = current.stopped.is_some_and(|stopped| id <= stopped)
                || current.lesson.as_ref().is_some_and(|it| id <= it.id);
            if is_late {
                return Err(STOPPED.into());
            }
            let before = current.lesson.replace(Lesson {
                account_ids,
                id,
                stop: stop.clone(),
            });
            if let Some(before) = before {
                before.stop.cancel();
            }
        }
        // Dropping the work ends the tool it runs.
        stop.run_until_cancelled(work(stop.clone()))
            .await
            .unwrap_or_else(|| Err(STOPPED.into()))
    }

    pub fn stop(&self, id: StyleLessonId) {
        let mut current = self.lock();
        current.stopped = current.stopped.max(Some(id));
        if let Some(lesson) = current.lesson.as_ref().filter(|it| it.id == id) {
            lesson.stop.cancel();
        }
    }

    pub fn stop_account(&self, account_id: &AccountId) {
        let current = self.lock();
        if let Some(lesson) = current
            .lesson
            .as_ref()
            .filter(|it| it.account_ids.contains(account_id))
        {
            lesson.stop.cancel();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Current> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How one style sounds, by the user's sent mail. Never printed: it has no `Debug`.
pub struct StyleLearned {
    /// The generic style it was learned for; `None` for the one the user described.
    pub style: Option<WritingStyleId>,
    /// Empty for a generic style, which has one.
    pub name: String,
    pub instructions: String,
    /// Whole emails of the user's, or their beginning, and who sent them.
    pub examples: Vec<(AccountId, String)>,
}

pub(crate) async fn learn_styles(
    host: &dyn AiHost,
    providers: &Providers,
    request: LearnStylesRequest,
) -> Reply<Vec<StyleLearned>> {
    let settings = host.settings().await?;
    let model = choose_model(&settings, request.model)?;
    let generic: Vec<WritingStyle> = match &request.lesson {
        StyleLesson::Described(_) => Vec::new(),
        StyleLesson::Generic => {
            let mut styles = host.writing_styles().await?;
            styles.retain(|style| style.is_generic);
            styles
        }
    };
    let ids = short_ids("s", generic.len().max(1));
    let lesson: Vec<LessonStyle<'_>> = match &request.lesson {
        StyleLesson::Described(description) => vec![LessonStyle {
            id: &ids[0],
            name: "",
            description: whitespace::trim(description),
        }],
        StyleLesson::Generic => generic
            .iter()
            .zip(&ids)
            .map(|(style, id)| LessonStyle {
                id,
                name: &style.name,
                description: &style.instructions,
            })
            .collect(),
    };
    if lesson.is_empty() {
        return Ok(Vec::new());
    }

    let mut accounts = Vec::new();
    for account_id in &request.account_ids {
        // Some have nothing the user wrote in them.
        accounts.push(host.sent_emails(account_id, 3 * MAX_STYLE_EMAILS).await?);
    }
    let emails = own_emails(accounts);
    if emails.len() < MIN_FITTING {
        return Err(NO_MAIL.into());
    }
    let email_ids = short_ids("m", emails.len());
    let sample: Vec<SampleEmail<'_>> = emails
        .iter()
        .zip(&email_ids)
        .map(|(email, id)| SampleEmail {
            id,
            to: &email.to,
            subject: &email.subject,
            text: &email.text,
        })
        .collect();

    let prompt = learn_prompt(&lesson, &sample);
    let answer: StylesAnswer = generate(providers, &model, LEARN_SYSTEM, &prompt).await?;

    let find = |id: &String| email_ids.iter().position(|known| known == id);
    let mut answered = HashSet::new();
    let mut learned = Vec::new();
    for given in &answer.styles {
        let Some(at) = ids.iter().position(|id| *id == given.id) else {
            continue;
        };
        if answered.insert(at)
            && let Some(style) = to_learned(given, generic.get(at), &emails, find)
        {
            learned.push(style);
        }
    }
    if learned.is_empty() {
        return Err(match request.lesson {
            StyleLesson::Described(_) => NONE_FITS.into(),
            StyleLesson::Generic => NOTHING_LEARNED.into(),
        });
    }
    Ok(learned)
}

/// The passages are taken from the mail by their ids, so that a model cannot make one up. `None` if too
/// few emails fit.
fn to_learned(
    given: &LearnedAnswer,
    generic: Option<&WritingStyle>,
    emails: &[OwnEmail],
    find: impl Fn(&String) -> Option<usize>,
) -> Option<StyleLearned> {
    let fitting: HashSet<usize> = given.emails.iter().filter_map(&find).collect();
    let instructions = whitespace::trim(&given.instructions);
    if fitting.len() < MIN_FITTING || instructions.is_empty() {
        return None;
    }
    let mut seen = HashSet::new();
    let examples = given
        .examples
        .iter()
        .filter_map(&find)
        .filter(|at| fitting.contains(at) && seen.insert(*at))
        .take(MAX_STYLE_EXAMPLES)
        .map(|at| (emails[at].account_id.clone(), beginning(&emails[at].text)))
        .collect();
    let name = match whitespace::trim(&given.name).lines().next() {
        _ if generic.is_some() => "",
        None | Some("") => "My style",
        Some(name) => whitespace::trim(utf16::prefix(name, MAX_STYLE_NAME_LENGTH)),
    };
    Some(StyleLearned {
        style: generic.map(|style| style.id.clone()),
        name: name.to_owned(),
        instructions: whitespace::trim(utf16::prefix(instructions, MAX_STYLE_INSTRUCTIONS_LENGTH))
            .to_owned(),
        examples,
    })
}

/// An email that is too long ends with a whole paragraph where it can.
fn beginning(text: &str) -> String {
    let start = utf16::prefix(text, MAX_EXAMPLE_CHARACTERS);
    if start.len() == text.len() {
        return text.to_owned();
    }
    let end = start.rfind("\n\n").filter(|end| *end > start.len() / 2);
    let start = end.map_or(start, |end| &start[..end]);
    format!("{} …", whitespace::trim(start))
}

/// A model is not told the real ids.
fn short_ids(prefix: &str, count: usize) -> Vec<String> {
    (1..=count).map(|at| format!("{prefix}{at}")).collect()
}

/// The styles that a model may write in, as it is shown them.
pub(crate) struct StylesToWriteIn {
    styles: Vec<WritingStyle>,
    ids: Vec<String>,
}

#[derive(Serialize)]
pub(crate) struct ShownStyle<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub instructions: &'a str,
    pub examples: Vec<&'a str>,
}

impl StylesToWriteIn {
    /// The chosen one alone, or else all of them.
    pub async fn load(host: &dyn AiHost, chosen: Option<&WritingStyleId>) -> Reply<Self> {
        let mut styles = host.writing_styles().await?;
        if let Some(chosen) = chosen {
            styles.retain(|style| style.id == *chosen);
            if styles.is_empty() {
                return Err(STYLE_GONE.into());
            }
        }
        let ids = short_ids("s", styles.len());
        Ok(Self { styles, ids })
    }

    /// The styles take turns with their examples, best first, for as long as there is room, so that
    /// none of them has five where another has none.
    pub fn shown(&self) -> Vec<ShownStyle<'_>> {
        let mut shown: Vec<ShownStyle<'_>> = self
            .styles
            .iter()
            .zip(&self.ids)
            .map(|(style, id)| ShownStyle {
                id,
                name: &style.name,
                instructions: &style.instructions,
                examples: Vec::new(),
            })
            .collect();
        let mut left = MAX_ALL_EXAMPLE_CHARACTERS;
        for turn in 0..MAX_STYLE_EXAMPLES {
            for (style, shown) in self.styles.iter().zip(&mut shown) {
                let Some(example) = style.examples.get(turn) else {
                    continue;
                };
                let length = utf16::len(&example.text);
                if length <= left {
                    left -= length;
                    shown.examples.push(&example.text);
                }
            }
        }
        shown
    }

    /// The one that a model says it wrote in. With only one there is no other.
    pub fn used(&self, said: &str) -> Option<WritingStyleId> {
        let at = match self.styles.len() {
            1 => 0,
            _ => self
                .ids
                .iter()
                .position(|id| id == whitespace::trim(said))?,
        };
        self.styles.get(at).map(|style| style.id.clone())
    }
}
