//! Answers WebKit's questions about a message and receives what the setup script reports.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::DynBlock;
use kisa_message_view::navigation::{Decision, Request, decide};
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSURL};
use objc2_web_kit::{
    WKFrameInfo, WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKNavigationResponse, WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters,
    WKScriptMessage, WKScriptMessageHandler, WKUIDelegate, WKUserContentController, WKWebView,
    WKWebViewConfiguration, WKWebpagePreferences, WKWindowFeatures,
};

use super::{page, values};
use crate::event::{Event, Failure, Link};
use crate::state::State;

pub(super) struct Ivars {
    state: Rc<State>,
    /// Weak: WebKit's configuration owns this object as its message handler.
    web: RefCell<Weak<WKWebView>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the type does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KisaMessageDelegate"]
    #[ivars = Ivars]
    pub(super) struct Delegate;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the signatures are the protocol's own, as objc2-web-kit declares them.
    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:preferences:decisionHandler:))]
        fn decide_navigation(
            &self,
            _web: &WKWebView,
            action: &WKNavigationAction,
            preferences: &WKWebpagePreferences,
            answer: &DynBlock<dyn Fn(WKNavigationActionPolicy, NonNull<WKWebpagePreferences>)>,
        ) {
            // SAFETY: plain property access on objects WebKit passed in, on the main thread.
            unsafe { preferences.setAllowsContentJavaScript(false) };
            answer.call((self.decide(action), NonNull::from(preferences)));
        }

        // A message comes from a string. A response means something was fetched to replace it.
        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _web: &WKWebView,
            _response: &WKNavigationResponse,
            answer: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            answer.call((WKNavigationResponsePolicy::Cancel,));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, _web: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.ivars().state.showing.set(true);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_ended(&self, _web: &WKWebView) {
            let state = &self.ivars().state;
            let again = state.crashed();
            let web = self.ivars().web.borrow().load();

            match web {
                Some(web) if again => page::show(&web, state),
                _ => state.emit(Event::Failed(Failure::Crashed)),
            }
        }
    }

    // SAFETY: as above.
    unsafe impl WKUIDelegate for Delegate {
        // Links that ask for a new window were answered in `decide_navigation`. Nothing else may
        // open one.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_window(
            &self,
            _web: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            _action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            None
        }

        // `<input type="file">` in a message gets no file.
        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            _web: &WKWebView,
            _parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            answer: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            answer.call((std::ptr::null_mut(),));
        }
    }

    // SAFETY: as above.
    unsafe impl WKScriptMessageHandler for Delegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn received(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: plain property access on the main thread.
            let body = unsafe { message.body() };

            if let Some(message) = values::from_message(&body) {
                self.ivars().state.receive(&message);

                if let Some(web) = self.ivars().web.borrow().load() {
                    page::await_drawing(&web, &self.ivars().state);
                }
            }
        }
    }
);

impl Delegate {
    pub fn new(state: Rc<State>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            state,
            web: RefCell::new(Weak::default()),
        });

        // SAFETY: the ivars are set, and NSObject's `init` has the signature used here.
        unsafe { msg_send![super(this), init] }
    }

    pub fn attach(&self, web: &Retained<WKWebView>) {
        *self.ivars().web.borrow_mut() = Weak::from_retained(web);
        // SAFETY: WebKit keeps both delegates weakly; `Page` owns this object for as long as it
        // owns the view.
        unsafe {
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            web.setUIDelegate(Some(ProtocolObject::from_ref(self)));
        }
    }

    fn decide(&self, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        let state = &self.ivars().state;
        // SAFETY: plain property access on the main thread.
        let (url, kind, replaces_message) = unsafe {
            (
                action.request().URL().and_then(|url| url.absoluteString()),
                action.navigationType(),
                action
                    .targetFrame()
                    .is_some_and(|frame| frame.isMainFrame()),
            )
        };
        let url = url.map(|url| url.to_string()).unwrap_or_default();

        match decide(Request {
            url: &url,
            pressed_link: kind == WKNavigationType::LinkActivated,
            replaces_message,
            load_expected: state.loads_expected.get() > 0 && kind == WKNavigationType::Other,
        }) {
            Decision::Allow => {
                state
                    .loads_expected
                    .set(state.loads_expected.get().saturating_sub(1));
                WKNavigationActionPolicy::Allow
            }
            Decision::Report(url) => {
                state.emit(Event::LinkActivated(Link::new(url)));
                WKNavigationActionPolicy::Cancel
            }
            Decision::Refuse => WKNavigationActionPolicy::Cancel,
        }
    }
}
