//! Reading the front window for the control socket: `? tree`, `? ocr` and `? capture`.
//!
//! They answer as on macOS, with the same names of roles where there is one, so that a
//! script works on both. Points are pixels, as `m x y` takes them. Whether the user allows
//! it is checked before, in `capslockx_core::control`.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::picture::{area_of, visible_frame, Picture};
use crate::programs::{pid_of, Program};
use capslockx_core::access::Access;
use capslockx_core::hit::{instead, near, once_told, Hit, Thing};
use capslockx_core::pages;
use capslockx_core::platform::{around, Area, Front};
use serde_json::{json, Value};
use windows::core::{w, Result as ComResult, BSTR, PCWSTR, VARIANT};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, SAFEARRAY,
};
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetUBound};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindow,
    GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsChild, IsWindow, IsWindowVisible,
    IsZoomed, SendMessageTimeoutW, WindowFromPoint, ES_MULTILINE, GA_ROOT, GWL_EXSTYLE, GWL_STYLE,
    GW_OWNER, HTCLOSE, HTHELP, HTMAXBUTTON, HTMINBUTTON, SMTO_ABORTIFHUNG, WM_GETTEXT,
    WM_GETTEXTLENGTH, WM_NCHITTEST, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};

/// A long article has some 7000 elements that take about a second, and the longest pages of a
/// manual 20,000. Without all of them nobody knows whether something is missing.
const TREE_BUDGET: Duration = Duration::from_secs(6);
/// At least so long if they have to be asked for one by one.
const STEPS_BUDGET: Duration = Duration::from_secs(2);
/// How long a browser takes to tell about its page, once it knows that somebody asks.
const PAGE_BUDGET: Duration = Duration::from_millis(1500);
/// Of these Edge and Chrome never tell that a point is on them, see `once_told`.
const NEVER_TOLD: [&str; 4] = ["menuitem", "option", "radio", "tab"];
const MAX_ELEMENTS: usize = 40_000;
const MAX_DEPTH: usize = 60;
/// As on macOS. Of a longer text the item tells that it is longer.
const MAX_TEXT: usize = 10_000;

pub const OUT_OF_REACH: &str =
    "no_window: the window in front belongs to a program that runs as administrator, and clx \
     does not, so Windows keeps it out";

/// The same of what is under the pointer.
pub const PROTECTED: &str =
    "no_window: what is under the pointer belongs to a program that runs as administrator, and clx \
     does not, so Windows keeps it out";

const HIDDEN: &str = "no_window: the window in front is hidden";
pub const BUSY: &str = "unclear: the program in front does not answer; it may be busy";

/// The window that `? tree` reads, with the menus and lists that are open on it.
pub fn front() -> Result<Front, String> {
    crate::output::able(Access::Read)?;
    let window = front_window()?;
    let own = match is_seen(window) {
        true => Some(visible_frame(window).ok_or("no_window: the window in front is minimized")?),
        false => None,
    };
    let popups = popups_of(window).into_iter().filter_map(visible_frame);
    let program = Program::of(window);
    Ok(Front {
        id: window.0 as u64,
        app: program.name,
        also: program.also,
        title: title_of(window),
        area: own.into_iter().chain(popups).reduce(around).ok_or(HIDDEN)?,
    })
}

/// The screen with most of the front window on it, or else the main one.
pub fn screen() -> Result<Area, String> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let known = unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info)
    };
    match known.as_bool() {
        true => Ok(area_of(info.rcMonitor)),
        false => Err("not_supported: there is no screen".into()),
    }
}

fn front_window() -> Result<HWND, String> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return Err("no_window: no application is in front".into());
    }
    // Windows shows this in place of a window whose program does not answer.
    if class_of(window) == "Ghost" {
        return Err(BUSY.into());
    }
    // It can have the focus and not be on the screen. That is so while the menu of an icon in
    // the taskbar is open, and otherwise nobody works with it.
    let window = match is_seen(window) || !popups_of(window).is_empty() {
        true => window,
        false => first_seen_of(pid_of(window)).ok_or(HIDDEN)?,
    };
    match crate::output::is_out_of_reach(pid_of(window)) {
        true => Err(OUT_OF_REACH.into()),
        false => Ok(window),
    }
}

/// The window that lies on top of all, if it is one of this program. In Firefox another one,
/// that nobody sees, has the focus after some program has opened a page in it.
fn first_seen_of(pid: u32) -> Option<HWND> {
    let top = crate::programs::shown().into_iter().next()?;
    (pid_of(top) == pid).then_some(top)
}

pub fn class_of(window: HWND) -> String {
    let mut name = [0; 256];
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

pub fn title_of(window: HWND) -> String {
    let mut title = [0; 512];
    let length = unsafe { GetWindowTextW(window, &mut title) };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

/// What can be seen of it. The border of a window that fills the screen is beyond that, and
/// the lower one lies under the taskbar.
fn frame_of(window: HWND) -> Option<Frame> {
    let (x, y, w, h) = crate::picture::visible_frame(window)?;
    Some((x.into(), y.into(), w.into(), h.into()))
}

/// `Google Chrome` for `chrome.exe`.
pub fn description_of(path: &str) -> Option<String> {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let path = PCWSTR(path.as_ptr());
    unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        let mut info = vec![0u8; size as usize];
        GetFileVersionInfoW(path, 0, size, info.as_mut_ptr().cast()).ok()?;
        let look_up = |key: PCWSTR| {
            let (mut found, mut length) = (std::ptr::null_mut(), 0u32);
            VerQueryValueW(info.as_ptr().cast(), key, &mut found, &mut length)
                .as_bool()
                .then_some((found, length))
                .filter(|(found, length)| !found.is_null() && *length > 0)
        };
        let (language, _) = look_up(w!("\\VarFileInfo\\Translation"))?;
        let [language, page] = *(language as *const [u16; 2]);
        let key = format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription\0");
        let key: Vec<u16> = key.encode_utf16().collect();
        let (text, length) = look_up(PCWSTR(key.as_ptr()))?;
        let text = std::slice::from_raw_parts(text as *const u16, length as usize);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

// ── ? tree ───────────────────────────────────────────────────────────────────

/// Controls and texts of the front window, as UI Automation reports them. `beyond`: also what
/// is scrolled out of view.
pub fn tree(beyond: bool) -> Result<String, String> {
    crate::output::able(Access::Read)?;
    let front = front_window()?;
    let mut walk = Walk::of(front, beyond, None)?;
    let (shows_pages, start) = (shows_pages(front), Instant::now());
    let (pid, window) = (pid_of(front), front.0 as u64);
    if shows_pages && !walk.has_page && pages::known().may_come(pid, window, start) {
        while !walk.has_page && start.elapsed() < PAGE_BUDGET {
            std::thread::sleep(Duration::from_millis(50));
            walk = Walk::of(front, beyond, None)?;
        }
    }
    let lacks_page =
        shows_pages && pages::known().is_missing(pid, window, walk.has_page, Instant::now());
    pages::known().mark_new(&mut walk.items, walk.began, Instant::now());
    let program = Program::of(front);
    Ok(json!({
        "app": program.name,
        "also": program.also,
        "window": title_of(front),
        "truncated": walk.truncated || lacks_page,
        "lacks_page": lacks_page,
        "states": true,
        "items": walk.items,
    })
    .to_string())
}

/// Lets the program show what it told about before. `id` is from `? tree`.
pub fn reveal(id: &str) -> Result<(), String> {
    let (element, in_box) = told_before(id)?;
    // Edge and Chrome say that they do it. They do not, and tell a wrong place after the wheel.
    if in_box && is_in_page(&element) {
        return Err("not_supported: the browser does not tell where it is in the list".into());
    }
    let shown = unsafe {
        let pattern = element.GetCurrentPatternAs(UIA_ScrollItemPatternId);
        pattern.and_then(|it: IUIAutomationScrollItemPattern| it.ScrollIntoView())
    };
    shown.map_err(|_| "not_supported: the application does not scroll to it by itself".into())
}

/// Lets the program take an entry of an open list.
pub fn pick(id: &str) -> Result<(), String> {
    let (entry, _) = told_before(id)?;
    let taken = unsafe {
        let does = entry.GetCurrentPatternAs(UIA_InvokePatternId);
        does.and_then(|it: IUIAutomationInvokePattern| it.Invoke())
            .or_else(|_| {
                let does = entry.GetCurrentPatternAs(UIA_SelectionItemPatternId);
                does.and_then(|it: IUIAutomationSelectionItemPattern| it.Select())
            })
    };
    taken.map_err(|_| "not_supported: the application does not take it that way".into())
}

/// What gets a click at this point of a page in place of the element `id`, if something does.
pub fn hit(id: &str, point: POINT) -> Result<Hit, String> {
    crate::output::able(Access::Read)?;
    let front = front_window()?;
    // An open list has a window of its own, over the page. What lies on that was seen before.
    if other_at(front, point).is_some() {
        return Ok(Hit::Meant);
    }
    let reader = Reader::new().map_err(|e| format!("cannot use UI Automation: {e}"))?;
    let at = |point| {
        unsafe {
            reader
                .automation
                .ElementFromPointBuildCache(point, &reader.single)
        }
        .ok()
    };
    // It, if that is it or a part of it.
    let is_it = |it: &IUIAutomationElement| runtime_id(it).as_deref() == Some(id);
    let meant_by = |it: &IUIAutomationElement| {
        let line = reader.line_of(it.clone(), is_it);
        line.last().filter(|it| is_it(it)).cloned()
    };
    let is_meant = |it: &IUIAutomationElement| meant_by(it).is_some();
    let is_same = |a: &IUIAutomationElement, b: &IUIAutomationElement| {
        let id = runtime_id(a);
        id.is_some() && id == runtime_id(b)
    };
    let is_chromium = class_of(front).starts_with("Chrome_WidgetWin_");
    let mut point = point;
    let hit = match is_chromium {
        true => once_told(|| at(point), is_same, is_meant),
        false => at(point),
    };
    let hit = match hit.as_ref().and_then(meant_by) {
        Some(meant) if class_of(front) == FIREFOX => {
            let place = unsafe { meant.CachedBoundingRectangle() }.map(frame);
            let (x, y, w, h) = place.unwrap_or_default();
            let near = near((point.x.into(), point.y.into()), [x, y, w, h]);
            let other = near.into_iter().skip(1).find_map(|(x, y)| {
                let (x, y) = (x.round() as i32, y.round() as i32);
                let there = POINT { x, y };
                Some((at(there).filter(|it| !is_meant(it))?, there))
            });
            other.map(|(it, there)| {
                point = there;
                it
            })
        }
        _ => hit,
    };
    // It does not tell.
    let Some(hit) = hit.filter(|it| !is_meant(it)) else {
        return Ok(Hit::Meant);
    };
    let line = reader.line_of(hit, |_| false);
    let (meant, _) = told_before(id)?;
    let own = reader.line_of(meant, |_| false);
    let ids =
        |line: &[IUIAutomationElement]| -> Vec<_> { line.iter().rev().map(runtime_id).collect() };
    let (theirs, ours) = (ids(&line), ids(&own));
    let pairs = theirs.iter().zip(&ours);
    let shared = pairs.take_while(|(a, b)| a.is_some() && a == b).count();
    // What lies on the window was seen before, or gives way.
    let is_elsewhere = |it: HWND| unsafe { GetAncestor(it, GA_ROOT) } != front;
    if shared == 0 || line.iter().find_map(window_of).is_some_and(is_elsewhere) {
        return Ok(Hit::Meant);
    }
    let is_never_told = || NEVER_TOLD.contains(&&facts_of(&own[0]).aria_role[..]);
    let things = |line: &[IUIAutomationElement]| -> Vec<Thing> { line.iter().map(thing).collect() };
    let point = (point.x.into(), point.y.into());
    let ours = things(&own);
    let is_around = shared == line.len();
    if is_around && is_chromium && is_never_told() {
        return Ok(Hit::Meant);
    }
    Ok(instead(&things(&line), &ours, shared, point))
}

fn thing(element: &IUIAutomationElement) -> Thing {
    let facts = facts_of(element);
    let place = unsafe { element.CachedBoundingRectangle() }.map(frame);
    let (x, y, w, h) = place.unwrap_or_default();
    Thing {
        role: role_of(&facts).to_owned(),
        name: label_of(&facts),
        frame: [x, y, w, h],
    }
}

/// The element, and whether it is behind a box that opens a list.
fn told_before(id: &str) -> Result<(IUIAutomationElement, bool), String> {
    crate::output::able(Access::Read)?;
    let walk = Walk::of(front_window()?, true, Some(id))?;
    walk.found.ok_or(match walk.truncated {
        true => "unclear: there is too much in the window to find that again".into(),
        false => "not_found: that is not there any more".into(),
    })
}

/// The class of its windows, and of those of all that is built on it.
const FIREFOX: &str = "MozillaWindowClass";

/// One of Chrome, Firefox, or of what is built on them.
fn shows_pages(window: HWND) -> bool {
    let class = class_of(window);
    class.starts_with("Chrome_WidgetWin_") || class == FIREFOX
}

/// The menus, lists and dialogs that are open on it, from top to bottom.
pub fn popups_of(window: HWND) -> Vec<HWND> {
    struct Search(HWND, Vec<HWND>);
    /// From top to bottom, so what comes after the window is below it.
    unsafe extern "system" fn each(other: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search.0 as *mut Search);
        if other == search.0 {
            return BOOL(0);
        }
        let thread = |window| GetWindowThreadProcessId(window, None);
        let is_list = || matches!(&class_of(other)[..], "#32768" | "ComboLBox");
        let ours =
            || is_owned_by(other, search.0) || is_list() && thread(other) == thread(search.0);
        let shows = |(_, _, w, h): Frame| w > 1.0 && h > 1.0;
        if is_seen(other) && ours() && frame_of(other).is_some_and(shows) {
            search.1.push(other);
        }
        TRUE
    }
    let mut search = Search(window, Vec::new());
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut search as *mut _ as isize)) };
    search.1
}

/// Also when the one in front is a dialog, which has an owner itself.
fn is_owned_by(window: HWND, owner: HWND) -> bool {
    let above = |window: &HWND| unsafe { GetWindow(*window, GW_OWNER) }.ok();
    std::iter::successors(above(&window), above)
        .take(50)
        .any(|above| above == owner)
}

/// It is on the screen, or could be if nothing lay on it.
pub fn is_seen(window: HWND) -> bool {
    unsafe { IsWindowVisible(window) }.as_bool() && !is_cloaked(window)
}

/// Visible for its program, but not on the screen.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let size = std::mem::size_of::<u32>() as u32;
    let into = &mut cloaked as *mut u32 as *mut _;
    unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, into, size) }.is_ok() && cloaked != 0
}

/// The window that would get a click there, if it is another one, or something else on this
/// one if the element is a window itself (`own`). One that lets clicks through does
/// not count.
fn cover_of(window: HWND, own: Option<HWND>, (x, y, w, h): Frame) -> Option<HWND> {
    let middle = POINT {
        x: (x + w / 2.0).round() as i32,
        y: (y + h / 2.0).round() as i32,
    };
    unsafe {
        let hit = WindowFromPoint(middle);
        if GetAncestor(hit, GA_ROOT) == window {
            // A disabled one lets its parent answer.
            let related =
                |own| own == hit || IsChild(own, hit).as_bool() || IsChild(hit, own).as_bool();
            return own.filter(|own| !related(*own)).map(|_| hit);
        }
    }
    other_at(window, middle)
}

/// Another window than `window` that would get a click there.
fn other_at(window: HWND, point: POINT) -> Option<HWND> {
    unsafe {
        let top = GetAncestor(WindowFromPoint(point), GA_ROOT);
        let is_other = top != window && !top.is_invalid() && !is_cloaked(top);
        (is_other && !gives_way(top, window)).then_some(top)
    }
}

/// It is only for looking at, and goes away when the pointer comes. So a browser shows the address
/// of a link in the corner of its `window`.
fn gives_way(top: HWND, window: HWND) -> bool {
    let is_hint = WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0;
    let style = unsafe { GetWindowLongW(top, GWL_EXSTYLE) } as u32;
    style & is_hint == is_hint && pid_of(top) == pid_of(window)
}

/// Whether something like that is still under the pointer.
pub fn is_giving_way() -> bool {
    let mut at = POINT::default();
    unsafe {
        let front = GetForegroundWindow();
        let is_known = GetCursorPos(&mut at).is_ok();
        let top = GetAncestor(WindowFromPoint(at), GA_ROOT);
        is_known && !top.is_invalid() && top != front && gives_way(top, front)
    }
}

/// What to call `cover`, which lies on something in `window`.
fn name_of_cover(cover: HWND, window: HWND) -> Option<String> {
    let title = || Some(title_of(cover)).filter(|title| !title.trim().is_empty());
    match () {
        () if unsafe { GetAncestor(cover, GA_ROOT) } == window => None,
        () if class_of(cover) == "#32768" => Some("an open menu".into()),
        () if pid_of(cover) == pid_of(window) => title(),
        () => Some(Program::of(cover).name),
    }
}

/// The program does not answer.
struct Silent;

/// What a button there does with the window: the same words in every language, and on macOS.
/// Also in a window that draws them itself, as browsers do.
fn window_button(window: HWND, (x, y, w, h): Frame) -> Result<Option<&'static str>, Silent> {
    /// Below that there is no such button, even on a large display.
    const TOP: f64 = 150.0;
    /// More than a browser needs that starts.
    const PATIENCE: u32 = 500;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    if !frame_of(window).is_some_and(|(_, top, _, _)| cy < top + TOP) {
        return Ok(None);
    }
    let point = LPARAM(((cy as i16 as u16 as isize) << 16) | cx as i16 as u16 as isize);
    let mut part = 0;
    let answer = unsafe {
        let (none, wait) = (WPARAM(0), SMTO_ABORTIFHUNG);
        SendMessageTimeoutW(
            window,
            WM_NCHITTEST,
            none,
            point,
            wait,
            PATIENCE,
            Some(&mut part),
        )
    };
    if answer.0 == 0 {
        return Err(Silent);
    }
    Ok(match part as u32 {
        HTCLOSE => Some("Close"),
        HTMINBUTTON => Some("Minimize"),
        HTMAXBUTTON if unsafe { IsZoomed(window) }.as_bool() => Some("Restore"),
        HTMAXBUTTON => Some("Maximize"),
        HTHELP => Some("Help"),
        _ => None,
    })
}

type Frame = (f64, f64, f64, f64);

fn frame(r: RECT) -> Frame {
    let [left, top, right, bottom] = [r.left, r.top, r.right, r.bottom].map(f64::from);
    (left, top, right - left, bottom - top)
}

struct Reader {
    automation: IUIAutomation2,
    /// Which elements there are: the usual ones, and every text.
    view: IUIAutomationCondition,
    /// An element with everything below it, in one question.
    whole: IUIAutomationCacheRequest,
    /// Only the element.
    single: IUIAutomationCacheRequest,
}

impl Reader {
    fn new() -> ComResult<Self> {
        unsafe {
            // Each connection has its own thread. A second time does no harm.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            automation.SetConnectionTimeout(1000)?;
            automation.SetTransactionTimeout(TREE_BUDGET.as_millis() as u32)?;
            let text = VARIANT::from(UIA_TextControlTypeId.0);
            let is_text = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &text)?;
            let usual = automation.ControlViewCondition()?;
            let view = automation.CreateOrCondition(&usual, &is_text)?;
            let request = |scope| -> ComResult<IUIAutomationCacheRequest> {
                let request = automation.CreateCacheRequest()?;
                request.SetTreeScope(scope)?;
                request.SetTreeFilter(&view)?;
                for property in PROPERTIES {
                    request.AddProperty(property)?;
                }
                Ok(request)
            };
            Ok(Self {
                whole: request(TreeScope_Subtree)?,
                single: request(TreeScope_Element)?,
                view,
                automation,
            })
        }
    }
}

impl Reader {
    /// The element and what it is in, up to the `last` one, or to the window.
    fn line_of(
        &self,
        element: IUIAutomationElement,
        last: impl Fn(&IUIAutomationElement) -> bool,
    ) -> Vec<IUIAutomationElement> {
        let mut line = vec![element];
        // Also what Windows does not count as something to use. The place between the lines of a
        // text can belong to its paragraph.
        let Ok(walker) = (unsafe { self.automation.RawViewWalker() }) else {
            return line;
        };
        while line.len() < MAX_DEPTH && !line.last().is_some_and(&last) {
            let above = line
                .last()
                .map(|it| unsafe { walker.GetParentElementBuildCache(it, &self.single) });
            match above {
                Some(Ok(above)) => line.push(above),
                _ => break,
            }
        }
        line
    }
}

const PROPERTIES: [UIA_PROPERTY_ID; 32] = [
    UIA_IsControlElementPropertyId,
    UIA_IsDialogPropertyId,
    UIA_AriaRolePropertyId,
    UIA_HeadingLevelPropertyId,
    UIA_IsGridItemPatternAvailablePropertyId,
    UIA_FrameworkIdPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsTextPatternAvailablePropertyId,
    UIA_IsScrollItemPatternAvailablePropertyId,
    UIA_NativeWindowHandlePropertyId,
    UIA_IsScrollPatternAvailablePropertyId,
    UIA_RuntimeIdPropertyId,
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_ClassNamePropertyId,
    UIA_HelpTextPropertyId,
    UIA_ItemStatusPropertyId,
    UIA_AriaPropertiesPropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_RangeValueValuePropertyId,
];

/// What was read of one element.
#[derive(Default, Clone)]
struct Facts {
    kind: i32,
    name: String,
    class: String,
    help: String,
    status: String,
    aria: String,
    /// What the page says that it is.
    aria_role: String,
    in_page: bool,
    /// One line of a table has several of these.
    is_cell: bool,
    is_heading: bool,
    /// It asks or tells something, over the rest of the window.
    is_dialog: bool,
    /// One can type into it.
    takes_text: bool,
    password: bool,
    /// Can be written into.
    editable: bool,
    /// Looks like a field, but is only a text, or a cell with one.
    fixed: bool,
    /// A plain field of Windows with several lines.
    tall: bool,
    value: Option<String>,
    /// 0 is off, 1 is on, 2 is both, for something with several parts.
    toggled: Option<i32>,
    selected: Option<bool>,
}

/// What holds for an element because of what it is in.
#[derive(Clone, Copy, Default)]
struct Within {
    depth: usize,
    /// So many of those that are listed have it in them. The others cannot be counted by who
    /// reads the list.
    holders: usize,
    /// The window, or the part of it that shows this.
    visible: Option<Frame>,
    /// The part that shows the page.
    page: Option<Frame>,
    /// What scrolls when the wheel is turned over it.
    view: Option<Frame>,
    /// Behind a box that opens a list. The list can lie on a window of its own.
    in_box: bool,
    selected: Option<bool>,
    /// How the column is sorted that this is the head of.
    sort: Option<&'static str>,
    /// Directly in what is over the columns.
    in_header: bool,
    /// Directly in something that is out of view.
    is_away: bool,
}

struct Walk<'a> {
    reader: Reader,
    items: Vec<Value>,
    ids: HashSet<String>,
    seen: usize,
    beyond: bool,
    /// A page of a browser is in it.
    has_page: bool,
    /// The number to look for,
    wanted: Option<&'a str>,
    /// and what has it, and whether that is behind a box that opens a list.
    found: Option<(IUIAutomationElement, bool)>,
    /// The number of the window that is being read. In Firefox what is in an open list has
    /// the same one.
    root: Option<String>,
    /// The one that is being read.
    window: HWND,
    began: Instant,
    deadline: Instant,
    /// Not all of this window was read,
    cut: bool,
    /// or of one of them.
    truncated: bool,
    /// The whole tree at once took too long.
    step_by_step: bool,
    /// It does not tell which buttons are those of the window.
    is_silent: bool,
    /// Within the title bar.
    in_title: bool,
}

impl<'a> Walk<'a> {
    fn of(front: HWND, beyond: bool, wanted: Option<&'a str>) -> Result<Self, String> {
        let reader = Reader::new().map_err(|e| format!("cannot use UI Automation: {e}"))?;
        let mut walk = Walk {
            reader,
            items: Vec::new(),
            ids: HashSet::new(),
            seen: 0,
            beyond,
            has_page: false,
            wanted,
            found: None,
            root: None,
            window: front,
            began: Instant::now(),
            deadline: Instant::now(),
            cut: false,
            truncated: false,
            step_by_step: false,
            is_silent: false,
            in_title: false,
        };
        // Open menus and lists are windows of their own, on top of it.
        for popup in popups_of(front) {
            walk.window(popup);
        }
        walk.window(front);
        match walk.seen {
            0 => Err(BUSY.into()),
            _ => Ok(walk),
        }
    }

    fn window(&mut self, window: HWND) {
        if self.found.is_some() {
            return;
        }
        let first = self.items.len();
        let automation = self.reader.automation.clone();
        let read = |request: &IUIAutomationCacheRequest| unsafe {
            automation.ElementFromHandleBuildCache(window, request)
        };
        let start = Instant::now();
        self.window = window;
        self.root = None;
        self.step_by_step = false;
        self.is_silent = false;
        self.cut = false;
        let root = read(&self.reader.whole).or_else(|_| {
            self.step_by_step = true;
            self.deadline = (start + TREE_BUDGET).max(Instant::now() + STEPS_BUDGET);
            read(&self.reader.single)
        });
        let whole = frame_of(window);
        let within = Within {
            visible: whole,
            view: whole,
            ..Within::default()
        };
        match root {
            Ok(root) => self.visit(&root, within),
            // A menu can close meanwhile.
            Err(_) => self.cut = unsafe { IsWindow(window) }.as_bool(),
        }
        self.truncated |= self.cut;
        let own = self.items.split_off(first);
        self.items.extend(without_doubles(own));
    }

    fn visit(&mut self, element: &IUIAutomationElement, at: Within) {
        // What is here already costs no more time.
        let late = self.step_by_step && Instant::now() > self.deadline;
        if self.seen >= MAX_ELEMENTS || at.depth > MAX_DEPTH || late {
            self.cut = true;
            return;
        }
        self.seen += 1;
        let yes = |property| flag(element, property).unwrap_or(false);
        let id = runtime_id(element);
        if at.depth == 0 {
            self.root.clone_from(&id);
        }
        // Seen before, as a window on top.
        let is_new = id.as_ref().is_none_or(|id| self.ids.insert(id.clone()));
        if !is_new && id != self.root {
            return;
        }
        if self.wanted.is_some() && self.wanted == id.as_deref() {
            self.found = Some((element.clone(), at.in_box));
            self.cut = true;
            return;
        }
        let mut facts = facts_of(element);
        let role = match role_of(&facts) {
            // One can also open a filter with it.
            "Button" if at.in_header => "HeaderItem",
            role => role,
        };
        // The page of another tab. The one in front is never out of view as a whole. Right after a
        // change of tabs only what it is in says so.
        let is_away = yes(UIA_IsOffscreenPropertyId);
        if role == "WebArea" && at.page.is_none() && (is_away || at.is_away && is_gecko(element)) {
            return;
        }
        let on_page = at.page.is_some() || role == "WebArea";
        let mut children = match facts.password {
            true => Vec::new(),
            false => self.parts(element, &mut facts, on_page, at.depth),
        };
        // To Firefox an open list has itself in it, and then all that follows in the window.
        let is_itself = |it: &&IUIAutomationElement| id.is_some() && runtime_id(it) == id;
        if at.depth == 0 {
            if let Some(itself) = children.iter().find(is_itself).cloned() {
                children = vec![itself];
            }
        }
        let is_box = facts.kind == UIA_ComboBoxControlTypeId.0;
        // Some tell it only by what is chosen in their list.
        if is_box && facts.value.as_ref().is_none_or(|value| value.is_empty()) {
            let is_chosen = |it: &&IUIAutomationElement| {
                flag(it, UIA_SelectionItemIsSelectedPropertyId) == Some(true)
            };
            let chosen = children.iter().find(is_chosen);
            let chosen = chosen.map(|it| shown(&text(it, UIA_NamePropertyId)));
            facts.value = chosen.or(facts.value);
        }
        // The lines have `scroll`.
        if role == "ScrollBar" {
            return;
        }
        self.has_page |= role == "WebArea" && !children.is_empty();
        let has_size = |(_, _, w, h): &Frame| *w > 0.0 && *h > 0.0;
        let place = unsafe { element.CachedBoundingRectangle() }.map(frame).ok();
        // Of a page, or of a text that is longer than the window, what can be seen. And a window
        // has a border that nobody sees.
        let part = place.map(|place| overlap(place, at.visible));
        let is_long = place.is_some_and(|place| is_larger(place, at.visible));
        let is_cut = role == "WebArea" || at.depth == 0 || is_long;
        let part = part.filter(|part| is_cut && has_size(part));
        let sized = part.or(place).filter(has_size);
        let mut is_listed = false;
        // Of the windows only those that ask or tell something.
        if (at.depth > 0 || role == "Dialog") && self.wanted.is_none() {
            // A button in a marked row is not marked itself.
            let of_the_row = at.selected.filter(|_| !is_control(role));
            let selected = facts.selected.or(of_the_row);
            let is_hidden = yes(UIA_IsOffscreenPropertyId);
            let is_there = |place: Frame| reachable(clicked(role, place), at.visible);
            let out = is_hidden || !sized.is_some_and(is_there);
            // One that is not made yet has no size, but its program can show it.
            let can_come = sized.is_some() || yes(UIA_IsScrollItemPatternAvailablePropertyId);
            if !out || self.beyond && can_come {
                let place = sized.unwrap_or_default();
                is_listed = self.list(
                    element,
                    &facts,
                    role,
                    place,
                    id,
                    Within { selected, ..at },
                    out,
                );
            }
        }
        let mut below = Within {
            depth: at.depth + 1,
            holders: at.holders + usize::from(is_listed),
            selected: facts
                .selected
                .or(at.selected)
                .filter(|_| !facts.is_choice()),
            sort: sort_of(&facts).or(at.sort),
            in_header: role == "Header",
            is_away,
            ..at
        };
        // Half of a row can stick out, over what is below the list.
        match sized {
            // What is in an open list lies elsewhere.
            _ if is_box => (below.visible, below.view, below.in_box) = (None, None, true),
            Some(place) if scrolls(&facts) || yes(UIA_IsScrollPatternAvailablePropertyId) => {
                let part = overlap(place, at.visible);
                below.visible = Some(part);
                if part.2 > 0.0 && part.3 > 0.0 {
                    below.view = below.visible;
                }
            }
            _ => {}
        }
        if role == "WebArea" {
            below.page = below.visible;
        }
        // A menu that a page shows over its boxes does not end where they do.
        let is_over = |it: &IUIAutomationElement| {
            let place = unsafe { it.CachedBoundingRectangle() }.map(frame);
            flag(it, UIA_IsOffscreenPropertyId) == Some(false)
                && place.is_ok_and(|place| has_size(&place) && !touches(place, below.visible))
        };
        if facts.in_page && below.page.is_some() && children.iter().any(is_over) {
            (below.visible, below.view) = (below.page, below.page);
        }
        let outside = self.in_title;
        self.in_title |= role == "TitleBar";
        for child in children {
            self.visit(&child, below);
            if self.cut {
                break;
            }
        }
        self.in_title = outside;
    }

    /// If it says something. Returns whether that is so. `out`: it is not in view.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &mut self,
        element: &IUIAutomationElement,
        facts: &Facts,
        role: &'static str,
        place: Frame,
        id: Option<String>,
        at: Within,
        out: bool,
    ) -> bool {
        let (mut label, has_more) = cut(&label_of(facts));
        let mut role = role;
        if role == "Button" && !out {
            let does = self.window_button(place);
            // `click all button "Close"` must not close the window.
            if does.is_some() || self.in_title {
                role = "WindowButton";
            }
            label = does.map_or(label, str::to_owned);
        }
        if !worth_listing(role, &label) {
            return false;
        }
        let mut item = item(role, &label, place, at.holders);
        if let Some(id) = id {
            item["id"] = id.into();
        }
        // Firefox does not say it.
        if role == "WebArea" && facts.aria("busy") == Some("true") {
            item["loading"] = true.into();
        }
        if has_more {
            item["more"] = true.into();
        }
        describe(&mut item, role, facts);
        if let Some(sort) = sort_of(facts).or(at.sort.filter(|_| !is_control(role))) {
            item["sort"] = sort.into();
        }
        if let Some(selected) = at.selected.filter(|_| !facts.is_choice()) {
            item["selected"] = selected.into();
        }
        if role == "WindowButton" && self.in_title {
            item["in_title"] = true.into();
        }
        if flag(element, UIA_HasKeyboardFocusPropertyId) == Some(true) {
            item["focused"] = true.into();
        }
        if flag(element, UIA_IsEnabledPropertyId) == Some(false) {
            item["enabled"] = false.into();
        }
        if out {
            item["out"] = true.into();
            if let Some(view) = at.view.filter(|_| place != Frame::default()) {
                item["view"] = whole(view).into();
            }
            self.items.push(item);
            return true;
        }
        let cover = cover_of(self.window, window_of(element), clicked(role, place));
        // The list itself, which the browser draws in a window of its own.
        let is_list = |it: &HWND| at.in_box && is_owned_by(*it, self.window);
        if let Some(cover) = cover.filter(|it| !is_list(it)) {
            item["covered"] = true.into();
            if let Some(name) = name_of_cover(cover, self.window) {
                item["by"] = name.into();
            }
            if pid_of(cover) == pid_of(self.window) {
                item["own"] = true.into();
            }
        }
        self.items.push(item);
        true
    }

    /// The same as [`window_button`]. If nobody can tell, it can be one, and so not all is known of
    /// this window.
    fn window_button(&mut self, place: Frame) -> Option<&'static str> {
        if self.is_silent {
            return None;
        }
        window_button(self.window, place).unwrap_or_else(|Silent| {
            (self.is_silent, self.truncated) = (true, true);
            None
        })
    }

    /// What is directly in it, as far as it is worth a look.
    fn parts(
        &mut self,
        element: &IUIAutomationElement,
        facts: &mut Facts,
        on_page: bool,
        depth: usize,
    ) -> Vec<IUIAutomationElement> {
        let mut children = self.children(element);
        if on_page && facts.kind == UIA_ListItemControlTypeId.0 {
            let place = |it: &_| unsafe { IUIAutomationElement::CachedBoundingRectangle(it) };
            let name = |it: &_| text(it, UIA_NamePropertyId);
            let is_marked = children.first().is_some_and(|first| {
                let begin = Begin {
                    text: name(first),
                    place: place(first).map(frame).unwrap_or_default(),
                    is_usual: flag(first, UIA_IsControlElementPropertyId) == Some(true),
                    then: children.get(1).map(name).unwrap_or_default(),
                };
                let is_text = facts_of(first).kind == UIA_TextControlTypeId.0;
                let entry = place(element).map(frame).unwrap_or_default();
                is_text && facts.take_marker(&begin, entry, is_gecko(element))
            });
            if is_marked {
                children.remove(0);
            }
        }
        self.worth_a_look(children, facts, on_page, depth)
    }

    fn worth_a_look(
        &mut self,
        children: Vec<IUIAutomationElement>,
        facts: &Facts,
        on_page: bool,
        depth: usize,
    ) -> Vec<IUIAutomationElement> {
        let mut parts = Vec::new();
        for child in children {
            let is_usual = flag(&child, UIA_IsControlElementPropertyId) != Some(false);
            let name = text(&child, UIA_NamePropertyId);
            if is_usual || on_page && facts.has_besides(name.trim()) {
                parts.push(child);
            } else if self.step_by_step && name.is_empty() {
                // To look into it takes time, so it has to wait for its turn.
                parts.push(child);
            } else if depth < MAX_DEPTH && !self.step_by_step {
                // Windows leaves out such a text, but not what is in it: a paragraph can be one.
                let inner = self.children(&child);
                parts.extend(self.worth_a_look(inner, facts, on_page, depth + 1));
            }
        }
        parts
    }

    fn children(&mut self, element: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
        let list = unsafe {
            match self.step_by_step {
                false => element.GetCachedChildren(),
                true => {
                    let Reader { view, single, .. } = &self.reader;
                    element.FindAllBuildCache(TreeScope_Children, view, single)
                }
            }
        };
        let list = match list {
            Ok(list) => list,
            Err(e) => {
                // None is told as an empty answer, not as an error.
                self.cut |= e.code().is_err();
                return Vec::new();
            }
        };
        let count = unsafe { list.Length() }.unwrap_or(0);
        (0..count)
            .filter_map(|i| unsafe { list.GetElement(i) }.ok())
            .collect()
    }
}

fn property(element: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> Option<VARIANT> {
    unsafe { element.GetCachedPropertyValue(id) }.ok()
}

fn flag(element: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> Option<bool> {
    bool::try_from(&property(element, id)?).ok()
}

fn text(element: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> String {
    let text = property(element, id).and_then(|v| BSTR::try_from(&v).ok());
    text.map(|text| text.to_string()).unwrap_or_default()
}

/// The element itself, if it is a window of its own.
fn window_of(element: &IUIAutomationElement) -> Option<HWND> {
    let handle = property(element, UIA_NativeWindowHandlePropertyId)?;
    let handle = i32::try_from(&handle).ok().filter(|handle| *handle != 0)?;
    Some(HWND(handle as isize as *mut _))
}

fn facts_of(element: &IUIAutomationElement) -> Facts {
    let has = |id| flag(element, id).unwrap_or(false);
    let number = |id| property(element, id).and_then(|v| i32::try_from(&v).ok());
    let password = has(UIA_IsPasswordPropertyId);
    let writable = has(UIA_IsValuePatternAvailablePropertyId);
    let class = text(element, UIA_ClassNamePropertyId);
    let tall = class.to_ascii_lowercase().contains("edit")
        && window_of(element).is_some_and(|window| {
            let style = unsafe { GetWindowLongW(window, GWL_STYLE) };
            style & ES_MULTILINE != 0
        });
    let kind = number(UIA_ControlTypePropertyId).unwrap_or(0);
    let read_only = flag(element, UIA_ValueIsReadOnlyPropertyId);
    let in_page = is_in_page(element);
    // A `<select>` on a page says that its value can be set. Only a field that one can write
    // into has a text.
    let takes_text = has(UIA_IsTextPatternAvailablePropertyId);
    let only_a_list = in_page && kind == UIA_ComboBoxControlTypeId.0 && !takes_text;
    let can_focus = has(UIA_IsKeyboardFocusablePropertyId);
    let is_enabled = flag(element, UIA_IsEnabledPropertyId) != Some(false);
    let is_cell = has(UIA_IsGridItemPatternAvailablePropertyId);
    let is_fixed = match is_cell && !takes_text {
        true => read_only == Some(true) || !can_focus,
        false => read_only == Some(true) && !can_focus,
    };
    let level = number(UIA_HeadingLevelPropertyId);
    let aria_role = text(element, UIA_AriaRolePropertyId);
    let mut facts = Facts {
        tall,
        kind,
        name: shown(&text(element, UIA_NamePropertyId)),
        class,
        help: shown(&text(element, UIA_HelpTextPropertyId)),
        status: text(element, UIA_ItemStatusPropertyId),
        aria: text(element, UIA_AriaPropertiesPropertyId),
        password,
        editable: writable && read_only == Some(false) && !only_a_list,
        fixed: is_fixed && is_enabled,
        // Firefox does not tell how large a heading is.
        is_heading: aria_role == "heading"
            || level.is_some_and(|level| level > HeadingLevel_None.0),
        aria_role,
        in_page,
        is_cell,
        is_dialog: has(UIA_IsDialogPropertyId),
        takes_text,
        ..Facts::default()
    };
    // A password must not get out here either.
    if writable && !password {
        let value = text(element, UIA_ValueValuePropertyId);
        // Of a plain field Windows tells no more than that, and does not say so.
        let may_be_cut = value.encode_utf16().count() >= 4096;
        let whole = window_of(element).filter(|_| may_be_cut).and_then(text_in);
        // It can end within a rare character.
        let begin = value.trim_end_matches('\u{fffd}');
        let whole = whole.filter(|whole| whole.starts_with(begin));
        facts.value = Some(shown(&whole.unwrap_or(value)));
    }
    if has(UIA_IsTogglePatternAvailablePropertyId) {
        facts.toggled = number(UIA_ToggleToggleStatePropertyId);
    }
    if has(UIA_IsSelectionItemPatternAvailablePropertyId) {
        facts.selected = flag(element, UIA_SelectionItemIsSelectedPropertyId);
    }
    if has(UIA_IsRangeValuePatternAvailablePropertyId) && facts.value.is_none() {
        let number = property(element, UIA_RangeValueValuePropertyId);
        facts.value = number
            .and_then(|v| f64::try_from(&v).ok())
            .map(|n| n.to_string());
    }
    // Rich text has no value, only a text.
    if facts.is_rich_text() && !password && facts.value.is_none() {
        facts.editable = true;
        // It always ends with one line end too many.
        facts.value = document_text(element).map(|text| shown(without_last_end(&text)));
    }
    // Nor has a part of a page that one can write into.
    let is_part = ![
        UIA_DocumentControlTypeId,
        UIA_TextControlTypeId,
        UIA_HyperlinkControlTypeId,
    ]
    .iter()
    .any(|it| it.0 == kind);
    if in_page && is_part && takes_text && can_focus && !writable && can_be_edited(element) {
        facts.editable = true;
        facts.value = document_text(element).map(|text| shown(&text));
    }
    facts
}

/// How an entry of a list on a page begins.
struct Begin {
    text: String,
    place: Frame,
    /// Something to use, and not only a text that is a part of the entry.
    is_usual: bool,
    /// What comes after it.
    then: String,
}

impl Facts {
    /// Whether an entry begins with the dot or the number that the browser writes in front of it, and
    /// not with a text of the page. To Firefox (`is_gecko`) that is a part of the name of the
    /// entry, and then this takes it off.
    fn take_marker(&mut self, begin: &Begin, entry: Frame, is_gecko: bool) -> bool {
        let ((x, _, w, _), (left, _, wide, _)) = (begin.place, entry);
        let has_place = w > 0.0 && wide > 0.0;
        // In a language that is written from right to left it is on the other side.
        let is_beside = has_place && (x + w <= left + 2.0 || x >= left + wide - 2.0);
        let words = |text: &str| -> String { text.split_whitespace().collect() };
        let begins_with = |text: &str| words(&self.name).starts_with(&words(text));
        let is_marker = is_beside
            || match is_gecko {
                true => begin.is_usual && (begins_with(&begin.text) || is_mark(&begin.text)),
                // It is in the entry then, but not in its name.
                false => is_mark(&begin.text) && !begins_with(&(begin.text.clone() + &begin.then)),
            };
        if is_marker && is_gecko {
            let name = self.name.trim_start();
            let rest = name.strip_prefix(begin.text.trim());
            self.name = rest.unwrap_or(name).trim().to_owned();
        }
        is_marker
    }

    fn is_rich_text(&self) -> bool {
        self.class.to_ascii_lowercase().contains("richedit")
    }

    fn aria(&self, key: &str) -> Option<&str> {
        let pairs = self.aria.split(';').filter_map(|pair| pair.split_once('='));
        pairs.into_iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn asks(&self) -> bool {
        // The class of those that Windows itself makes.
        self.is_dialog || self.aria_role.contains("dialog") || self.class == "#32770"
    }

    /// Of a text in it, which the browser marks as not worth a look, because it is a part of its
    /// name. But an entry of a list is called like all that is in it, also the buttons, and then the
    /// text is something else. A button is one thing, whatever is on it.
    fn has_besides(&self, text: &str) -> bool {
        let is_one = [
            UIA_ButtonControlTypeId,
            UIA_CheckBoxControlTypeId,
            UIA_ComboBoxControlTypeId,
            UIA_EditControlTypeId,
            UIA_ImageControlTypeId,
            UIA_MenuItemControlTypeId,
            UIA_ProgressBarControlTypeId,
            UIA_RadioButtonControlTypeId,
            UIA_SliderControlTypeId,
            UIA_SpinnerControlTypeId,
            UIA_SplitButtonControlTypeId,
            UIA_TabItemControlTypeId,
            UIA_ToolTipControlTypeId,
        ];
        !is_one.iter().any(|kind| kind.0 == self.kind)
            && !text.is_empty()
            && text != self.name.trim()
    }

    /// Of these exactly one is on, and one says so instead of that it is selected.
    fn is_choice(&self) -> bool {
        [UIA_RadioButtonControlTypeId.0, UIA_TabItemControlTypeId.0].contains(&self.kind)
    }
}

/// It looks like what a browser writes in front of an entry of a list.
fn is_mark(text: &str) -> bool {
    let mark = text.trim();
    let is_dot = matches!(mark, "•" | "◦" | "▪" | "▸" | "▾" | "■" | "○");
    let number = mark.strip_suffix(['.', ')']);
    let is_number = number.is_some_and(|number| {
        let mut letters = number.chars();
        let one = letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none();
        let all_in =
            |digits: &str| !number.is_empty() && number.chars().all(|c| digits.contains(c));
        one || all_in("0123456789") || all_in("ivxlcdm") || all_in("IVXLCDM")
    });
    text.ends_with(' ') && (is_dot || is_number)
}

/// Drawn by a browser, or by a program that is built on one.
fn is_in_page(element: &IUIAutomationElement) -> bool {
    let by = text(element, UIA_FrameworkIdPropertyId);
    matches!(&by[..], "Chrome" | "Gecko")
}

fn is_gecko(element: &IUIAutomationElement) -> bool {
    text(element, UIA_FrameworkIdPropertyId) == "Gecko"
}

fn can_be_edited(element: &IUIAutomationElement) -> bool {
    let read_only = || unsafe {
        let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId)?;
        pattern
            .DocumentRange()?
            .GetAttributeValue(UIA_IsReadOnlyAttributeId)
    };
    read_only().is_ok_and(|it: VARIANT| bool::try_from(&it) == Ok(false))
}

/// All that is in a plain field.
fn text_in(field: HWND) -> Option<String> {
    let ask = |what, size: usize, into: isize| {
        let (size, into, mut got) = (WPARAM(size), LPARAM(into), 0);
        let wait = SMTO_ABORTIFHUNG;
        let answer =
            unsafe { SendMessageTimeoutW(field, what, size, into, wait, 1000, Some(&mut got)) };
        (answer.0 != 0).then_some(got)
    };
    let mut text = vec![0u16; ask(WM_GETTEXTLENGTH, 0, 0)? + 1];
    let length = ask(WM_GETTEXT, text.len(), text.as_mut_ptr() as isize)?;
    Some(String::from_utf16_lossy(text.get(..length)?))
}

fn document_text(element: &IUIAutomationElement) -> Option<String> {
    unsafe {
        let pattern: IUIAutomationTextPattern =
            element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let text = pattern.DocumentRange().ok()?;
        // All of it.
        Some(text.GetText(-1).ok()?.to_string())
    }
}

fn without_last_end(text: &str) -> &str {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.strip_suffix('\r').unwrap_or(text)
}

/// Lines end as everywhere else.
fn shown(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// As much of it as is told, and whether there is more.
fn cut(text: &str) -> (String, bool) {
    match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => (text[..end].to_owned(), true),
        None => (text.to_owned(), false),
    }
}

/// `42.1184.4.7`: the same for the same thing in every look.
fn runtime_id(element: &IUIAutomationElement) -> Option<String> {
    const ARRAY_OF_NUMBERS: u16 = 0x2000 | 3;
    let value = property(element, UIA_RuntimeIdPropertyId)?;
    let mut parts = Vec::new();
    unsafe {
        // The type, and a pointer behind three reserved numbers.
        let raw = &value as *const VARIANT as *const u8;
        if *(raw as *const u16) != ARRAY_OF_NUMBERS {
            return None;
        }
        let array = *(raw.add(8) as *const *const SAFEARRAY);
        for i in 0..=SafeArrayGetUBound(array, 1).ok()? {
            let mut part = 0i32;
            SafeArrayGetElement(array, &i, &mut part as *mut i32 as *mut _).ok()?;
            parts.push(part.to_string());
        }
    }
    (!parts.is_empty()).then(|| parts.join("."))
}

/// Named as on macOS where that has the same thing.
#[allow(non_upper_case_globals)]
fn role_of(facts: &Facts) -> &'static str {
    let many_lines = facts.tall || facts.aria("multiline") == Some("true");
    match UIA_CONTROLTYPE_ID(facts.kind) {
        // Entries of a menu on a page, with a mark.
        _ if facts.aria_role.starts_with("menuitem") => "MenuItem",
        // A switch, or a button that stays pressed.
        UIA_ButtonControlTypeId if facts.toggled.is_some() => "CheckBox",
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "Button",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_RadioButtonControlTypeId => "RadioButton",
        // One that takes no text is only for choosing.
        UIA_ComboBoxControlTypeId if facts.editable => "ComboBox",
        UIA_ComboBoxControlTypeId => "PopUpButton",
        UIA_EditControlTypeId if facts.fixed && facts.is_cell => "Cell",
        UIA_EditControlTypeId if facts.fixed => "StaticText",
        UIA_EditControlTypeId if many_lines || facts.is_rich_text() => "TextArea",
        UIA_EditControlTypeId => "TextField",
        UIA_DocumentControlTypeId if facts.editable => "TextArea",
        UIA_DocumentControlTypeId if facts.in_page => "WebArea",
        UIA_DocumentControlTypeId => "Document",
        UIA_HyperlinkControlTypeId => "Link",
        UIA_TextControlTypeId if facts.is_heading => "Heading",
        UIA_TextControlTypeId => "StaticText",
        UIA_ImageControlTypeId => "Image",
        UIA_SliderControlTypeId => "Slider",
        // A field for a number.
        UIA_SpinnerControlTypeId if facts.editable && facts.takes_text => "TextField",
        UIA_SpinnerControlTypeId => "Incrementor",
        UIA_ProgressBarControlTypeId => "ProgressIndicator",
        UIA_TabItemControlTypeId => "TabItem",
        UIA_TabControlTypeId => "TabGroup",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_MenuControlTypeId => "Menu",
        UIA_MenuBarControlTypeId => "MenuBar",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_ListControlTypeId => "List",
        UIA_TreeItemControlTypeId => "TreeItem",
        UIA_TreeControlTypeId => "Outline",
        UIA_DataItemControlTypeId if facts.aria_role.ends_with("header") => "HeaderItem",
        UIA_DataItemControlTypeId if facts.is_cell => "Cell",
        UIA_DataItemControlTypeId => "Row",
        UIA_DataGridControlTypeId | UIA_TableControlTypeId => "Table",
        UIA_HeaderItemControlTypeId => "HeaderItem",
        UIA_HeaderControlTypeId => "Header",
        UIA_ToolBarControlTypeId => "Toolbar",
        UIA_ToolTipControlTypeId => "HelpTag",
        UIA_StatusBarControlTypeId => "StatusBar",
        UIA_ScrollBarControlTypeId => "ScrollBar",
        // Any other window within a window is no more than a part of it.
        UIA_WindowControlTypeId if facts.asks() => "Dialog",
        // Of a page in Firefox.
        UIA_PaneControlTypeId if facts.aria_role.contains("dialog") => "Dialog",
        UIA_TitleBarControlTypeId => "TitleBar",
        _ if facts.editable && facts.takes_text => "TextArea",
        // What stands there to a term. Only Firefox calls it so.
        _ if facts.aria_role == "definition" => "StaticText",
        _ => "Group",
    }
}

fn is_input(role: &str) -> bool {
    matches!(role, "TextField" | "TextArea" | "ComboBox")
}

/// Everything that says something, and controls even when they do not.
fn worth_listing(role: &str, label: &str) -> bool {
    !label.trim().is_empty()
        || is_input(role)
        || matches!(
            role,
            "Button"
                | "CheckBox"
                | "Dialog"
                | "Link"
                | "PopUpButton"
                | "RadioButton"
                | "Slider"
                | "WebArea"
        )
}

fn label_of(facts: &Facts) -> String {
    // Called like its column.
    if facts.kind == UIA_EditControlTypeId.0 && facts.fixed && facts.is_cell {
        return facts.value.clone().unwrap_or_default();
    }
    [Some(&facts.name), facts.value.as_ref(), Some(&facts.help)]
        .into_iter()
        .flatten()
        .find(|text| !text.trim().is_empty())
        .cloned()
        .unwrap_or_default()
}

fn describe(item: &mut Value, role: &str, facts: &Facts) {
    if is_input(role) {
        // `text` can be what is in the field, so say what it is for.
        let placeholder = facts.aria("placeholder").unwrap_or_default();
        let label = [&facts.name[..], placeholder, &facts.help]
            .into_iter()
            .find(|text| !text.trim().is_empty());
        let (label, has_more) = cut(label.unwrap_or_default());
        item["label"] = label.into();
        // `text` is not its name.
        match has_more {
            true => item["more"] = true.into(),
            false => drop(item.as_object_mut().map(|it| it.remove("more"))),
        }
    }
    if facts.password {
        item["secret"] = true.into();
        return;
    }
    let on = match facts.is_choice() {
        true => facts.selected.map(i32::from),
        false => facts.toggled,
    };
    let value = match on {
        Some(on) => Some(on.to_string()),
        // The address, which macOS does not tell.
        None if role == "Link" => None,
        None => facts.value.clone(),
    };
    let Some(value) = value else { return };
    let (told, is_cut) = cut(&value);
    if told.is_empty() || !is_input(role) && item["text"] == told[..] {
        return;
    }
    item["value"] = told.into();
    if is_cut {
        item["length"] = value.chars().count().into();
    }
}

/// Firefox draws the buttons of its window itself, and Windows tells about some more that are
/// elsewhere. `items` are those of one window: a second one has its own.
fn without_doubles(mut items: Vec<Value>) -> Vec<Value> {
    let drawn = |it: &&Value| it["role"] == "WindowButton" && it.get("in_title").is_none();
    let drawn = items.iter().filter(drawn);
    let mut known: HashSet<String> = drawn.map(|it| it["text"].to_string()).collect();
    items.retain_mut(|it| {
        let in_title = it.as_object_mut().and_then(|it| it.remove("in_title"));
        in_title.is_none() || known.insert(it["text"].to_string())
    });
    items
}

/// Something to click for itself, also within a row.
fn is_control(role: &str) -> bool {
    let controls = [
        "Button",
        "CheckBox",
        "Link",
        "PopUpButton",
        "RadioButton",
        "Slider",
        "TabItem",
    ];
    controls.contains(&role)
}

fn sort_of(facts: &Facts) -> Option<&'static str> {
    let said = facts.aria("sort").unwrap_or(&facts.status);
    let said = said.to_ascii_lowercase();
    match () {
        () if said.contains("descending") => Some("descending"),
        () if said.contains("ascending") => Some("ascending"),
        () => None,
    }
}

fn scrolls(facts: &Facts) -> bool {
    [
        UIA_ListControlTypeId,
        UIA_TreeControlTypeId,
        UIA_DataGridControlTypeId,
    ]
    .iter()
    .any(|kind| kind.0 == facts.kind)
}

/// What of `frame` can be seen within `visible`.
fn overlap((x, y, w, h): Frame, visible: Option<Frame>) -> Frame {
    let Some((vx, vy, vw, vh)) = visible else {
        return (x, y, w, h);
    };
    let (left, top) = (x.max(vx), y.max(vy));
    let (right, bottom) = ((x + w).min(vx + vw), (y + h).min(vy + vh));
    (left, top, right - left, bottom - top)
}

/// All of it can never be seen at once.
fn is_larger((_, _, w, h): Frame, visible: Option<Frame>) -> bool {
    visible.is_some_and(|(_, _, vw, vh)| w > vw || h > vh)
}

fn in_middle_of((x, y, w, h): Frame, (ox, oy, ow, oh): Frame) -> bool {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    (ox..=ox + ow).contains(&cx) && (oy..=oy + oh).contains(&cy)
}

fn reachable(frame: Frame, window: Option<Frame>) -> bool {
    frame.2 > 0.0 && frame.3 > 0.0 && window.is_none_or(|window| in_middle_of(frame, window))
}

/// The part of it that a click has to hit.
fn clicked(role: &str, frame: Frame) -> Frame {
    clx_ipc::clicked_part(role, frame.into()).into()
}

fn touches(frame: Frame, visible: Option<Frame>) -> bool {
    let (_, _, w, h) = overlap(frame, visible);
    w > 0.0 && h > 0.0
}

fn whole((x, y, w, h): Frame) -> [i64; 4] {
    [x, y, w, h].map(|n| n.round() as i64)
}

/// `cx` and `cy` are where a click on it goes.
fn item(role: &str, text: &str, frame: Frame, depth: usize) -> Value {
    let [x, y, w, h] = whole(frame);
    let (left, top, wide, high) = clicked(role, frame);
    let [cx, cy, ..] = whole((left + wide / 2.0, top + high / 2.0, 0.0, 0.0));
    json!({
        "role": role, "text": text, "depth": depth,
        "x": x, "y": y, "w": w, "h": h, "cx": cx, "cy": cy,
    })
}

// ── ? ocr ────────────────────────────────────────────────────────────────────

/// The texts in a picture of `area`, and where they are.
pub fn texts(picture: &Picture, area: Area) -> Result<Value, String> {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let items = read_texts(picture, area).map_err(|e| match e.code().is_ok() {
        true => "not_supported: Windows has no text recognition for your languages; add one in \
                 Settings, Language, Optional features"
            .to_string(),
        false => format!("cannot read the screen: {e}"),
    })?;
    Ok(items.into())
}

fn read_texts(picture: &Picture, (x, y, width, height): Area) -> ComResult<Vec<Value>> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let most = OcrEngine::MaxImageDimension()? as i32;
    // Small letters are read better from a bigger picture.
    let times = if width.max(height) * 2 <= most { 2 } else { 1 };
    let large = picture.enlarged(times)?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(large.pixels())?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        large.width,
        large.height,
    )?;
    let mut items = Vec::new();
    for line in engine.RecognizeAsync(&bitmap)?.get()?.Lines()? {
        let (mut left, mut top) = (f64::MAX, f64::MAX);
        let (mut right, mut bottom) = (0f64, 0f64);
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            let [rx, ry, rw, rh] = [r.X, r.Y, r.Width, r.Height].map(f64::from);
            (left, top) = (left.min(rx), top.min(ry));
            (right, bottom) = (right.max(rx + rw), bottom.max(ry + rh));
        }
        if right <= left {
            continue;
        }
        let times = f64::from(times);
        let (left, top) = (f64::from(x) + left / times, f64::from(y) + top / times);
        let (right, bottom) = (f64::from(x) + right / times, f64::from(y) + bottom / times);
        let mut item = item(
            "Text",
            &join_ideographs(&line.Text()?.to_string()),
            (left, top, right - left, bottom - top),
            0,
        );
        for key in ["role", "depth"] {
            item.as_object_mut().map(|item| item.remove(key));
        }
        items.push(item);
    }
    Ok(items)
}

/// The engine takes each ideograph for a word.
fn join_ideographs(text: &str) -> String {
    let is_one = |c: &char| matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}');
    let chars: Vec<char> = text.chars().collect();
    let keep = |&(i, c): &(usize, &char)| {
        let near = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(is_one);
        *c != ' ' || !near(i.checked_sub(1)) || !near(i.checked_add(1))
    };
    let kept = chars.iter().enumerate().filter(keep);
    kept.map(|(_, c)| *c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(kind: UIA_CONTROLTYPE_ID) -> Facts {
        Facts {
            kind: kind.0,
            name: "Name".into(),
            ..Facts::default()
        }
    }

    #[test]
    fn roles_are_those_that_scripts_know() {
        assert_eq!(role_of(&of(UIA_ButtonControlTypeId)), "Button");
        let choice = of(UIA_ComboBoxControlTypeId);
        assert_eq!(role_of(&choice), "PopUpButton");
        let editable = Facts {
            editable: true,
            ..choice
        };
        assert_eq!(role_of(&editable), "ComboBox");
        let mut field = of(UIA_EditControlTypeId);
        assert_eq!(role_of(&field), "TextField");
        field.aria = "readonly=false;multiline=true".into();
        assert_eq!(role_of(&field), "TextArea");
        let fixed = Facts {
            fixed: true,
            ..field.clone()
        };
        assert_eq!(role_of(&fixed), "StaticText");
        field.aria.clear();
        field.tall = true;
        assert_eq!(role_of(&field), "TextArea");
        let mut page = of(UIA_DocumentControlTypeId);
        assert_eq!(role_of(&page), "Document");
        page.in_page = true;
        assert_eq!(role_of(&page), "WebArea");
    }

    #[test]
    fn an_entry_with_a_button_has_a_text_besides() {
        let mut entry = of(UIA_ListItemControlTypeId);
        entry.name = "TeaCut".into();
        assert!(entry.has_besides("Tea"));
        assert!(!entry.has_besides("") && entry.has_besides("$"));
        entry.name = " Tea".into();
        assert!(!entry.has_besides("Tea"));
        assert!(!of(UIA_ButtonControlTypeId).has_besides("Tea"));
    }

    /// As Edge and Firefox tell them.
    #[test]
    fn an_entry_can_begin_like_a_marker() {
        let entry = (74.0, 149.0, 901.0, 22.0);
        let take = |name: &str, (text, x, w): (&str, f64, f64), then: &str, is_gecko, is_usual| {
            let mut facts = of(UIA_ListItemControlTypeId);
            facts.name = name.into();
            let begin = Begin {
                text: text.into(),
                place: (x, 150.0, w, 19.0),
                is_usual,
                then: then.into(),
            };
            let taken = facts.take_marker(&begin, entry, is_gecko);
            (taken, facts.name)
        };
        let edge = |name, begin, then| take(name, begin, then, false, false);
        let all = |name: &str| (true, name.to_owned());
        let none = |name: &str| (false, name.to_owned());
        // To Edge it is no part of the name.
        let name = "1.5 l water Buy";
        assert_eq!(edge(name, ("1. ", 58.0, 16.0), "1.5 l water "), all(name));
        assert_eq!(edge("J. Smith", ("• ", 57.0, 7.0), "J. "), all("J. Smith"));
        assert_eq!(edge("Kanji", ("一、", 42.0, 32.0), "Kanji"), all("Kanji"));
        assert_eq!(edge("שלום", (". 1", 975.0, 16.0), "שלום"), all("שלום"));
        // Within the entry, or none at all.
        assert_eq!(edge("Nine", ("9. ", 74.0, 16.0), "Nine"), all("Nine"));
        assert_eq!(
            edge("10. Ten", ("10. ", 74.0, 24.0), "10. "),
            all("10. Ten")
        );
        assert_eq!(
            edge("J. None", ("J. ", 74.0, 15.0), "None"),
            none("J. None")
        );
        assert_eq!(edge("Tea", ("Tea", 74.0, 30.0), ""), none("Tea"));

        let firefox = |name, begin, is_usual| take(name, begin, "", true, is_usual);
        let name = "1. 1.5 l water Buy";
        assert_eq!(
            firefox(name, ("1. ", 58.0, 16.0), true),
            all("1.5 l water Buy")
        );
        assert_eq!(
            firefox("• J. Smith", ("• ", 74.0, 15.0), true),
            all("J. Smith")
        );
        assert_eq!(firefox("→ Arrow", ("→ ", 54.0, 20.0), true), all("Arrow"));
        assert_eq!(
            firefox("J. None", ("J. ", 74.0, 14.0), false),
            none("J. None")
        );
        // One that the page has called itself.
        assert_eq!(
            firefox("Tea, 3 $", ("• ", 58.0, 15.0), true),
            all("Tea, 3 $")
        );
    }

    #[test]
    fn a_marker_is_no_text() {
        for mark in ["• ", "◦ ", "1. ", "12. ", "iv. ", "b) "] {
            assert!(is_mark(mark), "{mark}");
        }
        for text in ["•", "1.", "✓ ", "Tea ", "Tea. ", "1. Tea ", "No. 4 ", ""] {
            assert!(!is_mark(text), "{text}");
        }
    }

    #[test]
    fn the_same_thing_is_called_as_on_a_mac() {
        let mut meaning = of(UIA_GroupControlTypeId);
        meaning.aria_role = "definition".into();
        assert_eq!(role_of(&meaning), "StaticText");
        let mut switch = of(UIA_ButtonControlTypeId);
        switch.toggled = Some(0);
        assert_eq!(role_of(&switch), "CheckBox");
        let mut number = of(UIA_SpinnerControlTypeId);
        assert_eq!(role_of(&number), "Incrementor");
        (number.editable, number.takes_text) = (true, true);
        assert_eq!(role_of(&number), "TextField");
        let mut part = of(UIA_GroupControlTypeId);
        assert_eq!(role_of(&part), "Group");
        (part.editable, part.takes_text) = (true, true);
        assert_eq!(role_of(&part), "TextArea");
        let mut cell = of(UIA_DataItemControlTypeId);
        assert_eq!(role_of(&cell), "Row");
        cell.is_cell = true;
        assert_eq!(role_of(&cell), "Cell");
        cell.aria_role = "columnheader".into();
        assert_eq!(role_of(&cell), "HeaderItem");
        let mut size = of(UIA_EditControlTypeId);
        (size.name, size.value) = ("Size".into(), Some("1 KB".into()));
        assert_eq!(
            (role_of(&size), &label_of(&size)[..]),
            ("TextField", "Size")
        );
        (size.is_cell, size.fixed) = (true, true);
        assert_eq!((role_of(&size), &label_of(&size)[..]), ("Cell", "1 KB"));
        let mut window = of(UIA_WindowControlTypeId);
        assert_eq!(role_of(&window), "Group");
        window.aria_role = "alertdialog".into();
        assert_eq!(role_of(&window), "Dialog");
        let mut entry = of(UIA_CheckBoxControlTypeId);
        entry.aria_role = "menuitemcheckbox".into();
        assert_eq!(role_of(&entry), "MenuItem");
    }

    #[test]
    fn sorting_is_told_in_two_ways() {
        let mut header = of(UIA_HeaderItemControlTypeId);
        assert_eq!(sort_of(&header), None);
        header.status = "Sorted (Ascending)".into();
        assert_eq!(sort_of(&header), Some("ascending"));
        header.aria = "sort=descending".into();
        assert_eq!(sort_of(&header), Some("descending"));
        header.aria = "sort=none".into();
        assert_eq!(sort_of(&header), None);
    }

    #[test]
    fn texts_are_as_elsewhere() {
        assert_eq!(shown("a\r\nb\rc"), "a\nb\nc");
        assert_eq!(without_last_end("a\r\n\r\n"), "a\r\n");
        assert_eq!(without_last_end("a\r"), "a");
        assert_eq!(
            join_ideographs("水 瓶 is a bottle 水"),
            "水瓶 is a bottle 水"
        );
    }

    #[test]
    fn a_long_text_tells_that_it_is_longer() {
        let long = "水".repeat(MAX_TEXT + 1);
        let (told, has_more) = cut(&long);
        assert_eq!((told.chars().count(), has_more), (MAX_TEXT, true));
        assert_eq!(cut(&told), (told.clone(), false));

        let mut field = of(UIA_EditControlTypeId);
        field.value = Some(long.clone());
        let told_of = |facts: &Facts| {
            let (text, has_more) = cut(&label_of(facts));
            let mut it = item(role_of(facts), &text, Frame::default(), 0);
            if has_more {
                it["more"] = true.into();
            }
            describe(&mut it, role_of(facts), facts);
            it
        };
        let it = told_of(&field);
        assert_eq!(it["value"], told[..]);
        assert_eq!(
            (&it["length"], it.get("more")),
            (&json!(MAX_TEXT + 1), None)
        );
        // What is in it is not its name.
        field.name.clear();
        let it = told_of(&field);
        assert_eq!((&it["text"], &it["label"]), (&json!(told), &json!("")));
        assert_eq!(it.get("more"), None);
        field.name.clone_from(&long);
        let it = told_of(&field);
        assert_eq!((&it["label"], &it["more"]), (&json!(told), &json!(true)));

        let mut text = of(UIA_TextControlTypeId);
        text.name.clone_from(&long);
        let it = told_of(&text);
        assert_eq!((&it["text"], &it["more"]), (&json!(told), &json!(true)));
        assert_eq!((it.get("value"), it.get("length")), (None, None));
    }

    #[test]
    fn a_window_has_its_own_buttons() {
        let button = |text: &str, in_title: bool| match in_title {
            true => json!({"role": "WindowButton", "text": text, "in_title": true}),
            false => json!({"role": "WindowButton", "text": text}),
        };
        let left = |items| -> Vec<String> {
            let left = without_doubles(items).into_iter();
            left.map(|it| {
                assert!(it.get("in_title").is_none());
                it["text"].as_str().unwrap().to_owned()
            })
            .collect()
        };
        // Those that the program draws come after those that Windows tells about.
        let firefox = vec![button("Close", true), button("Close", false)];
        assert_eq!(left(firefox), ["Close"]);
        let other = vec![button("Minimize", true), button("Close", true)];
        assert_eq!(left(other), ["Minimize", "Close"]);
    }

    #[test]
    fn only_what_can_be_clicked() {
        let window = Some((100.0, 100.0, 400.0, 300.0));
        assert!(reachable((110.0, 110.0, 50.0, 20.0), window));
        assert!(!reachable((110.0, 900.0, 50.0, 20.0), window));
        assert!(!reachable((110.0, 110.0, 0.0, 20.0), window));
    }

    #[test]
    fn what_sticks_out_of_a_list_is_not_there() {
        let window = Some((0.0, 0.0, 400.0, 300.0));
        let list = overlap((0.0, 0.0, 400.0, 100.0), window);
        assert!(reachable((0.0, 70.0, 400.0, 40.0), Some(list)));
        assert!(!reachable((0.0, 90.0, 400.0, 40.0), Some(list)));
        assert!(reachable((0.0, 90.0, 400.0, 40.0), window));
        // And a menu that lies over it is no row that sticks out.
        assert!(touches((0.0, 90.0, 400.0, 40.0), Some(list)));
        assert!(!touches((0.0, 120.0, 400.0, 40.0), Some(list)));
        assert!(touches((0.0, 120.0, 400.0, 40.0), None));
    }

    /// For trying `clx-do` by hand while another clx runs, without a keyboard hook:
    /// `CLX_IPC=C:\x\clx.port cargo test … serve_for_a_while -- --ignored`
    /// With `CLX_DO_READ_IN_TEST=1` it does everything, whatever the settings say.
    #[test]
    #[ignore = "opens a control socket that clicks and types"]
    fn serve_for_a_while() {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        assert!(std::env::var_os("CLX_IPC").is_some(), "set CLX_IPC");
        // As the real clx is, because of tauri.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        capslockx_core::control::start(std::sync::Arc::new(crate::output::WinPlatform::new()));
        std::thread::sleep(Duration::from_secs(600));
    }
}
