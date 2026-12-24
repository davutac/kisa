//! The page the browser shows when a sign-in redirects back to Kisa. It says only that the
//! browser's part is over: whether the account was added is Kisa's to report, once it has checked
//! the mailbox.

/// How the browser's part went. What the redirect said is not kept, so the page cannot repeat it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserOutcome {
    Returned,
    Declined,
    Failed,
}

/// Fixed text around `${title}` and `${detail}`.
const PAGE: &str = include_str!("callback_page.html");

pub(crate) fn render(outcome: BrowserOutcome) -> String {
    let (title, detail) = match outcome {
        BrowserOutcome::Returned => (
            "Return to Kisa",
            "You can close this tab and continue in Kisa.",
        ),
        BrowserOutcome::Declined => (
            "Sign-in canceled",
            "Nothing was changed. You can close this tab and return to Kisa.",
        ),
        BrowserOutcome::Failed => (
            "Sign-in failed",
            "The sign-in could not be completed. You can close this tab and try again in Kisa.",
        ),
    };

    PAGE.replace("${title}", title).replace("${detail}", detail)
}
