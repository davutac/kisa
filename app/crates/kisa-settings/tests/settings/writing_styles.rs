use kisa_contracts::{
    KisaEvent, MAX_WRITING_STYLES, StyleExampleId, WritingStyle, WritingStyleId, WritingStyleInput,
};
use kisa_settings::{LearnedStyle, StyleTarget, WritingStyleService};

use crate::support::{Fixture, account};

fn id(id: &str) -> WritingStyleId {
    WritingStyleId::new(id).expect("an id")
}

fn input(style: &str, name: &str, kept: &[StyleExampleId]) -> WritingStyleInput {
    WritingStyleInput {
        id: id(style),
        name: name.into(),
        instructions: " Mine. ".into(),
        kept_examples: kept.to_vec(),
    }
}

fn learned(target: StyleTarget, from: &[&str]) -> LearnedStyle {
    LearnedStyle {
        target,
        instructions: "Learned.".into(),
        examples: from
            .iter()
            .map(|from| (account(from), format!("sent by {from}")))
            .collect(),
    }
}

async fn find(styles: &WritingStyleService, style: &str) -> Option<WritingStyle> {
    let all = styles.list().await.expect("listed");
    all.into_iter().find(|it| it.id == id(style))
}

/// What the user wrote or deleted while a model was reading must not be written over.
#[tokio::test]
async fn learning_rewrites_only_styles_nobody_has_changed() {
    let fixture = Fixture::new().await;
    let styles = WritingStyleService::new(fixture.db.clone(), fixture.sink());
    let changed = styles.save(input("friendly", " Warm ", &[])).await;
    let changed = changed.expect("saved");
    assert_eq!((&*changed.name, &*changed.instructions), ("Warm", "Mine."));
    assert!(!changed.is_generic);
    styles.delete(id("casual")).await.expect("deleted");
    styles.delete(id("casual")).await.expect("already gone");

    let from = ["work@example.com", "personal@example.com"];
    let rewritten = ["friendly", "casual", "direct"]
        .map(|style| learned(StyleTarget::Rewrite(id(style)), &from));
    let saved = styles.save_learned(rewritten.into(), from.map(account).into(), || false);
    let saved = saved.await.expect("saved");

    // The deleted one stays away.
    let names: Vec<_> = saved.iter().map(|style| style.id.as_str()).collect();
    assert_eq!(names, ["direct"]);
    assert_eq!(find(&styles, "casual").await, None);
    assert_eq!(find(&styles, "friendly").await, Some(changed));
    let direct = find(&styles, "direct").await.expect("there");
    assert_eq!(direct.instructions, "Learned.");
    let texts: Vec<_> = direct.examples.iter().map(|it| &*it.text).collect();
    assert_eq!(
        texts,
        ["sent by work@example.com", "sent by personal@example.com"]
    );

    // The user takes one out.
    let kept = direct.examples[1].id;
    let saved = styles.save(input("direct", "Direct", &[kept])).await;
    assert_eq!(saved.expect("saved").examples, direct.examples[1..]);

    let events = fixture.events.lock().expect("no panic");
    let KisaEvent::WritingStylesChanged(last) = events.last().expect("announced") else {
        panic!("another event");
    };
    assert_eq!(last.len(), 3);
}

/// Stopping and disconnecting can come when the model has answered already.
#[tokio::test]
async fn nothing_is_kept_of_a_learning_that_must_not_be() {
    let fixture = Fixture::new().await;
    let styles = WritingStyleService::new(fixture.db.clone(), fixture.sink());
    let before = styles.list().await.expect("listed");
    let work = "work@example.com";
    let lesson = || {
        vec![
            learned(StyleTarget::Rewrite(id("direct")), &[work]),
            learned(StyleTarget::Add { name: "New".into() }, &[work]),
        ]
    };

    let stopped = styles.save_learned(lesson(), vec![account(work)], || true);
    stopped.await.expect_err("stopped");
    let accounts = vec![account(work), account("gone@example.com")];
    let gone = styles.save_learned(lesson(), accounts, || false);
    gone.await.expect_err("disconnected");
    assert_eq!(styles.list().await.expect("listed"), before);

    // Nor does it say that it rewrote what the user changed.
    let changed = styles.save(input("direct", "Direct", &[])).await;
    let direct = vec![learned(StyleTarget::Rewrite(id("direct")), &[work])];
    let late = styles.save_learned(direct, vec![account(work)], || false);
    late.await.expect_err("changed");
    assert_eq!(find(&styles, "direct").await, changed.ok());
}

#[tokio::test]
async fn a_name_is_used_once_and_there_are_only_so_many() {
    let fixture = Fixture::new().await;
    let styles = WritingStyleService::new(fixture.db.clone(), fixture.sink());

    for refused in [
        input("new", "FRIENDLY", &[]),
        input("new", " ", &[]),
        input("direct", "casual", &[]),
    ] {
        styles.save(refused).await.expect_err("refused");
    }
    let add = |name: &str| vec![learned(StyleTarget::Add { name: name.into() }, &[])];
    let added = styles.save_learned(add("Friendly"), Vec::new(), || false);
    let added = added.await.expect("added");
    assert_eq!(added[0].name, "Friendly 2");

    for at in 5..MAX_WRITING_STYLES {
        let name = format!("Style {at}");
        styles.save(input(&name, &name, &[])).await.expect("saved");
    }
    styles
        .save(input("more", "More", &[]))
        .await
        .expect_err("full");
    let more = styles.save_learned(add("More"), Vec::new(), || false);
    more.await.expect_err("full");
    assert_eq!(
        styles.list().await.expect("listed").len(),
        MAX_WRITING_STYLES
    );
}
