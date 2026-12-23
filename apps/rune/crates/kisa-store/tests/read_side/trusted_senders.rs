//! Whose images load without asking.

use kisa_contracts::TrustedImageSender;
use kisa_store::trusted_senders::{
    forget_trusted_image_senders, list_trusted_image_senders, load_trusted_image_senders,
    trust_image_sender,
};

use crate::support::{ONE, TWO, TestDb, account};

#[tokio::test]
async fn a_sender_is_trusted_by_one_account_until_it_is_disconnected() {
    let test = TestDb::open();
    let trust = |account_id, sender: &str| TrustedImageSender {
        account_id: account(account_id),
        sender_email: sender.to_owned(),
    };

    trust_image_sender(&test.db, &trust(ONE, " News@Example.com "))
        .await
        .unwrap();
    trust_image_sender(&test.db, &trust(ONE, "news@example.com"))
        .await
        .unwrap();
    let all = trust_image_sender(&test.db, &trust(TWO, "shop@example.com"))
        .await
        .unwrap();
    assert_eq!(
        all,
        [
            trust(ONE, "news@example.com"),
            trust(TWO, "shop@example.com")
        ]
    );

    let one = load_trusted_image_senders(&test.db, &account(ONE))
        .await
        .unwrap();
    assert!(one.contains("NEWS@example.com"));
    assert!(!one.contains("shop@example.com"));

    forget_trusted_image_senders(&test.db, &account(ONE))
        .await
        .unwrap();
    assert_eq!(
        list_trusted_image_senders(&test.db).await.unwrap(),
        [trust(TWO, "shop@example.com")]
    );
}
