//! All calls to WebView2, and the few to Windows around it.
//!
//! The page is drawn into a DirectComposition visual that Rune keeps under its canvas. It never
//! gets the pointer or the keyboard from Windows: Kisa passes both on through the DevTools
//! protocol, which also runs Kisa's scripts in a world of their own.
#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BasicAuthenticationRequestedEventHandler, CallDevToolsProtocolMethodCompletedHandler,
    CapturePreviewCompletedHandler, ClientCertificateRequestedEventHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DOMContentLoadedEventHandler,
    DevToolsProtocolEventReceivedEventHandler, DownloadStartingEventHandler,
    FocusChangedEventHandler, LaunchingExternalUriSchemeEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    ServerCertificateErrorDetectedEventHandler, WebResourceRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{IDCompositionDevice, IDCompositionVisual};
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, EnumThreadWindows, GetClientRect, GetForegroundWindow,
    IsWindow, IsWindowVisible, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{BOOL, HSTRING, IUnknown, Interface, PWSTR, Result, w};

use crate::document::Appearance;
use crate::gate::{Gate, Kind, Verdict};

/// Nothing is looked up, kept warm or reported in the background. And a message is drawn whatever
/// Windows thinks of the window it was made in.
const ARGUMENTS: &str = "--dns-prefetch-disable --disable-background-networking \
    --disable-domain-reliability --no-pings \
    --disable-features=msSmartScreenProtection,CalculateNativeWinOcclusion";
/// How many names of private profiles are in turn before the first is used again. What a profile
/// held is forgotten with the last view that used it, which takes a moment.
const PROFILES: usize = 32;

/// What a page tells the view it belongs to. All of it on the main thread.
pub(super) trait Owner {
    fn gate(&self) -> &Gate;
    /// The document last let go is there, though not all it loads.
    fn arrived(&self);
    /// It could not be shown.
    fn failed(&self);
    /// Kisa's scripts said something in this world.
    fn said(&self, world: i64, message: String);
    /// WebView2's process for this page ended, or that for all of them.
    fn ended(&self, all: bool);
}

enum Environment {
    New,
    Starting(Vec<Waiting>),
    Ready(ICoreWebView2Environment),
    /// There is no WebView2 on this computer.
    Missing,
}

type Waiting = Box<dyn FnOnce(Option<&ICoreWebView2Environment>)>;

thread_local! {
    static FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static ENVIRONMENT: RefCell<Environment> = const { RefCell::new(Environment::New) };
    static FREE_PROFILES: RefCell<VecDeque<usize>> = const { RefCell::new(VecDeque::new()) };
    static PROFILES_MADE: Cell<usize> = const { Cell::new(0) };
    static FIRST_PARENT: Cell<Option<HWND>> = const { Cell::new(None) };
}

pub(super) fn set_folder(folder: PathBuf) {
    FOLDER.set(Some(folder));
}

/// Starts WebView2's own processes, which takes longest of all.
pub(super) fn start() {
    with_environment(Box::new(|_| {}));
}

/// The processes ended. The next page starts them again.
pub(super) fn forget_environment() {
    ENVIRONMENT.with_borrow_mut(|environment| {
        if matches!(environment, Environment::Ready(_)) {
            *environment = Environment::New;
        }
    });
}

fn with_environment(act: Waiting) {
    let is_new = ENVIRONMENT.with_borrow(|environment| matches!(environment, Environment::New));

    if is_new {
        ENVIRONMENT.set(Environment::Starting(vec![act]));

        if create_environment().is_err() {
            environment_came(None);
        }

        return;
    }

    let ready = ENVIRONMENT.with_borrow_mut(|environment| match environment {
        Environment::Starting(waiting) => {
            waiting.push(act);
            None
        }
        Environment::Ready(ready) => Some((act, Some(ready.clone()))),
        Environment::New | Environment::Missing => Some((act, None)),
    });

    if let Some((act, environment)) = ready {
        act(environment.as_ref());
    }
}

fn create_environment() -> Result<()> {
    let folder = FOLDER
        .with_borrow(Clone::clone)
        .unwrap_or_else(|| std::env::temp_dir().join("kisa-message-view"));
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: the options are not shared yet.
    unsafe {
        options.set_additional_browser_arguments(ARGUMENTS.to_owned());
        // Reports of a crash go to Microsoft otherwise, with parts of a message in them.
        options.set_is_custom_crash_reporting_enabled(true);
        options.set_are_browser_extensions_enabled(false);
        options.set_scroll_bar_style(COREWEBVIEW2_SCROLLBAR_STYLE_FLUENT_OVERLAY);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        |result, environment: Option<ICoreWebView2Environment>| {
            environment_came(environment.filter(|_| result.is_ok()));
            Ok(())
        },
    ));

    // SAFETY: called on the main thread, whose messages Rune takes in.
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            None,
            &HSTRING::from(folder.as_path()),
            &options,
            &handler,
        )
    }
}

fn environment_came(environment: Option<ICoreWebView2Environment>) {
    let next = match &environment {
        Some(environment) => Environment::Ready(environment.clone()),
        None => Environment::Missing,
    };

    if let Environment::Starting(waiting) = ENVIRONMENT.replace(next) {
        for act in waiting {
            act(environment.as_ref());
        }
    }
}

/// The name of a private profile that no other page has now.
struct Profile(usize);

impl Profile {
    fn take() -> Self {
        let free = FREE_PROFILES.with_borrow_mut(|free| {
            if PROFILES_MADE.get() >= PROFILES {
                free.pop_front()
            } else {
                None
            }
        });

        Self(free.unwrap_or_else(|| {
            let next = PROFILES_MADE.get() + 1;
            PROFILES_MADE.set(next);
            next
        }))
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // The thread may be ending.
        let _ = FREE_PROFILES.try_with(|free| free.borrow_mut().push_back(self.0));
    }
}

pub(super) struct Browser {
    environment: ICoreWebView2Environment,
    composition: ICoreWebView2CompositionController,
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
    parent: Cell<HWND>,
    /// The navigation that was let go last.
    going: Rc<Cell<u64>>,
    /// Given back once the page is closed.
    _name: Profile,
}

impl Browser {
    /// `done` gets `None` where there is no WebView2, or one too old to keep a message in.
    pub fn open(owner: Weak<dyn Owner>, done: impl FnOnce(Option<Self>) + 'static) {
        with_environment(Box::new(move |environment| {
            let Some(environment) = environment else {
                return done(None);
            };
            let done = Rc::new(Cell::new(Some(done)));
            let after = Rc::clone(&done);

            if create(environment, owner, move |browser| {
                if let Some(done) = after.take() {
                    done(browser);
                }
            })
            .is_err()
                && let Some(done) = done.take()
            {
                done(None);
            }
        }));
    }

    pub fn go(&self, address: &str) -> bool {
        // SAFETY: plain calls on the main thread, as in all of this type.
        unsafe {
            // What images left behind. They come from others than the message's own address, whose
            // cookies are refused already.
            if let Ok(web) = self.web.cast::<ICoreWebView2_2>()
                && let Ok(cookies) = web.CookieManager()
            {
                let _ = cookies.DeleteAllCookies();
            }

            self.web.Navigate(&HSTRING::from(address)).is_ok()
        }
    }

    /// Calls a method of the DevTools protocol. `done` gets its result, or `None` if it failed.
    pub fn ask(
        &self,
        method: &str,
        parameters: &Value,
        done: impl FnOnce(Option<Value>) + 'static,
    ) {
        let done = Rc::new(Cell::new(Some(done)));
        let after = Rc::clone(&done);
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, value| {
                if let Some(done) = after.take() {
                    let value = result.ok().and_then(|()| serde_json::from_str(&value).ok());
                    done(value);
                }
                Ok(())
            }));
        // SAFETY: as above; WebView2 copies the texts.
        let asked = unsafe {
            self.web.CallDevToolsProtocolMethod(
                &HSTRING::from(method),
                &HSTRING::from(parameters.to_string()),
                &handler,
            )
        };

        if asked.is_err()
            && let Some(done) = done.take()
        {
            done(None);
        }
    }

    pub fn tell(&self, method: &str, parameters: &Value) {
        self.ask(method, parameters, |_| {});
    }

    /// In pixels, of which `scale` make one of the page's.
    pub fn set_size(&self, width: u32, height: u32, scale: f32) {
        let bounds = RECT {
            left: 0,
            top: 0,
            right: width.cast_signed(),
            bottom: height.cast_signed(),
        };
        // SAFETY: as above.
        unsafe {
            if let Ok(controller) = self.controller.cast::<ICoreWebView2Controller3>() {
                let _ = controller.SetRasterizationScale(f64::from(scale));
            }

            let _ = self.controller.SetBounds(bounds);
        }
    }

    /// Told to the page and not to its profile, whose change may come after the message.
    pub fn set_look(&self, look: Appearance) {
        let scheme = match look {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        };
        self.tell(
            "Emulation.setEmulatedMedia",
            &json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] }),
        );
    }

    pub fn set_backdrop(&self, [red, green, blue]: [u8; 3]) {
        // SAFETY: as above.
        unsafe {
            if let Ok(controller) = self.controller.cast::<ICoreWebView2Controller2>() {
                let _ = controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    R: red,
                    G: green,
                    B: blue,
                });
            }
        }
    }

    /// Draws the page into a visual of Rune's, in the window that is this high in pixels.
    pub fn show_in(&self, visual: *mut c_void, device: *mut c_void, window_height: i32) -> bool {
        // SAFETY: Rune hands out its live visual and the device that made it, which it owns for
        // longer than this call; both are only borrowed here.
        unsafe {
            let (Some(visual), Some(device)) = (
                IDCompositionVisual::from_raw_borrowed(&visual),
                IDCompositionDevice::from_raw_borrowed(&device),
            ) else {
                return false;
            };

            if let Some(parent) = window(window_height)
                && parent != self.parent.get()
                && self.controller.SetParentWindow(parent).is_ok()
            {
                self.parent.set(parent);
            }

            self.composition.SetRootVisualTarget(visual).is_ok() && device.Commit().is_ok()
        }
    }

    pub fn describe(&self) -> String {
        let mut is_visible = BOOL::default();
        let mut bounds = RECT::default();
        // SAFETY: as above.
        let (version, is_parent_visible) = unsafe {
            let _ = self.controller.IsVisible(&mut is_visible);
            let _ = self.controller.Bounds(&mut bounds);
            (
                text(|to| self.environment.BrowserVersionString(to)),
                IsWindowVisible(self.parent.get()),
            )
        };

        format!(
            "WebView2 {}, visible: {}, in a visible window: {}, {}x{}",
            version.unwrap_or_default(),
            is_visible.as_bool(),
            is_parent_visible.as_bool(),
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
        )
    }

    /// The window it was in is gone, and the page with it.
    pub fn has_lost_window(&self) -> bool {
        // SAFETY: any value may be asked about.
        !unsafe { IsWindow(Some(self.parent.get())) }.as_bool()
    }

    /// A PNG picture of the page as it stands.
    pub fn picture(&self, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
        // SAFETY: as above. The stream is memory that belongs to it.
        let Some(stream) = (unsafe { SHCreateMemStream(None) }) else {
            return done(None);
        };
        let done = Rc::new(Cell::new(Some(done)));
        let after = Rc::clone(&done);
        let drawn = stream.clone();
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
            if let Some(done) = after.take() {
                done(result.and_then(|()| read(&drawn)).ok());
            }
            Ok(())
        }));
        // SAFETY: as above.
        let asked = unsafe {
            self.web.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            )
        };

        if asked.is_err()
            && let Some(done) = done.take()
        {
            done(None);
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // SAFETY: as above. Nothing is reported once it is closed.
        unsafe {
            let _ = self.composition.SetRootVisualTarget(None::<&IUnknown>);
            let _ = self.controller.Close();
        }
    }
}

fn create(
    environment: &ICoreWebView2Environment,
    owner: Weak<dyn Owner>,
    done: impl FnOnce(Option<Browser>) + 'static,
) -> Result<()> {
    let parent = first_parent()?;
    let name = Profile::take();
    let maker: ICoreWebView2Environment10 = environment.cast()?;
    let environment = environment.clone();
    // SAFETY: plain calls on the main thread.
    unsafe {
        let options = maker.CreateCoreWebView2ControllerOptions()?;
        options.SetProfileName(&HSTRING::from(format!("message-{}", name.0)))?;
        // Kept in memory only, and apart from every other message.
        options.SetIsInPrivateModeEnabled(true)?;
        let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
            move |result, composition| {
                let browser = result
                    .and_then(|()| composition.ok_or_else(|| E_FAIL.into()))
                    .and_then(|made| set_up(environment, made, parent, name, &owner));
                done(browser.ok());
                Ok(())
            },
        ));
        maker.CreateCoreWebView2CompositionControllerWithOptions(parent, &options, &handler)
    }
}

/// Everything that keeps a message in. If any of it cannot be had, there is no page.
fn set_up(
    environment: ICoreWebView2Environment,
    composition: ICoreWebView2CompositionController,
    parent: HWND,
    name: Profile,
    owner: &Weak<dyn Owner>,
) -> Result<Browser> {
    // SAFETY: plain calls on the main thread, on objects WebView2 has just made.
    unsafe {
        let controller: ICoreWebView2Controller = composition.cast()?;
        let web = controller.CoreWebView2()?;
        let profile = web.cast::<ICoreWebView2_13>()?.Profile()?;
        // Made first, so that it is closed if anything below fails.
        let browser = Browser {
            environment,
            composition,
            controller,
            web,
            parent: Cell::new(parent),
            going: Rc::default(),
            _name: name,
        };
        let mut is_private = BOOL::default();
        profile.IsInPrivateModeEnabled(&mut is_private)?;

        if !is_private.as_bool() {
            return Err(E_FAIL.into());
        }

        let settings = browser.web.Settings()?;
        // The message's scripts only: Kisa's run in another world, where this does not count.
        settings.SetIsScriptEnabled(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        settings
            .cast::<ICoreWebView2Settings3>()?
            .SetAreBrowserAcceleratorKeysEnabled(false)?;
        let saves: ICoreWebView2Settings4 = settings.cast()?;
        saves.SetIsPasswordAutosaveEnabled(false)?;
        saves.SetIsGeneralAutofillEnabled(false)?;
        settings
            .cast::<ICoreWebView2Settings5>()?
            .SetIsPinchZoomEnabled(false)?;
        settings
            .cast::<ICoreWebView2Settings6>()?
            .SetIsSwipeNavigationEnabled(false)?;
        // It would tell Microsoft of every address.
        settings
            .cast::<ICoreWebView2Settings8>()?
            .SetIsReputationCheckingRequired(false)?;

        // Files dropped on a message belong to Rune, which may attach them to a draft.
        browser
            .controller
            .cast::<ICoreWebView2Controller4>()?
            .SetAllowExternalDrop(false)?;
        let scaled: ICoreWebView2Controller3 = browser.controller.cast()?;
        scaled.SetShouldDetectMonitorScaleChanges(false)?;
        scaled.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS)?;

        guard(&browser, owner)?;
        listen(&browser, owner)?;
        // It takes after the window it was made in, which is never seen. A page that is not visible
        // draws nothing, and hears of no new width.
        browser.controller.SetIsVisible(true)?;
        Ok(browser)
    }
}

/// Answers all WebView2 asks about where the page may go and what it may load.
///
/// # Safety
/// On the main thread.
unsafe fn guard(browser: &Browser, owner: &Weak<dyn Owner>) -> Result<()> {
    let web = &browser.web;
    let mut token = 0;
    // SAFETY: plain calls; the arguments of a handler live as long as it runs.
    unsafe {
        let asked = owner.clone();
        let going = Rc::clone(&browser.going);
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, event| {
                let Some(event) = event else { return Ok(()) };
                // Refused unless all below comes to the end.
                event.SetCancel(true)?;
                let url = text(|to| event.Uri(to))?;
                let mut is_redirected = BOOL::default();
                event.IsRedirected(&mut is_redirected)?;
                let mut id = 0;
                event.NavigationId(&mut id)?;

                if let Some(owner) = asked.upgrade()
                    && owner.gate().may_go(&url, is_redirected.as_bool())
                {
                    going.set(id);
                    event.SetCancel(false)?;
                }

                Ok(())
            })),
            &mut token,
        )?;
        web.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, event| match event {
                Some(event) => event.SetCancel(true),
                None => Ok(()),
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, event| match event {
                Some(event) => event.SetHandled(true),
                None => Ok(()),
            })),
            &mut token,
        )?;
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, event| match event {
                Some(event) => event.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY),
                None => Ok(()),
            })),
            &mut token,
        )?;
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, event| match event {
                Some(event) => {
                    event.SetCancel(true)?;
                    event.SetHandled(true)
                }
                None => Ok(()),
            })),
            &mut token,
        )?;
        // An image that asks for a name and password gets neither.
        web.cast::<ICoreWebView2_10>()?
            .add_BasicAuthenticationRequested(
                &BasicAuthenticationRequestedEventHandler::create(Box::new(
                    |_, event| match event {
                        Some(event) => event.SetCancel(true),
                        None => Ok(()),
                    },
                )),
                &mut token,
            )?;
        // Nor one that wants to know who the reader is by a certificate, which Windows would ask
        // the reader to choose.
        web.cast::<ICoreWebView2_5>()?
            .add_ClientCertificateRequested(
                &ClientCertificateRequestedEventHandler::create(Box::new(|_, event| match event {
                    Some(event) => {
                        event.SetCancel(true)?;
                        event.SetHandled(true)
                    }
                    None => Ok(()),
                })),
                &mut token,
            )?;
        web.cast::<ICoreWebView2_14>()?
            .add_ServerCertificateErrorDetected(
                &ServerCertificateErrorDetectedEventHandler::create(Box::new(
                    |_, event| match event {
                        Some(event) => {
                            event.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL)
                        }
                        None => Ok(()),
                    },
                )),
                &mut token,
            )?;
        web.cast::<ICoreWebView2_18>()?
            .add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, event| match event {
                    Some(event) => event.SetCancel(true),
                    None => Ok(()),
                })),
                &mut token,
            )?;

        // Every kind of request, from workers too, though no message can have one.
        web.cast::<ICoreWebView2_22>()?
            .AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        let asked = owner.clone();
        let environment = browser.environment.clone();
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, event| match event {
                Some(event) => answer(&environment, &asked, &event),
                None => Ok(()),
            })),
            &mut token,
        )
    }
}

/// Answers one request. It goes out only where the gate said so, not where asking it failed.
///
/// # Safety
/// On the main thread, while the event is raised.
unsafe fn answer(
    environment: &ICoreWebView2Environment,
    owner: &Weak<dyn Owner>,
    event: &ICoreWebView2WebResourceRequestedEventArgs,
) -> Result<()> {
    // SAFETY: plain calls; the stream owns a copy of the document.
    unsafe {
        match verdict(owner, event).unwrap_or(Verdict::Refuse) {
            Verdict::Allow => Ok(()),
            Verdict::Serve { html, headers } => {
                let document = SHCreateMemStream(Some(html.as_bytes()));
                event.SetResponse(&environment.CreateWebResourceResponse(
                    document.as_ref(),
                    200,
                    w!("OK"),
                    &HSTRING::from(headers),
                )?)
            }
            Verdict::Refuse => event.SetResponse(&environment.CreateWebResourceResponse(
                None,
                403,
                w!("Forbidden"),
                w!(""),
            )?),
        }
    }
}

/// # Safety
/// As [`answer`].
unsafe fn verdict(
    owner: &Weak<dyn Owner>,
    event: &ICoreWebView2WebResourceRequestedEventArgs,
) -> Result<Verdict> {
    // SAFETY: plain calls.
    unsafe {
        let request = event.Request()?;
        let url = text(|to| request.Uri(to))?;
        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
        event.ResourceContext(&mut context)?;
        let kind = match context {
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => Kind::Document,
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => Kind::Image,
            _ => Kind::Other,
        };
        let verdict = owner
            .upgrade()
            .map_or(Verdict::Refuse, |owner| owner.gate().request(&url, kind));

        if verdict == Verdict::Allow {
            let headers = request.Headers()?;

            for name in [w!("Cookie"), w!("Referer"), w!("Origin")] {
                // It fails where there is none.
                let _ = headers.RemoveHeader(name);
            }
        }

        Ok(verdict)
    }
}

/// # Safety
/// On the main thread.
unsafe fn listen(browser: &Browser, owner: &Weak<dyn Owner>) -> Result<()> {
    let web = &browser.web;
    let mut token = 0;
    // SAFETY: plain calls; the arguments of a handler live as long as it runs.
    unsafe {
        let told = owner.clone();
        let going = Rc::clone(&browser.going);
        web.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
            &DOMContentLoadedEventHandler::create(Box::new(move |_, event| {
                let Some(event) = event else { return Ok(()) };
                let mut id = 0;
                event.NavigationId(&mut id)?;

                if id == going.get()
                    && let Some(owner) = told.upgrade()
                {
                    owner.arrived();
                }

                Ok(())
            })),
            &mut token,
        )?;
        let told = owner.clone();
        let going = Rc::clone(&browser.going);
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, event| {
                let Some(event) = event else { return Ok(()) };
                let mut id = 0;
                event.NavigationId(&mut id)?;
                let mut is_success = BOOL::default();
                event.IsSuccess(&mut is_success)?;
                let mut why = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                event.WebErrorStatus(&mut why)?;

                if id == going.get()
                    && !is_success.as_bool()
                    // The next message was already on its way.
                    && why != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
                    && let Some(owner) = told.upgrade()
                {
                    owner.failed();
                }

                Ok(())
            })),
            &mut token,
        )?;
        let told = owner.clone();
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, event| {
                let Some(event) = event else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                event.ProcessFailedKind(&mut kind)?;
                let all = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                let own = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE;

                if (all || own)
                    && let Some(owner) = told.upgrade()
                {
                    owner.ended(all);
                }

                Ok(())
            })),
            &mut token,
        )?;
        let told = owner.clone();
        web.GetDevToolsProtocolEventReceiver(w!("Runtime.bindingCalled"))?
            .add_DevToolsProtocolEventReceived(
                &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let event = text(|to| event.ParameterObjectAsJson(to))?;

                    if let Ok(event) = serde_json::from_str::<Value>(&event)
                        && let Some(world) = event["executionContextId"].as_i64()
                        && let Some(message) = event["payload"].as_str()
                        && let Some(owner) = told.upgrade()
                    {
                        owner.said(world, message.to_owned());
                    }

                    Ok(())
                })),
                &mut token,
            )?;
        // The keyboard stays with Rune.
        browser.controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(|controller, _| {
                if let Some(controller) = controller {
                    let mut parent = HWND::default();
                    controller.ParentWindow(&mut parent)?;
                    let _ = SetFocus(Some(parent));
                }

                Ok(())
            })),
            &mut token,
        )
    }
}

/// # Safety
/// `get` stores a text that is the caller's, as WebView2's properties do.
unsafe fn text(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<String> {
    let mut text = PWSTR::null();
    get(&mut text)?;
    Ok(take_pwstr(text))
}

fn read(stream: &IStream) -> Result<Vec<u8>> {
    // SAFETY: the buffer is as long as is said.
    unsafe {
        let mut about = STATSTG::default();
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0; usize::try_from(about.cbSize).unwrap_or(0)];
        let mut filled = 0;

        while filled < bytes.len() {
            let rest = &mut bytes[filled..];
            let mut count = 0;
            let length = u32::try_from(rest.len()).unwrap_or(u32::MAX);
            stream
                .Read(rest.as_mut_ptr().cast(), length, Some(&mut count))
                .ok()?;

            if count == 0 {
                return Err(E_FAIL.into());
            }

            filled += count as usize;
        }

        Ok(bytes)
    }
}

/// A window that is never seen, for pages that are measured before they are in one.
fn first_parent() -> Result<HWND> {
    if let Some(window) = FIRST_PARENT.get() {
        return Ok(window);
    }

    // SAFETY: the class and the window belong to this thread and stay for as long as it runs.
    let window = unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(only_default),
            hInstance: module.into(),
            lpszClassName: w!("KisaMessages"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class.lpszClassName,
            w!(""),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )?
    };
    FIRST_PARENT.set(Some(window));
    Ok(window)
}

extern "system" fn only_default(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
) -> LRESULT {
    // SAFETY: Windows calls this with what it is to be given.
    unsafe { DefWindowProcW(window, message, first, second) }
}

/// The window of Rune's that a message of this window height is in. Rune does not tell; where two
/// are equally high it is the one in front.
fn window(height: i32) -> Option<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: the list outlives the call, which hands it to `add` and no one else.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(add),
            LPARAM(std::ptr::from_mut(&mut found) as isize),
        );
        let front = GetForegroundWindow();

        found.into_iter().min_by_key(|window| {
            let mut client = RECT::default();
            let _ = GetClientRect(*window, &mut client);
            ((client.bottom - height).abs(), *window != front)
        })
    }
}

extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the one `window` passed on, and this thread is the only one to use it.
    unsafe {
        if IsWindowVisible(window).as_bool() {
            (*(list.0 as *mut Vec<HWND>)).push(window);
        }
    }

    true.into()
}
