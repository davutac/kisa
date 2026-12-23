//! The worlds a fake can start with.

use kisa_contracts::named_enum;

use crate::clock::FakeClock;
use crate::world::FakeWorld;

named_enum! {
    pub enum Scenario {
        /// No account yet, as on the first start.
        NoAccounts = "no-accounts",
        /// The four demo accounts as the reference captures begin: no templates, scheduled mail or
        /// drafts, no AI provider chosen, and updates unavailable.
        Reference = "reference",
        /// The first three demo accounts with something of everything: templates, a scheduled
        /// message, a stashed draft, a trusted sender, an AI provider and an update.
        Populated = "populated",
        /// Two accounts whose conversations and messages have the same ids.
        CollidingAccounts = "colliding-accounts",
        /// One account with more conversations than several pages hold.
        LongInbox = "long-inbox",
    }
}

impl Scenario {
    pub(crate) fn world(self, clock: FakeClock) -> FakeWorld {
        let mut world = FakeWorld::empty(clock);

        match self {
            Self::NoAccounts => {}
            Self::Reference => world.fill_reference(),
            Self::Populated => world.fill_everything(),
            Self::CollidingAccounts => world.fill_colliding(),
            Self::LongInbox => world.fill_long_inbox(),
        }

        // Nobody was listening while the world was made.
        world.forget_events();
        world
    }
}
