//! The window by which a copy of a Chromium app finds the one that already runs.
//!
//! It is never shown. Its title is the app's folder. A second copy looks for it, sends it the
//! command line it was started with as `WM_COPYDATA`, and quits when the answer is not 0.

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GetMessageW,
    HWND_MESSAGE, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WNDCLASSEXW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Chromium's name for the class, which is part of what is looked for.
const CLASS: PCWSTR = w!("Chrome_MessageWindow");
/// `START`, in UTF-16 and with its end, as a second copy's message begins.
const START: [u8; 12] = *b"S\0T\0A\0R\0T\0\0\0";

thread_local! {
    /// Called for each copy that was turned away. A window's messages arrive on its own thread.
    static ON_LAUNCH: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// A window that stays open, answering on a thread of its own, until it is dropped.
pub struct LaunchWindow {
    /// The handle as a number: a pointer would keep this on one thread.
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl LaunchWindow {
    /// Whether an app that has this folder runs.
    pub fn is_open(folder: &Path) -> bool {
        // SAFETY: both strings outlive the call.
        unsafe {
            FindWindowExW(
                Some(HWND_MESSAGE),
                None,
                CLASS,
                &HSTRING::from(folder.as_os_str()),
            )
        }
        .is_ok()
    }

    pub fn open(folder: &Path, on_launch: impl Fn() + Send + 'static) -> io::Result<Self> {
        let title = HSTRING::from(folder.as_os_str());
        let (sender, opened) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("kisa-instance-lock".into())
            .spawn(move || {
                ON_LAUNCH.set(Some(Box::new(on_launch)));
                let window = create(&title);
                let is_open = window.is_ok();
                let _ = sender.send(window.map(|window| window.0 as isize));
                if is_open {
                    answer();
                }
            })?;
        let window = opened
            .recv()
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))??;

        Ok(Self {
            window,
            thread: Some(thread),
        })
    }

    pub fn is_answering(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for LaunchWindow {
    fn drop(&mut self) {
        // SAFETY: a message to a window that is gone fails, which the result says.
        let asked = unsafe {
            PostMessageW(
                Some(HWND(self.window as *mut _)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            )
        };

        if let (Ok(()), Some(thread)) = (asked, self.thread.take()) {
            let _ = thread.join();
        }
    }
}

fn create(title: &HSTRING) -> windows::core::Result<HWND> {
    // SAFETY: the strings and `class` outlive the calls that read them, and `receive` is a window
    // procedure.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or_default(),
            lpfnWndProc: Some(receive),
            hInstance: module,
            lpszClassName: CLASS,
            ..WNDCLASSEXW::default()
        };
        // It fails when this process has it already, and then there is nothing to do.
        RegisterClassExW(&raw const class);

        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            title,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module),
            None,
        )
    }
}

/// Runs until the window is closed.
fn answer() {
    let mut message = MSG::default();

    // SAFETY: `message` outlives both calls. 0 is the end, and -1 a failure.
    unsafe {
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&raw const message);
        }
    }
}

unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_COPYDATA => {
            // SAFETY: Windows passes a structure whose data lives until this returns. Any program
            // of the user can send one, so only its beginning is looked at, within its length.
            let is_launch = unsafe {
                (lparam.0 as *const COPYDATASTRUCT)
                    .as_ref()
                    .filter(|data| !data.lpData.is_null())
                    .is_some_and(|data| {
                        std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                            .starts_with(&START)
                    })
            };
            if is_launch {
                ON_LAUNCH.with_borrow(|on_launch| {
                    if let Some(on_launch) = on_launch {
                        on_launch();
                    }
                });
            }

            // Not 0: the other copy would take the mailbox from an app that did not want its call.
            LRESULT(1)
        }
        WM_CLOSE => {
            // SAFETY: this is the window's own thread.
            let _ = unsafe { DestroyWindow(window) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: it has no conditions.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: the arguments are the ones Windows gave.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// A mutex that programs of this session share by its name, held until it is dropped. It has to be
/// dropped by the thread that took it.
pub struct NamedMutex(HANDLE);

impl NamedMutex {
    /// `None` when another program keeps it for longer than `patience`.
    pub fn take(name: &str, patience: Duration) -> io::Result<Option<Self>> {
        let patience = u32::try_from(patience.as_millis()).unwrap_or(u32::MAX);

        // SAFETY: the name outlives the call, and the handle is closed once, here or on drop.
        unsafe {
            let mutex = CreateMutexW(None, false, &HSTRING::from(name))?;

            match WaitForSingleObject(mutex, patience) {
                WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Some(Self(mutex))),
                _ => {
                    let _ = CloseHandle(mutex);
                    Ok(None)
                }
            }
        }
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        // SAFETY: it is held, and used no more.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}
