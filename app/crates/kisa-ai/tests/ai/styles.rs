//! Learning how the user writes shows a model their own words, and keeps nothing a model made up.

use std::sync::Arc;

use kisa_ai::{AiService, StyleLearned};
use kisa_contracts::{
    AiProvider, LearnStylesRequest, MAX_STYLE_DESCRIPTION_LENGTH, Reply, StyleLesson,
    StyleLessonId, fallback,
};

use crate::support::host::FakeHost;
use crate::support::toolbox::{CODEX_WRITES, NEVER_ENDS, Toolbox};
use crate::support::{ACCOUNT, account, model, service, style};

fn learn(lesson: StyleLesson) -> LearnStylesRequest {
    LearnStylesRequest {
        id: StyleLessonId(1),
        account_ids: vec![account(ACCOUNT)],
        lesson,
        model: Some(model(AiProvider::Codex, "m", None)),
    }
}

/// Learns, and keeps what it learned here.
async fn learned(service: &AiService, request: LearnStylesRequest) -> Reply<Vec<StyleLearned>> {
    service
        .learn_styles(request, async |learned, _| Ok(learned))
        .await
}

/// Four emails, each a reply to one of someone else's.
fn host() -> Arc<FakeHost> {
    let mut host = FakeHost::new();
    let inner = Arc::get_mut(&mut host).expect("not shared yet");
    inner.styles = vec![
        style("friendly", true),
        style("mine", false),
        style("direct", true),
    ];
    inner.sent = (1..=4)
        .map(|at| {
            format!(
                "Hi Eve,\n\nnumber {at} works for me, see you there.\n\nBest,\nMe\n\n\
                 On Mon, Jan 5, 2026 at 9:14 AM Eve <eve@example.com> wrote:\n> THEIR WORDS"
            )
        })
        .collect();
    host
}

#[tokio::test]
async fn a_style_is_learned_from_the_users_own_words() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    // The second has too few emails, the third is no style that was asked about.
    toolbox.answer(
        r#"{"styles":[
            {"id":"s1","emails":["m1","m2","m4"],"name":"Other","instructions":" Be warm. ","examples":["m4","m9","m3","m4"]},
            {"id":"s2","emails":["m3","m3","m3","m8"],"name":"","instructions":"Be short.","examples":["m3"]},
            {"id":"s3","emails":["m1","m2","m3"],"name":"","instructions":"Invented.","examples":[]}
        ]}"#,
    );
    let service = service(&toolbox, &host());

    let learned = learned(&service, learn(StyleLesson::Generic)).await;
    service.stop().await;

    let learned = learned.unwrap_or_else(|error| panic!("it learns: {}", error.message()));
    assert_eq!(learned.len(), 1);
    assert_eq!(
        learned[0].style.as_ref().expect("a style").as_str(),
        "friendly"
    );
    assert_eq!(learned[0].instructions, "Be warm.");
    // Of the ids it gave, one is of an email that does not fit and one of none.
    let example = "Hi Eve,\n\nnumber 4 works for me, see you there.\n\nBest,\nMe";
    assert_eq!(
        learned[0].examples,
        [(account(ACCOUNT), example.to_owned())]
    );

    let sent = toolbox.read("codex.stdin").expect("it ran");
    assert!(sent.contains("number 1 works for me"));
    assert!(!sent.contains("THEIR WORDS"));
    assert!(!sent.contains("Sounds mine"), "the user changed that one");
}

#[tokio::test]
async fn nothing_is_read_for_a_request_outside_its_limits_or_without_enough_mail() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    let service = service(&toolbox, &FakeHost::new());
    let refusal = |reply: Reply<Vec<_>>| reply.err().expect("it is refused");

    let long = "x".repeat(MAX_STYLE_DESCRIPTION_LENGTH + 1);
    for description in [" ".to_owned(), long] {
        let reply = learned(&service, learn(StyleLesson::Described(description)));
        assert_eq!(refusal(reply.await), fallback::LEARN_STYLES.into());
    }
    let nobody = LearnStylesRequest {
        account_ids: Vec::new(),
        ..learn(StyleLesson::Generic)
    };
    let reply = learned(&service, nobody).await;
    assert_eq!(refusal(reply), fallback::LEARN_STYLES.into());

    let reply = learned(&service, learn(StyleLesson::Described("To clients".into())));
    refusal(reply.await);
    assert_eq!(toolbox.read("codex.args"), None);
}

/// Disconnecting deletes the mail right after this.
#[tokio::test]
async fn learning_ends_with_the_account_it_reads() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", NEVER_ENDS);
    let (started, ended) = toolbox.watch();
    let service = service(&toolbox, &host());

    let learning = learned(&service, learn(StyleLesson::Generic));
    let disconnecting = async {
        started.await.expect("it runs");
        service.cancel_account(&account(ACCOUNT)).await;
    };
    let (reply, ()) = tokio::join!(learning, disconnecting);
    assert_eq!(
        reply.err().expect("it ends").message(),
        "Learning was stopped"
    );
    ended.await.expect("every process has ended");
    service.stop().await;
}

/// Requests overtake each other on their way here.
#[tokio::test]
async fn a_stop_ends_only_the_learning_it_names() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    toolbox.answer(
        r#"{"styles":[{"id":"s1","emails":["m1","m2","m4"],"name":"","instructions":"Be warm.","examples":[]}]}"#,
    );
    let service = service(&toolbox, &host());
    let numbered = |id| LearnStylesRequest {
        id: StyleLessonId(id),
        ..learn(StyleLesson::Generic)
    };

    // Heard before the learning it is for.
    service.stop_learning_styles(StyleLessonId(1));
    let refused = learned(&service, numbered(1)).await;
    assert_eq!(
        refused.err().expect("refused").message(),
        "Learning was stopped"
    );
    assert_eq!(toolbox.read("codex.args"), None);

    // Heard once the next one is about to save.
    let next = service.learn_styles(numbered(2), async |learned, stop| {
        service.stop_learning_styles(StyleLessonId(1));
        assert!(!stop.is_cancelled());
        Ok(learned)
    });
    assert_eq!(next.await.map(|it| it.len()).ok(), Some(1));

    // Heard while this one saves: the save is told.
    let last = service.learn_styles(numbered(3), async |learned, stop| {
        service.stop_learning_styles(StyleLessonId(3));
        assert!(stop.is_cancelled());
        std::future::pending::<()>().await;
        Ok(learned)
    });
    last.await.err().expect("stopped");
    service.stop().await;
}
