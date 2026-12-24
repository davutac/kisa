//! The outside of the example on Windows: real input, as Windows delivers it, and WebView2's own
//! processes. It takes the pointer, the keyboard and the clipboard, so it wants a computer that
//! nobody is using, such as GitHub's.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2Controller, ICoreWebView2Environment,
};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
};
use windows::Win32::Foundation::{COLORREF, HGLOBAL, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateSolidBrush, DeleteObject, FillRect, GdiFlush, GetDC, GetPixel, ReleaseDC,
};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClientRect, SetCursorPos, SetForegroundWindow,
};
use windows::core::{HSTRING, PCWSTR, w};

const NOTCH: i32 = 120;
const UNICODE_TEXT: u32 = 13;

pub struct Window;

/// Where the message is in the window, as Rune last said.
pub static FRAME: Mutex<Option<[f32; 4]>> = Mutex::new(None);
static WATCHED: Mutex<usize> = Mutex::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mods {
    None,
    Command,
}

impl Mods {
    pub const fn empty() -> Self {
        Self::None
    }
}

pub fn window(_: &str) -> Window {
    Window
}

fn handle() -> HWND {
    // SAFETY: a plain call with a text that outlives it.
    unsafe { FindWindowW(None, &HSTRING::from(super::driver::TITLE)) }
        .expect("the example's window")
}

pub fn keep_in_front(_: &Window) {}

pub fn web_view(_: &Window) -> Option<()> {
    FRAME.lock().expect("a frame").map(|_| ())
}

pub fn describe(_: &Window) -> String {
    format!(
        "frame={:?} pages={:?}",
        FRAME.lock().expect("a frame"),
        processes("--type=renderer")
    )
}

pub fn message_frame(_: &Window) -> [f64; 4] {
    FRAME
        .lock()
        .expect("a frame")
        .expect("a message on screen")
        .map(f64::from)
}

pub fn focus_window() {
    // SAFETY: a plain call on a window of this process.
    let _ = unsafe { SetForegroundWindow(handle()) };
}

fn send(input: INPUT) {
    let size = i32::try_from(size_of::<INPUT>()).expect("a small size");
    // SAFETY: one input, whose size is given.
    let sent = unsafe { SendInput(&[input], size) };
    assert_eq!(sent, 1, "Windows took the input");
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) {
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                mouseData: data.cast_unsigned(),
                dwFlags: flags,
                ..MOUSEINPUT::default()
            },
        },
    });
}

fn keyboard(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) {
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..KEYBDINPUT::default()
            },
        },
    });
}

fn on_screen(x: f64, y: f64) -> POINT {
    let window = handle();
    // SAFETY: plain calls on a window of this process.
    unsafe {
        let scale = f64::from(GetDpiForWindow(window)) / 96.0;
        let mut at = POINT {
            x: (x * scale).round() as i32,
            y: (y * scale).round() as i32,
        };
        assert!(ClientToScreen(window, &mut at).as_bool());
        at
    }
}

pub fn hover(x: f64, y: f64) {
    let at = on_screen(x, y);
    // SAFETY: a plain call.
    unsafe { SetCursorPos(at.x, at.y) }.expect("the pointer moves");
}

pub fn click(_: &Window, x: f64, y: f64) {
    hover(x, y);
    mouse(MOUSEEVENTF_LEFTDOWN, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0);
}

pub fn drag(from: (f64, f64), to: (f64, f64)) {
    hover(from.0, from.1);
    mouse(MOUSEEVENTF_LEFTDOWN, 0);

    for step in 1..=4 {
        let part = f64::from(step) / 4.0;
        std::thread::sleep(std::time::Duration::from_millis(30));
        hover(
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        );
    }

    std::thread::sleep(std::time::Duration::from_millis(30));
    mouse(MOUSEEVENTF_LEFTUP, 0);
}

pub fn key(_: &Window, characters: &str, _: u16, mods: Mods) {
    let key = match characters {
        "\t" => VK_TAB,
        "\r" => VK_RETURN,
        other => VIRTUAL_KEY(u16::from(other.as_bytes()[0].to_ascii_uppercase())),
    };

    if mods == Mods::Command {
        keyboard(VK_CONTROL, KEYBD_EVENT_FLAGS::default());
    }

    keyboard(key, KEYBD_EVENT_FLAGS::default());
    keyboard(key, KEYEVENTF_KEYUP);

    if mods == Mods::Command {
        keyboard(VK_CONTROL, KEYEVENTF_KEYUP);
    }
}

/// Four notches of a wheel. The signs are the Mac's: down is negative, and so is right.
pub fn wheel(x: f64, y: f64, dx: f64, dy: f64) {
    let (flags, data) = if dx.abs() > dy.abs() {
        (MOUSEEVENTF_HWHEEL, if dx < 0.0 { NOTCH } else { -NOTCH })
    } else {
        (MOUSEEVENTF_WHEEL, if dy < 0.0 { -NOTCH } else { NOTCH })
    };
    hover(x, y);

    for _ in 0..4 {
        mouse(flags, data);
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

pub fn copied_text() -> Option<String> {
    // SAFETY: the text stays while the clipboard is open, and ends with a zero.
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(UNICODE_TEXT).ok().and_then(|data| {
            let data = HGLOBAL(data.0);
            let start = GlobalLock(data).cast::<u16>();

            if start.is_null() {
                return None;
            }

            let text = PCWSTR(start).to_string().ok();
            let _ = GlobalUnlock(data);
            text
        });
        let _ = CloseClipboard();
        text
    }
}

fn powershell(script: &str) -> String {
    let done = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .expect("PowerShell");
    String::from_utf8_lossy(&done.stdout).into_owned()
}

/// WebView2's processes below this one that were started with `argument`. With none it is the one
/// they all come from.
fn processes(argument: &str) -> Vec<u32> {
    let script = format!(
        "$all = Get-CimInstance Win32_Process -Filter \"Name = 'msedgewebview2.exe'\"; \
         $own = @($all | Where-Object {{ $_.ParentProcessId -eq {} }}); \
         $ids = @($own.ProcessId); \
         $below = @($all | Where-Object {{ $ids -contains $_.ParentProcessId }}); \
         if ('{argument}') {{ $below | Where-Object {{ $_.CommandLine -like '*{argument}*' }} | \
         ForEach-Object {{ $_.ProcessId }} }} else {{ $ids }}",
        std::process::id()
    );
    powershell(&script)
        .split_whitespace()
        .filter_map(|id| id.parse().ok())
        .collect()
}

fn end(processes: &[u32]) {
    for process in processes {
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &process.to_string()])
            .output();
    }
}

pub fn end_web_process(_: &Window) -> bool {
    let pages = processes("--type=renderer");
    end(&pages);
    !pages.is_empty()
}

/// Ends the process all others of WebView2 come from.
pub fn end_programs() {
    end(&processes(""));
}

pub fn watch(_: &Window) {
    *WATCHED.lock().expect("a count") = processes("--type=renderer").len();
}

/// WebView2 may keep an empty process ready for the next page.
pub fn watched_is_gone() -> bool {
    processes("--type=renderer").len() < *WATCHED.lock().expect("a count")
}

thread_local! {
    static OTHERS: RefCell<Vec<ICoreWebView2Controller>> = const { RefCell::new(Vec::new()) };
}

/// Loads `html` in a plain WebView2, with scripts and without any of Kisa's rules.
pub fn load_unprotected(_: &Window, html: String, _: Option<String>, directory: &Path) {
    let window = handle();
    let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment: Option<ICoreWebView2Environment>| {
            result?;
            let environment = environment.expect("an environment");
            let opened = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |result, controller: Option<ICoreWebView2Controller>| {
                    result?;
                    let controller = controller.expect("a controller");
                    // SAFETY: plain calls on the main thread.
                    unsafe {
                        // Beside the window, where it takes no input.
                        controller.SetBounds(RECT {
                            left: 5000,
                            top: 0,
                            right: 5600,
                            bottom: 512,
                        })?;
                        controller
                            .CoreWebView2()?
                            .NavigateToString(&HSTRING::from(html))?;
                    }
                    OTHERS.with_borrow_mut(|others| others.push(controller));
                    Ok(())
                },
            ));
            // SAFETY: as above.
            unsafe { environment.CreateCoreWebView2Controller(window, &opened) }
        },
    ));
    // SAFETY: called on the main thread, whose messages Rune takes in.
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(w!(""), &HSTRING::from(directory), None, &made)
    }
    .expect("WebView2 is installed");
}

pub fn drop_unprotected() {
    for controller in OTHERS.take() {
        // SAFETY: a plain call on the main thread.
        let _ = unsafe { controller.Close() };
    }
}

/// The colour that is on the screen at a point of the window.
pub fn colour(x: f64, y: f64) -> [u8; 3] {
    let at = on_screen(x, y);
    // SAFETY: plain calls; the screen's context is given back.
    let colour = unsafe {
        let screen = GetDC(None);
        let colour = GetPixel(screen, at.x, at.y);
        ReleaseDC(None, screen);
        colour.0
    };
    let [red, green, blue, _] = colour.to_le_bytes();
    [red, green, blue]
}

/// Fills the picture Windows itself keeps of the window, which is under all that Rune draws.
pub fn leave_old_picture([red, green, blue]: [u8; 3]) {
    let window = handle();
    // SAFETY: plain calls; the context and the brush are given back.
    unsafe {
        let mut whole = RECT::default();
        GetClientRect(window, &mut whole).expect("the window's size");
        let context = GetDC(Some(window));
        let brush = CreateSolidBrush(COLORREF(u32::from_le_bytes([red, green, blue, 0])));
        FillRect(context, &whole, brush);
        let _ = GdiFlush();
        let _ = DeleteObject(brush.into());
        ReleaseDC(Some(window), context);
    }
}

pub fn capture(_: &Window, file: &Path) {
    powershell(&format!(
        "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; \
         $all = [System.Windows.Forms.SystemInformation]::VirtualScreen; \
         $picture = New-Object System.Drawing.Bitmap $all.Width, $all.Height; \
         [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($all.Location, \
         [System.Drawing.Point]::Empty, $all.Size); $picture.Save('{}')",
        file.display()
    ));
}
