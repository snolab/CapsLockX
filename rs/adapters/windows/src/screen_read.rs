//! Reading the front window for the control socket: `? tree` and `? ocr`.
//!
//! Both answer one line of JSON as on macOS, with the same names of roles where
//! there is one, so that a script works on both. Points are pixels, as `m x y`
//! takes them. Off unless the user turned it on.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows::core::{w, Result as ComResult, BSTR, PCWSTR, VARIANT};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, SAFEARRAY,
};
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetUBound};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsChild, IsWindow,
    IsWindowVisible, SendMessageTimeoutW, WindowFromPoint, ES_MULTILINE, GA_ROOT, GWL_STYLE,
    GW_OWNER, HTCLOSE, HTHELP, HTMAXBUTTON, HTMINBUTTON, SMTO_ABORTIFHUNG, WM_NCHITTEST,
};

const TREE_BUDGET: Duration = Duration::from_secs(2);
const MAX_ELEMENTS: usize = 5000;
const MAX_DEPTH: usize = 60;
/// As on macOS; `clx-do` knows the number.
const MAX_TEXT: usize = 200;
/// More than this Windows does not recognise at once, on any version so far.
const MAX_PICTURE: i32 = 10_000;

fn allowed() -> Result<(), String> {
    // So that `serve_for_a_while` needs no change to the settings of the user.
    if crate::config_store::clx_do_read()
        || cfg!(test) && std::env::var_os("CLX_DO_READ_IN_TEST").is_some()
    {
        return Ok(());
    }
    Err("reading the screen is off; turn on \"Let clx-do read the screen\" in CapsLockX preferences".into())
}

struct Front {
    window: HWND,
    app: String,
}

fn front() -> Result<Front, String> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return Err("no application is in front".into());
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    if crate::output::is_out_of_reach(pid) {
        return Err(
            "the window in front belongs to a program that runs as administrator, and clx does \
             not, so Windows keeps it out"
                .into(),
        );
    }
    // A store app lives in a frame of another program.
    if class_of(window) == "ApplicationFrameWindow" {
        pid = guest_of(window, pid).unwrap_or(pid);
    }
    let path = crate::output::process_image_path(pid).unwrap_or_default();
    let file = path.rsplit('\\').next().unwrap_or_default();
    let stem = file.strip_suffix(".exe").unwrap_or(file).to_owned();
    Ok(Front {
        window,
        app: description_of(&path).unwrap_or(stem),
    })
}

fn class_of(window: HWND) -> String {
    let mut name = [0; 256];
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

fn title_of(window: HWND) -> String {
    let mut title = [0; 512];
    let length = unsafe { GetWindowTextW(window, &mut title) };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

fn frame_of(window: HWND) -> Option<Frame> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some(frame(rect))
}

/// The other process that has a window within this one.
fn guest_of(window: HWND, host: u32) -> Option<u32> {
    struct Search(u32, Option<u32>);
    unsafe extern "system" fn each(child: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search.0 as *mut Search);
        let mut pid = 0;
        GetWindowThreadProcessId(child, Some(&mut pid));
        if pid != search.0 {
            search.1 = Some(pid);
        }
        BOOL::from(search.1.is_none())
    }
    let mut search = Search(host, None);
    let _ = unsafe { EnumChildWindows(window, Some(each), LPARAM(&mut search as *mut _ as isize)) };
    search.1
}

/// `Google Chrome` for `chrome.exe`.
fn description_of(path: &str) -> Option<String> {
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

/// Controls and texts of the front window, as UI Automation reports them.
pub fn tree() -> Result<String, String> {
    allowed()?;
    let front = front()?;
    let reader = Reader::new().map_err(|e| format!("cannot use UI Automation: {e}"))?;
    let mut walk = Walk {
        reader,
        items: Vec::new(),
        ids: HashSet::new(),
        seen: 0,
        window: front.window,
        deadline: Instant::now(),
        cut: false,
        truncated: false,
        step_by_step: false,
        in_title: false,
    };
    // Open menus and lists are windows of their own, on top of it.
    for popup in popups_of(front.window) {
        walk.window(popup);
    }
    walk.window(front.window);
    if walk.seen == 0 {
        return Err("the program in front does not answer; it may be busy".into());
    }
    Ok(json!({
        "app": front.app,
        "window": title_of(front.window),
        "truncated": walk.truncated,
        "states": true,
        "items": walk.items,
    })
    .to_string())
}

fn popups_of(window: HWND) -> Vec<HWND> {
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
        if IsWindowVisible(other).as_bool()
            && !is_cloaked(other)
            && ours()
            && frame_of(other).is_some_and(shows)
        {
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

/// Visible for its program, but not on the screen.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let size = std::mem::size_of::<u32>() as u32;
    let into = &mut cloaked as *mut u32 as *mut _;
    unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, into, size) }.is_ok() && cloaked != 0
}

/// Whether a click there would go to another window, or to something else on this
/// one if the element is a window itself (`own`). One that lets clicks through does
/// not count.
fn is_covered(window: HWND, own: Option<HWND>, (x, y, w, h): Frame) -> bool {
    let middle = POINT {
        x: (x + w / 2.0).round() as i32,
        y: (y + h / 2.0).round() as i32,
    };
    unsafe {
        let hit = WindowFromPoint(middle);
        let top = GetAncestor(hit, GA_ROOT);
        if top == window {
            // A disabled one lets its parent answer.
            let related =
                |own| own == hit || IsChild(own, hit).as_bool() || IsChild(hit, own).as_bool();
            return own.is_some_and(|own| !related(own));
        }
        !top.is_invalid() && !is_cloaked(top)
    }
}

/// Whether this button closes, enlarges or hides the window. Also in a window that
/// draws them itself, as browsers do.
fn is_of_the_frame(window: HWND, (x, y, w, h): Frame) -> bool {
    /// Below that there is no such button, even on a large display.
    const TOP: f64 = 150.0;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    if !frame_of(window).is_some_and(|(_, top, _, _)| cy < top + TOP) {
        return false;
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
            100,
            Some(&mut part),
        )
    };
    answer.0 != 0 && [HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTHELP].contains(&(part as u32))
}

type Frame = (f64, f64, f64, f64);

fn frame(r: RECT) -> Frame {
    let [left, top, right, bottom] = [r.left, r.top, r.right, r.bottom].map(f64::from);
    (left, top, right - left, bottom - top)
}

struct Reader {
    automation: IUIAutomation2,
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
            let request = |scope| -> ComResult<IUIAutomationCacheRequest> {
                let request = automation.CreateCacheRequest()?;
                request.SetTreeScope(scope)?;
                for property in PROPERTIES {
                    request.AddProperty(property)?;
                }
                Ok(request)
            };
            Ok(Self {
                whole: request(TreeScope_Subtree)?,
                single: request(TreeScope_Element)?,
                automation,
            })
        }
    }
}

const PROPERTIES: [UIA_PROPERTY_ID; 23] = [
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
    password: bool,
    /// Can be written into.
    editable: bool,
    /// A plain field of Windows with several lines.
    tall: bool,
    value: Option<String>,
    toggled: Option<bool>,
    selected: Option<bool>,
}

struct Walk {
    reader: Reader,
    items: Vec<Value>,
    ids: HashSet<String>,
    seen: usize,
    /// The one that is being read.
    window: HWND,
    deadline: Instant,
    /// Not all of this window was read,
    cut: bool,
    /// or of one of them.
    truncated: bool,
    /// The whole tree at once took too long.
    step_by_step: bool,
    /// Within the title bar.
    in_title: bool,
}

impl Walk {
    fn window(&mut self, window: HWND) {
        let automation = self.reader.automation.clone();
        let read = |request: &IUIAutomationCacheRequest| unsafe {
            automation.ElementFromHandleBuildCache(window, request)
        };
        self.window = window;
        self.step_by_step = false;
        self.cut = false;
        let root = read(&self.reader.whole).or_else(|_| {
            self.step_by_step = true;
            self.deadline = Instant::now() + TREE_BUDGET;
            read(&self.reader.single)
        });
        match root {
            Ok(root) => self.visit(&root, 0, frame_of(window)),
            // A menu can close meanwhile.
            Err(_) => self.cut = unsafe { IsWindow(window) }.as_bool(),
        }
        self.truncated |= self.cut;
    }

    /// `visible`: the window, or the part of it that shows this.
    fn visit(&mut self, element: &IUIAutomationElement, depth: usize, visible: Option<Frame>) {
        // What is here already costs no more time.
        let late = self.step_by_step && Instant::now() > self.deadline;
        if self.seen >= MAX_ELEMENTS || depth > MAX_DEPTH || late {
            self.cut = true;
            return;
        }
        self.seen += 1;
        let yes = |property| flag(element, property).unwrap_or(false);
        let id = runtime_id(element);
        // Seen before, as a window on top.
        if id.as_ref().is_some_and(|id| !self.ids.insert(id.clone())) {
            return;
        }
        let facts = facts_of(element);
        let mut role = role_of(&facts);
        let place = unsafe { element.CachedBoundingRectangle() }.map(frame).ok();
        if let Some(place) = place.filter(|place| reachable(*place, visible)) {
            let label = label_of(&facts);
            // `click all button "Close"` must not close the window.
            if role == "Button" && (self.in_title || is_of_the_frame(self.window, place)) {
                role = "WindowButton";
            }
            if depth > 0 && !yes(UIA_IsOffscreenPropertyId) && worth_listing(role, &label) {
                let mut item = item(role, &label, place, depth);
                if let Some(id) = id {
                    item["id"] = id.into();
                }
                describe(&mut item, role, &facts);
                if yes(UIA_HasKeyboardFocusPropertyId) {
                    item["focused"] = true.into();
                }
                if flag(element, UIA_IsEnabledPropertyId) == Some(false) {
                    item["enabled"] = false.into();
                }
                if is_covered(self.window, window_of(element), place) {
                    item["covered"] = true.into();
                }
                self.items.push(item);
            }
        }
        if facts.password {
            return;
        }
        // Half of a row can stick out, over what is below the list.
        let within = match place.filter(|(_, _, w, h)| *w > 0.0 && *h > 0.0) {
            Some(place) if scrolls(&facts) || yes(UIA_IsScrollPatternAvailablePropertyId) => {
                Some(overlap(place, visible))
            }
            _ => visible,
        };
        let outside = self.in_title;
        self.in_title |= role == "TitleBar";
        for child in self.children(element) {
            self.visit(&child, depth + 1, within);
            if self.cut {
                break;
            }
        }
        self.in_title = outside;
    }

    fn children(&mut self, element: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
        let list = unsafe {
            match self.step_by_step {
                false => element.GetCachedChildren(),
                true => self
                    .reader
                    .automation
                    .ControlViewCondition()
                    .and_then(|controls| {
                        let request = &self.reader.single;
                        element.FindAllBuildCache(TreeScope_Children, &controls, request)
                    }),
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
    let mut facts = Facts {
        tall,
        kind: number(UIA_ControlTypePropertyId).unwrap_or(0),
        name: shown(&text(element, UIA_NamePropertyId)),
        class,
        help: shown(&text(element, UIA_HelpTextPropertyId)),
        status: text(element, UIA_ItemStatusPropertyId),
        aria: text(element, UIA_AriaPropertiesPropertyId),
        password,
        editable: writable && flag(element, UIA_ValueIsReadOnlyPropertyId) == Some(false),
        ..Facts::default()
    };
    // A password must not get out here either.
    if writable && !password {
        facts.value = Some(shown(&text(element, UIA_ValueValuePropertyId)));
    }
    if has(UIA_IsTogglePatternAvailablePropertyId) {
        facts.toggled = match number(UIA_ToggleToggleStatePropertyId) {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        };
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
        facts.value = document_text(element);
    }
    facts
}

impl Facts {
    fn is_rich_text(&self) -> bool {
        self.class.to_ascii_lowercase().contains("richedit")
    }

    fn aria(&self, key: &str) -> Option<&str> {
        let pairs = self.aria.split(';').filter_map(|pair| pair.split_once('='));
        pairs.into_iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}

fn document_text(element: &IUIAutomationElement) -> Option<String> {
    unsafe {
        let pattern: IUIAutomationTextPattern =
            element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let text = pattern.DocumentRange().ok()?;
        // It counts in halves of rare characters, and a line can end with two.
        let text = text.GetText(MAX_TEXT as i32 * 2 + 2).ok()?.to_string();
        // It always ends with one line end too many.
        Some(shown(without_last_end(&text)))
    }
}

fn without_last_end(text: &str) -> &str {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.strip_suffix('\r').unwrap_or(text)
}

/// Lines end as everywhere else, and there are not too many of them.
fn shown(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.chars().take(MAX_TEXT).collect()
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
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "Button",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_RadioButtonControlTypeId => "RadioButton",
        // One that takes no text is only for choosing.
        UIA_ComboBoxControlTypeId if facts.editable => "ComboBox",
        UIA_ComboBoxControlTypeId => "PopUpButton",
        UIA_EditControlTypeId if many_lines || facts.is_rich_text() => "TextArea",
        UIA_EditControlTypeId => "TextField",
        UIA_DocumentControlTypeId if facts.editable => "TextArea",
        UIA_DocumentControlTypeId => "Document",
        UIA_HyperlinkControlTypeId => "Link",
        UIA_TextControlTypeId => "StaticText",
        UIA_ImageControlTypeId => "Image",
        UIA_SliderControlTypeId => "Slider",
        UIA_SpinnerControlTypeId => "Spinner",
        UIA_ProgressBarControlTypeId => "ProgressBar",
        UIA_TabItemControlTypeId => "TabItem",
        UIA_TabControlTypeId => "TabList",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_MenuControlTypeId => "Menu",
        UIA_MenuBarControlTypeId => "MenuBar",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_ListControlTypeId => "List",
        UIA_TreeItemControlTypeId => "TreeItem",
        UIA_TreeControlTypeId => "Tree",
        UIA_DataItemControlTypeId => "Row",
        UIA_DataGridControlTypeId | UIA_TableControlTypeId => "Table",
        UIA_HeaderItemControlTypeId => "HeaderItem",
        UIA_HeaderControlTypeId => "Header",
        UIA_ToolBarControlTypeId => "Toolbar",
        UIA_ToolTipControlTypeId => "ToolTip",
        UIA_StatusBarControlTypeId => "StatusBar",
        UIA_ScrollBarControlTypeId => "ScrollBar",
        UIA_WindowControlTypeId => "Window",
        UIA_TitleBarControlTypeId => "TitleBar",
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
            "Button" | "CheckBox" | "Link" | "PopUpButton" | "RadioButton" | "Slider"
        )
}

fn label_of(facts: &Facts) -> String {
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
        item["label"] = label.unwrap_or_default().into();
    }
    if facts.password {
        item["secret"] = true.into();
        return;
    }
    let on = match role {
        "RadioButton" | "TabItem" => facts.selected,
        _ => facts.toggled,
    };
    let value = match on {
        Some(on) => Some(u8::from(on).to_string()),
        None => facts.value.clone(),
    };
    let label = item["text"].as_str().unwrap_or_default().to_owned();
    if let Some(value) = value.filter(|v| !v.is_empty() && (is_input(role) || *v != label)) {
        item["value"] = value.into();
    }
    if let Some(sort) = sort_of(facts) {
        item["sort"] = sort.into();
    }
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

fn in_middle_of((x, y, w, h): Frame, (ox, oy, ow, oh): Frame) -> bool {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    (ox..=ox + ow).contains(&cx) && (oy..=oy + oh).contains(&cy)
}

fn reachable(frame: Frame, window: Option<Frame>) -> bool {
    frame.2 > 0.0 && frame.3 > 0.0 && window.is_none_or(|window| in_middle_of(frame, window))
}

fn item(role: &str, text: &str, (x, y, w, h): Frame, depth: usize) -> Value {
    let whole = |n: f64| n.round() as i64;
    json!({
        "role": role,
        "text": text,
        "x": whole(x), "y": whole(y), "w": whole(w), "h": whole(h),
        "cx": whole(x + w / 2.0), "cy": whole(y + h / 2.0),
        "depth": depth,
    })
}

// ── ? ocr ────────────────────────────────────────────────────────────────────

/// Text in the front window, or in `region` (x, y, width, height).
pub fn ocr(region: Option<(i32, i32, i32, i32)>) -> Result<String, String> {
    allowed()?;
    let front = front()?;
    let (x, y, width, height) = match region {
        Some(region) => region,
        None => {
            let (x, y, w, h) = frame_of(front.window).ok_or("the window has no frame")?;
            (x as i32, y as i32, w as i32, h as i32)
        }
    };
    if width < 1 || height < 1 {
        return Err("there is nothing to read in an area of no size".into());
    }
    if width.max(height) > MAX_PICTURE {
        return Err(format!(
            "the area is larger than {MAX_PICTURE} pixels, which is too much"
        ));
    }
    let items = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        read_texts(x, y, width, height)
    };
    let items = items.map_err(|e| match e.code().is_ok() {
        true => "Windows has no text recognition for your languages; add one in Settings, \
                 Language, Optional features"
            .to_string(),
        false => format!("cannot read the screen: {e}"),
    })?;
    Ok(json!({ "app": front.app, "items": items }).to_string())
}

unsafe fn read_texts(x: i32, y: i32, width: i32, height: i32) -> ComResult<Vec<Value>> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let most = OcrEngine::MaxImageDimension()? as i32;
    // Small letters are read better from a bigger picture.
    let times = if width.max(height) * 2 <= most { 2 } else { 1 };
    let (wide, high) = (width * times, height * times);
    let pixels = capture((x, y, width, height), (wide, high))?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        wide,
        high,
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

/// Pixels as blue, green, red and one more, from the top row down.
unsafe fn capture(from: (i32, i32, i32, i32), (wide, high): (i32, i32)) -> ComResult<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::*;
    let (x, y, width, height) = from;
    let screen = GetDC(None);
    let memory = CreateCompatibleDC(screen);
    let bitmap = CreateCompatibleBitmap(screen, wide, high);
    let before = SelectObject(memory, bitmap);
    SetStretchBltMode(memory, HALFTONE);
    let how = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
    let copied = StretchBlt(memory, 0, 0, wide, high, screen, x, y, width, height, how);
    SelectObject(memory, before);
    if let Err(e) = copied.ok() {
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        return Err(e);
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: wide,
            // Negative: the top row first.
            biHeight: -high,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; wide as usize * high as usize * 4];
    let rows = GetDIBits(
        memory,
        bitmap,
        0,
        high as u32,
        Some(pixels.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(memory);
    ReleaseDC(None, screen);
    match rows {
        0 => Err(windows::core::Error::from_win32()),
        _ => Ok(pixels),
    }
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
        field.aria.clear();
        field.tall = true;
        assert_eq!(role_of(&field), "TextArea");
        assert_eq!(role_of(&of(UIA_DocumentControlTypeId)), "Document");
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
        assert_eq!(shown(&"水".repeat(300)).chars().count(), MAX_TEXT);
        assert_eq!(
            join_ideographs("水 瓶 is a bottle 水"),
            "水瓶 is a bottle 水"
        );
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
    }

    /// For trying `clx-do` by hand while another clx runs, without a keyboard hook:
    /// `CLX_IPC=C:\x\clx.port cargo test … serve_for_a_while -- --ignored`
    /// With `CLX_DO_READ_IN_TEST=1` it reads the screen whatever the settings say.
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
