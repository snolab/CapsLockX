//! `clx-do --hud "text" -- command`: a panel that says "hands off" for as long as
//! the command runs. It takes no focus and lets every click through.
//!
//! Declared by hand because this crate has no dependencies.

use std::cell::RefCell;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const COUNT: u64 = 3;
/// "You can type again" stays so long.
const GOODBYE: Duration = Duration::from_millis(1800);
/// Between two looks at the command.
const TICK: Duration = Duration::from_millis(50);
/// How long a stopped command may take to clean up.
const PATIENCE: Duration = Duration::from_secs(3);
/// What a program ends with after Ctrl+C.
const INTERRUPTED: i32 = 0xC000_013A_u32 as i32;
/// On a display without scaling.
const SIZE: (i32, i32) = (620, 92);

const BLACK: u32 = 0x1a1a1a;
const RED: u32 = 0x1a1abf;
const GREEN: u32 = 0x33800d;

type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct WindowClass {
    style: u32,
    procedure: unsafe extern "system" fn(Handle, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
struct Message {
    window: Handle,
    message: u32,
    wide: usize,
    long: isize,
    time: u32,
    point: [i32; 2],
}

#[repr(C)]
struct Paint {
    dc: Handle,
    erase: i32,
    area: Rect,
    reserved: [u8; 40],
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WindowClass) -> u16;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        data: *const c_void,
    ) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, wide: usize, long: isize) -> isize;
    fn DestroyWindow(window: Handle) -> i32;
    fn SetWindowPos(window: Handle, after: isize, x: i32, y: i32, w: i32, h: i32, how: u32) -> i32;
    fn SetLayeredWindowAttributes(window: Handle, key: u32, alpha: u8, flags: u32) -> i32;
    fn InvalidateRect(window: Handle, area: *const Rect, erase: i32) -> i32;
    fn UpdateWindow(window: Handle) -> i32;
    fn PeekMessageW(message: *mut Message, window: Handle, from: u32, to: u32, how: u32) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn BeginPaint(window: Handle, paint: *mut Paint) -> Handle;
    fn EndPaint(window: Handle, paint: *const Paint) -> i32;
    fn GetClientRect(window: Handle, area: *mut Rect) -> i32;
    fn FillRect(dc: Handle, area: *const Rect, brush: Handle) -> i32;
    fn DrawTextW(dc: Handle, text: *const u16, length: i32, area: *mut Rect, how: u32) -> i32;
    fn EnumDisplayMonitors(
        dc: Handle,
        clip: *const Rect,
        each: unsafe extern "system" fn(Handle, Handle, *mut Rect, isize) -> i32,
        data: isize,
    ) -> i32;
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    fn GetDpiForWindow(window: Handle) -> u32;
    fn GetProcessWindowStation() -> Handle;
    fn GetUserObjectInformationW(
        object: Handle,
        what: i32,
        into: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(colour: u32) -> Handle;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        precision: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> Handle;
    fn SelectObject(dc: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn SetBkMode(dc: Handle, mode: i32) -> i32;
    fn SetTextColor(dc: Handle, colour: u32) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> Handle;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn SetInformationJobObject(job: Handle, what: i32, from: *const c_void, size: u32) -> i32;
    fn TerminateJobObject(job: Handle, status: u32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct JobLimits {
    times: [i64; 2],
    flags: u32,
    working_set: [usize; 2],
    processes: u32,
    affinity: usize,
    classes: [u32; 2],
    counters: [u64; 6],
    memory: [usize; 4],
}

static STOPPED: AtomicBool = AtomicBool::new(false);

/// Ctrl+C, or the terminal closes. The command gets it as well.
unsafe extern "system" fn on_stop(event: u32) -> i32 {
    STOPPED.store(true, Ordering::SeqCst);
    // The terminal closes, or the user logs off: Windows ends the program as soon
    // as this returns, and the command has to be stopped before.
    if event >= 2 {
        std::thread::sleep(Duration::from_secs(60));
    }
    1
}

thread_local! {
    static SHOWN: RefCell<(Vec<u16>, u32)> = const { RefCell::new((Vec::new(), BLACK)) };
}

/// Returns the exit status of the command, which is not started when the panel
/// cannot be shown.
pub fn run(text: &str, mut command: Command) -> Result<i32, String> {
    let mut hud = Hud::open().ok_or(
        "cannot show the panel, so nothing was started. It needs the desktop of somebody who is \
         logged in, which a service or a remote shell does not have",
    )?;
    unsafe { SetConsoleCtrlHandler(Some(on_stop), 1) };
    for left in (1..=COUNT).rev() {
        hud.say(&format!("Hands off in {left}…\n{text}"), BLACK);
        hud.pump_for(Duration::from_secs(1));
        if STOPPED.load(Ordering::SeqCst) {
            return Ok(INTERRUPTED);
        }
    }
    let result = match command.spawn() {
        Ok(child) => hud.watch(child, text),
        Err(e) => {
            const NOT_A_PROGRAM: i32 = 193;
            let program = command.get_program().to_string_lossy();
            let is_script =
                e.raw_os_error() == Some(NOT_A_PROGRAM) || e.kind() == std::io::ErrorKind::NotFound;
            let hint = match is_script {
                true => {
                    ". For a script name what runs it: `-- powershell -File test.ps1` or \
                         `-- cmd /c test`"
                }
                false => "",
            };
            Err(format!("{program}: {e}{hint}"))
        }
    };
    hud.say("Done. You can type again.", GREEN);
    hud.pump_for(GOODBYE);
    result
}

struct Hud {
    /// One on each display.
    panels: Vec<Handle>,
    displays: Vec<Rect>,
}

impl Hud {
    fn open() -> Option<Self> {
        const PER_MONITOR_V2: isize = -4;
        if !somebody_sees_it() {
            return None;
        }
        unsafe {
            // Fails if the program has said so already, which is as good.
            SetProcessDpiAwarenessContext(PER_MONITOR_V2);
            let class = WindowClass {
                style: 0,
                procedure: on_message,
                extra: [0; 2],
                instance: GetModuleHandleW(null()),
                icon: null_mut(),
                cursor: null_mut(),
                background: null_mut(),
                menu: null(),
                name: CLASS.as_ptr(),
            };
            RegisterClassW(&class);
        }
        let mut hud = Self {
            panels: vec![],
            displays: vec![],
        };
        hud.follow_displays();
        (!hud.panels.is_empty()).then_some(hud)
    }

    /// A panel on each display, also when one was added or moved since.
    fn follow_displays(&mut self) {
        let displays = displays();
        if displays.is_empty() || displays == self.displays {
            return;
        }
        let panels: Option<Vec<_>> = displays.iter().map(|at| unsafe { panel(at) }).collect();
        // Rather the old ones than none.
        if let Some(panels) = panels {
            for old in std::mem::replace(&mut self.panels, panels) {
                unsafe { DestroyWindow(old) };
            }
            self.displays = displays;
        }
    }

    fn say(&self, text: &str, colour: u32) {
        SHOWN.with_borrow_mut(|shown| *shown = (text.encode_utf16().collect(), colour));
        const TOPMOST: isize = -1;
        const KEEP_PLACE_AND_FOCUS: u32 = 0x1 | 0x2 | 0x10;
        for panel in &self.panels {
            unsafe {
                // Another window may have become topmost since.
                SetWindowPos(*panel, TOPMOST, 0, 0, 0, 0, KEEP_PLACE_AND_FOCUS);
                InvalidateRect(*panel, null(), 0);
                UpdateWindow(*panel);
            }
        }
        self.pump();
    }

    fn pump(&self) {
        let mut message = std::mem::MaybeUninit::<Message>::uninit();
        unsafe {
            while PeekMessageW(message.as_mut_ptr(), null_mut(), 0, 0, 1) != 0 {
                DispatchMessageW(message.as_ptr());
            }
        }
    }

    fn pump_for(&self, time: Duration) {
        let start = Instant::now();
        while start.elapsed() < time {
            self.pump();
            std::thread::sleep(TICK);
        }
    }

    fn watch(&mut self, mut child: Child, text: &str) -> Result<i32, String> {
        let job = Job::of(&child);
        let start = Instant::now();
        let mut shown = None;
        let mut stopping: Option<Instant> = None;
        loop {
            // First, because Ctrl+C reaches the command as well, and may end it now.
            if STOPPED.load(Ordering::SeqCst) {
                stopping.get_or_insert_with(Instant::now);
            }
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                // What it has started may still click. If nobody stopped it, that is
                // on purpose, such as a server that stays.
                if stopping.is_some()
                    || STOPPED.load(Ordering::SeqCst)
                    || status.code() == Some(INTERRUPTED)
                {
                    job.end();
                } else {
                    job.let_go();
                }
                return Ok(status.code().unwrap_or(1));
            }
            if stopping.is_some_and(|since| since.elapsed() > PATIENCE) {
                job.end();
                let _ = child.kill();
            }
            let seconds = start.elapsed().as_secs();
            if shown != Some(seconds) {
                shown = Some(seconds);
                self.follow_displays();
                let line = format!("Test running, hands off  ·  {seconds} s\n{text}");
                self.say(&line, RED);
            }
            self.pump_for(TICK);
        }
    }
}

/// Everything that the command starts.
struct Job(Handle);

impl Job {
    fn of(child: &Child) -> Self {
        unsafe {
            let job = Self(CreateJobObjectW(null(), null()));
            // Without the panel nothing may go on, also if this program is killed.
            const END_WITH_US: u32 = 0x2000;
            job.limit(END_WITH_US);
            AssignProcessToJobObject(job.0, child.as_raw_handle());
            job
        }
    }

    fn limit(&self, flags: u32) {
        const EXTENDED: i32 = 9;
        let limits = JobLimits {
            flags,
            ..JobLimits::default()
        };
        let size = std::mem::size_of::<JobLimits>() as u32;
        unsafe { SetInformationJobObject(self.0, EXTENDED, &limits as *const _ as _, size) };
    }

    /// What is still there may stay.
    fn let_go(&self) {
        self.limit(0);
    }

    fn end(&self) {
        unsafe { TerminateJobObject(self.0, INTERRUPTED as u32) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// `ClxDoHud`
const CLASS: [u16; 9] = [67, 108, 120, 68, 111, 72, 117, 100, 0];

unsafe fn panel(display: &Rect) -> Option<Handle> {
    const TOPMOST: u32 = 0x8;
    const CLICKS_GO_THROUGH: u32 = 0x20 | 0x8_0000;
    const NOT_IN_THE_TASKBAR: u32 = 0x80;
    const NEVER_ACTIVE: u32 = 0x0800_0000;
    const POPUP: u32 = 0x8000_0000;
    const SHOW_WITHOUT_FOCUS: u32 = 0x4 | 0x10 | 0x40;
    let window = CreateWindowExW(
        TOPMOST | CLICKS_GO_THROUGH | NOT_IN_THE_TASKBAR | NEVER_ACTIVE,
        CLASS.as_ptr(),
        CLASS.as_ptr(),
        POPUP,
        display.left,
        display.top,
        1,
        1,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    if window.is_null() {
        return None;
    }
    SetLayeredWindowAttributes(window, 0, 255, 2);
    let (width, height) = (scaled(window, SIZE.0), scaled(window, SIZE.1));
    let left = display.left + (display.right - display.left - width) / 2;
    let top = display.top + scaled(window, 48);
    let shown = SetWindowPos(window, 0, left, top, width, height, SHOW_WITHOUT_FOCUS);
    (shown != 0).then_some(window)
}

unsafe fn scaled(window: Handle, length: i32) -> i32 {
    length * GetDpiForWindow(window).max(96) as i32 / 96
}

unsafe extern "system" fn on_message(
    window: Handle,
    message: u32,
    wide: usize,
    long: isize,
) -> isize {
    const PAINT: u32 = 0x000F;
    const CLOSE: u32 = 0x0010;
    match message {
        // Somebody asks this program to end. The panel stays until the command has.
        CLOSE => {
            STOPPED.store(true, Ordering::SeqCst);
            0
        }
        PAINT => {
            draw(window);
            0
        }
        _ => DefWindowProcW(window, message, wide, long),
    }
}

unsafe fn draw(window: Handle) {
    let mut paint = std::mem::zeroed::<Paint>();
    let dc = BeginPaint(window, &mut paint);
    let mut area = Rect::default();
    GetClientRect(window, &mut area);
    SHOWN.with_borrow(|(text, colour)| {
        let brush = CreateSolidBrush(*colour);
        FillRect(dc, &area, brush);
        DeleteObject(brush);
        let face: Vec<u16> = OsStr::new("Segoe UI").encode_wide().chain([0]).collect();
        let height = -scaled(window, 24);
        let font = CreateFontW(height, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let before = SelectObject(dc, font);
        SetBkMode(dc, 1);
        SetTextColor(dc, 0xffffff);
        const CENTRE: u32 = 0x1;
        const NO_PREFIX: u32 = 0x800;
        const END_ELLIPSIS: u32 = 0x8000;
        area.top += scaled(window, 12);
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut area,
            CENTRE | NO_PREFIX | END_ELLIPSIS,
        );
        SelectObject(dc, before);
        DeleteObject(font);
    });
    EndPaint(window, &paint);
}

/// Services and remote shells can open windows too, where nobody sees them.
fn somebody_sees_it() -> bool {
    const FLAGS: i32 = 1;
    const VISIBLE: u32 = 1;
    let mut flags = [0u32; 3];
    let into = flags.as_mut_ptr().cast();
    let known = unsafe {
        GetUserObjectInformationW(GetProcessWindowStation(), FLAGS, into, 12, null_mut())
    };
    known != 0 && flags[2] & VISIBLE != 0
}

fn displays() -> Vec<Rect> {
    unsafe extern "system" fn each(_: Handle, _: Handle, area: *mut Rect, list: isize) -> i32 {
        (*(list as *mut Vec<Rect>)).push(*area);
        1
    }
    let mut list: Vec<Rect> = Vec::new();
    unsafe { EnumDisplayMonitors(null_mut(), null(), each, &mut list as *mut _ as isize) };
    list
}
