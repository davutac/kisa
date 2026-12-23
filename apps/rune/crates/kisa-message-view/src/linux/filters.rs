//! The compiled rules that keep messages off the network. The bindings leave these calls out.
#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::ptr::{NonNull, null_mut};
use std::rc::Rc;

use glib::object::ObjectType;
use glib::translate::ToGlibPtr;
use webkit2gtk::ffi::{
    WebKitUserContentFilter, WebKitUserContentFilterStore, webkit_user_content_filter_store_new,
    webkit_user_content_filter_store_save, webkit_user_content_filter_store_save_finish,
    webkit_user_content_filter_unref, webkit_user_content_manager_add_filter,
    webkit_user_content_manager_remove_all_filters,
};
use webkit2gtk::{UserContentManager, gio};

/// One compiled list, let go of with its last user.
pub struct Filter(NonNull<WebKitUserContentFilter>);

impl Filter {
    /// Puts this list in place of every other. Both happen before WebKit is told of the next load,
    /// so no load ever goes without one.
    pub fn apply(&self, manager: &UserContentManager) {
        // SAFETY: both objects are alive, and the manager takes a reference of its own.
        unsafe {
            webkit_user_content_manager_remove_all_filters(manager.as_ptr());
            webkit_user_content_manager_add_filter(manager.as_ptr(), self.0.as_ptr());
        }
    }
}

impl Drop for Filter {
    fn drop(&mut self) {
        // SAFETY: this is the reference `webkit_user_content_filter_store_save_finish` gave.
        unsafe { webkit_user_content_filter_unref(self.0.as_ptr()) }
    }
}

type Waiting = Box<dyn FnOnce(Option<Rc<Filter>>)>;

enum Slot {
    Waiting(Vec<Waiting>),
    Ready(Rc<Filter>),
    Failed,
}

/// The two lists, by whether images are allowed. A load that comes before its list is compiled
/// waits for it.
pub struct Filters {
    slots: [RefCell<Slot>; 2],
    asked: Cell<bool>,
}

impl Filters {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            slots: [
                RefCell::new(Slot::Waiting(Vec::new())),
                RefCell::new(Slot::Waiting(Vec::new())),
            ],
            asked: Cell::new(false),
        })
    }

    pub fn with(&self, images: bool, act: impl FnOnce(Option<Rc<Filter>>) + 'static) {
        let mut slot = self.slots[usize::from(images)].borrow_mut();
        let ready = match &mut *slot {
            Slot::Waiting(waiting) => return waiting.push(Box::new(act)),
            Slot::Ready(filter) => Some(Rc::clone(filter)),
            Slot::Failed => None,
        };
        drop(slot);
        act(ready);
    }

    /// Compiles both lists, once.
    pub fn install(
        self: &Rc<Self>,
        directory: &str,
        blocked: &str,
        images: &str,
        failed: impl Fn() + Clone + 'static,
    ) {
        if self.asked.replace(true) {
            return;
        }

        for (index, (name, rules)) in [("blocked", blocked), ("images", images)]
            .into_iter()
            .enumerate()
        {
            let filters = Rc::clone(self);
            let failed = failed.clone();

            compile(directory, name, rules, move |filter| {
                let filter = filter.map(Rc::new);

                if filter.is_none() {
                    failed();
                }

                let slot = match &filter {
                    Some(filter) => Slot::Ready(Rc::clone(filter)),
                    None => Slot::Failed,
                };

                if let Slot::Waiting(waiting) = filters.slots[index].replace(slot) {
                    for act in waiting {
                        act(filter.clone());
                    }
                }
            });
        }
    }
}

type Done = Box<dyn FnOnce(Option<Filter>)>;

fn compile(directory: &str, name: &str, rules: &str, done: impl FnOnce(Option<Filter>) + 'static) {
    unsafe extern "C" fn saved(
        store: *mut glib::gobject_ffi::GObject,
        result: *mut gio::ffi::GAsyncResult,
        data: glib::ffi::gpointer,
    ) {
        // SAFETY: `data` is the box handed over below, and GIO calls this once.
        let done = unsafe { Box::from_raw(data.cast::<Done>()) };
        let mut error = null_mut();
        // SAFETY: these are the store and result of the call below.
        let filter = unsafe {
            webkit_user_content_filter_store_save_finish(
                store.cast::<WebKitUserContentFilterStore>(),
                result,
                &raw mut error,
            )
        };

        if !error.is_null() {
            // SAFETY: a set error is ours to free.
            unsafe { glib::ffi::g_error_free(error) };
        }

        done(NonNull::new(filter).map(Filter));
    }

    let (Ok(directory), Ok(name)) = (CString::new(directory), CString::new(name)) else {
        return done(None);
    };
    let rules = glib::Bytes::from(rules.as_bytes());
    let done: Box<Done> = Box::new(Box::new(done));

    // SAFETY: WebKit copies the strings and references the bytes. The operation keeps the store, so
    // the reference made here can go at once.
    unsafe {
        let store = webkit_user_content_filter_store_new(directory.as_ptr());
        webkit_user_content_filter_store_save(
            store,
            name.as_ptr(),
            rules.to_glib_none().0,
            null_mut(),
            Some(saved),
            Box::into_raw(done).cast(),
        );
        glib::gobject_ffi::g_object_unref(store.cast());
    }
}
