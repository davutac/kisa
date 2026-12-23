use kisa_contracts::{AccountProvider, DisplayName};

use super::world::{GMAIL, ICLOUD, World, id};

#[tokio::test]
async fn renames_one_account_and_announces_it() {
    let world = World::new();
    world.connect_password(GMAIL).await;
    world.connect_password(ICLOUD).await;
    let rename = |address, name: &str| {
        let name = DisplayName::new(name).unwrap();
        world.accounts.rename(id(address), name)
    };

    let accounts = rename(GMAIL, "  New Name ").await.unwrap();
    let names: Vec<_> = accounts
        .iter()
        .map(|account| account.display_name.as_deref())
        .collect();
    // They were added in the same millisecond, and still keep the order they were added in.
    assert_eq!(names, [Some("New Name"), Some("Stored Name")]);
    assert_eq!(world.take_announced(), [[GMAIL, ICLOUD]]);

    let accounts = rename(GMAIL, "  ").await.unwrap();
    assert_eq!(accounts[0].display_name, None);
    assert_eq!(accounts[0].provider, AccountProvider::Gmail);

    world.take_announced();
    let refusal = rename("gone@example.org", "Name").await.unwrap_err();
    assert_eq!(refusal.message(), "That account is no longer connected");
    assert!(world.take_announced().is_empty());
}
