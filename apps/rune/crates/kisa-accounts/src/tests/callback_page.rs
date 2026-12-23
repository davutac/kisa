use crate::microsoft::callback_page::{BrowserOutcome, render};

#[test]
fn says_only_that_the_browsers_part_is_over() {
    let page = render(BrowserOutcome::Returned);

    assert!(page.contains("Return to Kisa"));
    assert!(page.contains("You can close this tab and continue in Kisa."));
    assert!(!page.to_lowercase().contains("account added"));
}

#[test]
fn tells_declining_and_failing_apart_and_fills_every_blank() {
    let declined = render(BrowserOutcome::Declined);
    let failed = render(BrowserOutcome::Failed);

    assert!(declined.contains("Sign-in canceled"));
    assert!(failed.contains("Sign-in failed"));
    assert!(!format!("{declined}{failed}").contains("${"));
}
