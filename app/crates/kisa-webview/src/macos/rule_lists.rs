//! The two compiled rule lists, shared by every message view in the process.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::{NSError, NSString, NSURL};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};

use crate::document::Images;
use crate::rules::content_rules;

type List = Retained<WKContentRuleList>;
type Waiting = Box<dyn FnOnce(Option<List>)>;

enum Slot {
    /// Not asked for yet, or the last attempt failed and the next one starts over.
    Empty,
    Compiling(Vec<Waiting>),
    Ready(List),
}

thread_local! {
    static BLOCKED: Rc<RefCell<Slot>> = Rc::new(RefCell::new(Slot::Empty));
    static HTTPS_IMAGES: Rc<RefCell<Slot>> = Rc::new(RefCell::new(Slot::Empty));
    static DIRECTORY: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Where WebKit keeps the compiled lists. They hold only Kisa's rules, nothing about mail.
pub(super) fn set_directory(directory: PathBuf) {
    DIRECTORY.with(|cell| *cell.borrow_mut() = Some(directory));
}

/// Calls `done` with the list, at once when it is compiled already, or with `None` when WebKit
/// refused it. A message must not be loaded then.
///
/// Lists are compiled once per run instead of looked up from an earlier one, so a list left by a
/// version of Kisa with other rules is never used.
pub(super) fn with(
    images: Images,
    mtm: MainThreadMarker,
    done: impl FnOnce(Option<List>) + 'static,
) {
    let slot = match images {
        Images::Blocked => BLOCKED.with(Rc::clone),
        Images::AllowedOverHttps => HTTPS_IMAGES.with(Rc::clone),
    };

    {
        let mut current = slot.borrow_mut();

        match &mut *current {
            Slot::Ready(list) => {
                let list = list.clone();
                drop(current);
                return done(Some(list));
            }
            Slot::Compiling(waiting) => return waiting.push(Box::new(done)),
            Slot::Empty => *current = Slot::Compiling(vec![Box::new(done)]),
        }
    }

    compile(images, mtm, move |list| {
        let next = list.clone().map_or(Slot::Empty, Slot::Ready);
        let previous = slot.replace(next);

        if let Slot::Compiling(waiting) = previous {
            for done in waiting {
                done(list.clone());
            }
        }
    });
}

fn compile(images: Images, mtm: MainThreadMarker, done: impl FnOnce(Option<List>) + 'static) {
    let Some(store) = store(mtm) else {
        return done(None);
    };
    let name = match images {
        Images::Blocked => "kisa-blocked",
        Images::AllowedOverHttps => "kisa-https-images",
    };
    let done = RefCell::new(Some(done));
    let handler = RcBlock::new(move |list: *mut WKContentRuleList, _: *mut NSError| {
        // SAFETY: WebKit passes a valid list or null, and retaining keeps it past this call.
        let list = unsafe { Retained::retain(list) };

        if let Some(done) = done.borrow_mut().take() {
            done(list);
        }
    });

    // SAFETY: called on the main thread, which `mtm` proves; WebKit copies the block.
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str(name)),
            Some(&NSString::from_str(content_rules(images))),
            Some(&handler),
        );
    }
}

fn store(mtm: MainThreadMarker) -> Option<Retained<WKContentRuleListStore>> {
    let directory = DIRECTORY.with(|cell| cell.borrow().clone());

    // SAFETY: both constructors are called on the main thread, which `mtm` proves.
    unsafe {
        match directory {
            Some(directory) => {
                let url = NSURL::from_directory_path(directory)?;
                WKContentRuleListStore::storeWithURL(Some(&url), mtm)
            }
            None => WKContentRuleListStore::defaultStore(mtm),
        }
    }
}
