//! An orange frame, for a moment, around what a program has taken a picture of: the user
//! sees each time that it happens, and of what.

use crate::permission::on_main;
use capslockx_core::platform::Area;
use core_graphics::display::CGDisplay;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSColor, NSTitlePosition, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SHOWN: Duration = Duration::from_millis(800);
/// A picture of the screen waits so long for a frame to go, because the user has to see it.
const LEAST: Duration = Duration::from_millis(300);
/// So many at once. One more waits for the first of them, as above.
const MOST: usize = 6;
const WIDTH: f64 = 4.0;
/// Above menus and full screens, as a screen saver is.
pub const ON_TOP: i32 = 1000;

/// A frame that is up, or will be as soon as the main thread comes to it.
struct Sign {
    id: u64,
    since: Instant,
}

static SIGNS: Mutex<Vec<Sign>> = Mutex::new(Vec::new());

fn signs() -> MutexGuard<'static, Vec<Sign>> {
    SIGNS.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    /// On the main thread, by the numbers of the signs.
    static WINDOWS: RefCell<Vec<(u64, Retained<NSWindow>)>> = const { RefCell::new(Vec::new()) };
}

/// Returns at once, unless there are many of them.
pub fn show(area: Area) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let first = {
        let mut signs = signs();
        (signs.len() >= MOST).then(|| signs.remove(0))
    };
    if let Some(first) = first {
        std::thread::sleep(LEAST.saturating_sub(first.since.elapsed()));
        on_main(move |_| take_down(first.id));
    }
    signs().push(Sign {
        id,
        since: Instant::now(),
    });
    on_main(move |mtm| put_up(mtm, id, area));
    std::thread::spawn(move || {
        std::thread::sleep(SHOWN);
        on_main(move |_| {
            take_down(id);
            // Not before, or `hide` would think that there is none.
            signs().retain(|sign| sign.id != id);
        });
    });
}

/// Returns when there is none any more, so that none is in the next picture of the screen.
pub fn hide() {
    let up = std::mem::take(&mut *signs());
    let Some(last) = up.last() else { return };
    std::thread::sleep(LEAST.saturating_sub(last.since.elapsed()));
    let (done, gone) = channel();
    on_main(move |_| {
        for sign in up {
            take_down(sign.id);
        }
        let _ = done.send(());
    });
    let _ = gone.recv_timeout(Duration::from_millis(500));
    // The next frame of the screen comes without them.
    std::thread::sleep(Duration::from_millis(40));
}

fn take_down(id: u64) {
    WINDOWS.with_borrow_mut(|windows| {
        windows.retain(|(sign, window)| {
            if *sign == id {
                window.orderOut(None);
            }
            *sign != id
        })
    });
}

fn put_up(mtm: MainThreadMarker, id: u64, (x, y, w, h): Area) {
    // AppKit counts from the bottom of the main screen.
    let bottom = CGDisplay::main().bounds().size.height - f64::from(y) - f64::from(h);
    let rect = CGRect::new(
        CGPoint::new(x.into(), bottom),
        CGSize::new(w.into(), h.into()),
    );
    // SAFETY: a borderless window, which is only ever ordered out.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    let frame = NSBox::new(mtm);
    frame.setBoxType(NSBoxType::Custom);
    frame.setTitlePosition(NSTitlePosition::NoTitle);
    frame.setBorderWidth(WIDTH);
    // The orange of the dot on the icon.
    let orange = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 149.0 / 255.0, 0.0, 1.0);
    frame.setBorderColor(&orange);
    frame.setFillColor(&NSColor::clearColor());
    window.setContentView(Some(&frame));
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(false);
    window.setIgnoresMouseEvents(true);
    window.setLevel(ON_TOP as isize);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    window.orderFrontRegardless();
    WINDOWS.with_borrow_mut(|windows| windows.push((id, window)));
}
