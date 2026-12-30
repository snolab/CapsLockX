//! The control socket: `clx-do` and friends driving this process.
//!
//! [`clx_ipc`] carries lines; this decides what they mean. A line is either a
//! query or an effect in the language of [`crate::effects`].
//!
//! | Query | Answer |
//! |---|---|
//! | `? ping` | `capslockx <version>` |
//! | `? pos` | `x y` |
//! | `? mode` | the mode that counts for this connection |
//! | `? tree` | JSON: controls and texts of the front window |
//! | `? ocr`, `? ocr x y w h` | JSON: texts seen in the front window, or a region |
//!
//! `cfg mode=human` changes how the pointer moves and how keys are typed, see
//! [`Pace`]. It holds for all clients, until the next `cfg` or the end of clx.
//! `cfg` alone answers with it. `mode=human` does the same for one connection only,
//! comes before `cfg`, and is gone when the connection is, however it ends.
//!
//! `md` keeps a mouse button down between lines. While it does, this looks at it
//! every [`WATCH`] and lets go when the owner moves the mouse, the client is gone
//! or time is up. Whatever ends a drag early, a failed line included, ends the
//! script: the lines after it were written for a pointer that is somewhere else
//! now, so they are refused for the rest of the connection.
//!
//! Anything that can connect can type and click as the user, with whatever
//! permissions clx was granted. Who can connect is `clx_ipc`'s job.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use clx_ipc::Peer;
use unicode_segmentation::UnicodeSegmentation;

use crate::effects::{self, Effect, Point, Runner};
use crate::hold::{self, Hold, Keyboard, Pace, Pointer};
use crate::human::Dice;
use crate::platform::{MouseButton, Platform};
use crate::rhythm::{self, Press, Rhythm};

/// How long a client may sit silent mid-connection before another may act.
const IDLE_LEASE: Duration = Duration::from_millis(500);

/// How often a held button is looked after.
const WATCH: Duration = Duration::from_millis(10);

/// Start listening in the background. Failure is logged, never fatal: a clx
/// without its control socket is still a working clx.
pub fn start(platform: Arc<dyn Platform>) {
    let turn = Arc::new(Turn::default());
    let pace = Arc::new(Mutex::new(Pace::default()));
    let served = clx_ipc::serve(move |peer| {
        let mut session = Session::new(platform.clone(), turn.clone(), pace.clone(), peer);
        move |line: &str| session.handle(line)
    });
    match served {
        Ok(path) => eprintln!("[CLX] control socket: {}", path.display()),
        Err(e) => eprintln!("[CLX] control socket unavailable, `clx-do` will not work: {e}"),
    }
}

/// Whose turn it is to inject input.
///
/// A client keeps the turn between its lines, so two scripts running at once
/// do not type into each other's words. One that goes quiet loses it after
/// [`IDLE_LEASE`]: a forgotten `nc -U` must not lock everyone else out.
#[derive(Default)]
struct Turn {
    holder: Mutex<Option<Holder>>,
    changed: Condvar,
}

struct Holder {
    id: u64,
    /// `None` while an effect is being performed.
    idle_since: Option<Instant>,
}

impl Turn {
    fn lock(&self) -> MutexGuard<'_, Option<Holder>> {
        self.holder.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait for the turn. `true` if `id` has held it since its last line.
    fn take(&self, id: u64) -> bool {
        let mut holder = self.lock();
        loop {
            let wait = match &*holder {
                Some(h) if h.id != id => match h.idle_since {
                    None => Some(Duration::MAX),
                    Some(since) => IDLE_LEASE
                        .checked_sub(since.elapsed())
                        .filter(|left| !left.is_zero()),
                },
                _ => None,
            };
            holder = match wait {
                None => {
                    let kept = holder.as_ref().is_some_and(|h| h.id == id);
                    *holder = Some(Holder {
                        id,
                        idle_since: None,
                    });
                    return kept;
                }
                Some(Duration::MAX) => self.changed.wait(holder).unwrap_or_else(|e| e.into_inner()),
                Some(left) => {
                    self.changed
                        .wait_timeout(holder, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
            };
        }
    }

    /// The effect is done; keep the turn, but start the idle clock.
    fn rest(&self, id: u64) {
        if let Some(h) = self.lock().as_mut().filter(|h| h.id == id) {
            h.idle_since = Some(Instant::now());
        }
        self.changed.notify_all();
    }

    fn give_up(&self, id: u64) {
        let mut holder = self.lock();
        if holder.as_ref().is_some_and(|h| h.id == id) {
            *holder = None;
        }
        drop(holder);
        self.changed.notify_all();
    }
}

/// One connection.
struct Session {
    runner: Runner,
    /// For every client.
    pace: Arc<Mutex<Pace>>,
    /// For this connection. Nothing has to put it back.
    own: Manner,
    shared: Arc<Shared>,
}

/// What `mode=human kbd=laptop mousemode=trackpad` sets. Each stays as it is until
/// it is named.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Manner {
    pace: Option<Pace>,
    /// These two count only where the pace is human.
    keyboard: Option<Keyboard>,
    pointer: Option<Pointer>,
}

impl Manner {
    /// `None` if a word is not a setting, so that nothing is changed halfway.
    fn with(mut self, settings: &[&str]) -> Option<Self> {
        for setting in settings {
            match setting.split_once('=')? {
                ("mode" | "speed", name) => self.pace = Some(Pace::from_name(name)?),
                ("kbd", "laptop") => self.keyboard = Some(Keyboard::Laptop),
                ("mousemode", "trackpad") => self.pointer = Some(Pointer::Trackpad),
                _ => return None,
            }
        }
        Some(self)
    }
}

/// The part of a connection that the watcher of a held button needs too.
struct Shared {
    id: u64,
    platform: Arc<dyn Platform>,
    turn: Arc<Turn>,
    peer: Peer,
    grip: Mutex<Grip>,
}

#[derive(Default)]
struct Grip {
    hold: Option<Hold>,
    /// Counts the holds, so that a watcher knows its own.
    nth: u64,
    /// The client's own thread is performing a line, and will end the turn.
    busy: bool,
    /// Why a drag ended early. Nothing is performed after that.
    stopped: Option<String>,
}

impl Grip {
    fn may_go_on(&self) -> Result<(), String> {
        match &self.stopped {
            Some(why) => Err(format!("not performed, stopped before this: {why}")),
            None => Ok(()),
        }
    }
}

impl Shared {
    fn grip(&self) -> MutexGuard<'_, Grip> {
        self.grip.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn platform(&self) -> &dyn Platform {
        self.platform.as_ref()
    }

    /// Let go, and refuse the rest of the script.
    fn stop(&self, grip: &mut Grip, why: String) -> String {
        if let Some(hold) = grip.hold.take() {
            hold.release(self.platform());
        }
        let answer = format!("{why}; stopped here, the rest is not performed");
        grip.stopped.get_or_insert(why);
        answer
    }

    fn wanted(&self) -> Result<(), String> {
        match self.peer.is_gone() {
            true => Err("the client is gone".into()),
            false => Ok(()),
        }
    }

    /// `md`
    fn press(self: &Arc<Self>, button: MouseButton) -> Result<(), String> {
        let mut grip = self.grip();
        grip.nth += 1;
        let nth = grip.nth;
        // It may have left while this waited for its turn.
        let pressed = self
            .wanted()
            .and_then(|()| Hold::press(self.platform(), button));
        match pressed {
            Ok(hold) => grip.hold = Some(hold),
            // What follows was written for a drag, so it must not happen.
            Err(why) => return Err(self.stop(&mut grip, why)),
        }
        let watched = Arc::downgrade(self);
        // Weak, or the client would wait for the watcher to see the end.
        let watcher = std::thread::Builder::new()
            .name("clx-hold".into())
            .spawn(move || loop {
                std::thread::sleep(WATCH);
                match watched.upgrade() {
                    Some(shared) if shared.watch(nth) => {}
                    _ => return,
                }
            });
        match watcher {
            Ok(_) => Ok(()),
            Err(e) => Err(self.stop(&mut grip, format!("nothing can watch the button: {e}"))),
        }
    }

    /// Look after hold number `nth` once. `false` when it is over.
    fn watch(&self, nth: u64) -> bool {
        let mut grip = self.grip();
        let Some(hold) = grip.hold.as_ref().filter(|_| grip.nth == nth) else {
            return false;
        };
        let Err(why) = self.wanted().and_then(|()| hold.check(self.platform())) else {
            return true;
        };
        // Let go first: writing the log can block.
        self.stop(&mut grip, why.clone());
        // The client may be silent, and then nobody else would say so.
        if !grip.busy {
            self.turn.rest(self.id);
        }
        drop(grip);
        eprintln!("[CLX] drag stopped: {why}");
        false
    }

    /// One line while a button is down.
    fn perform_held(&self, effect: &Effect, pace: Pace, runner: &mut Runner) -> Result<(), String> {
        let result = match effect {
            // The lock is kept for the whole way, so the watcher waits; every
            // step makes the same checks.
            Effect::MouseTo { x, y } => self.moving(|hold, p| match pace {
                Pace::Normal | Pace::God => hold.move_to(p, *x, *y),
                Pace::Human => hold.stroll_to(p, *x, *y, &|| self.wanted()),
            }),
            Effect::MouseMove { dx, dy } => self.moving(|hold, p| match pace {
                Pace::Normal | Pace::God => hold.move_by(p, *dx, *dy),
                Pace::Human => hold.stroll_by(p, *dx, *dy, &|| self.wanted()),
            }),
            Effect::Scroll { dx, dy } if pace == Pace::Human => self.moving(|hold, p| {
                hold::swipe(p, *dx, *dy, &|| self.wanted().and_then(|()| hold.check(p)))
            }),
            Effect::Wait(time) => {
                let start = Instant::now();
                // The watcher does the watching; this only has to notice.
                while let Some(left) = time.checked_sub(start.elapsed()) {
                    if left.is_zero() || self.grip().stopped.is_some() {
                        break;
                    }
                    std::thread::sleep(left.min(WATCH));
                }
                Ok(())
            }
            Effect::ButtonUp(button) => {
                let mut grip = self.grip();
                match grip.hold.take() {
                    Some(hold) if hold.button() == *button => {
                        // Released either way, but only a drag that went well
                        // to the end is `ok`.
                        let went_well = hold.check(self.platform());
                        hold.release(self.platform());
                        went_well
                    }
                    other => {
                        grip.hold = other;
                        Err("another mouse button is down".into())
                    }
                }
            }
            Effect::ButtonDown(_) | Effect::Click { .. } | Effect::Drag { .. } => {
                Err("a mouse button is down; `mu` first".into())
            }
            other => self.keys(other, pace, runner),
        };
        let mut grip = self.grip();
        // What the watcher saw came first, and explains the rest.
        match (grip.stopped.clone(), result) {
            (Some(why), _) | (None, Err(why)) => Err(self.stop(&mut grip, why)),
            (None, Ok(())) => Ok(()),
        }
    }

    /// Everything that is not the mouse.
    fn keys(&self, effect: &Effect, pace: Pace, runner: &mut Runner) -> Result<(), String> {
        if pace != Pace::Human {
            return runner.perform(effect, self.platform());
        }
        let go_on = || self.wanted().and_then(|()| self.grip().may_go_on());
        match effect {
            Effect::Type(text) => {
                let ones: Vec<&str> = text.graphemes(true).collect();
                let presses: Vec<Press> = ones.iter().map(|one| Press::Text(one)).collect();
                match self.press_keys(&presses, &go_on) {
                    Ok(()) => runner.was_typed(text),
                    Err((why, count)) => {
                        runner.was_typed(&ones[..count].concat());
                        return Err(self.stop(&mut self.grip(), why));
                    }
                }
                Ok(())
            }
            Effect::Key { key, mods } => self
                .press_keys(&[Press::Combo(*key, mods)], &go_on)
                .map_err(|(why, _)| self.stop(&mut self.grip(), why)),
            other => runner.perform(other, self.platform()),
        }
    }

    fn press_keys(
        &self,
        presses: &[Press],
        go_on: &dyn Fn() -> Result<(), String>,
    ) -> Result<(), (String, usize)> {
        let events = Rhythm::load().plan(&Press::strokes(presses), &mut Dice::new());
        rhythm::perform(self.platform(), presses, &events, go_on)
    }

    fn moving(
        &self,
        step: impl FnOnce(&mut Hold, &dyn Platform) -> Result<(), String>,
    ) -> Result<(), String> {
        match self.grip().hold.as_mut() {
            Some(hold) => step(hold, self.platform()),
            None => Ok(()), // Stopped just now. The caller says why.
        }
    }
}

impl Session {
    fn new(
        platform: Arc<dyn Platform>,
        turn: Arc<Turn>,
        pace: Arc<Mutex<Pace>>,
        peer: Peer,
    ) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            runner: Runner::new(),
            pace,
            own: Manner::default(),
            shared: Arc::new(Shared {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                platform,
                turn,
                peer,
                grip: Mutex::default(),
            }),
        }
    }

    fn handle(&mut self, line: &str) -> Result<Option<String>, String> {
        // Queries inject nothing, so they never wait for a turn.
        let words: Vec<&str> = line.split_whitespace().collect();
        let answer = match (line.trim().strip_prefix('?'), &words[..]) {
            (Some(query), _) => Some(self.query(query.trim()).map(Some)),
            (None, ["cfg", settings @ ..]) => Some(self.configure(settings)),
            (None, settings @ [first, ..]) if is_setting(first) => {
                Some(match self.own.with(settings) {
                    Some(own) => {
                        self.own = own;
                        Ok(None)
                    }
                    None => Err(SETTINGS.into()),
                })
            }
            _ => None,
        };
        if let Some(answer) = answer {
            return answer.map_err(|why| {
                let mut grip = self.shared.grip();
                match grip.hold {
                    // A script that cannot see must not go on dragging.
                    Some(_) => self.shared.stop(&mut grip, why),
                    None => why,
                }
            });
        }
        let effect = effects::parse(line);
        if effect == Effect::Comment {
            return Ok(None);
        }
        let shared = self.shared.clone();
        shared.grip().may_go_on()?;
        if !shared.turn.take(shared.id) {
            // Somebody else may have typed since, so `retype` must not
            // backspace over what is now their text.
            self.runner = Runner::new();
        }
        let result = self.perform(&effect);
        // A button that is down keeps the turn: nobody else may click now. The
        // watcher ends that if this client does not.
        let mut grip = shared.grip();
        grip.busy = false;
        if grip.hold.is_none() {
            shared.turn.rest(shared.id);
        }
        drop(grip);
        result.map(|()| None)
    }

    fn perform(&mut self, effect: &Effect) -> Result<(), String> {
        let shared = &self.shared;
        let pace = self.pace();
        // Both under one lock, or a drag that is stopped in between would let
        // this line through.
        let held = {
            let mut grip = shared.grip();
            grip.may_go_on()?;
            grip.busy = true;
            grip.hold.is_some()
        };
        if held {
            return shared.perform_held(effect, pace, &mut self.runner);
        }
        let wanted = || shared.wanted();
        // What follows a movement that was cut short was written for its end.
        let stroll = |to| {
            hold::stroll(shared.platform(), to, &wanted)
                .map_err(|why| shared.stop(&mut shared.grip(), why))
        };
        match effect {
            Effect::MouseTo { x, y } if pace == Pace::Human => stroll(Point::To(*x, *y)),
            Effect::MouseMove { dx, dy } if pace == Pace::Human => stroll(Point::By(*dx, *dy)),
            Effect::Scroll { dx, dy } if pace == Pace::Human => {
                hold::free_swipe(shared.platform(), *dx, *dy, &wanted)
                    .map_err(|why| shared.stop(&mut shared.grip(), why))
            }
            Effect::Click { button, times } if pace == Pace::Human => {
                hold::tap(shared.platform(), *button, *times, &wanted)
            }
            Effect::ButtonDown(button) => shared.press(*button),
            Effect::ButtonUp(_) => Err("no mouse button is down".into()),
            Effect::Drag { from, to, button } => {
                hold::drag(shared.platform(), *from, *to, *button, pace, &wanted).map_err(
                    |failed| match failed {
                        hold::Failed::BeforePress(why) => why,
                        hold::Failed::Halfway(why) => shared.stop(&mut shared.grip(), why),
                    },
                )
            }
            other => shared.keys(other, pace, &mut self.runner),
        }
    }

    fn pace(&self) -> Pace {
        self.own
            .pace
            .unwrap_or_else(|| *self.pace.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// `cfg`, `cfg mode=human`. `speed` is another word for `mode`.
    fn configure(&self, settings: &[&str]) -> Result<Option<String>, String> {
        let mut pace = self.pace.lock().unwrap_or_else(|e| e.into_inner());
        match settings {
            [] => Ok(Some(format!("mode={}", pace.name()))),
            [setting] => {
                let own = Manner::default().with(&[setting]);
                *pace = own
                    .and_then(|own| own.pace)
                    .ok_or("settings are `cfg mode=normal`, `cfg mode=human` and `cfg mode=god`")?;
                Ok(None)
            }
            _ => Err("one setting at a time, as in `cfg mode=human`".into()),
        }
    }

    fn query(&self, query: &str) -> Result<String, String> {
        let words: Vec<&str> = query.split_whitespace().collect();
        match words[..] {
            ["mode"] => Ok(match self.pace() {
                Pace::Human => format!(
                    "human kbd={:?} mousemode={:?}",
                    self.own.keyboard.unwrap_or_default(),
                    self.own.pointer.unwrap_or_default()
                )
                .to_lowercase(),
                pace => pace.name().into(),
            }),
            ["ping"] => Ok(format!("capslockx {}", env!("CARGO_PKG_VERSION"))),
            ["pos"] => match self.shared.platform.cursor_pos() {
                Some((x, y)) => Ok(format!("{x} {y}")),
                None => Err("pointer position is not available on this platform".into()),
            },
            ["tree"] => self.shared.platform.read_tree(),
            ["ocr"] => self.shared.platform.read_ocr(None),
            ["ocr", x, y, w, h] => match [x, y, w, h].map(str::parse::<i32>) {
                [Ok(x), Ok(y), Ok(w), Ok(h)] if w > 0 && h > 0 => {
                    self.shared.platform.read_ocr(Some((x, y, w, h)))
                }
                _ => Err("a region is `? ocr x y width height`, in whole points".into()),
            },
            _ => Err("unknown query; try `? ping`, `? pos`, `? tree` or `? ocr`".into()),
        }
    }
}

const SETTINGS: &str = "settings are `mode=normal`, `mode=human` and `mode=god`, `kbd=laptop` and \
                        `mousemode=trackpad`";

fn is_setting(word: &str) -> bool {
    let key = word.split_once('=').map(|(key, _)| key);
    matches!(key, Some("mode" | "speed" | "kbd" | "mousemode"))
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut grip = self.shared.grip();
        if let Some(hold) = grip.hold.take() {
            hold.release(self.shared.platform());
        }
        drop(grip);
        self.shared.turn.give_up(self.shared.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_platform::{Call, MockPlatform};
    use std::sync::atomic::AtomicBool;
    use std::thread;

    fn pair() -> (Arc<MockPlatform>, Session, Session) {
        let platform = Arc::new(MockPlatform::new());
        let turn = Arc::new(Turn::default());
        let pace: Arc<Mutex<Pace>> = Arc::default();
        let session =
            |turn| Session::new(platform.clone(), turn, pace.clone(), Peer::new(|| false));
        let (a, b) = (session(turn.clone()), session(turn));
        (platform, a, b)
    }

    /// A pointer at a known place, and a client that can go away.
    fn dragging() -> (Arc<MockPlatform>, Session, Arc<AtomicBool>) {
        let platform = Arc::new(MockPlatform::new());
        *platform.cursor.lock().unwrap() = Some((100, 100));
        let gone = Arc::new(AtomicBool::new(false));
        let seen = gone.clone();
        let peer = Peer::new(move || seen.load(Ordering::SeqCst));
        let session = Session::new(platform.clone(), Arc::default(), Arc::default(), peer);
        (platform, session, gone)
    }

    fn button_is_down(p: &MockPlatform) -> bool {
        !p.down.lock().unwrap().is_empty()
    }

    fn soon(done: impl Fn() -> bool) -> bool {
        (0..100).any(|_| {
            thread::sleep(Duration::from_millis(5));
            done()
        })
    }

    fn typed(platform: &MockPlatform) -> Vec<String> {
        let text = |c: Call| match c {
            Call::TypeText(t) => Some(t),
            _ => None,
        };
        platform.calls().into_iter().filter_map(text).collect()
    }

    #[test]
    fn queries_and_effects() {
        let (platform, mut s, _) = pair();
        let pong = s.handle("? ping").unwrap().unwrap();
        assert!(pong.starts_with("capslockx "), "{pong}");
        assert_eq!(s.handle("m 400 300"), Ok(None));
        assert_eq!(s.handle("? pos"), Ok(Some("400 300".into())));
        assert_eq!(s.handle("# note"), Ok(None));
        assert!(s.handle("? screen").is_err());
        assert!(s.handle("frobnicate").is_err());
        assert!(platform.calls().contains(&Call::MouseMoveTo(400, 300)));
    }

    #[test]
    fn reading_the_screen() {
        let (_, mut s, _) = pair();
        assert_eq!(s.handle("? tree"), Ok(Some("tree".into())));
        assert_eq!(s.handle("? ocr"), Ok(Some("ocr None".into())));
        assert_eq!(
            s.handle("? ocr -5 0  30 40"),
            Ok(Some("ocr Some((-5, 0, 30, 40))".into()))
        );
        for bad in ["? ocr 1 2 3", "? ocr 1 2 0 4", "? ocr a b c d", "? tree x"] {
            assert!(s.handle(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_script_finishes_before_another_client_acts() {
        let (platform, mut a, mut b) = pair();
        a.handle(r#"k "a1""#).unwrap();
        let other = thread::spawn(move || b.handle(r#"k "b""#));
        thread::sleep(Duration::from_millis(30));
        a.handle(r#"k "a2""#).unwrap();
        drop(a);
        other.join().unwrap().unwrap();
        assert_eq!(typed(&platform), ["a1", "a2", "b"]);
    }

    #[test]
    fn an_idle_client_loses_its_turn_but_not_its_place() {
        let (platform, mut a, mut b) = pair();
        a.handle(r#"k "draft""#).unwrap();
        b.handle(r#"k "b""#).unwrap();
        drop(b);
        // Revising now would erase what `b` typed.
        a.handle(r#"retype "drafts""#).unwrap();
        assert_eq!(typed(&platform), ["draft", "b", "drafts"]);
        let erased = |c: &Call| matches!(c, Call::KeyDown(crate::KeyCode::Backspace));
        assert_eq!(platform.count(erased), 0);
    }

    #[test]
    fn queries_do_not_wait() {
        let (_, mut a, mut b) = pair();
        a.handle("k a").unwrap();
        let start = Instant::now();
        b.handle("? ping").unwrap();
        assert!(start.elapsed() < IDLE_LEASE / 2);
    }

    #[test]
    fn a_mode_holds_for_every_client_until_the_next() {
        let (p, mut a, mut b) = pair();
        *p.cursor.lock().unwrap() = Some((0, 0));
        let moves = |s: &mut Session, line: &str| {
            p.clear();
            assert_eq!(s.handle(line), Ok(None), "{line}");
            let moved = |c: &&Call| matches!(c, Call::MouseMoveTo(..));
            p.calls().iter().filter(moved).count()
        };
        assert_eq!(a.handle("cfg"), Ok(Some("mode=normal".into())));
        for bad in [
            "cfg mode=quick",
            "cfg human",
            "cfg x=human",
            "cfg mode=god y",
        ] {
            assert!(a.handle(bad).is_err(), "{bad}");
        }
        assert_eq!(a.handle("cfg speed=human"), Ok(None));
        drop(a);
        assert_eq!(b.handle("cfg"), Ok(Some("mode=human".into())));
        assert!(moves(&mut b, "m 100 100") > 2);
        assert_eq!(b.handle("md"), Ok(None));
        assert!(moves(&mut b, "m 300 100") > 2);
        assert!(moves(&mut b, "m cur -50 0") > 2);
        assert_eq!(p.cursor_pos(), Some((250, 100)));
        assert_eq!(b.handle("cfg mode=god"), Ok(None));
        assert_eq!(moves(&mut b, "m 300 100"), 1);
        assert_eq!(b.handle("mu"), Ok(None));
        assert_eq!(moves(&mut b, "drag 0 0 -> 900 0"), 2);
        assert!(!button_is_down(&p));
    }

    #[test]
    fn a_mode_of_one_connection_stays_there() {
        let (p, mut a, mut b) = pair();
        *p.cursor.lock().unwrap() = Some((0, 0));
        assert!(a.handle("mode=quick").is_err());
        for bad in ["kbd=piano", "mode=human kbd=x", "kbd=laptop x"] {
            assert!(a.handle(bad).is_err(), "{bad}");
        }
        // A device alone changes nothing yet, and stays when the mode comes later.
        assert_eq!(a.handle("kbd=laptop"), Ok(None));
        assert_eq!(a.handle("? mode"), Ok(Some("normal".into())));
        assert_eq!(a.handle("speed=human"), Ok(None));
        let human = "human kbd=laptop mousemode=trackpad";
        assert_eq!(a.handle("? mode"), Ok(Some(human.into())));
        // Neither the other connection nor the setting for all has changed.
        assert_eq!(b.handle("? mode"), Ok(Some("normal".into())));
        assert_eq!(a.handle("cfg"), Ok(Some("mode=normal".into())));
        assert_eq!(b.handle("cfg mode=god"), Ok(None));
        assert_eq!(a.handle("? mode"), Ok(Some(human.into())));
        a.handle(r#"k "ab""#).unwrap();
        assert_eq!(typed(&p), ["a", "b"]);
        drop(a);
        p.clear();
        b.handle(r#"k "ab""#).unwrap();
        assert_eq!(typed(&p), ["ab"]);
        assert_eq!(b.handle("cfg"), Ok(Some("mode=god".into())));
    }

    #[test]
    fn a_human_types_whole_characters_and_whole_combos() {
        let (p, mut s, _) = dragging();
        s.handle("mode=human").unwrap();
        let start = Instant::now();
        s.handle("k \"e\u{301}水👩\u{200d}👧🇯🇵\\n\"").unwrap();
        assert_eq!(typed(&p), ["e\u{301}", "水", "👩\u{200d}👧", "🇯🇵", "\n"]);
        assert!(start.elapsed() > Duration::from_millis(5 * 40));
        p.clear();
        s.handle("k c-s-t").unwrap();
        let human = p.calls();
        p.clear();
        s.handle("mode=normal").unwrap();
        s.handle("k c-s-t").unwrap();
        assert_eq!(human, p.calls());
        // `retype` still knows what is there.
        s.handle("mode=human").unwrap();
        s.handle(r#"k "tea""#).unwrap();
        p.clear();
        s.handle(r#"retype "teas""#).unwrap();
        assert_eq!(typed(&p), ["s"]);
    }

    #[test]
    fn human_typing_ends_with_its_client() {
        let (p, mut s, gone) = dragging();
        s.handle("mode=human").unwrap();
        let (seen, leave) = (p.clone(), gone.clone());
        let t = thread::spawn(move || {
            while typed(&seen).len() < 2 {
                thread::sleep(Duration::from_millis(1));
            }
            leave.store(true, Ordering::SeqCst);
        });
        let why = s.handle(r#"k "abcdefghijklmnop""#).unwrap_err();
        assert!(why.contains("gone"), "{why}");
        t.join().unwrap();
        assert!((2..=3).contains(&typed(&p).len()));
        assert!(s.handle(r#"k "x""#).is_err());
    }

    #[test]
    fn a_wait_is_as_long_as_it_says_in_every_mode() {
        let (_, mut s, _) = dragging();
        s.handle("mode=human").unwrap();
        // A busy computer makes every sleep longer, so compare with a plain one.
        let shortest = |wait: &mut dyn FnMut()| {
            let took = (0..5).map(|_| {
                let start = Instant::now();
                wait();
                start.elapsed().as_millis()
            });
            took.min().unwrap()
        };
        let plain = shortest(&mut || thread::sleep(Duration::from_millis(50)));
        let took = shortest(&mut || drop(s.handle("w 50ms").unwrap()));
        assert!((50..plain * 2).contains(&took), "{took}, plain {plain}");
    }

    #[test]
    fn a_click_does_not_follow_a_human_movement_that_was_cut_short() {
        let (p, mut s, _) = dragging();
        let owner = p.clone();
        assert_eq!(s.handle("cfg mode=human"), Ok(None));
        let start = p.cursor_pos();
        let t = thread::spawn(move || {
            while owner.cursor_pos() == start {
                thread::sleep(Duration::from_millis(1));
            }
            *owner.cursor.lock().unwrap() = Some((5, 900));
        });
        assert!(s.handle("m 900 100").unwrap_err().contains("moved"));
        t.join().unwrap();
        p.clear();
        assert!(s.handle("click").is_err());
        assert_eq!(p.calls(), []);
    }

    #[test]
    fn a_client_that_leaves_ends_a_human_movement() {
        let (p, mut s, gone) = dragging();
        for line in ["cfg mode=human", "m 100 100", "md"] {
            assert_eq!(s.handle(line), Ok(None), "{line}");
        }
        let (pointer, leave) = (p.clone(), gone.clone());
        let t = thread::spawn(move || {
            while pointer.cursor_pos() == Some((100, 100)) {
                thread::sleep(Duration::from_millis(1));
            }
            leave.store(true, Ordering::SeqCst);
        });
        assert!(s.handle("m 900 100").unwrap_err().contains("gone"));
        assert!(!button_is_down(&p));
        assert_ne!(p.cursor_pos(), Some((900, 100)));
        t.join().unwrap();
    }

    #[test]
    fn a_drag_in_pieces() {
        let (p, mut s, _) = dragging();
        for line in [
            "md",
            "m cur +20 0",
            "w 30ms",
            "m 150 120",
            "k shift",
            "mu",
            "m 1 1",
        ] {
            assert_eq!(s.handle(line), Ok(None), "{line}");
        }
        let mouse = |c: &Call| matches!(c, Call::MouseButton(..) | Call::MouseMoveTo(..));
        let calls: Vec<Call> = p.calls().into_iter().filter(mouse).collect();
        assert_eq!(
            calls,
            [
                Call::MouseButton(MouseButton::Left, true),
                Call::MouseMoveTo(120, 100),
                Call::MouseMoveTo(150, 120),
                Call::MouseButton(MouseButton::Left, false),
                Call::MouseMoveTo(1, 1),
            ]
        );
    }

    #[test]
    fn a_failed_line_lets_go_and_ends_the_script() {
        let bad = [
            "frobnicate",
            "m 50% 50%",
            "click",
            "md",
            "mu r",
            "drag cur -> 1 1",
            "\u{fffd}",
            "? poz",
        ];
        for line in bad {
            let (p, mut s, _) = dragging();
            s.handle("md").unwrap();
            assert!(s.handle(line).is_err(), "{line}");
            assert!(!button_is_down(&p), "{line}");
            assert!(s.handle(r#"k "x""#).is_err());
            assert!(s.handle("mu").is_err());
            assert_eq!(typed(&p), Vec::<String>::new());
            assert!(s.handle("? pos").is_ok());
        }
    }

    #[test]
    fn the_owner_takes_the_mouse() {
        // Between two lines, during a wait, and just before the end.
        for (line, pause) in [("m cur +5 0", 60), ("w 5s", 0), ("mu", 0)] {
            let (p, mut s, _) = dragging();
            s.handle("md").unwrap();
            let owner = p.clone();
            let moved = thread::spawn(move || {
                thread::sleep(Duration::from_millis(if line == "w 5s" { 50 } else { 0 }));
                *owner.cursor.lock().unwrap() = Some((400, 400));
            });
            if line != "w 5s" {
                moved.join().unwrap();
            }
            thread::sleep(Duration::from_millis(pause));
            let start = Instant::now();
            let why = s.handle(line).unwrap_err();
            assert!(why.contains("moved the pointer"), "{line}: {why}");
            assert!(start.elapsed() < Duration::from_secs(1));
            assert!(!button_is_down(&p));
            assert_eq!(p.cursor_pos(), Some((400, 400)));
        }
    }

    #[test]
    fn a_client_that_goes_away_lets_go() {
        // Its connection ends.
        let (p, mut s, _) = dragging();
        s.handle("md").unwrap();
        drop(s);
        assert!(!button_is_down(&p));
        // It is killed while clx is waiting on its behalf.
        let (p, mut s, gone) = dragging();
        s.handle("md").unwrap();
        gone.store(true, Ordering::SeqCst);
        let start = Instant::now();
        assert!(s.handle("w 9s").is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(!button_is_down(&p));
    }

    #[test]
    fn nobody_clicks_while_somebody_drags() {
        let (platform, mut a, mut b) = pair();
        *platform.cursor.lock().unwrap() = Some((0, 0));
        a.handle("md").unwrap();
        let other = thread::spawn(move || b.handle("click"));
        thread::sleep(IDLE_LEASE + Duration::from_millis(100));
        assert_eq!(platform.calls().len(), 1, "{:?}", platform.calls());
        // The owner stops the silent client, and the other one gets its turn.
        *platform.cursor.lock().unwrap() = Some((50, 50));
        assert!(soon(|| !button_is_down(&platform)));
        other.join().unwrap().unwrap();
        assert!(a.handle("mu").is_err());
    }

    #[test]
    fn a_whole_drag_in_one_line() {
        let (p, mut s, gone) = dragging();
        assert_eq!(s.handle("drag cur -> cur +60 0"), Ok(None));
        assert_eq!(p.cursor_pos(), Some((160, 100)));
        assert!(!button_is_down(&p));
        assert!(s.handle("mu").is_err(), "nothing is down");
        assert_eq!(s.handle("k a"), Ok(None), "and that was not a drag");
        // Nothing is pressed for a client that left while it was in the queue.
        gone.store(true, Ordering::SeqCst);
        p.clear();
        assert!(s.handle("drag 5 5 -> 60 0").is_err());
        assert!(s.handle("md").is_err());
        assert_eq!(p.calls(), []);
    }
}
