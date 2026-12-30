//! What clx tells the user for a moment, without a click or the focus: an orange frame around
//! what a program has taken a picture of, or a few words.

use crate::permission::on_main;
use capslockx_core::platform::Area;
use core_graphics::display::CGDisplay;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSColor, NSFont, NSScreen, NSTextField, NSTitlePosition,
    NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// One that has to go for another one, or for a picture of the screen, stays so long, because
/// the user has to see it.
const LEAST: Duration = Duration::from_millis(300);
/// So many frames at once. One more waits for the first of them, as above.
const MOST: usize = 6;
const WIDTH: f64 = 4.0;
/// Around the words of a note, and from the top of the screen.
const MARGIN: (f64, f64) = (20.0, 12.0);
const FROM_THE_TOP: f64 = 60.0;
/// A note that is wider gets more lines, and one with more lines is cut.
const WIDEST: f64 = 600.0;
const MOST_LINES: isize = 6;
/// As round as one with a single line.
const ROUND: f64 = 22.0;
/// Above menus and full screens, as a screen saver is.
pub const ON_TOP: i32 = 1000;

/// One that is up, or will be as soon as the main thread comes to it.
struct Sign {
    id: u64,
    is_note: bool,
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

/// Around `area`, of which there is a picture now.
pub fn frame(area: Area) {
    let time = Duration::from_millis(800);
    show(false, time, move |mtm| Some(framed(mtm, area)));
}

/// In place of an older one.
pub fn note(text: &str, time: Duration) {
    static ONE_AFTER_THE_OTHER: Mutex<()> = Mutex::new(());
    let _turn = ONE_AFTER_THE_OTHER.lock();
    let text = text.to_owned();
    show(true, time, move |mtm| noted(mtm, &text));
}

/// Returns at once, or as soon as there is room.
fn show(
    is_note: bool,
    time: Duration,
    make: impl FnOnce(MainThreadMarker) -> Option<(CGRect, Retained<NSView>)> + Send + 'static,
) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let in_the_way = {
        let signs = signs();
        let note = signs.iter().find(|sign| is_note && sign.is_note);
        let full = signs.first().filter(|_| signs.len() >= MOST);
        note.or(full).map(|old| (old.id, old.since))
    };
    if let Some((old, since)) = in_the_way {
        std::thread::sleep(LEAST.saturating_sub(since.elapsed()));
        end(old);
    }
    signs().push(Sign {
        id,
        is_note,
        since: Instant::now(),
    });
    on_main(move |mtm| {
        if let Some((place, view)) = make(mtm) {
            put_up(mtm, id, place, &view);
        }
    });
    std::thread::spawn(move || {
        std::thread::sleep(time);
        end(id);
    });
}

fn end(id: u64) {
    on_main(move |_| {
        take_down(id);
        // Not before, or `hide` would think that there is none.
        signs().retain(|sign| sign.id != id);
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

fn framed(mtm: MainThreadMarker, (x, y, w, h): Area) -> (CGRect, Retained<NSView>) {
    // AppKit counts from the bottom of the main screen.
    let bottom = CGDisplay::main().bounds().size.height - f64::from(y) - f64::from(h);
    let place = CGRect::new(
        CGPoint::new(x.into(), bottom),
        CGSize::new(w.into(), h.into()),
    );
    let frame = plain_box(mtm);
    frame.setBorderWidth(WIDTH);
    // The orange of the dot on the icon.
    let orange = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 149.0 / 255.0, 0.0, 1.0);
    frame.setBorderColor(&orange);
    frame.setFillColor(&NSColor::clearColor());
    (place, frame.into_super())
}

/// Below the menu bar of the screen that the user works on.
fn noted(mtm: MainThreadMarker, text: &str) -> Option<(CGRect, Retained<NSView>)> {
    let screen = NSScreen::mainScreen(mtm)?.visibleFrame();
    let words = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    words.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
    words.setTextColor(Some(&NSColor::whiteColor()));
    words.setMaximumNumberOfLines(MOST_LINES);
    let widest = WIDEST.min(screen.size.width - 4.0 * MARGIN.0);
    let size = words.sizeThatFits(CGSize::new(widest, screen.size.height));
    words.setFrameSize(size);
    let width = size.width + 2.0 * MARGIN.0;
    let height = size.height + 2.0 * MARGIN.1;
    let left = screen.origin.x + (screen.size.width - width) / 2.0;
    let bottom = screen.origin.y + screen.size.height - FROM_THE_TOP - height;
    let ground = plain_box(mtm);
    ground.setBorderWidth(0.0);
    ground.setCornerRadius(ROUND.min(height / 2.0));
    ground.setFillColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
        0.1, 0.1, 0.1, 0.92,
    ));
    words.setFrameOrigin(CGPoint::new(MARGIN.0, MARGIN.1));
    ground.addSubview(&words);
    let place = CGRect::new(CGPoint::new(left, bottom), CGSize::new(width, height));
    Some((place, ground.into_super()))
}

fn plain_box(mtm: MainThreadMarker) -> Retained<NSBox> {
    let plain = NSBox::new(mtm);
    plain.setBoxType(NSBoxType::Custom);
    plain.setTitlePosition(NSTitlePosition::NoTitle);
    plain
}

fn put_up(mtm: MainThreadMarker, id: u64, rect: CGRect, view: &NSView) {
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
    window.setContentView(Some(view));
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
