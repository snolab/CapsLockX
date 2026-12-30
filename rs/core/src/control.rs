//! The control socket: `clx-do` and friends driving this process.
//!
//! [`clx_ipc`] carries lines and knows what they mean, this performs them. A line is
//! either a query or an effect, see [`clx_ipc::effect`].
//!
//! | Query | Answer |
//! |---|---|
//! | `? ping` | `capslockx <version>` |
//! | `? caps` | JSON: what works here and what the user allows now |
//! | `? pos` | `x y` |
//! | `? ready` | nothing, but only when a press here is a click of its own, see [`Platform::ready_to_press`] |
//! | `? mode` | the mode that counts for this connection |
//! | `? tree` | JSON: controls and texts of the front window |
//! | `? tree all` | The same, and what is scrolled out of view, with `out` |
//! | `? hit ID x y` | JSON: `by`, what of a page would get a click there in place of the element with that `id`, or `around`, if only something would that the element is in |
//! | `? ocr`, `? ocr x y w h` | JSON: texts seen in the front window, or a region |
//! | `? call`, `? call <since> <name>` | JSON, when the user presses CLX+M: what is in front then. Without data if nobody has for a while |
//! | `? capture`, `? capture x y w h`, `? capture screen` | JSON: a picture of it, as PNG in base64 |
//!
//! `? call` makes the client one that listens, for as long as it is connected, see
//! [`crate::calls`]. It needs no permission, and nothing of the window is told without one.
//! The call counts as heard when another line comes on the same connection.
//!
//! A region that is within the front window shows only that window, whatever else lies on it.
//! Anything more shows what is on the screen, and is for the user to allow on its own. `window`
//! before the numbers means only what is of the front window there.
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
//! Anything that can connect could type, click and read as the user, with whatever
//! permissions clx was granted. Who can connect is `clx_ipc`'s job. What they may do then
//! is up to the user, see [`crate::access`]: all of that is checked here, for every line.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use clx_ipc::effect::{Question, Sight};
use clx_ipc::{Code, Peer, Place};
use unicode_segmentation::UnicodeSegmentation;

use crate::access::Access;
use crate::calls::{Calls, Listener, News};
use crate::effects::{self, Effect, Point, Runner};
use crate::hit::Hit;
use crate::hold::{self, Hold, Keyboard, Pace, Pointer};
use crate::human::Dice;
use crate::platform::{common, Area, Front, MouseButton, Platform, Scene};
use crate::rhythm::{self, Press, Rhythm};

/// How long a client may sit silent mid-connection before another may act.
const IDLE_LEASE: Duration = Duration::from_millis(500);

/// How often a held button is looked after.
const WATCH: Duration = Duration::from_millis(10);

/// How often a line that takes a while, or a held button, asks whether it still may. That
/// takes a part of a millisecond.
const ASK_AGAIN: Duration = Duration::from_millis(100);

/// So many characters are typed before that question.
const AT_ONCE: usize = 50;

/// Until a window that was asked to is in front.
const COMES: Duration = Duration::from_secs(3);

/// How many windows an error names.
const MOST_NAMES: usize = 12;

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
    /// It waits for the user to call it.
    listener: Option<Listener>,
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
    asked: Mutex<Instant>,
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
    /// The client knows it: it was the answer to one of its lines.
    told: bool,
}

impl Grip {
    fn may_go_on(&mut self) -> Result<(), String> {
        let Some(why) = &self.stopped else {
            return Ok(());
        };
        let (code, why) = Code::split(why);
        // What happened between two lines is news for the second.
        let code = match std::mem::replace(&mut self.told, true) {
            true => Code::Skipped,
            false => code,
        };
        Err(code.because(format!("not performed, stopped before this: {why}")))
    }
}

impl Shared {
    fn grip(&self) -> MutexGuard<'_, Grip> {
        self.grip.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn platform(&self) -> &dyn Platform {
        self.platform.as_ref()
    }

    /// Let go, and refuse the rest of the script. Returns what to answer.
    fn stop(&self, grip: &mut Grip, why: String) -> String {
        if let Some(hold) = grip.hold.take() {
            hold.release(self.platform());
        }
        let answer = format!("{why}; stopped here, the rest is not performed");
        grip.stopped.get_or_insert(why);
        grip.told = true;
        answer
    }

    /// A script that cannot see, or may not go on, must not go on dragging.
    fn refuse(&self, grip: &mut Grip, why: String) -> String {
        match grip.hold {
            Some(_) => self.stop(grip, why),
            None => why,
        }
    }

    /// The user allows it, and the system does.
    fn may(&self, what: Access) -> Result<(), String> {
        self.platform.allows(what)?;
        self.platform.able(what)
    }

    /// Whether to go on with something that takes a while.
    fn wanted(&self, what: Access) -> Result<(), String> {
        if self.peer.is_gone() {
            return Err("lost: the client is gone".into());
        }
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if asked.elapsed() < ASK_AGAIN {
            return Ok(());
        }
        *asked = Instant::now();
        drop(asked);
        self.may(what)
    }

    /// `md`
    fn press(self: &Arc<Self>, button: MouseButton) -> Result<(), String> {
        let ready = hold::ready(self.platform());
        let mut grip = self.grip();
        grip.nth += 1;
        let nth = grip.nth;
        // It may have left while this waited for its turn.
        let pressed = ready
            .and_then(|_| self.wanted(Access::Pointer))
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
        let fine = self.wanted(Access::Pointer);
        let Err(why) = fine.and_then(|()| hold.check(self.platform())) else {
            return true;
        };
        // Let go first: writing the log can block.
        self.stop(&mut grip, why.clone());
        grip.told = false;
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
                Pace::Human => hold.stroll_to(p, *x, *y, &|| self.wanted(Access::Pointer)),
            }),
            Effect::MouseMove { dx, dy } => self.moving(|hold, p| match pace {
                Pace::Normal | Pace::God => hold.move_by(p, *dx, *dy),
                Pace::Human => hold.stroll_by(p, *dx, *dy, &|| self.wanted(Access::Pointer)),
            }),
            Effect::Scroll { dx, dy } if pace == Pace::Human => self.moving(|hold, p| {
                let fine = || self.wanted(Access::Pointer).and_then(|()| hold.check(p));
                hold::swipe(p, *dx, *dy, &fine)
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
                    Some(hold) if hold.button() == (*button).into() => {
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
            Effect::ButtonDown(_)
            | Effect::Click { .. }
            | Effect::Drag { .. }
            | Effect::Open { .. }
            | Effect::Switch(_)
            | Effect::Reveal(_)
            | Effect::Pick(_) => Err("a mouse button is down; `mu` first".into()),
            other => self.keys(other, pace, runner),
        };
        let mut grip = self.grip();
        // What the watcher saw came first, and explains the rest.
        match (grip.stopped.clone(), result) {
            (Some(why), _) | (None, Err(why)) => Err(self.stop(&mut grip, why)),
            (None, Ok(())) => Ok(()),
        }
    }

    /// Brings a window to the front. Of several, the one that was there last.
    fn switch(&self, place: &Place) -> Result<(), String> {
        // It tells how other windows are called.
        self.may(Access::Read)?;
        let windows = self.platform().windows()?;
        let is_meant = |window: &Front| {
            let mut names = std::iter::once(&window.app).chain(&window.also);
            names.any(|app| place.fits(app, &window.title))
        };
        let Some(window) = windows.iter().find(|window| is_meant(window)) else {
            let mut names: Vec<String> = Vec::new();
            for window in &windows {
                names.push(format!("{:?} of {:?}", window.title, window.app));
            }
            let names = match names.len() {
                0 => "there is none".into(),
                n if n > MOST_NAMES => format!("{}, … {n} in all", names[..MOST_NAMES].join(", ")),
                _ => names.join(", "),
            };
            return Err(format!("not_found: no {place} on this desktop: {names}"));
        };
        // A dialog comes instead of its window.
        let is_there = || {
            let front = || self.platform().front();
            self.platform().is_in_front(window) || front().is_ok_and(|front| is_meant(&front))
        };
        if !is_there() {
            self.platform().bring_to_front(window)?;
        }
        if self.comes(COMES, &is_there)? {
            return Ok(());
        }
        // Such as a question of the system that lets nothing over it.
        let front = self.platform().front()?;
        Err(format!(
            "no_effect: {place} did not come to the front: there is {:?} of {:?}",
            front.title, front.app
        ))
    }

    fn open(&self, app: &str, patience: Duration) -> Result<(), String> {
        let start = Instant::now();
        let is_there = self.platform().open_app(app)?;
        // At least one look.
        let left = patience.saturating_sub(start.elapsed());
        match self.comes(left, &is_there)? {
            true => Ok(()),
            false => Err(format!(
                "timeout: {app:?} was started, but has no window in front after {}",
                clx_ipc::pretty(patience)
            )),
        }
    }

    /// Whether something is there within that time. Not longer than the client waits.
    fn comes(&self, patience: Duration, is_there: &dyn Fn() -> bool) -> Result<bool, String> {
        let start = Instant::now();
        while !is_there() {
            // To look again costs more than to see whether that is still wanted.
            for _ in 0..5 {
                if start.elapsed() >= patience {
                    return Ok(false);
                }
                self.wanted(Access::Pointer)?;
                std::thread::sleep(WATCH);
            }
        }
        Ok(true)
    }

    /// Everything that is not the mouse.
    fn keys(&self, effect: &Effect, pace: Pace, runner: &mut Runner) -> Result<(), String> {
        let go_on = || {
            self.wanted(Access::Keys)
                .and_then(|()| self.grip().may_go_on())
        };
        match effect {
            Effect::Type(text) if pace == Pace::Human => {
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
            Effect::Key { key, mods, times } if pace == Pace::Human => {
                let (key, mods) = effects::combination(*key, mods);
                let presses: Vec<Press> = (0..*times).map(|_| Press::Combo(key, &mods)).collect();
                self.press_keys(&presses, &go_on)
                    .map_err(|(why, _)| self.stop(&mut self.grip(), why))
            }
            Effect::Key { key, mods, times } => {
                effects::tap(self.platform(), *key, mods, *times, &go_on)
                    .map_err(|why| self.stop(&mut self.grip(), why))
            }
            // The user must know that these are not the words of clx.
            Effect::Tell(text) => {
                let time = effects::reading_time(text);
                self.platform().show_note(&format!("clx-do: {text}"), time)
            }
            // Without a pause, but a very long one still takes a while.
            Effect::Type(text) | Effect::Retype(text) => {
                let mut done = match effect {
                    Effect::Retype(_) => runner
                        .back_to(text, self.platform(), &go_on)
                        .map_err(|why| self.stop(&mut self.grip(), why))?,
                    _ => 0,
                };
                let ones: Vec<&str> = text[done..].graphemes(true).collect();
                for (nth, piece) in ones.chunks(AT_ONCE).enumerate() {
                    if let Err(why) = if nth > 0 { go_on() } else { Ok(()) } {
                        runner.was_typed(&text[..done]);
                        return Err(self.stop(&mut self.grip(), why));
                    }
                    let piece = piece.concat();
                    self.platform().type_lines(&piece);
                    done += piece.len();
                }
                runner.was_typed(text);
                Ok(())
            }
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
            listener: None,
            shared: Arc::new(Shared {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                platform,
                turn,
                peer,
                grip: Mutex::default(),
                asked: Mutex::new(Instant::now()),
            }),
        }
    }

    /// The answer to a line. A reason always has a code.
    fn handle(&mut self, line: &str) -> Result<Option<String>, String> {
        self.answer(line).map_err(|why| {
            let (code, text) = Code::split(&why);
            code.because(text)
        })
    }

    fn answer(&mut self, line: &str) -> Result<Option<String>, String> {
        let line = line.trim_start_matches('\u{feff}').trim();
        // Queries inject nothing, so they never wait for a turn.
        let words: Vec<&str> = line.split_whitespace().collect();
        if let Some(listener) = &self.listener {
            listener.heard();
        }
        let answer = match (line.strip_prefix('?'), &words[..]) {
            (Some(question), _) => Some(self.query(question)),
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
        let shared = self.shared.clone();
        let refused = |why| {
            let mut grip = shared.grip();
            let held = grip.hold.is_some();
            let why = shared.refuse(&mut grip, why);
            if held {
                shared.turn.rest(shared.id);
            }
            why
        };
        if let Some(answer) = answer {
            return answer.map_err(refused);
        }
        let effect = effects::parse(line);
        if effect == Ok(Effect::Comment) {
            return Ok(None);
        }
        shared.grip().may_go_on()?;
        let effect = effect.map_err(|why| refused(Code::BadLine.because(why)))?;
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
        // Not before the turn was taken, because that can take long.
        let may = needs(effect).map_or(Ok(()), |what| shared.may(what));
        let platform = shared.platform();
        let may = may.and_then(|()| effects::can_do(platform, effect));
        let may = may.and_then(|()| match effect {
            Effect::Retype(text) => self.runner.can_become(text),
            _ => Ok(()),
        });
        // Both under one lock, or a drag that is stopped in between would let
        // this line through.
        let held = {
            let mut grip = shared.grip();
            grip.may_go_on()?;
            if let Err(why) = may {
                return Err(match effect {
                    // What follows was written for a drag.
                    Effect::ButtonDown(_) => shared.stop(&mut grip, why),
                    _ => shared.refuse(&mut grip, why),
                });
            }
            grip.busy = true;
            grip.hold.is_some()
        };
        self.runner.next_is(effect);
        if held {
            return shared.perform_held(effect, pace, &mut self.runner);
        }
        let wanted = || shared.wanted(Access::Pointer);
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
                hold::tap(platform, (*button).into(), *times, &wanted)
            }
            Effect::Click { button, times } => effects::click(platform, *button, *times, &wanted),
            Effect::ButtonDown(button) => shared.press((*button).into()),
            Effect::ButtonUp(_) => Err("no mouse button is down".into()),
            Effect::Drag { from, to, button } => {
                hold::drag(platform, *from, *to, (*button).into(), pace, &wanted).map_err(
                    |failed| match failed {
                        hold::Failed::BeforePress(why) => why,
                        hold::Failed::Halfway(why) => shared.stop(&mut shared.grip(), why),
                    },
                )
            }
            Effect::Open { app, patience } => shared.open(app, *patience),
            Effect::Switch(place) => shared.switch(place),
            Effect::Reveal(id) => shared.platform().reveal(id),
            Effect::Pick(id) => shared.platform().pick(id),
            other => shared.keys(other, pace, &mut self.runner),
        }
    }

    /// Waits until the user presses CLX+M, but not for ever, or until the client has left.
    /// `who`: since when it listens, in seconds since 1970, and its name.
    fn next_call(&mut self, who: &str) -> Result<Option<String>, String> {
        let listener = self.listener.get_or_insert_with(|| {
            let (first, name) = who.split_once(' ').unwrap_or((who, ""));
            match first.parse() {
                Ok(since) => Calls::shared().listen(Some(since), name),
                Err(_) => Calls::shared().listen(None, who),
            }
        });
        match listener.next(|| self.shared.peer.has_finished()) {
            News::Call(call) => Ok(Some(call.json())),
            News::None => Ok(None),
            News::Left => {
                self.listener = None;
                Err("lost: the client does not listen any more".into())
            }
        }
    }

    /// `ok`, or why not, for each kind of line.
    fn caps(&self) -> String {
        let state = |may: Result<(), String>| may.map_or_else(|why| why, |()| "ok".into());
        let act = self.shared.may(Access::Pointer);
        let points = act
            .clone()
            .and_then(|()| match self.shared.platform.cursor_pos() {
                Some(_) => Ok(()),
                None => Err(hold::NO_POINTS.into()),
            });
        serde_json::json!({
            "clx": env!("CARGO_PKG_VERSION"),
            "system": std::env::consts::OS,
            "language": clx_ipc::LANGUAGE,
            "act": state(act),
            "points": state(points),
            "read": state(self.shared.may(Access::Read)),
            "ocr": state(self.shared.may(Access::Ocr)),
            "capture": state(self.shared.may(Access::Capture)),
            "whole_screen": state(self.shared.may(Access::Outside)),
            "agents": Calls::shared().names(),
            "last_agent": Calls::shared().last(),
        })
        .to_string()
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
            // It is about every script, so it is something done.
            [setting] => {
                self.shared.may(Access::Pointer)?;
                let own = Manner::default().with(&[setting]);
                *pace = own.and_then(|own| own.pace).ok_or(
                    "bad_line: settings are `cfg mode=normal`, `cfg mode=human` and `cfg mode=god`",
                )?;
                Ok(None)
            }
            _ => Err("bad_line: one setting at a time, as in `cfg mode=human`".into()),
        }
    }

    fn query(&mut self, question: &str) -> Result<Option<String>, String> {
        let question = Question::read(question).map_err(|why| Code::BadLine.because(why))?;
        let answer = match question {
            Question::Call(who) => return self.next_call(&who),
            Question::Mode => match self.pace() {
                Pace::Human => format!(
                    "human kbd={:?} mousemode={:?}",
                    self.own.keyboard.unwrap_or_default(),
                    self.own.pointer.unwrap_or_default()
                )
                .to_lowercase(),
                pace => pace.name().into(),
            },
            Question::Ping => format!("capslockx {}", env!("CARGO_PKG_VERSION")),
            Question::Caps => self.caps(),
            Question::Ready => {
                self.shared.may(Access::Pointer)?;
                self.shared.platform.ready_to_press();
                return Ok(None);
            }
            Question::Pos => {
                let (x, y) = self.shared.platform.cursor_pos().ok_or(hold::NO_POINTS)?;
                format!("{x} {y}")
            }
            Question::Tree { beyond } => {
                self.shared.platform.allows(Access::Read)?;
                self.shared.platform.read_tree(beyond)?
            }
            Question::Hit { id, x, y } => {
                self.shared.platform.allows(Access::Read)?;
                let answer = match self.shared.platform.hit(&id, x, y)? {
                    Hit::Meant => serde_json::json!({}),
                    Hit::Around => serde_json::json!({ "around": true }),
                    Hit::Other(by) => serde_json::json!({ "by": by }),
                };
                answer.to_string()
            }
            Question::Ocr(sight) => self.look(sight, Access::Ocr, |of, area| {
                let items = self.shared.platform.read_ocr(of, area)?;
                Ok(serde_json::json!({ "items": items }))
            })?,
            Question::Capture(sight) => self.look(sight, Access::Capture, |of, area| {
                let png = self.shared.platform.picture(of, area)?;
                self.shared.platform.show_taken(area);
                eprintln!(
                    "[CLX] a program took a picture of {}",
                    match of {
                        Scene::Window(front) => &front.app,
                        Scene::Screen => "the screen",
                    }
                );
                Ok(serde_json::json!({ "png": png }))
            })?,
        };
        Ok(Some(answer))
    }

    /// Answers with what `see` makes of a sight, and with what that was.
    fn look(
        &self,
        sight: Sight,
        what: Access,
        see: impl FnOnce(Scene, Area) -> Result<serde_json::Value, String>,
    ) -> Result<String, String> {
        let platform = &self.shared.platform;
        platform.allows(what)?;
        let (front, area) = match sight {
            Sight::Front => {
                let front = platform.front()?;
                let area = front.area;
                (Some(front), area)
            }
            Sight::Within(x, y, w, h) => {
                let front = platform.front()?;
                let area = common(front.area, (x, y, w, h))
                    .ok_or("not_found: that is not in the front window any more")?;
                (Some(front), area)
            }
            Sight::Part(x, y, w, h) => match platform.front() {
                Ok(front) if common(front.area, (x, y, w, h)) == Some((x, y, w, h)) => {
                    (Some(front), (x, y, w, h))
                }
                seen => {
                    if let Err(off) = platform.allows(Access::Outside) {
                        // That switch would not help while the screen is locked.
                        return Err(match seen {
                            Err(why) if Code::split(&why).0 != Code::NoWindow => why,
                            _ => off,
                        });
                    }
                    (None, (x, y, w, h))
                }
            },
            Sight::Screen => {
                platform.allows(Access::Outside)?;
                (None, platform.screen()?)
            }
        };
        if area.2.max(area.3) > MOST {
            return Err(format!(
                "not_supported: more than {MOST} points on a side are too many"
            ));
        }
        let of = front.as_ref().map_or(Scene::Screen, Scene::Window);
        let mut answer = see(of, area)?;
        // That can take many seconds, and meanwhile the user can have turned it off.
        platform.allows(what)?;
        if front.is_none() {
            platform.allows(Access::Outside)?;
        }
        let (x, y, w, h) = area;
        answer["frame"] = serde_json::json!([x, y, w, h]);
        if let Some(Front { app, title, .. }) = front {
            answer["app"] = app.into();
            answer["window"] = title.into();
        }
        Ok(answer.to_string())
    }
}

/// What a line needs. A pause does nothing.
fn needs(effect: &Effect) -> Option<Access> {
    match effect {
        // Any program can show a text to the user, and one that lacks a switch must be able to
        // say so.
        Effect::Wait(_) | Effect::Tell(_) | Effect::Comment => None,
        Effect::Key { .. } | Effect::Type(_) | Effect::Retype(_) | Effect::Commit => {
            Some(Access::Keys)
        }
        Effect::MouseMove { .. }
        | Effect::MouseTo { .. }
        | Effect::Click { .. }
        | Effect::Drag { .. }
        | Effect::ButtonDown(_)
        | Effect::ButtonUp(_)
        | Effect::Open { .. }
        | Effect::Switch(_)
        | Effect::Reveal(_)
        | Effect::Pick(_)
        | Effect::Scroll { .. } => Some(Access::Pointer),
    }
}

/// Of a picture, on each side. Windows reads no texts in a larger one.
const MOST: i32 = 10_000;

const SETTINGS: &str =
    "bad_line: settings are `mode=normal`, `mode=human` and `mode=god`, `kbd=laptop` and \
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
    use crate::access::Allowed;
    use crate::test_platform::{Call, MockPlatform};
    use crate::KeyCode;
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
        assert_eq!(s.handle("? tree all"), Ok(Some("whole tree".into())));
        assert_eq!(s.handle("? hit 7 40 -5"), Ok(Some("{}".into())));
        let by = r#"{"by":"Text \"40 -5\""}"#;
        assert_eq!(s.handle("? hit 9 40 -5"), Ok(Some(by.into())));
        let around = r#"{"around":true}"#;
        assert_eq!(s.handle("? hit 8 40 -5"), Ok(Some(around.into())));
        for bad in [
            "? ocr 1 2 3",
            "? ocr 1 2 0 4",
            "? ocr a b c d",
            "? tree x",
            "? tree all x",
        ] {
            assert!(s.handle(bad).is_err(), "{bad}");
        }
    }

    fn window(id: u64, app: &str, title: &str) -> Front {
        Front {
            also: Vec::new(),
            id,
            app: app.into(),
            title: title.into(),
            area: (0, 0, 10, 10),
        }
    }

    #[test]
    fn a_window_comes_to_the_front() {
        let (p, mut s, _) = pair();
        *p.behind.lock().unwrap() = vec![
            window(8, "Mail", "Inbox (3)"),
            window(9, "Notes", "Water"),
            window(10, "Mail", "Draft"),
        ];
        let mut switch = |to: &str| {
            p.clear();
            let answer = s.handle(&format!("switch to {to}"));
            (answer.map_err(|why| Code::split(&why).0), p.calls())
        };
        let to = |id| vec![Call::BringToFront(id)];
        // Already there, and so is the one of two that was there last.
        assert_eq!(switch(r#"window "Tea""#), (Ok(None), vec![]));
        assert_eq!(switch(r#"app "Notes""#), (Ok(None), vec![]));
        assert_eq!(switch(r#"app "Mail""#), (Ok(None), to(8)));
        assert_eq!(switch(r#"window "Dra*""#), (Ok(None), to(10)));
        assert_eq!(switch(r#"app "Notes""#), (Ok(None), to(7)));
        assert_eq!(switch(r#"window "Milk""#), (Err(Code::NotFound), vec![]));
        for bad in [
            r#"button "Tea""#,
            "window",
            r#"window "Tea" "Milk""#,
            "window $x",
            "",
        ] {
            assert_eq!(switch(bad), (Err(Code::BadLine), vec![]), "{bad}");
        }
        // It says what there is.
        let why = s.handle(r#"switch to window "Milk""#).unwrap_err();
        assert!(why.contains(r#""Inbox (3)" of "Mail""#), "{why}");
        let many = (20..50).map(|id| window(id, "Notes", &format!("Page {id}")));
        p.behind.lock().unwrap().extend(many);
        let why = s.handle(r#"switch to window "Milk""#).unwrap_err();
        assert!(
            why.contains("34 in all") && !why.contains("Page 40"),
            "{why}"
        );
    }

    #[test]
    fn what_other_windows_are_called_is_for_who_may_read() {
        let (p, mut s, _) = pair();
        p.behind
            .lock()
            .unwrap()
            .push(window(8, "Mail", "Inbox (3)"));
        p.allowed.lock().unwrap().read = false;
        for line in [r#"switch to window "Milk""#, r#"switch to app "Mail""#] {
            let why = s.handle(line).unwrap_err();
            assert_eq!(Code::split(&why).0, Code::NotAllowed);
            assert!(!why.contains("Inbox"), "{why}");
        }
        assert_eq!(p.calls(), []);
    }

    #[test]
    fn a_window_that_stays_behind_is_no_success() {
        let (p, mut s, _) = pair();
        p.behind.lock().unwrap().push(window(8, "Mail", "stuck"));
        let why = s.handle(r#"switch to app "Mail""#).unwrap_err();
        assert_eq!(Code::split(&why).0, Code::NoEffect);
        assert!(why.ends_with(r#": there is "Tea" of "Notes""#), "{why}");
    }

    #[test]
    fn a_window_that_nobody_may_read_can_come_to_the_front() {
        let (p, mut s, _) = pair();
        *p.protected.lock().unwrap() = Some(8);
        let others = [window(9, "Setup", "Install"), window(8, "Mail", "stuck")];
        p.behind.lock().unwrap().extend(others);
        assert_eq!(s.handle(r#"switch to window "Install""#), Ok(None));
        assert_eq!(p.calls(), [Call::BringToFront(9)]);
        // And if nothing gets over it, the reason is told.
        p.behind.lock().unwrap().push(window(7, "Notes", "stuck"));
        let why = s.handle(r#"switch to window "stuck""#).unwrap_err();
        assert_eq!(why, crate::test_platform::PROTECTED);
    }

    #[test]
    fn the_program_that_does_not_answer_is_named() {
        let (p, mut s, _) = pair();
        p.behind.lock().unwrap().push(window(8, "Mail", "busy"));
        let start = Instant::now();
        let why = s.handle(r#"switch to app "Mail""#).unwrap_err();
        assert_eq!(why, "unclear: Mail does not answer");
        assert!(start.elapsed() < COMES);
    }

    #[test]
    fn a_program_is_opened_and_waited_for() {
        let (p, mut s, _) = pair();
        assert_eq!(s.handle(r#"open app "Notes" 5s"#), Ok(None));
        assert_eq!(s.handle(r#"open app "Say \"hi\"""#), Ok(None));
        let opened = |name: &str| Call::OpenApp(name.into());
        assert_eq!(p.calls(), [opened("Notes"), opened(r#"Say "hi""#)]);
        let why = s.handle(r#"open app "Slow" 30ms"#);
        assert_eq!(code(why), Code::Timeout);
        for bad in ["open", "open app", "open app Notes", r#"open "Notes""#] {
            assert_eq!(code(s.handle(bad)), Code::BadLine, "{bad}");
        }
    }

    #[test]
    fn nobody_waits_for_a_program_when_the_client_has_left() {
        let (p, mut s, gone) = dragging();
        gone.store(true, Ordering::Relaxed);
        let start = Instant::now();
        assert_eq!(code(s.handle(r#"open app "Slow" 60s"#)), Code::Lost);
        assert!(start.elapsed() < Duration::from_secs(20));
        drop(p);
    }

    #[test]
    fn a_note_says_that_it_is_from_a_program() {
        let (p, mut s, _) = pair();
        *p.allowed.lock().unwrap() = Allowed::NOTHING;
        assert_eq!(s.handle(r#"tell "the tea is ready""#), Ok(None));
        assert_eq!(
            p.calls(),
            [Call::ShowNote("clx-do: the tea is ready".into())]
        );
        assert_eq!(code(s.handle("tell tea")), Code::BadLine);
    }

    #[test]
    fn a_key_many_times() {
        for mode in ["normal", "god"] {
            let (p, mut s, _) = pair();
            assert_eq!(s.handle(&format!("mode={mode}")), Ok(None));
            assert_eq!(s.handle("k s-down x120"), Ok(None));
            let downs = p.count(|call| *call == Call::KeyDown(KeyCode::Down));
            assert_eq!(downs, 120, "{mode}");
            for bad in ["k down x0", "k down x1001", "k down 3", "k down x2 x2"] {
                assert_eq!(code(s.handle(bad)), Code::BadLine, "{bad}");
            }
            // It ends when the user says so.
            p.allowed.lock().unwrap().act = false;
            assert_eq!(code(s.handle("k down x9")), Code::NotAllowed);
        }
    }

    /// The front window of the tests is at 100 50 and has 400 x 300 points.
    #[test]
    fn a_picture_shows_the_front_window_unless_more_is_allowed() {
        // What is asked for, what it shows, and whether that needs the last switch.
        let sights = [
            ("", "window 7 (100, 50, 400, 300)", false),
            (" 100 50 400 300", "window 7 (100, 50, 400, 300)", false),
            (" 150  60 20 30", "window 7 (150, 60, 20, 30)", false),
            (" window 0 0 150 100", "window 7 (100, 50, 50, 50)", false),
            (" 99 50 400 300", "screen (99, 50, 400, 300)", true),
            (" -5 0 30 40", "screen (-5, 0, 30, 40)", true),
            (" screen", "screen (0, 0, 1000, 800)", true),
        ];
        for bits in 0..8 {
            let [read, capture, outside] = [1, 2, 4].map(|bit| bits & bit != 0);
            let (p, mut s, _) = pair();
            *p.allowed.lock().unwrap() = Allowed {
                act: false,
                read,
                capture,
                outside,
            };
            for (words, wanted, more) in sights {
                for (what, on) in [("ocr", read), ("capture", capture)] {
                    let line = format!("? {what}{words}");
                    p.clear();
                    let answer = s.handle(&line);
                    if !on || (more && !outside) {
                        assert_eq!(code(answer), Code::NotAllowed, "{line} {bits}");
                        assert_eq!(p.calls(), []);
                        continue;
                    }
                    let answer = answer.unwrap().unwrap();
                    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
                    let (x, y, w, h) = match what {
                        "ocr" => {
                            assert_eq!(answer["items"], serde_json::json!([wanted]));
                            assert_eq!(p.calls(), []);
                            continue;
                        }
                        _ => match p.calls()[..] {
                            [Call::ShowTaken(area)] => area,
                            ref other => panic!("{line}: {other:?}"),
                        },
                    };
                    assert_eq!(answer["png"], wanted, "{line}");
                    assert_eq!(answer["frame"], serde_json::json!([x, y, w, h]));
                    let app = (!more).then_some("Notes");
                    assert_eq!(answer["app"].as_str(), app, "{line}");
                }
            }
        }
    }

    #[test]
    fn a_picture_without_its_window() {
        let (p, mut s, _) = pair();
        assert_eq!(code(s.handle("? capture window 0 0 9 9")), Code::NotFound);
        for bad in [
            "x",
            "1 2 3",
            "1 2 0 4",
            "screen 1",
            "window",
            "window 1 2 3",
        ] {
            assert_eq!(code(s.handle(&format!("? capture {bad}"))), Code::BadLine);
        }
        *p.front.lock().unwrap() = Err("no_window: there is no window in front".into());
        for line in ["? capture", "? ocr", "? capture window 100 50 9 9"] {
            assert_eq!(code(s.handle(line)), Code::NoWindow, "{line}");
        }
        assert_eq!(code(s.handle("? ocr 0 0 9 10001")), Code::NotSupported);
        assert_eq!(p.calls(), []);
        assert!(s.handle("? capture screen").is_ok());
        assert!(s.handle("? capture 100 50 9 9").is_ok());
        p.allowed.lock().unwrap().outside = false;
        assert_eq!(code(s.handle("? capture 100 50 9 9")), Code::NotAllowed);
        *p.front.lock().unwrap() = Err("locked: the screen is locked".into());
        assert_eq!(code(s.handle("? capture 100 50 9 9")), Code::Locked);
    }

    /// One line of each kind that does something.
    const ACTS: [&str; 18] = [
        r#"open app "Notes""#,
        r#"switch to app "Notes""#,
        "reveal 7",
        "pick 7",
        "k a",
        "k c-c",
        r#"k "text""#,
        r#"retype "text""#,
        "commit",
        "m 5 5",
        "m +5 -5",
        "hover 5 5",
        "click",
        "dbl",
        "scroll down 3",
        "drag 5 5 -> 60 0",
        "md",
        "cfg mode=human",
    ];

    fn code(answer: Result<Option<String>, String>) -> Code {
        Code::split(&answer.expect_err("a reason")).0
    }

    fn allowed(act: bool, read: bool) -> Allowed {
        Allowed {
            act,
            read,
            ..Default::default()
        }
    }

    #[test]
    fn nothing_is_done_or_read_unless_the_user_allows_it() {
        for (act, read) in [(false, false), (true, false), (false, true), (true, true)] {
            for line in ACTS {
                let (p, mut s, _) = dragging();
                *p.allowed.lock().unwrap() = allowed(act, read);
                // An error of that one names other windows.
                match act && (read || !line.starts_with("switch")) {
                    true => assert_eq!(s.handle(line), Ok(None), "{line}"),
                    false => {
                        assert_eq!(code(s.handle(line)), Code::NotAllowed, "{line}");
                        assert_eq!(p.calls(), [], "{line}");
                        assert_eq!(s.handle("cfg"), Ok(Some("mode=normal".into())));
                    }
                }
            }
            let (p, mut s, _) = dragging();
            *p.allowed.lock().unwrap() = allowed(act, read);
            for line in ["? tree", "? hit 7 1 1", "? ocr", "? ocr 100 50 9 9"] {
                match read {
                    true => assert!(s.handle(line).is_ok(), "{line}"),
                    false => assert_eq!(code(s.handle(line)), Code::NotAllowed, "{line}"),
                }
            }
            // These tell nothing about the user and change nothing.
            for line in [
                "? ping", "? pos", "? mode", "? caps", "w 1ms", "# note", "", "cfg",
            ] {
                assert!(s.handle(line).is_ok(), "{line}");
            }
            assert_eq!(s.handle("mode=human"), Ok(None));
            assert_eq!(p.calls(), []);
        }
    }

    /// Two lines are never one double click: `x2` is.
    #[test]
    fn a_click_does_not_belong_to_the_line_before() {
        for mode in ["mode=normal", "mode=human"] {
            let (p, mut s, _) = dragging();
            for line in [
                mode,
                "click",
                "click x3",
                "dbl",
                "drag 5 5 -> 9 9",
                "md",
                "mu",
                "click",
            ] {
                assert_eq!(s.handle(line), Ok(None), "{line}");
            }
            assert_eq!(*p.begins.lock().unwrap(), [0, 1, 4, 6, 7, 8], "{mode}");
        }
    }

    /// The lines that press a button.
    const PRESSES: [&str; 5] = ["click", "click x2", "dbl", "drag 5 5 -> 9 9", "md"];

    #[test]
    fn a_hand_on_the_mouse_before_a_press_stops_it() {
        for mode in ["mode=normal", "mode=human"] {
            for line in PRESSES {
                let (p, mut s, _) = dragging();
                assert_eq!(s.handle(mode), Ok(None));
                *p.hand.lock().unwrap() = Some((300, 80));
                assert_eq!(code(s.handle(line)), Code::Interrupted, "{mode} {line}");
                let presses = p.count(|call| matches!(call, Call::MouseButton(..)));
                assert_eq!(presses, 0, "{mode} {line}");
            }
        }
    }

    #[test]
    fn nothing_is_done_to_what_the_system_protects() {
        for mode in ["mode=normal", "mode=human"] {
            for line in PRESSES.into_iter().chain(["scroll down", "scroll right 3"]) {
                let (p, mut s, _) = dragging();
                assert_eq!(s.handle(mode), Ok(None));
                *p.protected.lock().unwrap() = Some(-1);
                assert_eq!(code(s.handle(line)), Code::NoWindow, "{mode} {line}");
                let is_done = |call: &Call| !matches!(call, Call::MouseMoveTo(..));
                assert_eq!(p.count(is_done), 0, "{mode} {line}");
            }
        }
        // To go there is no harm.
        let (p, mut s, _) = dragging();
        *p.protected.lock().unwrap() = Some(100);
        assert_eq!(s.handle("m 500 5"), Ok(None));
        assert_eq!(code(s.handle("click")), Code::NoWindow);
        assert_eq!(s.handle("m 50 5"), Ok(None));
        assert_eq!(s.handle("click"), Ok(None));
    }

    #[test]
    fn who_may_do_nothing_does_not_learn_when_to_press() {
        let (p, mut s, _) = dragging();
        assert_eq!(s.handle("? ready"), Ok(None));
        p.allowed.lock().unwrap().act = false;
        assert_eq!(code(s.handle("? ready")), Code::NotAllowed);
        assert_eq!(p.begins.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_switch_counts_at_once() {
        let (p, mut s, _) = dragging();
        *p.allowed.lock().unwrap() = Allowed::default();
        assert_eq!(code(s.handle("k a")), Code::NotAllowed);
        p.allowed.lock().unwrap().act = true;
        assert_eq!(s.handle("k a"), Ok(None));

        // While the script says nothing, too.
        assert_eq!(s.handle("md"), Ok(None));
        assert_eq!(s.handle("m cur +20 0"), Ok(None));
        *p.allowed.lock().unwrap() = Allowed::default();
        assert!(soon(|| !button_is_down(&p)));
        // The first line after it says why, and the others that they were not done:
        // they were written for the drag.
        p.allowed.lock().unwrap().act = true;
        assert_eq!(code(s.handle("m cur +20 0")), Code::NotAllowed);
        assert_eq!(code(s.handle("k a")), Code::Skipped);
        assert_eq!(p.cursor_pos(), Some((120, 100)));
    }

    /// The rest of a long text would go into the password field of the lock screen.
    #[test]
    fn typing_stops_when_the_screen_is_locked() {
        for (mode, line, times) in [
            ("human", "k", 9),
            ("normal", "k", 2000),
            ("normal", "retype", 2000),
        ] {
            let (p, mut s, _) = dragging();
            s.handle(&format!("mode={mode}")).unwrap();
            // Fast ones still take some time each.
            *p.slow.lock().unwrap() = Duration::from_millis(1);
            let mock = p.clone();
            let user = std::thread::spawn(move || {
                assert!(soon(|| !mock.calls().is_empty()));
                *mock.unable.lock().unwrap() = Some("locked: the screen is locked".into());
                mock.calls().len()
            });
            let text = "a text that takes somebody a good while to type ".repeat(times);
            let answer = s.handle(&format!("{line} \"{text}\""));
            assert_eq!(code(answer), Code::Locked, "{mode} {line}");
            let more = p.calls().len() - user.join().unwrap();
            assert!(
                more < 200,
                "{more} more events after the lock, {mode} {line}"
            );
            *p.unable.lock().unwrap() = None;
            assert_eq!(code(s.handle("k ret")), Code::Skipped);
        }
    }

    #[test]
    fn a_long_text_is_typed_whole_and_can_be_changed() {
        let (p, mut s, _) = pair();
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f466}";
        let text = format!("0123456789\u{e9}{family}").repeat(20);
        s.handle(&format!("k \"{text}\"")).unwrap();
        assert_eq!(typed(&p).concat(), text);
        assert!(typed(&p).iter().all(|piece| !piece.starts_with('\u{200d}')));
        p.clear();
        s.handle(&format!("retype \"{text}, and more\"")).unwrap();
        assert_eq!(typed(&p), [", and more"]);
        p.clear();
        s.handle(&format!("retype \"{text}, and\"")).unwrap();
        assert_eq!(
            (typed(&p).len(), p.calls().len()),
            (0, 10),
            "5 times backspace"
        );
    }

    #[test]
    fn many_clicks_stop_when_the_user_says_so() {
        let (p, mut s, _) = dragging();
        *p.slow.lock().unwrap() = Duration::from_millis(1);
        let mock = p.clone();
        let user = std::thread::spawn(move || {
            assert!(soon(|| !mock.calls().is_empty()));
            *mock.allowed.lock().unwrap() = Allowed::default();
        });
        assert_eq!(code(s.handle("click x1000")), Code::NotAllowed);
        user.join().unwrap();
        assert!(p.calls().len() < 1000);
        assert!(!button_is_down(&p));
    }

    #[test]
    fn nothing_goes_on_after_a_refused_drag() {
        let (p, mut s, _) = dragging();
        *p.unable.lock().unwrap() = Some("locked: the screen is locked".into());
        assert_eq!(code(s.handle("md")), Code::Locked);
        *p.unable.lock().unwrap() = None;
        for line in ["m 600 300", "mu", "k enter"] {
            assert_eq!(code(s.handle(line)), Code::Skipped, "{line}");
        }
        assert_eq!(p.calls(), []);
    }

    #[test]
    fn a_failed_question_during_a_drag_ends_the_turn() {
        let (p, mut a, mut b) = pair();
        *p.cursor.lock().unwrap() = Some((100, 100));
        a.handle("md").unwrap();
        assert_eq!(code(a.handle("? ocr 1 2 3")), Code::BadLine);
        assert!(!button_is_down(&p));
        let start = Instant::now();
        b.handle("k a").unwrap();
        assert!(start.elapsed() < IDLE_LEASE * 3);
    }

    #[test]
    fn what_has_no_key_is_not_typed_halfway() {
        /// As on Linux: only keys, and no pointer that can be read.
        struct KeysOnly(Mutex<Vec<KeyCode>>);
        const A_MOMENT: KeyCode = KeyCode::Unknown(0);
        impl Platform for KeysOnly {
            fn key_down(&self, key: KeyCode) {
                self.0.lock().unwrap().push(key);
            }
            fn key_up(&self, _: KeyCode) {}
            fn let_them_read(&self) {
                self.0.lock().unwrap().push(A_MOMENT);
            }
            fn mouse_move(&self, _: i32, _: i32) {}
            fn scroll_v(&self, _: i32) {}
            fn scroll_h(&self, _: i32) {}
            fn mouse_button(&self, _: MouseButton, _: bool) {}
            fn cycle_windows(&self, _: i32) {}
            fn arrange_windows(&self, _: crate::platform::ArrangeMode) {}
            fn close_tab(&self) {}
            fn close_window(&self) {}
            fn kill_window(&self) {}
            fn set_window_transparent(&self, _: u8) {}
            fn restore_window(&self) {}
            fn toggle_window_topmost(&self) {}
            fn allows(&self, _: Access) -> Result<(), String> {
                Ok(())
            }
        }
        let p = Arc::new(KeysOnly(Mutex::default()));
        let turn = Arc::new(Turn::default());
        let mut s = Session::new(p.clone(), turn, Arc::default(), Peer::new(|| false));
        let typed = || std::mem::take(&mut *p.0.lock().unwrap());
        for line in [
            "k \"a\u{4e0b}b\"",
            "retype \"\u{e9}\"",
            "k \u{e9}",
            "k c-\u{4e0b} x3",
            "tell \"tea\"",
        ] {
            assert_eq!(code(s.handle(line)), Code::NotSupported, "{line}");
            assert_eq!(typed(), [], "{line}");
        }
        // Programs there lose keys that come too fast.
        assert_eq!(s.handle("k a x3"), Ok(None));
        assert_eq!(typed(), [KeyCode::A, A_MOMENT].repeat(3));
        assert_eq!(s.handle("k \"it's\""), Ok(None));
        assert_eq!(typed().len(), 4);
        let line = r#"k "Az 09,<./?-_=+[{]}\\|!@#$%^&*()""#;
        assert_eq!(s.handle(line), Ok(None));
        let shifts = typed().iter().filter(|k| **k == KeyCode::LShift).count();
        assert_eq!(shifts, 18);
        assert_eq!(code(s.handle("? tree")), Code::NotSupported);
        assert_eq!(code(s.handle("m 5 5")), Code::NotSupported);
    }

    #[test]
    fn what_the_system_does_not_let_clx_do_is_not_ok() {
        let (p, mut s, _) = dragging();
        *p.unable.lock().unwrap() = Some("locked: the screen is locked".into());
        for line in ACTS {
            assert_eq!(code(s.handle(line)), Code::Locked, "{line}");
        }
        assert_eq!(p.calls(), []);
    }

    #[test]
    fn caps_tell_what_works_and_what_is_missing() {
        let (p, mut s, _) = dragging();
        let mut caps = || {
            let text = s.handle("? caps").unwrap().unwrap();
            let json: serde_json::Value = serde_json::from_str(&text).unwrap();
            ["act", "points", "read", "ocr", "capture", "whole_screen"].map(|key| {
                let state = json[key].as_str().unwrap();
                match state {
                    "ok" => "ok",
                    why => Code::split(why).0.word(),
                }
            })
        };
        assert_eq!(caps(), ["ok"; 6]);
        p.allowed.lock().unwrap().act = false;
        assert_eq!(
            caps(),
            ["not_allowed", "not_allowed", "ok", "ok", "ok", "ok"]
        );
        *p.allowed.lock().unwrap() = allowed(true, false);
        *p.cursor.lock().unwrap() = None;
        assert_eq!(caps()[..2], ["ok", "not_supported"]);
        assert_eq!(caps()[2..], ["not_allowed"; 4]);
        *p.unable.lock().unwrap() = Some("no_permission: no Accessibility".into());
        assert_eq!(caps()[..2], ["no_permission"; 2]);
        let text = s.handle("? caps").unwrap().unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["clx"], env!("CARGO_PKG_VERSION"));
        assert_eq!(json["system"], std::env::consts::OS);
    }

    #[test]
    fn every_reason_has_its_code() {
        for (line, wanted) in [
            ("frobnicate", Code::BadLine),
            ("k entr", Code::BadLine),
            ("w soon", Code::BadLine),
            ("m 50% 50%", Code::BadLine),
            ("wf \"Done\" 5s", Code::BadLine),
            ("mode=quick", Code::BadLine),
            ("cfg mode=quick", Code::BadLine),
            ("cfg a b", Code::BadLine),
            ("? poz", Code::BadLine),
            ("? ocr 1 2 3", Code::BadLine),
            ("? ocr 1 2 0 4", Code::BadLine),
            ("? capture all", Code::BadLine),
            ("mu", Code::Failed),
            ("k \u{4e0b}", Code::NotSupported),
            ("m 5000 5", Code::NoEffect),
            ("m to -1 5", Code::NoEffect),
            ("drag 1 1 -> 5000 5", Code::NoEffect),
            ("drag 5000 5 -> 1 1", Code::NoEffect),
        ] {
            let (p, mut s, _) = dragging();
            *p.screen.lock().unwrap() = Some((0, 0, 1000, 800));
            assert_eq!(code(s.handle(line)), wanted, "{line}");
            assert_eq!(p.calls(), [], "{line}");
        }
        // Without a pointer that can be read, as on Linux.
        let (platform, mut s, _) = pair();
        for line in ["? pos", "drag 1 1 -> 5 5"] {
            assert_eq!(code(s.handle(line)), Code::NotSupported, "{line}");
        }
        assert_eq!(platform.calls(), []);
        // Somebody takes the mouse.
        let (p, mut s, _) = dragging();
        s.handle("md").unwrap();
        *p.cursor.lock().unwrap() = Some((400, 400));
        assert_eq!(code(s.handle("m cur +5 0")), Code::Interrupted);
        assert_eq!(code(s.handle("k a")), Code::Skipped);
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

    /// What the user did since then is not for `retype` to erase.
    #[test]
    fn a_text_can_be_changed_until_something_else_is_done() {
        let erased = |p: &MockPlatform| {
            let erased = |c: &Call| *c == Call::KeyDown(KeyCode::Backspace);
            p.count(erased)
        };
        for (between, count) in [
            ("w 1ms", 5),
            ("tell \"wait\"", 5),
            ("# a note", 5),
            ("? pos", 5),
            ("m +1 0", 5),
            ("scroll up", 5),
            ("frobnicate", 5),
            ("k \u{e9}", 5),
            ("k enter", 0),
            ("k s-tab x2", 0),
            ("click", 0),
            ("switch to app \"Notes\"", 0),
            ("commit", 0),
        ] {
            for mode in ["normal", "human"] {
                let (p, mut s, _) = dragging();
                s.handle(&format!("mode={mode}")).unwrap();
                s.handle(r#"k "draft""#).unwrap();
                let _ = s.handle(between);
                s.handle(r#"retype "tea""#).unwrap();
                assert_eq!(erased(&p), count, "{between} {mode}");
                assert_eq!(typed(&p).last().unwrap(), "tea");
            }
        }
        // A large part is not changed at all, and what is there is still known.
        let (p, mut s, _) = dragging();
        s.handle(&format!("k \"{}\"", "x".repeat(257))).unwrap();
        p.clear();
        assert_eq!(code(s.handle(r#"retype "tea""#)), Code::Refused);
        assert_eq!(p.calls(), []);
        assert_eq!(s.handle(r#"retype "x""#), Ok(None));
        assert_eq!((erased(&p), typed(&p).len()), (256, 0));
    }

    /// `clx-do` asks the same function before it sends anything.
    #[test]
    fn what_is_checked_before_is_what_counts() {
        let right = [
            "k a",
            "k c-s-+ x2",
            "k \"",
            "k 'tea'",
            "m +5 0",
            "m 5 5",
            "click r x2",
            "dbl",
            "commit",
            "scroll down 200px",
            "w 1ms",
            "tell \"tea\"",
            "drag cur -> +9 0",
            "",
            "# x",
            "? pos",
            "?caps",
            "? tree all",
            "? ocr 100 50 9 9",
            "cfg",
            "cfg mode=human",
            "mode=human kbd=laptop",
            "\u{feff}k a",
            "\u{feff}? mode",
        ];
        let wrong = [
            "k A",
            "k c-",
            "k f13",
            "k a x0",
            "k \"a",
            "k \"\\d\"",
            "k ctrl+c",
            "m 5",
            "m +5 5",
            "click r l",
            "click x1001",
            "dbl x2",
            "commit x",
            "scroll down 0",
            "w 5",
            "tell tea",
            "drag 1 1",
            "? poz",
            "? ocr 1 2 3",
            "cfg x",
            "cfg kbd=laptop",
            "mode=x",
            "frobnicate",
            "find",
        ];
        for (lines, good) in [(&right[..], true), (&wrong[..], false)] {
            for line in lines {
                let (_, mut s, _) = dragging();
                assert_eq!(clx_ipc::effect::check(line).is_ok(), good, "{line}");
                match good {
                    true => assert!(s.handle(line).is_ok(), "{line}"),
                    false => assert_eq!(code(s.handle(line)), Code::BadLine, "{line}"),
                }
            }
        }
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
        let mut times = |mode: &str| {
            s.handle(mode).unwrap();
            let once = |_| {
                let start = Instant::now();
                s.handle("w 50ms").unwrap();
                start.elapsed().as_millis()
            };
            (0..5).map(once).collect::<Vec<_>>()
        };
        // A busy computer makes every wait longer, so compare them with each other.
        let (normal, human) = (times("mode=normal"), times("mode=human"));
        assert!(normal.iter().chain(&human).all(|took| *took >= 50));
        let near = human.iter().min() <= normal.iter().max().map(|most| most * 2).as_ref();
        assert!(near, "{human:?}, otherwise {normal:?}");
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
