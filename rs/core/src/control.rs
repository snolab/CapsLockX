//! The control socket: `clx-do` and friends driving this process.
//!
//! [`clx_ipc`] carries lines; this decides what they mean. A line is either a
//! query or an effect in the language of [`crate::effects`].
//!
//! | Query | Answer |
//! |---|---|
//! | `? ping` | `capslockx <version>` |
//! | `? pos` | `x y` |
//! | `? tree` | JSON: controls and texts of the front window |
//! | `? ocr`, `? ocr x y w h` | JSON: texts seen in the front window, or a region |
//!
//! Anything that can connect can type and click as the user, with whatever
//! permissions clx was granted. Who can connect is `clx_ipc`'s job.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::effects::{self, Effect, Runner};
use crate::platform::Platform;

/// How long a client may sit silent mid-connection before another may act.
const IDLE_LEASE: Duration = Duration::from_millis(500);

/// Start listening in the background. Failure is logged, never fatal: a clx
/// without its control socket is still a working clx.
pub fn start(platform: Arc<dyn Platform>) {
    let turn = Arc::new(Turn::default());
    let served = clx_ipc::serve(move || {
        let mut session = Session::new(platform.clone(), turn.clone());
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
    id: u64,
    runner: Runner,
    platform: Arc<dyn Platform>,
    turn: Arc<Turn>,
}

impl Session {
    fn new(platform: Arc<dyn Platform>, turn: Arc<Turn>) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            runner: Runner::new(),
            platform,
            turn,
        }
    }

    fn handle(&mut self, line: &str) -> Result<Option<String>, String> {
        // Queries inject nothing, so they never wait for a turn.
        if let Some(query) = line.trim().strip_prefix('?') {
            return self.query(query.trim()).map(Some);
        }
        let effect = effects::parse(line);
        if effect == Effect::Comment {
            return Ok(None);
        }
        if !self.turn.take(self.id) {
            // Somebody else may have typed since, so `retype` must not
            // backspace over what is now their text.
            self.runner = Runner::new();
        }
        let result = self.runner.perform(&effect, self.platform.as_ref());
        self.turn.rest(self.id);
        result.map(|()| None)
    }

    fn query(&self, query: &str) -> Result<String, String> {
        let words: Vec<&str> = query.split_whitespace().collect();
        match words[..] {
            ["ping"] => Ok(format!("capslockx {}", env!("CARGO_PKG_VERSION"))),
            ["pos"] => match self.platform.cursor_pos() {
                Some((x, y)) => Ok(format!("{x} {y}")),
                None => Err("pointer position is not available on this platform".into()),
            },
            ["tree"] => self.platform.read_tree(),
            ["ocr"] => self.platform.read_ocr(None),
            ["ocr", x, y, w, h] => match [x, y, w, h].map(str::parse::<i32>) {
                [Ok(x), Ok(y), Ok(w), Ok(h)] if w > 0 && h > 0 => {
                    self.platform.read_ocr(Some((x, y, w, h)))
                }
                _ => Err("a region is `? ocr x y width height`, in whole points".into()),
            },
            _ => Err("unknown query; try `? ping`, `? pos`, `? tree` or `? ocr`".into()),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.turn.give_up(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_platform::{Call, MockPlatform};
    use std::thread;

    fn pair() -> (Arc<MockPlatform>, Session, Session) {
        let platform = Arc::new(MockPlatform::new());
        let turn = Arc::new(Turn::default());
        let a = Session::new(platform.clone(), turn.clone());
        let b = Session::new(platform.clone(), turn);
        (platform, a, b)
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
}
