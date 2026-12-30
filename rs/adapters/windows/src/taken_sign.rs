//! An orange frame, for a moment, around what a program has taken a picture of: the user
//! sees each time that it happens, and of what.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use capslockx_core::platform::Area;
use windows::core::{w, Result as ComResult, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateSolidBrush, DeleteObject, SetWindowRgn, RGN_DIFF,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, RegisterClassW,
    SetLayeredWindowAttributes, ShowWindow, LWA_ALPHA, MSG, PM_REMOVE, SW_SHOWNOACTIVATE,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

const SHOWN: Duration = Duration::from_millis(800);
/// A picture of the screen waits so long for a frame to go, because the user has to see it.
const LEAST: Duration = Duration::from_millis(300);
/// So many at once. One more waits for the first of them, as above.
const MOST: usize = 6;
const WIDTH: i32 = 4;
/// The orange of the dot on the icon, with blue in front.
const ORANGE: COLORREF = COLORREF(0x00_95_ff);
const CLASS: PCWSTR = w!("CapsLockXTaken");

struct Sign {
    since: Instant,
    /// It goes when this does.
    stay: Sender<()>,
    thread: JoinHandle<()>,
}

fn signs() -> MutexGuard<'static, Vec<Sign>> {
    static SIGNS: Mutex<Vec<Sign>> = Mutex::new(Vec::new());
    SIGNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Returns at once, unless there are many of them.
pub fn show(area: Area) {
    let mut signs = signs();
    signs.retain(|sign| !sign.thread.is_finished());
    if signs.len() >= MOST {
        take_down(signs.remove(0));
    }
    let (stay, asked) = channel();
    signs.push(Sign {
        since: Instant::now(),
        stay,
        thread: thread::spawn(move || be_there(area, asked)),
    });
}

/// Returns when there is none any more, so that none is in the next picture of the screen.
pub fn hide() {
    let up = std::mem::take(&mut *signs());
    if up.is_empty() {
        return;
    }
    up.into_iter().for_each(take_down);
    // The next picture of the screen comes without them. Also without one that has just gone
    // by itself.
    let _ = unsafe { DwmFlush() };
}

fn take_down(sign: Sign) {
    let Sign {
        since,
        stay,
        thread,
    } = sign;
    if !thread.is_finished() {
        thread::sleep(LEAST.saturating_sub(since.elapsed()));
    }
    drop(stay);
    let _ = thread.join();
}

fn be_there(area: Area, asked: Receiver<()>) {
    let Ok(window) = put_up(area) else { return };
    let until = Instant::now() + SHOWN;
    let mut message = MSG::default();
    while Instant::now() < until {
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
        if asked.recv_timeout(Duration::from_millis(15)) != Err(RecvTimeoutError::Timeout) {
            break;
        }
    }
    let _ = unsafe { DestroyWindow(window) };
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    DefWindowProcW(window, message, wide, long)
}

/// It takes no focus and lets every click through.
fn put_up((x, y, w, h): Area) -> ComResult<HWND> {
    static CLASS_IS_KNOWN: Once = Once::new();
    unsafe {
        let program = GetModuleHandleW(None)?;
        CLASS_IS_KNOWN.call_once(|| {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: program.into(),
                hbrBackground: CreateSolidBrush(ORANGE),
                lpszClassName: CLASS,
                ..Default::default()
            });
        });
        let how =
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let window = CreateWindowExW(
            how,
            CLASS,
            w!(""),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            program,
            None,
        )?;
        let frame = CreateRectRgn(0, 0, w, h);
        let middle = CreateRectRgn(WIDTH, WIDTH, w - WIDTH, h - WIDTH);
        CombineRgn(frame, frame, middle, RGN_DIFF);
        let _ = DeleteObject(middle);
        // From now on the frame belongs to the window.
        SetWindowRgn(window, frame, false);
        SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(window)
    }
}
