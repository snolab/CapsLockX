//! What clx tells the user for a moment, without a click or the focus: an orange frame around
//! what a program has taken a picture of, or a few words.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use capslockx_core::platform::Area;
use windows::core::{w, Result as ComResult, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CombineRgn, CreateFontW, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush,
    DeleteObject, DrawTextW, EndPaint, GetDC, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow,
    ReleaseDC, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CALCRECT, DT_EDITCONTROL, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_WORDBREAK, FW_SEMIBOLD, HDC, HFONT, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY, OUT_DEFAULT_PRECIS, PAINTSTRUCT, RGN_DIFF, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetForegroundWindow, GetWindowTextW, PeekMessageW, RegisterClassW, SetLayeredWindowAttributes,
    SetWindowPos, ShowWindow, HWND_TOPMOST, LWA_ALPHA, MSG, PM_REMOVE, SWP_NOACTIVATE,
    SW_SHOWNOACTIVATE, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// One that has to go for another one, or for a picture of the screen, stays so long, because
/// the user has to see it.
const LEAST: Duration = Duration::from_millis(300);
/// So many frames at once. One more waits for the first of them, as above.
const MOST: usize = 6;
/// Of the frame.
const WIDTH: i32 = 4;
/// A note that is wider gets more lines, and one that is higher is cut.
const WIDEST: f32 = 600.0;
const HIGHEST: f32 = 150.0;
/// Around the words of a note.
const MARGIN: (f32, f32) = (20.0, 12.0);
/// As round as one with a single line.
const ROUND: f32 = 44.0;
/// So much of a note is kept.
const MOST_TEXT: usize = 1000;
/// The orange of the dot on the icon. All of these begin with blue.
const ORANGE: COLORREF = COLORREF(0x00_95_ff);
const DARK: COLORREF = COLORREF(0x1a_1a_1a);
const WHITE: COLORREF = COLORREF(0xff_ff_ff);
const FRAME: PCWSTR = w!("CapsLockXTaken");
const NOTE: PCWSTR = w!("CapsLockXNote");

enum Kind {
    Frame(Area),
    Note(String),
}

struct Sign {
    is_note: bool,
    since: Instant,
    /// It goes when this does.
    stay: Sender<()>,
    thread: JoinHandle<()>,
}

fn signs() -> MutexGuard<'static, Vec<Sign>> {
    static SIGNS: Mutex<Vec<Sign>> = Mutex::new(Vec::new());
    SIGNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Around `area`, of which there is a picture now.
pub fn frame(area: Area) {
    show(Kind::Frame(area), Duration::from_millis(800));
}

/// In place of an older one.
pub fn note(text: &str, time: Duration) {
    show(Kind::Note(text.to_owned()), time);
}

/// Returns at once, or as soon as there is room.
fn show(kind: Kind, time: Duration) {
    let is_note = matches!(kind, Kind::Note(_));
    let mut signs = signs();
    signs.retain(|sign| !sign.thread.is_finished());
    let note = signs.iter().position(|sign| is_note && sign.is_note);
    let full = (signs.len() >= MOST).then_some(0);
    if let Some(at) = note.or(full) {
        take_down(signs.remove(at));
    }
    let (stay, asked) = channel();
    signs.push(Sign {
        is_note,
        since: Instant::now(),
        stay,
        thread: thread::spawn(move || be_there(kind, time, asked)),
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
    if !sign.thread.is_finished() {
        thread::sleep(LEAST.saturating_sub(sign.since.elapsed()));
    }
    drop(sign.stay);
    let _ = sign.thread.join();
}

fn be_there(kind: Kind, time: Duration, asked: Receiver<()>) {
    let made = match kind {
        Kind::Frame(area) => framed(area),
        Kind::Note(text) => noted(&text),
    };
    let Ok(window) = made else { return };
    let until = Instant::now() + time;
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

unsafe extern "system" fn on_message_to_note(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    if message != WM_PAINT {
        return DefWindowProcW(window, message, wide, long);
    }
    let mut paint = PAINTSTRUCT::default();
    let to = BeginPaint(window, &mut paint);
    let mut inside = RECT::default();
    let _ = GetClientRect(window, &mut inside);
    let mut text = [0; MOST_TEXT + 1];
    let length = GetWindowTextW(window, &mut text).max(0) as usize;
    let scale = scale(window);
    let margin = [MARGIN.0, MARGIN.1].map(|size| (size * scale) as i32);
    inside.left += margin[0];
    inside.right -= margin[0];
    inside.top += margin[1];
    inside.bottom -= margin[1];
    SetBkMode(to, TRANSPARENT);
    SetTextColor(to, WHITE);
    write(to, scale, &mut text[..length], &mut inside, false);
    let _ = EndPaint(window, &paint);
    LRESULT(0)
}

/// On the screen that it is on.
fn scale(window: HWND) -> f32 {
    unsafe { GetDpiForWindow(window) }.max(96) as f32 / 96.0
}

/// In as many lines as it takes. `measure` changes `within` to the size of the text, and
/// writes nothing.
unsafe fn write(to: HDC, scale: f32, text: &mut [u16], within: &mut RECT, measure: bool) {
    let font = font(scale);
    let before = SelectObject(to, HGDIOBJ(font.0));
    let how = DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
    DrawTextW(
        to,
        text,
        within,
        match measure {
            true => how | DT_CALCRECT,
            false => how | DT_END_ELLIPSIS,
        },
    );
    SelectObject(to, before);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

fn font(scale: f32) -> HFONT {
    unsafe {
        CreateFontW(
            (-17.0 * scale) as i32,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0.into(),
            OUT_DEFAULT_PRECIS.0.into(),
            CLIP_DEFAULT_PRECIS.0.into(),
            CLEARTYPE_QUALITY.0.into(),
            0,
            w!("Segoe UI"),
        )
    }
}

/// It takes no focus and lets every click through. Not to be seen yet.
fn window(class: PCWSTR, title: &str, (x, y, w, h): Area) -> ComResult<HWND> {
    static CLASSES_ARE_KNOWN: Once = Once::new();
    unsafe {
        let program = GetModuleHandleW(None)?;
        CLASSES_ARE_KNOWN.call_once(|| {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: program.into(),
                hbrBackground: CreateSolidBrush(ORANGE),
                lpszClassName: FRAME,
                ..Default::default()
            });
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(on_message_to_note),
                hInstance: program.into(),
                hbrBackground: CreateSolidBrush(DARK),
                lpszClassName: NOTE,
                ..Default::default()
            });
        });
        let how =
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        CreateWindowExW(
            how,
            class,
            &HSTRING::from(title),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            program,
            None,
        )
    }
}

fn framed((x, y, w, h): Area) -> ComResult<HWND> {
    let window = window(FRAME, "", (x, y, w, h))?;
    unsafe {
        let frame = CreateRectRgn(0, 0, w, h);
        let middle = CreateRectRgn(WIDTH, WIDTH, w - WIDTH, h - WIDTH);
        CombineRgn(frame, frame, middle, RGN_DIFF);
        let _ = DeleteObject(middle);
        // From now on the frame belongs to the window.
        SetWindowRgn(window, frame, false);
        SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    Ok(window)
}

/// At the top of the screen that the user works on.
fn noted(text: &str) -> ComResult<HWND> {
    let mut screen = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let front = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        if !GetMonitorInfoW(front, &mut screen).as_bool() {
            let main = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            GetMonitorInfoW(main, &mut screen).ok()?;
        }
        let RECT {
            left, top, right, ..
        } = screen.rcWork;
        // There already, because its place says how large everything is there.
        let window = window(NOTE, text, (left, top, 1, 1))?;
        let scale = scale(window);
        let scaled = |size: f32| (size * scale) as i32;
        let widest = scaled(WIDEST).min(right - left - 4 * scaled(MARGIN.0));
        let mut size = RECT {
            right: widest,
            ..RECT::default()
        };
        let on_screen = GetDC(window);
        let mut text: Vec<u16> = text.encode_utf16().take(MOST_TEXT).collect();
        write(on_screen, scale, &mut text, &mut size, true);
        ReleaseDC(window, on_screen);
        let width = size.right.min(widest) + 2 * scaled(MARGIN.0);
        let height = size.bottom.min(scaled(HIGHEST)) + 2 * scaled(MARGIN.1);
        SetWindowPos(
            window,
            HWND_TOPMOST,
            left + (right - left - width) / 2,
            top + scaled(60.0),
            width,
            height,
            SWP_NOACTIVATE,
        )?;
        let round = scaled(ROUND).min(height);
        let shape = CreateRoundRectRgn(0, 0, width + 1, height + 1, round, round);
        SetWindowRgn(window, shape, false);
        SetLayeredWindowAttributes(window, COLORREF(0), 235, LWA_ALPHA)?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(window)
    }
}
