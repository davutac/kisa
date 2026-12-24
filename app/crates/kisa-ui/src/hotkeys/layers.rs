//! Which commands a window listens to at the moment.
//!
//! What is on screen decides: each open page, conversation, composer or dialog is a layer, and the
//! topmost one says which commands work besides its own. Layers are read from the window's state
//! every time (see `Windows::top_layer`), so none can be left behind by something that closed.

/// Something on screen with commands of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Layer {
    /// A question, or a dialog that must be answered first.
    Blocking,
    Settings,
    Search,
    /// The New email page, or a scheduled email being edited.
    Composer,
    /// The reply area of a conversation.
    ThreadComposer,
    Thread,
    Mailbox,
    Scheduled,
    Templates,
}

/// Every layer, the topmost first. Mailbox, Scheduled and Templates are pages, of which one shows
/// at a time, so their order among themselves never matters.
pub const LAYERS: [Layer; 9] = [
    Layer::Blocking,
    Layer::Settings,
    Layer::Search,
    Layer::Composer,
    Layer::ThreadComposer,
    Layer::Thread,
    Layer::Mailbox,
    Layer::Scheduled,
    Layer::Templates,
];

/// Where a command belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Always,
    /// The window as a whole.
    App,
    Layer(Layer),
}

impl Scope {
    /// Whether commands of this scope work while `top` is the topmost layer.
    pub fn is_active(self, top: Option<Layer>) -> bool {
        if self == Self::Always {
            return true;
        }

        match top {
            Some(Layer::Blocking) => false,
            None => self == Self::App,
            // These take the whole keyboard: a key means nothing else while they are open.
            Some(top @ (Layer::Composer | Layer::Search | Layer::Settings)) => {
                self == Self::Layer(top)
            }
            Some(top) => self == Self::App || self == Self::Layer(top),
        }
    }

    /// Whether a layer exists in which both scopes work, so that their keys must differ.
    pub fn can_meet(self, other: Self) -> bool {
        std::iter::once(None)
            .chain(LAYERS.map(Some))
            .any(|top| self.is_active(top) && other.is_active(top))
    }
}
