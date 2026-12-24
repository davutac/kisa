//! The message bodies of the open conversation, each in a web view of its own.
//!
//! What a message is and how it looks are two things. [`Parts`] is what was read out of it: the reply
//! apart from the messages it quotes, and whether it wants images from the network. It never changes
//! while the message does not. [`Dress`] is how it is to be shown: the theme, the reader's choice of
//! colours, and whether its images may load. [`sync`] loads a document wherever the dress on screen is
//! not the wanted one, so theme, consent and trust need no handling of their own.
//!
//! A web view is made only for an expanded message that has come near the visible part of the page.
//! When the message collapses it rests, so that opening the message again loads nothing: it is there
//! at once, as it was. A few rest at a time, and none that would have to look different by now. The
//! height outlives the view, so that the message opens in place all the same.
//!
//! Remote images are allowed in one place, [`allows_images`], and nowhere is a sender's text made
//! part of a document by this crate: `kisa_html` writes every document.

use super::address;
use super::ahead::within;
use super::conversation::FOLDED;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{MailThread, MessageBody, MessageId, ThreadMessage};
use kisa_html::{
    ADAPT_COLORS, BodyContent, ColorScheme, MessageColors, MessageDocument, SplitMessageBody,
    Surface, contains_remote_images, external_link, is_forward_subject, match_quoted_messages,
    rendered_text, resolve_copy_text, split_quoted_messages,
};
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_shared::sender_trust::can_apply_sender_trust;
use kisa_webview::{
    Appearance, Area, Document, Event, Failure, Images, MIN_HEIGHT, MessageView, Script, Snapshot,
};
use rune::{Live, Tx};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A message up to this many bytes is read on the thread that draws, in well under a millisecond, and
/// so shows with the frame that opens it. A longer one is read beside it.
const SHORT: usize = 32 * 1024;
/// How many web views of collapsed messages a conversation keeps. Each may be a process of its own.
const RESTING: usize = 4;
/// How long a message that is ready may take to say that it is drawn. After that it is shown as it is.
const DRAWING: Duration = Duration::from_millis(600);
/// How long the place of a message takes from the height it waited in to its own.
pub const REVEAL: f32 = 0.2;

/// Numbers views and opened conversations, so that what still arrives for one that is gone finds
/// nobody, even when the same conversation is open again.
pub fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// What the message itself says, without what it quotes.
    Own,
    /// One of the messages it quotes.
    Quote(usize),
    /// All of it, under the reply area that forwards it.
    Forwarded,
}

/// One body on screen.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BodyId {
    pub message: MessageId,
    pub part: Part,
}

impl BodyId {
    pub fn new(message: &MessageId, part: Part) -> Self {
        Self {
            message: message.clone(),
            part,
        }
    }

    /// Within its window.
    pub fn key(&self) -> String {
        match self.part {
            Part::Own => format!("body-{}", self.message),
            Part::Quote(at) => format!("body-{}-quote-{at}", self.message),
            Part::Forwarded => format!("body-{}-forwarded", self.message),
        }
    }
}

/// What was read out of a message.
pub struct Parts {
    source: MessageBody,
    split: Option<SplitMessageBody>,
    /// For each quote, the conversation's own message it repeats.
    pub matches: Vec<Option<MessageId>>,
    pub has_remote_images: bool,
}

impl Parts {
    fn read(source: MessageBody, folds_quotes: bool) -> Self {
        let (html, text) = (source.html.as_deref(), source.text.as_deref());
        Self {
            has_remote_images: contains_remote_images(html),
            split: folds_quotes
                .then(|| split_quoted_messages(html, text))
                .flatten(),
            matches: Vec::new(),
            source,
        }
    }

    pub fn quotes(&self) -> &[kisa_html::QuotedMessage] {
        self.split.as_ref().map_or(&[], |split| &split.quotes)
    }

    /// What was split off. `None` where the message is shown as it came.
    fn split_off(&self, part: Part) -> Option<&BodyContent> {
        match part {
            Part::Own => self.split.as_ref().map(|split| &split.reply),
            Part::Quote(at) => self.quotes().get(at).map(|quote| &quote.body),
            Part::Forwarded => None,
        }
    }

    fn html(&self, part: Part) -> Option<&str> {
        match self.split_off(part) {
            Some(BodyContent::Html(html)) => Some(html),
            Some(BodyContent::Text(_)) => None,
            None => self.source.html.as_deref(),
        }
    }

    /// The body as text, where it is one or has one beside its markup.
    pub fn text(&self, part: Part) -> Option<&str> {
        match self.split_off(part) {
            Some(BodyContent::Html(_)) => None,
            Some(BodyContent::Text(text)) => Some(text),
            None => self.source.text.as_deref(),
        }
    }

    pub fn is_html(&self, part: Part) -> bool {
        self.html(part).is_some()
    }
}

/// How a body is to be shown.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Dress {
    scheme: ColorScheme,
    shows_own_colors: bool,
    allows_images: bool,
}

/// One web view.
pub struct Body {
    number: u64,
    view: MessageView,
    dress: Dress,
    /// The message has another body now.
    is_outdated: bool,
    /// Counts the documents asked for. A long one may be ready after a later one.
    loads: u64,
    colors: Option<MessageColors>,
    /// The page the message ended on, once the script that repairs its colours has said so.
    surface: Option<Surface>,
    is_ready: bool,
    /// When its first document was on screen. What stood in its place goes then.
    drawn_at: Option<Instant>,
    /// It could be read before the conversation was opened, so nothing ever stood in its place.
    was_ready: bool,
    /// It is to be copied once it can be read.
    copy_when_ready: bool,
    pub picture: Option<Snapshot>,
    /// Its message is collapsed. The later it was, the higher the number.
    rests_since: Option<u64>,
}

impl Body {
    pub fn view(&self) -> &MessageView {
        &self.view
    }

    /// Whether there is nothing of it to see yet.
    fn is_loading(&self) -> bool {
        self.drawn_at.is_none() && !self.was_ready
    }

    fn plan(&self) -> Option<kisa_html::SurfacePlan> {
        let dress = self.dress;
        self.colors
            .map(|colors| colors.plan(dress.scheme, dress.shows_own_colors))
    }

    /// Whether the message sits on a light page, whatever the theme.
    pub fn is_light(&self) -> bool {
        self.plan().is_some_and(|plan| plan.is_light(self.surface))
    }

    pub fn can_choose_colors(&self) -> bool {
        self.plan()
            .is_some_and(|plan| plan.can_choose_colors(self.surface))
    }
}

/// How one body is shown, kept while its web view comes and goes.
#[derive(Default)]
struct Kept {
    /// `None` until a web view has measured it.
    height: Option<f32>,
    shows_own_colors: bool,
    /// The web view cannot show it, so its text stands there instead.
    failure: Option<Failure>,
    /// What it says then, if it came as HTML only.
    words: Option<String>,
}

#[derive(Default)]
pub struct Bodies {
    parts: HashMap<MessageId, Parts>,
    /// Messages being read beside the thread that draws.
    reading: HashSet<MessageId>,
    views: HashMap<BodyId, Body>,
    kept: HashMap<BodyId, Kept>,
    places: RefCell<HashMap<BodyId, Live<f32>>>,
    /// Whether each is near the visible part of the page, once it has been laid out there.
    near: HashMap<BodyId, bool>,
    /// Messages whose images the reader asked for. For this one opening only.
    shown_images: HashSet<MessageId>,
    /// The quote open under a message.
    quotes: HashMap<MessageId, usize>,
    /// The message unfolded under the reply area that forwards it.
    forwarded: Option<MessageId>,
    /// Quotes and the forwarded message that were folded away, and are still on screen until they
    /// have slid shut. With the change that did it.
    closing: HashMap<BodyId, u64>,
    /// When each of those was last unfolded.
    opened_at: HashMap<BodyId, Instant>,
    /// The view that has the keyboard.
    focused: Option<u64>,
    /// How wide a message is. Zero before the first layout.
    width: f32,
    /// As last drawn. Only a view knows the theme in force.
    scheme: Cell<Option<ColorScheme>>,
    is_sync_posted: Cell<bool>,
    /// How high WebKit makes these messages, which a scene cannot measure.
    #[cfg(feature = "scenes")]
    pub scene_heights: HashMap<BodyId, f32>,
}

impl Bodies {
    pub fn parts(&self, id: &MessageId) -> Option<&Parts> {
        self.parts.get(id)
    }

    /// The web view of a body that is on screen.
    pub fn body(&self, id: &BodyId) -> Option<&Body> {
        self.views.get(id).filter(|body| body.rests_since.is_none())
    }

    pub fn height(&self, id: &BodyId) -> f32 {
        #[cfg(feature = "scenes")]
        if rune::is_headless()
            && let Some(height) = self.scene_heights.get(id)
        {
            return *height;
        }
        self.known_height(id).unwrap_or(MIN_HEIGHT)
    }

    fn known_height(&self, id: &BodyId) -> Option<f32> {
        self.kept.get(id)?.height
    }

    /// Whether there is nothing of it to see yet.
    pub fn is_loading(&self, id: &BodyId) -> bool {
        match self.parts(&id.message) {
            None => true,
            Some(parts) if parts.is_html(id.part) && !self.has_failed(id) => {
                self.views.get(id).is_none_or(Body::is_loading)
            }
            Some(_) => false,
        }
    }

    /// The height of its place in the page, and whether it moves there. While it loads that is `room`,
    /// unless the message was open before. The place then moves to the height of the message once, and
    /// follows it at once from there on.
    ///
    /// While the message slides open it takes its height as soon as that is known, unseen, so that
    /// there is one movement and not two.
    pub fn place(&self, id: &BodyId, room: f32, is_opening: bool) -> (Live<f32>, bool) {
        let known = self.known_height(id);
        let height = if !self.is_loading(id) {
            Some(self.height(id))
        } else if is_opening {
            known
        } else {
            None
        };
        let mut places = self.places.borrow_mut();
        let place = places
            .entry(id.clone())
            .or_insert_with(|| Live::new(known.unwrap_or(room)));
        if let Some(height) = height {
            place.set(height);
        }
        let is_revealed = self
            .views
            .get(id)
            .and_then(|body| body.drawn_at)
            .is_some_and(|at| at.elapsed().as_secs_f32() < REVEAL * 1.5);
        (place.clone(), is_revealed && !is_opening)
    }

    pub fn has_failed(&self, id: &BodyId) -> bool {
        self.kept.get(id).is_some_and(|kept| kept.failure.is_some())
    }

    /// The system has nothing to show it with.
    pub fn lacks_web_view(&self, id: &BodyId) -> bool {
        self.kept
            .get(id)
            .is_some_and(|kept| kept.failure == Some(Failure::Unsupported))
    }

    /// The whole of a body the web view cannot show, however it came.
    pub fn text(&self, id: &BodyId) -> Option<&str> {
        let text = self
            .parts(&id.message)
            .and_then(|parts| parts.text(id.part));

        text.or_else(|| self.kept.get(id)?.words.as_deref())
    }

    pub fn shows_own_colors(&self, id: &BodyId) -> bool {
        self.kept.get(id).is_some_and(|kept| kept.shows_own_colors)
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn is_near(&self, id: &BodyId) -> bool {
        self.near.get(id) == Some(&true)
    }

    /// Whether it may be seen, as far as is known.
    pub fn may_be_near(&self, id: &BodyId) -> bool {
        self.near.get(id) != Some(&false)
    }

    pub fn is_forwarded_open(&self, id: &MessageId) -> bool {
        self.forwarded.as_ref() == Some(id)
    }

    pub fn open_quote(&self, id: &MessageId) -> Option<usize> {
        self.quotes.get(id).copied()
    }

    /// Whether anything is to be seen of a quote or the forwarded message.
    pub fn is_unfolded(&self, id: &BodyId) -> bool {
        let is_open = match id.part {
            Part::Own => false,
            Part::Quote(at) => self.open_quote(&id.message) == Some(at),
            Part::Forwarded => self.is_forwarded_open(&id.message),
        };
        is_open || self.closing.contains_key(id)
    }

    /// Whether a quote or the forwarded message is still sliding open.
    pub fn is_opening(&self, id: &BodyId) -> bool {
        let opened_at = self.opened_at.get(id);
        opened_at.is_some_and(|at| at.elapsed() < FOLDED)
    }

    /// The conversation is likely to be opened, with this message open in it. What a view would find out
    /// is foretold.
    pub fn expect(&mut self, latest: &MessageId, width: f32, scheme: ColorScheme) {
        self.width = width;
        self.scheme.set(Some(scheme));
        self.near.insert(BodyId::new(latest, Part::Own), true);
    }

    /// The conversation that was expected is opened.
    pub fn shown(&mut self) {
        for body in self.views.values_mut() {
            body.was_ready = body.is_ready;
        }
    }

    fn keep(&mut self, id: &BodyId) -> &mut Kept {
        self.kept.entry(id.clone()).or_default()
    }

    /// The conversation was read again. Messages whose body is another one now start over; the others
    /// stay as they are on screen. A message is new to the quotes of those after it, too.
    pub fn thread_changed(&mut self, thread: &MailThread) {
        let same = |id: &MessageId, parts: &Parts| {
            thread
                .messages
                .iter()
                .any(|message| message.id == *id && message.body == parts.source)
        };
        self.parts.retain(|id, parts| same(id, parts));
        for (id, body) in &mut self.views {
            body.is_outdated |= !self.parts.contains_key(&id.message);
        }
        self.reading.clear();
        for (at, message) in thread.messages.iter().enumerate() {
            if let Some(parts) = self.parts.get_mut(&message.id) {
                parts.matches = matches(parts, &thread.messages[..at]);
            }
        }
    }
}

/// The conversation's own messages that `parts` quotes. `earlier` are those before it.
fn matches(parts: &Parts, earlier: &[ThreadMessage]) -> Vec<Option<MessageId>> {
    let from: Vec<&str> = earlier.iter().map(|message| &*message.from).collect();
    match_quoted_messages(parts.quotes().iter().map(|quote| &quote.sender), &from)
        .into_iter()
        .map(|at| at.map(|at| earlier[at].id.clone()))
        .collect()
}

/// Whether a body may load images from the network: the reader asked for it, or trusts this sender,
/// which counts only where the server vouched for the address and did not call the message spam.
pub fn allows_images(ui: &Ui, win: WindowId, message: &ThreadMessage, part: Part) -> bool {
    // What is about to be sent on is looked at without telling its sender.
    if part == Part::Forwarded {
        return false;
    }
    ui.reader(win).is_some_and(|reader| {
        // A sender is not to be told of a message that nobody has opened.
        if reader.is_ahead {
            return false;
        }
        let sender = address::parse(&message.from).email;
        let trusted = &ui.data.trusted_senders;
        reader.bodies.shown_images.contains(&message.id)
            || (can_apply_sender_trust(message)
                && trusted.is_trusted(&reader.key.account_id, sender))
    })
}

/// How a body should be shown now. `None` before the first view.
fn wanted(ui: &Ui, win: WindowId, message: &ThreadMessage, id: &BodyId) -> Option<Dress> {
    let bodies = &ui.reader(win)?.bodies;
    Some(Dress {
        scheme: bodies.scheme.get()?,
        shows_own_colors: bodies.shows_own_colors(id),
        allows_images: allows_images(ui, win, message, id.part),
    })
}

/// As [`wanted`], for a web view. `None` also when its message is gone.
fn wanted_of(ui: &Ui, win: WindowId, id: &BodyId) -> Option<Dress> {
    let thread = ui.reader(win)?.thread.as_ref()?;
    let message = thread.messages.iter().find(|m| m.id == id.message)?;
    wanted(ui, win, message, id)
}

/// The bodies that belong on screen: of every message that is not shut its own and the quote open under it,
/// and the message being forwarded.
fn on_screen(ui: &Ui, win: WindowId) -> Vec<(&ThreadMessage, BodyId)> {
    let Some(reader) = ui.reader(win) else {
        return Vec::new();
    };
    let Some(thread) = &reader.thread else {
        return Vec::new();
    };
    let mut shown = Vec::new();
    for message in &thread.messages {
        let id = &message.id;
        if reader.conversation.is_unfolded(id) {
            shown.push((message, BodyId::new(id, Part::Own)));
            let quotes = reader
                .bodies
                .parts(id)
                .map_or(0, |parts| parts.quotes().len());
            let quotes = (0..quotes).map(|at| BodyId::new(id, Part::Quote(at)));
            let quotes = quotes.filter(|quote| reader.bodies.is_unfolded(quote));
            shown.extend(quotes.map(|quote| (message, quote)));
        }
        let forwarded = BodyId::new(id, Part::Forwarded);
        if reader.bodies.is_unfolded(&forwarded) {
            shown.push((message, forwarded));
        }
    }
    shown
}

/// Called by the view. Asks for a [`sync`] when something it does not hear about has changed: the
/// theme, or whom the reader trusts.
pub fn check(ui: &Ui, win: WindowId, is_dark: bool) {
    let Some(reader) = ui.reader(win) else {
        return;
    };
    let scheme = if is_dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    };
    let bodies = &reader.bodies;
    let is_first = bodies.scheme.replace(Some(scheme)).is_none();
    let is_stale = is_first
        || bodies
            .views
            .iter()
            .any(|(id, body)| wanted_of(ui, win, id).is_some_and(|dress| dress != body.dress));
    if is_stale && !bodies.is_sync_posted.replace(true) {
        ui.poster(win)(Box::new(move |ui, tx| {
            ui.reader_mut(win).bodies.is_sync_posted.set(false);
            sync(ui, win, tx);
        }));
    }
}

/// Makes the web views what they should be: lets those of collapsed messages rest, makes the missing
/// ones that are near, and loads a document into each that is dressed for something else.
pub fn sync(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    read_expanded(ui, win);

    let shown = on_screen(ui, win);
    let mut loads = Vec::new();
    for (message, id) in &shown {
        let bodies = match ui.reader(win) {
            Some(reader) => &reader.bodies,
            None => return,
        };
        let is_html = bodies
            .parts(&message.id)
            .is_some_and(|parts| parts.is_html(id.part));
        let Some(dress) = wanted(ui, win, message, id).filter(|_| is_html) else {
            continue;
        };
        let is_due = match bodies.views.get(id) {
            Some(body) => body.is_outdated || body.dress != dress,
            None => bodies.is_near(id) && bodies.width > 0.0,
        };
        if is_due && !bodies.has_failed(id) {
            loads.push((id.clone(), dress));
        }
    }
    let shown: HashSet<BodyId> = shown.into_iter().map(|(_, id)| id).collect();
    rest(ui, win, &shown);
    for (id, dress) in loads {
        load(ui, win, id, dress, tx);
    }
}

/// Sees to the web views whose messages are not on screen any more.
fn rest(ui: &mut Ui, win: WindowId, shown: &HashSet<BodyId>) {
    // A page nobody sees must not go on with images the reader no longer allows.
    let outdated: Vec<BodyId> = ui.reader(win).map_or_else(Vec::new, |reader| {
        let views = reader.bodies.views.iter();
        views
            .filter(|(id, body)| {
                let is_dressed = wanted_of(ui, win, id) == Some(body.dress);
                !shown.contains(*id) && (body.is_outdated || !is_dressed)
            })
            .map(|(id, _)| id.clone())
            .collect()
    });
    let bodies = &mut ui.reader_mut(win).bodies;
    bodies.near.retain(|id, _| shown.contains(id));
    bodies.places.get_mut().retain(|id, _| shown.contains(id));
    for id in outdated {
        bodies.views.remove(&id);
    }
    for (id, body) in &mut bodies.views {
        if shown.contains(id) {
            body.rests_since = None;
        } else if body.rests_since.is_none() {
            body.rests_since = Some(next_number());
            body.copy_when_ready = false;
            body.view.release_focus();
        }
    }
    let mut resting: Vec<u64> = bodies
        .views
        .values()
        .filter_map(|body| body.rests_since)
        .collect();
    resting.sort_unstable_by(|a, b| b.cmp(a));
    if let Some(&last) = resting.get(RESTING) {
        bodies
            .views
            .retain(|_, body| body.rests_since.is_none_or(|since| since > last));
    }
    if let Some(focused) = bodies.focused
        && !bodies
            .views
            .values()
            .any(|body| body.number == focused && body.rests_since.is_none())
    {
        focus_changed(ui, win, focused, false);
    }
}

/// Reads the messages that have been expanded since.
fn read_expanded(ui: &mut Ui, win: WindowId) {
    let mut long = Vec::new();
    let reader = ui.reader_mut(win);
    let Some(thread) = &reader.thread else {
        return;
    };
    let bodies = &mut reader.bodies;
    for (at, message) in thread.messages.iter().enumerate() {
        let id = &message.id;
        let is_shown = reader.conversation.is_expanded(id) || bodies.is_forwarded_open(id);
        if !is_shown || bodies.parts.contains_key(id) || bodies.reading.contains(id) {
            continue;
        }
        // The first message repeats nothing above it, and a forward is about what it quotes.
        let folds_quotes = at > 0 && !is_forward_subject(&message.subject);
        let source = message.body.clone();
        let length = source.html.as_ref().or(source.text.as_ref());
        if length.is_none_or(|text| text.len() <= SHORT) {
            let mut parts = Parts::read(source, folds_quotes);
            parts.matches = matches(&parts, &thread.messages[..at]);
            bodies.parts.insert(id.clone(), parts);
        } else {
            bodies.reading.insert(id.clone());
            long.push((id.clone(), source, folds_quotes));
        }
    }
    let opening = reader.opening;
    for (id, source, folds_quotes) in long {
        let post = ui.poster(win);
        let started = rune::task::spawn_background("read-message", move || {
            let parts = Parts::read(source, folds_quotes);
            post(Box::new(move |ui, tx| {
                within(ui, win, opening, tx, |ui, tx| {
                    was_read(ui, win, id, parts, tx)
                });
            }));
        });
        // Without a thread to spare the body stays empty until the conversation is opened again.
        // Nothing else in the app would work by then either.
        let _ = started;
    }
}

fn was_read(ui: &mut Ui, win: WindowId, id: MessageId, mut parts: Parts, tx: &mut Tx) {
    let reader = ui.reader_mut(win);
    let Some(thread) = &reader.thread else {
        return;
    };
    let at = thread.messages.iter().position(|message| message.id == id);
    // It may have been read again meanwhile, with another body.
    let Some(at) = at.filter(|at| thread.messages[*at].body == parts.source) else {
        return;
    };
    parts.matches = matches(&parts, &thread.messages[..at]);
    reader.bodies.reading.remove(&id);
    reader.bodies.parts.insert(id, parts);
    sync(ui, win, tx);
}

/// Loads a body as `dress` says, into its view or a new one.
fn load(ui: &mut Ui, win: WindowId, id: BodyId, dress: Dress, tx: &mut Tx) {
    let post = ui.poster(win);
    let zoom = ui.prefs.zoom();
    let reader = ui.reader_mut(win);
    let opening = reader.opening;
    let bodies = &mut reader.bodies;
    let html = bodies
        .parts
        .get(&id.message)
        .and_then(|parts| parts.html(id.part))
        .map(str::to_owned);
    let Some(html) = html else {
        return;
    };
    let width = bodies.width;
    let body = bodies.views.entry(id.clone()).or_insert_with(|| {
        let number = next_number();
        let (events, of) = (post.clone(), id.clone());
        // Called while Rune may be drawing, and by the view itself: it only queues work.
        let view = MessageView::new(width, move |event| {
            let id = of.clone();
            events(Box::new(move |ui, tx| {
                within(ui, win, opening, tx, |ui, tx| {
                    received(ui, win, &id, number, event, tx);
                });
            }));
        });
        Body {
            number,
            view,
            dress,
            is_outdated: false,
            loads: 0,
            colors: None,
            surface: None,
            is_ready: false,
            drawn_at: None,
            was_ready: false,
            copy_when_ready: false,
            picture: None,
            rests_since: None,
        }
    });
    body.dress = dress;
    if std::mem::take(&mut body.is_outdated) {
        body.colors = None;
    }
    body.loads += 1;
    body.surface = None;
    body.is_ready = false;
    // It is measured before it is on screen.
    body.view.set_zoom(zoom);
    body.view.set_appearance(match dress.scheme {
        ColorScheme::Light => Appearance::Light,
        ColorScheme::Dark => Appearance::Dark,
    });
    let (number, loads, known) = (body.number, body.loads, body.colors);
    let write = move || {
        let colors = known.unwrap_or_else(|| MessageColors::of(&html));
        let plan = colors.plan(dress.scheme, dress.shows_own_colors);
        let document = MessageDocument::message(&html, dress.scheme, plan, dress.allows_images);
        (colors, document)
    };
    let is_short = bodies.parts.get(&id.message).is_some_and(|parts| {
        let html = parts.html(id.part).map_or(0, str::len);
        html <= SHORT
    });
    if is_short {
        let (colors, document) = write();
        written(ui, win, &id, (number, loads), colors, document, tx);
        return;
    }
    let started = rune::task::spawn_background("write-message", move || {
        let (colors, document) = write();
        post(Box::new(move |ui, tx| {
            within(ui, win, opening, tx, |ui, tx| {
                written(ui, win, &id, (number, loads), colors, document, tx);
            });
        }));
    });
    // As in `read_expanded`.
    let _ = started;
}

/// A document is ready. Only the last one asked for counts, so a document that may load images cannot
/// arrive after one that may not.
fn written(
    ui: &mut Ui,
    win: WindowId,
    id: &BodyId,
    (number, loads): (u64, u64),
    colors: MessageColors,
    document: MessageDocument,
    _tx: &mut Tx,
) {
    let body = ui.reader_mut(win).bodies.views.get_mut(id);
    let Some(body) = body.filter(|body| body.number == number && body.loads == loads) else {
        return;
    };
    body.colors = Some(colors);
    body.view.load(to_web_document(document));
}

fn to_web_document(document: MessageDocument) -> Document {
    let images = if document.allows_remote_images {
        Images::AllowedOverHttps
    } else {
        Images::Blocked
    };
    let scripts = document.scripts;
    scripts
        .into_iter()
        .fold(Document::new(document.html, images), |document, script| {
            document.script(Script::new(script.name, script.body))
        })
}

/// What a web view reported.
fn received(ui: &mut Ui, win: WindowId, id: &BodyId, number: u64, event: Event, tx: &mut Tx) {
    let reader = ui.reader_mut(win);
    let (opening, is_ahead) = (reader.opening, reader.is_ahead);
    let bodies = &mut reader.bodies;
    let body = bodies.views.get_mut(id);
    let Some(body) = body.filter(|body| body.number == number) else {
        return;
    };
    match event {
        Event::Ready => {
            body.is_ready = true;
            let copies = std::mem::take(&mut body.copy_when_ready);
            // One that is not on screen has nothing to say about that.
            if body.is_loading() && !is_ahead {
                let of = id.clone();
                ui.after(win, DRAWING, move |ui, tx| {
                    within(ui, win, opening, tx, |ui, tx| {
                        drawn(ui, win, &of, number, tx)
                    });
                });
            }
            if copies {
                copy(ui, win, id, tx);
            }
        }
        Event::Drawn => drawn(ui, win, id, number, tx),
        Event::HeightChanged { height, .. } => bodies.keep(id).height = Some(height),
        Event::LinkActivated(link) => open_link(link.as_str(), tx),
        // Rune does not see this press.
        Event::Pressed => {
            ui.reader_mut(win).conversation.select(&id.message);
        }
        Event::FocusChanged(has_focus) => focus_changed(ui, win, number, has_focus),
        Event::ScriptFinished { name, value } if name == ADAPT_COLORS => {
            body.surface = value.as_str().and_then(Surface::from_script);
        }
        // The message is shown all the same, only not repaired.
        Event::Failed(Failure::Script(_)) => {}
        Event::Failed(failure) => {
            bodies.views.remove(id);
            let html = bodies
                .parts(&id.message)
                .and_then(|parts| parts.html(id.part));
            let words = html.map(|html| {
                rendered_text(html).unwrap_or_else(|| kisa_text::html_text::to_index_text(html))
            });
            let kept = bodies.keep(id);
            kept.failure = Some(failure);
            kept.words = words;
            focus_changed(ui, win, number, false);
        }
        Event::KeyForwarded
        | Event::SelectionChanged(_)
        | Event::Copied
        | Event::ScriptFinished { .. } => {}
    }
}

/// The message is on screen, under what stands in its place until now.
fn drawn(ui: &mut Ui, win: WindowId, id: &BodyId, number: u64, tx: &mut Tx) {
    let body = ui.reader_mut(win).bodies.views.get_mut(id);
    match body.filter(|body| body.number == number && body.is_loading()) {
        Some(body) => {
            body.drawn_at = Some(Instant::now());
            // What stood in its place fades, though nobody pressed anything.
            tx.animated();
        }
        None => tx.live_only(),
    }
}

/// The one way a message leads out of the app. The address may name the reader, so Rune keeps it out
/// of its logs.
fn open_link(url: &str, tx: &mut Tx) {
    if let Some(url) = external_link(url) {
        // Refused only when it is no web address, and those are not opened.
        let _ = tx.open_url_redacted(url);
    }
}

/// The keyboard moves straight from one message to another, and the news of that may come in either
/// order.
fn focus_changed(ui: &mut Ui, win: WindowId, number: u64, has_focus: bool) {
    let focused = &mut ui.reader_mut(win).bodies.focused;
    if has_focus {
        *focused = Some(number);
    } else if *focused == Some(number) {
        *focused = None;
    } else {
        return;
    }
    let is_any = focused.is_some();
    ui.window_mut(win).hotkeys.message_focused = is_any;
}

// ---------------------------------------------------------------- What the reader does

pub fn width_changed(ui: &mut Ui, win: WindowId, width: f32, tx: &mut Tx) {
    let bodies = &mut ui.reader_mut(win).bodies;
    let is_first = bodies.width <= 0.0;
    bodies.width = width;
    if is_first {
        sync(ui, win, tx);
    }
}

/// A body has come near the visible part of the page, or left it. Answers whether that is new.
pub fn near_changed(ui: &mut Ui, win: WindowId, id: &BodyId, is_near: bool, tx: &mut Tx) -> bool {
    let bodies = &mut ui.reader_mut(win).bodies;
    if bodies.near.insert(id.clone(), is_near) == Some(is_near) {
        return false;
    }
    if is_near && !bodies.views.contains_key(id) {
        sync(ui, win, tx);
    }
    true
}

pub fn show_images(ui: &mut Ui, win: WindowId, id: &MessageId, tx: &mut Tx) {
    ui.reader_mut(win).bodies.shown_images.insert(id.clone());
    sync(ui, win, tx);
}

pub fn toggle_quote(ui: &mut Ui, win: WindowId, id: &MessageId, quote: usize, tx: &mut Tx) {
    let bodies = &mut ui.reader_mut(win).bodies;
    let shut = bodies.quotes.remove(id);
    let opened = (shut != Some(quote)).then_some(quote);
    if let Some(quote) = opened {
        bodies.quotes.insert(id.clone(), quote);
    }
    let body = |at| BodyId::new(id, Part::Quote(at));
    fold(ui, win, shut.map(body), opened.map(body), tx);
}

pub fn toggle_forwarded(ui: &mut Ui, win: WindowId, id: &MessageId, tx: &mut Tx) {
    let bodies = &mut ui.reader_mut(win).bodies;
    let shut = bodies.forwarded.take();
    let opened = (shut.as_ref() != Some(id)).then(|| id.clone());
    bodies.forwarded.clone_from(&opened);
    let body = |id: MessageId| BodyId::new(&id, Part::Forwarded);
    fold(ui, win, shut.map(body), opened.map(body), tx);
}

/// To be called after a quote or the forwarded message was folded away or unfolded. The web view of
/// what was folded away stays until that has slid shut.
fn fold(ui: &mut Ui, win: WindowId, shut: Option<BodyId>, opened: Option<BodyId>, tx: &mut Tx) {
    let change = next_number();
    let reader = ui.reader_mut(win);
    let opening = reader.opening;
    let bodies = &mut reader.bodies;
    if let Some(id) = opened {
        bodies.closing.remove(&id);
        bodies.opened_at.insert(id, Instant::now());
    }
    let is_closing = shut.is_some();
    bodies.closing.extend(shut.map(|id| (id, change)));
    sync(ui, win, tx);
    if !is_closing {
        return;
    }
    ui.after(win, FOLDED, move |ui, tx| {
        let reader = ui.reader_mut(win);
        let closing = &mut reader.bodies.closing;
        let before = closing.len();
        closing.retain(|_, of| *of != change);
        if reader.opening == opening && closing.len() < before {
            sync(ui, win, tx);
        } else {
            tx.live_only();
        }
    });
}

pub fn toggle_colors(ui: &mut Ui, win: WindowId, id: &BodyId, tx: &mut Tx) {
    let kept = ui.reader_mut(win).bodies.keep(id);
    kept.shows_own_colors = !kept.shows_own_colors;
    sync(ui, win, tx);
}

/// Copies a body as text: as it was written, its own text part, or what the page shows of it.
pub fn copy(ui: &mut Ui, win: WindowId, id: &BodyId, tx: &mut Tx) {
    let reader = ui.reader_mut(win);
    let thread = reader.thread.as_ref();
    let message = thread.and_then(|t| t.messages.iter().find(|m| m.id == id.message));
    let (Some(message), Some(parts)) = (message, reader.bodies.parts.get(&id.message)) else {
        return;
    };
    let fallback = match id.part {
        Part::Own | Part::Forwarded => message.snippet.clone(),
        Part::Quote(_) => String::new(),
    };
    // The whole message, the quotes folded away under it included.
    let split = parts.split.as_ref().filter(|_| id.part == Part::Own);
    let split = split.map(|split| &*split.copy_text);
    let text = reader.bodies.text(id);
    let is_known = split.or(text).is_some();
    let has_failed = reader.bodies.has_failed(id);
    if is_known || !parts.is_html(id.part) || has_failed {
        let text = resolve_copy_text(split, text, None, &fallback);
        copy_text(win, text, tx);
        return;
    }
    match reader.bodies.views.get_mut(id) {
        Some(body) if body.is_ready => {
            let post = ui.poster(win);
            let body = &ui.reader_mut(win).bodies.views[id];
            body.view.visible_text(move |shown| {
                post(Box::new(move |_, tx| {
                    let text = resolve_copy_text(None, None, shown.ok(), &fallback);
                    copy_text(win, text, tx);
                }));
            });
        }
        Some(body) => body.copy_when_ready = true,
        // Scrolled far away since it was expanded.
        None => {
            near_changed(ui, win, id, true, tx);
            if let Some(body) = ui.reader_mut(win).bodies.views.get_mut(id) {
                body.copy_when_ready = true;
            }
        }
    }
}

fn copy_text(win: WindowId, text: String, tx: &mut Tx) {
    tx.copy_then(text, move |ui: &mut Ui, copied, tx| match copied {
        Ok(()) => {
            let toast = Toast::new(ToastKind::Success, "Message copied");
            ui.toast(win, toast, tx);
        }
        Err(_) => ui.show_error(win, "Could not copy message", tx),
    });
}

/// Puts a picture in the place of each message in view, or takes the pictures away. A dialog blurs
/// what is under it, which reaches only what Rune draws. The live message stays until its picture has
/// come, a frame or two later.
pub fn cover(ui: &mut Ui, win: WindowId, is_covered: bool) {
    let post = ui.poster(win);
    let bodies = &mut ui.reader_mut(win).bodies;
    for (id, body) in &mut bodies.views {
        body.picture = None;
        if !is_covered || bodies.near.get(id) != Some(&true) {
            continue;
        }
        let (post, id, number) = (post.clone(), id.clone(), body.number);
        body.view.snapshot(Area::Visible, move |picture| {
            post(Box::new(move |ui, _| {
                let reader = ui.reader_mut(win);
                let body = reader.bodies.views.get_mut(&id);
                if let Some(body) = body.filter(|body| body.number == number)
                    && reader.is_covered
                {
                    body.picture = picture;
                }
            }));
        });
    }
}

/// Gives the keyboard back to Rune, for a focus that is about to move within the window.
pub fn release_focus(ui: &Ui, win: WindowId) {
    let Some(reader) = ui.reader(win) else {
        return;
    };
    let bodies = &reader.bodies;
    let focused = bodies
        .views
        .values()
        .find(|body| Some(body.number) == bodies.focused);
    if let Some(body) = focused {
        body.view.release_focus();
    }
}
