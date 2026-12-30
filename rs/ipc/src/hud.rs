//! `clx-do --hud "text" -- command`: a panel that says "hands off" for as long as
//! the command runs. It takes no focus and lets every click through.
//!
//! AppKit is loaded only here, because `clx-do` must otherwise start at once.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

const COUNT: u64 = 3;
/// "You can type again" stays so long.
const GOODBYE: Duration = Duration::from_millis(1800);
/// Between two looks at the command.
const TICK: f64 = 0.05;
/// How long a stopped command may take to clean up.
const PATIENCE: Duration = Duration::from_secs(3);
const INTERRUPT: c_int = 2;
const SIZE: (f64, f64) = (620.0, 92.0);

type Id = *mut c_void;
const NIL: Id = std::ptr::null_mut();

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Rect(f64, f64, f64, f64);

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn signal(signal: c_int, handler: *const c_void) -> *const c_void;
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn isatty(file: c_int) -> c_int;
}

/// The signal that came, so that the command does not go on without the panel.
static ENDED_BY: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(signal: c_int) {
    ENDED_BY.store(signal, Ordering::SeqCst);
}

/// Returns the exit status of the command, which is not started when the panel
/// cannot be shown.
pub fn run(text: &str, mut command: Command) -> Result<i32, String> {
    let mut hud =
        Hud::open().ok_or("cannot show the panel on this screen, so nothing was started")?;
    for signal_number in [1, 2, 15] {
        unsafe { signal(signal_number, on_signal as *const c_void) };
    }
    for left in (1..=COUNT).rev() {
        hud.say(&format!("Hands off in {left}…\n{text}"), Colour::Black);
        hud.pump_for(Duration::from_secs(1));
        if ENDED_BY.load(Ordering::SeqCst) != 0 {
            return Ok(128 + ENDED_BY.load(Ordering::SeqCst));
        }
    }
    // Its own group, so that a signal reaches all it has started. At a terminal it
    // stays in this one, or it could not read the keyboard.
    let own_group = unsafe { isatty(0) } == 0;
    if own_group {
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
    }
    let start = Instant::now();
    let child = command.spawn();
    let result = match child {
        Ok(child) => hud.watch(child, own_group, text, start),
        Err(e) => Err(format!("{}: {e}", command.get_program().to_string_lossy())),
    };
    hud.say("Done. You can type again.", Colour::Green);
    hud.pump_for(GOODBYE);
    result
}

enum Colour {
    Black,
    Red,
    Green,
}

struct Hud {
    objc: Objc,
    app: Id,
    /// The window and its text, for each display.
    panels: Vec<(Id, Id)>,
    /// What the panels were made for.
    displays: Vec<Rect>,
}

impl Hud {
    fn open() -> Option<Self> {
        unsafe {
            let objc = Objc::load()?;
            let _pool = objc.made("NSAutoreleasePool");
            let app = objc.get(objc.class("NSApplication"), "sharedApplication");
            if app.is_null() {
                return None;
            }
            // No Dock icon, no menu, and never the front application.
            objc.int(app, "setActivationPolicy:", 1);
            objc.get(app, "finishLaunching");
            let mut hud = Self {
                objc,
                app,
                panels: vec![],
                displays: vec![],
            };
            hud.follow_displays();
            if hud.panels.is_empty() {
                return None;
            }
            Some(hud)
        }
    }

    /// A panel on each display, also when one was added or moved since.
    fn follow_displays(&mut self) {
        let Some(displays) = (unsafe { displays() }).filter(|now| *now != self.displays) else {
            return;
        };
        let main_height = displays.first().map_or(0.0, |main| main.3);
        let place = |&Rect(x, y, w, h): &Rect| {
            // Cocoa counts from the bottom left of the first display.
            let bottom = main_height - y - h;
            let left = x + (w - SIZE.0) / 2.0;
            Rect(left, bottom + h - SIZE.1 - 48.0, SIZE.0, SIZE.1)
        };
        let places = displays.iter().map(place);
        let panels: Option<Vec<_>> = places.map(|at| unsafe { self.panel(at) }).collect();
        // Rather the old ones than none.
        if let Some(panels) = panels {
            for (old, _) in std::mem::replace(&mut self.panels, panels) {
                unsafe { self.objc.with(old, "orderOut:", NIL) };
            }
            self.displays = displays;
        }
    }

    unsafe fn panel(&self, place: Rect) -> Option<(Id, Id)> {
        let o = &self.objc;
        let make: extern "C" fn(Id, Id, Rect, usize, usize, bool) -> Id =
            std::mem::transmute(o.send);
        let place_text: extern "C" fn(Id, Id, Rect) -> Id = std::mem::transmute(o.send);
        // Borderless and not activating; buffered.
        let panel = make(
            o.get(o.class("NSPanel"), "alloc"),
            o.selector("initWithContentRect:styleMask:backing:defer:"),
            place,
            1 << 7,
            2,
            false,
        );
        if panel.is_null() {
            return None;
        }
        o.int(panel, "setLevel:", 1000);
        o.int(panel, "setIgnoresMouseEvents:", 1);
        o.int(panel, "setHidesOnDeactivate:", 0);
        // On every desktop, does not slide with them, also over full screen.
        o.int(panel, "setCollectionBehavior:", 1 | 1 << 4 | 1 << 8);
        let label = place_text(
            o.get(o.class("NSTextField"), "alloc"),
            o.selector("initWithFrame:"),
            Rect(16.0, 10.0, SIZE.0 - 32.0, SIZE.1 - 20.0),
        );
        for off in [
            "setBezeled:",
            "setDrawsBackground:",
            "setEditable:",
            "setSelectable:",
        ] {
            o.int(label, off, 0);
        }
        o.int(
            label,
            "setAlignment:",
            if cfg!(target_arch = "aarch64") { 1 } else { 2 },
        );
        o.int(label, "setMaximumNumberOfLines:", 2);
        o.with(
            label,
            "setTextColor:",
            o.get(o.class("NSColor"), "whiteColor"),
        );
        let font: extern "C" fn(Id, Id, f64) -> Id = std::mem::transmute(o.send);
        let font = font(o.class("NSFont"), o.selector("boldSystemFontOfSize:"), 22.0);
        o.with(label, "setFont:", font);
        o.with(o.get(panel, "contentView"), "addSubview:", label);
        o.get(panel, "orderFrontRegardless");
        Some((panel, label))
    }

    fn say(&self, text: &str, colour: Colour) {
        let o = &self.objc;
        let (r, g, b) = match colour {
            Colour::Black => (0.1, 0.1, 0.1),
            Colour::Red => (0.75, 0.1, 0.1),
            Colour::Green => (0.05, 0.5, 0.2),
        };
        unsafe {
            let pool = o.made("NSAutoreleasePool");
            let colour: extern "C" fn(Id, Id, f64, f64, f64, f64) -> Id =
                std::mem::transmute(o.send);
            let selector = o.selector("colorWithSRGBRed:green:blue:alpha:");
            let colour = colour(o.class("NSColor"), selector, r, g, b, 1.0);
            let text = o.string(text);
            for (panel, label) in &self.panels {
                o.with(*panel, "setBackgroundColor:", colour);
                o.with(*label, "setStringValue:", text);
                o.get(*panel, "orderFrontRegardless");
            }
            o.get(pool, "drain");
        }
        self.pump();
    }

    /// Lets the window server draw.
    fn pump(&self) {
        let o = &self.objc;
        unsafe {
            let pool = o.made("NSAutoreleasePool");
            let later: extern "C" fn(Id, Id, f64) -> Id = std::mem::transmute(o.send);
            let selector = o.selector("dateWithTimeIntervalSinceNow:");
            let until = later(o.class("NSDate"), selector, TICK);
            let next: extern "C" fn(Id, Id, u64, Id, Id, bool) -> Id = std::mem::transmute(o.send);
            let event = next(
                self.app,
                o.selector("nextEventMatchingMask:untilDate:inMode:dequeue:"),
                u64::MAX,
                until,
                o.string("kCFRunLoopDefaultMode"),
                true,
            );
            if !event.is_null() {
                o.with(self.app, "sendEvent:", event);
            }
            o.get(pool, "drain");
        }
    }

    fn pump_for(&self, time: Duration) {
        let start = Instant::now();
        while start.elapsed() < time {
            self.pump();
        }
    }

    fn watch(
        &mut self,
        mut child: Child,
        own_group: bool,
        text: &str,
        start: Instant,
    ) -> Result<i32, String> {
        let group = -(child.id() as c_int);
        let mut shown = None;
        let mut stopping = None;
        loop {
            let status = child.try_wait().map_err(|e| e.to_string())?;
            if let Some(status) = status {
                use std::os::unix::process::ExitStatusExt;
                let by_signal = 128 + status.signal().unwrap_or_default();
                // What it has started may still click. Without a signal from here that
                // is on purpose, such as a server that stays.
                while own_group && stopping.is_some() && unsafe { kill(group, 0) } == 0 {
                    if stopping.is_some_and(|since: Instant| since.elapsed() > PATIENCE) {
                        unsafe { kill(group, 9) };
                    }
                    self.pump();
                }
                return Ok(status.code().unwrap_or(by_signal));
            }
            let signal = ENDED_BY.swap(0, Ordering::SeqCst);
            if signal != 0 {
                stopping.get_or_insert_with(Instant::now);
                match own_group {
                    true => unsafe { kill(group, signal) },
                    // Ctrl+C at a terminal has reached it already.
                    false if signal == INTERRUPT => 0,
                    false => unsafe { kill(child.id() as c_int, signal) },
                };
            }
            let seconds = start.elapsed().as_secs();
            if shown != Some(seconds) {
                shown = Some(seconds);
                self.follow_displays();
                let line = format!("Test running, hands off  ·  {seconds} s\n{text}");
                self.say(&line, Colour::Red);
            }
            self.pump();
        }
    }
}

/// In the coordinates of the window server; the first is the main one.
unsafe fn displays() -> Option<Vec<Rect>> {
    let list = symbol(NIL, c"CGGetActiveDisplayList")?;
    let list: extern "C" fn(u32, *mut u32, *mut u32) -> i32 = std::mem::transmute(list);
    let bounds: extern "C" fn(u32) -> Rect = std::mem::transmute(symbol(NIL, c"CGDisplayBounds")?);
    let (mut ids, mut count) = ([0u32; 16], 0);
    if list(16, ids.as_mut_ptr(), &mut count) != 0 || count == 0 {
        return None;
    }
    Some(ids[..count as usize].iter().map(|id| bounds(*id)).collect())
}

unsafe fn symbol(library: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    // RTLD_DEFAULT: what has been loaded.
    let library = if library.is_null() {
        -2isize as *mut c_void
    } else {
        library
    };
    Some(dlsym(library, name.as_ptr())).filter(|found| !found.is_null())
}

struct Objc {
    send: *mut c_void,
    class: extern "C" fn(*const c_char) -> Id,
    selector: extern "C" fn(*const c_char) -> Id,
}

impl Objc {
    unsafe fn load() -> Option<Self> {
        let kit = c"/System/Library/Frameworks/AppKit.framework/AppKit";
        const NOW_AND_FOR_ALL: c_int = 2 | 8;
        if dlopen(kit.as_ptr(), NOW_AND_FOR_ALL).is_null() {
            return None;
        }
        Some(Self {
            send: symbol(NIL, c"objc_msgSend")?,
            class: std::mem::transmute::<*mut c_void, extern "C" fn(*const c_char) -> Id>(symbol(
                NIL,
                c"objc_getClass",
            )?),
            selector: std::mem::transmute::<*mut c_void, extern "C" fn(*const c_char) -> Id>(
                symbol(NIL, c"sel_registerName")?,
            ),
        })
    }

    fn class(&self, name: &str) -> Id {
        let name = CString::new(name).expect("no NUL in a name");
        (self.class)(name.as_ptr())
    }

    fn selector(&self, name: &str) -> Id {
        let name = CString::new(name).expect("no NUL in a name");
        (self.selector)(name.as_ptr())
    }

    unsafe fn get(&self, to: Id, what: &str) -> Id {
        let send: extern "C" fn(Id, Id) -> Id = std::mem::transmute(self.send);
        send(to, self.selector(what))
    }

    unsafe fn with(&self, to: Id, what: &str, argument: Id) -> Id {
        let send: extern "C" fn(Id, Id, Id) -> Id = std::mem::transmute(self.send);
        send(to, self.selector(what), argument)
    }

    unsafe fn int(&self, to: Id, what: &str, argument: isize) {
        let send: extern "C" fn(Id, Id, isize) = std::mem::transmute(self.send);
        send(to, self.selector(what), argument)
    }

    unsafe fn made(&self, class: &str) -> Id {
        self.get(self.class(class), "new")
    }

    unsafe fn string(&self, text: &str) -> Id {
        let text = CString::new(text.replace('\0', " ")).expect("just replaced");
        let make: extern "C" fn(Id, Id, *const c_char) -> Id = std::mem::transmute(self.send);
        let selector = self.selector("stringWithUTF8String:");
        make(self.class("NSString"), selector, text.as_ptr())
    }
}
