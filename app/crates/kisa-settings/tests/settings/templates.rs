use kisa_contracts::{HtmlAndText, TemplateId, TemplateInput};
use kisa_settings::TemplateService;

use crate::support::{Fixture, account};

fn template(id: &str, name: &str) -> TemplateInput {
    TemplateInput {
        account_id: Some(account("work@example.com")),
        bcc: vec![],
        body: HtmlAndText {
            html: "<p>Hello {{recipient.first_name}}</p>".into(),
            text: "Hello".into(),
        },
        cc: vec!["Zoë <zoe@example.com>".into()],
        id: TemplateId::new(id).expect("an id"),
        name: name.into(),
        subject: "Hi".into(),
        to: vec!["friend@example.com".into()],
    }
}

#[tokio::test]
async fn saves_replaces_and_deletes_a_template() {
    let fixture = Fixture::new().await;
    let templates = TemplateService::new(fixture.db.clone(), fixture.sink());

    let saved = templates
        .save(template("a", "  Weekly  "))
        .await
        .expect("saved");
    assert_eq!(saved.input, template("a", "Weekly"));

    let mut changed = template("a", "Weekly");
    changed.subject = "Changed".into();
    let replaced = templates.save(changed).await.expect("replaced");
    assert_eq!(replaced.created_at, saved.created_at);
    assert_eq!(templates.list().await.expect("listed"), [replaced]);

    let id = TemplateId::new("a").expect("an id");
    templates.delete(id.clone()).await.expect("deleted");
    templates.delete(id).await.expect("already gone");
    assert_eq!(templates.list().await.expect("listed"), []);
}

#[tokio::test]
async fn a_template_outlives_its_account() {
    let fixture = Fixture::new().await;
    let templates = TemplateService::new(fixture.db.clone(), fixture.sink());
    templates
        .save(template("a", "Weekly"))
        .await
        .expect("saved");
    fixture
        .execute("DELETE FROM mail_accounts WHERE account_id = 'work@example.com'")
        .await;

    let listed = templates.list().await.expect("listed");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].input.account_id, None);
}
