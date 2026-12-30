//! The user calls an agent with CLX+M.
//!
//! An agent listens with `clx-do --listen`, which stays connected and asks `? call` again
//! after each call. So clx knows who listens, and that a call was heard: whoever sends another
//! line has told the last one. A call that nobody hears goes to another agent, or the user
//! gets to see how to connect one.

use std::sync::{Condvar, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::access::Access;
use crate::platform::Platform;

/// So long an agent has to take a call. That is one line to write, so it is only for a
/// computer that is very busy, and for a client that hangs.
const PATIENCE: Duration = Duration::from_secs(3);

/// Most agents wake up only when a command ends. So theirs ends with the call, and nobody
/// listens until they have started it again. They count as at work for so long.
const AT_WORK: Duration = Duration::from_secs(120);

/// How often a client that listens is looked after.
const LOOK: Duration = Duration::from_millis(250);

/// How often it is told that nobody has called yet. So it notices a clx that has ended, also
/// where the connection stays open: Windows can keep a process that has ended for ever.
const STILL_HERE: Duration = Duration::from_secs(20);

/// Of the name that an agent gives itself.
const LONGEST_NAME: usize = 80;

/// What the agent gets to know.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// When the user pressed the keys.
    pub at: SystemTime,
    /// The agent has to take it until then. After that another one gets it.
    pub until: SystemTime,
    /// The front window, if programs may know that.
    pub front: Option<(String, String)>,
}

impl Call {
    /// Before anything else comes to the front.
    pub fn now(platform: &dyn Platform) -> Self {
        let at = SystemTime::now();
        let allowed = platform.allows(Access::Read);
        let front = allowed.and_then(|()| platform.front()).ok();
        Self {
            at,
            until: at + PATIENCE,
            front: front.map(|front| (front.app, front.title)),
        }
    }

    /// Times in milliseconds since 1970.
    pub fn json(&self) -> String {
        let since = |time: SystemTime| time.duration_since(UNIX_EPOCH).unwrap_or_default();
        let mut json = serde_json::json!({
            "at": since(self.at).as_millis() as u64,
            "until": since(self.until).as_millis() as u64,
        });
        if let Some((app, window)) = &self.front {
            json["app"] = app.as_str().into();
            json["window"] = window.as_str().into();
        }
        json.to_string()
    }
}

/// What became of a call.
#[derive(Debug, PartialEq)]
pub enum Called {
    /// This one has it.
    Heard(String),
    /// This one was called a moment ago, and does not listen again yet.
    AtWork(String),
    /// Those that listen did not take it.
    Unheard,
    Nobody,
}

/// What an agent gets to hear.
#[derive(Debug, PartialEq)]
pub enum News {
    Call(Call),
    /// Nobody has called yet. It may ask again.
    None,
    /// The client is not there any more.
    Left,
}

#[derive(Debug, PartialEq)]
enum State {
    Ready,
    Called(Call),
    /// It has the call, and did not say yet that it was heard.
    Told,
    /// It did not take the last one. It gets no other before it says something.
    Hangs,
}

struct Seat {
    id: u64,
    name: String,
    /// When it began to listen, in seconds since 1970. That can be before this clx was started.
    since: u64,
    state: State,
    /// It has asked for the next call.
    stays: bool,
}

/// Who listened last and does not any more.
struct Left {
    name: String,
    since: u64,
    /// With a call that it had just heard.
    called: Option<Instant>,
}

#[derive(Default)]
struct Room {
    /// The last to come is the last here.
    seats: Vec<Seat>,
    left: Option<Left>,
    /// Who has heard the call that is under way. It may have left since.
    heard: Option<u64>,
}

impl Room {
    fn seat(&mut self, id: u64) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|seat| seat.id == id)
    }

    /// Those that would hear a call, the last to come in front.
    fn listening(&self) -> impl Iterator<Item = &Seat> {
        let seats = self.seats.iter().rev();
        seats.filter(|seat| seat.state != State::Hangs)
    }

    /// Who was called a moment ago, and would be the first again.
    fn at_work(&self) -> Option<&str> {
        let left = self.left.as_ref()?;
        let recent = left.called?.elapsed() < AT_WORK;
        let first = self.listening().all(|seat| seat.since < left.since);
        (recent && first).then_some(&left.name)
    }
}

/// Who listens.
pub struct Calls {
    room: Mutex<Room>,
    changed: Condvar,
    /// One call at a time.
    calling: Mutex<()>,
}

impl Calls {
    pub const fn new() -> Self {
        Self {
            room: Mutex::new(Room {
                seats: Vec::new(),
                left: None,
                heard: None,
            }),
            changed: Condvar::new(),
            calling: Mutex::new(()),
        }
    }

    /// Of this clx.
    pub fn shared() -> &'static Self {
        static SHARED: Calls = Calls::new();
        &SHARED
    }

    fn room(&self) -> MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, room: MutexGuard<'a, Room>, time: Duration) -> MutexGuard<'a, Room> {
        let woken = self.changed.wait_timeout(room, time);
        woken.unwrap_or_else(|e| e.into_inner()).0
    }

    /// Who listens now, the one that is called first in front.
    pub fn names(&self) -> Vec<String> {
        let room = self.room();
        room.listening().map(|seat| seat.name.clone()).collect()
    }

    /// Who listened last, if nobody does now.
    pub fn last(&self) -> Option<String> {
        let room = self.room();
        let left = room.left.as_ref();
        let left = left.filter(|_| room.listening().next().is_none());
        left.map(|left| left.name.clone())
    }

    /// `None` while the call before is still under way.
    pub fn turn(&self) -> Option<MutexGuard<'_, ()>> {
        match self.calling.try_lock() {
            Ok(turn) => Some(turn),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Somebody was called, and has not said that it was heard.
    #[cfg(test)]
    pub fn is_calling(&self) -> bool {
        let is_called = |seat: &Seat| seat.state != State::Ready;
        self.room().seats.iter().any(is_called)
    }

    /// Calls the agent that came last, or the one before if that one does not hear it. `call`
    /// is made only if somebody listens.
    pub fn call(&self, _turn: &MutexGuard<'_, ()>, call: impl FnOnce() -> Call) -> Called {
        let ids: Vec<u64> = {
            let room = self.room();
            if let Some(name) = room.at_work() {
                return Called::AtWork(name.into());
            }
            room.listening().map(|seat| seat.id).collect()
        };
        if ids.is_empty() {
            return Called::Nobody;
        }
        let mut call = call();
        for id in ids {
            call.until = SystemTime::now() + PATIENCE;
            if let Some(name) = self.reach(id, &call) {
                return Called::Heard(name);
            }
        }
        Called::Unheard
    }

    fn reach(&self, id: u64, call: &Call) -> Option<String> {
        let mut room = self.room();
        let until = Instant::now() + PATIENCE;
        let seat = room.seat(id)?;
        let name = seat.name.clone();
        seat.state = State::Called(call.clone());
        room.heard = None;
        self.changed.notify_all();
        loop {
            if room.heard == Some(id) {
                return Some(name);
            }
            // Gone, if it is not there any more.
            let seat = room.seat(id)?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                seat.state = State::Hangs;
                return None;
            }
            room = self.wait(room, left);
        }
    }

    /// An agent begins to listen, until this is dropped. `since`: if it did so before this clx
    /// was started, in seconds since 1970.
    pub fn listen(&'static self, since: Option<u64>, name: &str) -> Listener {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.unwrap_or_default().as_secs();
        let since = since.unwrap_or(now).min(now);
        let plain: String = name.chars().filter(|c| !c.is_control()).collect();
        let name = match plain.trim() {
            "" => "your agent".into(),
            name => name.chars().take(LONGEST_NAME).collect(),
        };
        eprintln!("[CLX] an agent listens for CLX+M");
        let seats = &mut self.room().seats;
        let at = seats.partition_point(|seat| seat.since <= since);
        let seat = Seat {
            id,
            name,
            since,
            state: State::Ready,
            stays: true,
        };
        seats.insert(at, seat);
        Listener { calls: self, id }
    }
}

impl Default for Calls {
    fn default() -> Self {
        Self::new()
    }
}

/// The place of one agent.
pub struct Listener {
    calls: &'static Calls,
    id: u64,
}

impl Listener {
    /// It has sent a line, so it does not hang, and if it was told a call, it has heard that.
    pub fn heard(&self) {
        let mut room = self.calls.room();
        let Some(seat) = room.seat(self.id) else {
            return;
        };
        match seat.state {
            // The next call can be here already.
            State::Ready | State::Called(_) => {}
            State::Hangs => seat.state = State::Ready,
            State::Told => {
                seat.state = State::Ready;
                seat.stays = false;
                room.heard = Some(self.id);
                self.calls.changed.notify_all();
            }
        }
    }

    /// Waits for the next call. `left`: whether the client has.
    pub fn next(&self, left: impl Fn() -> bool) -> News {
        self.next_within(STILL_HERE, left)
    }

    fn next_within(&self, time: Duration, left: impl Fn() -> bool) -> News {
        self.heard();
        let until = Instant::now() + time;
        let mut room = self.calls.room();
        if let Some(seat) = room.seat(self.id) {
            seat.stays = true;
        }
        loop {
            let Some(seat) = room.seat(self.id) else {
                return News::Left;
            };
            if let State::Called(call) = &seat.state {
                let call = call.clone();
                seat.state = State::Told;
                return News::Call(call);
            }
            // If a call had to wait too long, that was up to clx and not to the client.
            seat.state = State::Ready;
            if left() {
                return News::Left;
            }
            if Instant::now() > until {
                return News::None;
            }
            room = self.calls.wait(room, LOOK);
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let mut room = self.calls.room();
        if let Some(at) = room.seats.iter().position(|seat| seat.id == self.id) {
            let seat = room.seats.remove(at);
            room.left = Some(Left {
                name: seat.name,
                since: seat.since,
                called: (!seat.stays).then(Instant::now),
            });
        }
        self.calls.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::thread;

    fn calls() -> &'static Calls {
        Box::leak(Box::default())
    }

    fn call(app: &str) -> Call {
        Call {
            at: UNIX_EPOCH,
            until: UNIX_EPOCH,
            front: Some((app.into(), String::new())),
        }
    }

    /// As the keys do it.
    fn press(calls: &Calls, app: &str) -> Called {
        calls.call(&calls.turn().unwrap(), || call(app))
    }

    fn heard(name: &str) -> Called {
        Called::Heard(name.into())
    }

    fn app(news: News) -> String {
        match news {
            News::Call(call) => call.front.unwrap().0,
            other => panic!("{other:?}"),
        }
    }

    fn soon(done: impl Fn() -> bool) -> bool {
        (0..200).any(|_| {
            thread::sleep(Duration::from_millis(5));
            done()
        })
    }

    #[test]
    fn nobody_listens() {
        let calls = calls();
        let called = calls.call(&calls.turn().unwrap(), || panic!("nobody wants to know"));
        assert_eq!((called, calls.last()), (Called::Nobody, None));
    }

    #[test]
    fn an_agent_hears_each_call_once() {
        let calls = calls();
        let (told, apps) = channel();
        let agent = calls.listen(None, " Tea \n");
        assert_eq!(calls.names(), ["Tea"]);
        let listening = thread::spawn(move || loop {
            let app = app(agent.next(|| false));
            let last = app == "last";
            told.send(app).unwrap();
            if last {
                return agent.heard();
            }
        });
        for app in ["one", "two", "last"] {
            assert_eq!(press(calls, app), heard("Tea"));
        }
        listening.join().unwrap();
        assert_eq!(apps.iter().collect::<Vec<_>>(), ["one", "two", "last"]);
        assert_eq!(calls.names(), [""; 0]);
    }

    /// `--listen --once`: the client is gone with the call, and somebody works on it.
    #[test]
    fn an_agent_at_work_is_not_called_again() {
        let calls = calls();
        let _older = calls.listen(Some(100), "older");
        let once = |since, name: &str| {
            let agent = calls.listen(Some(since), name);
            thread::spawn(move || {
                let told = app(agent.next(|| false));
                agent.heard();
                told
            })
        };
        let agent = once(200, "Tea");
        assert_eq!(press(calls, "a"), heard("Tea"));
        assert_eq!(agent.join().unwrap(), "a");
        assert_eq!(calls.names(), ["older"]);
        assert_eq!(press(calls, "b"), Called::AtWork("Tea".into()));
        // As soon as it listens again, it is.
        let agent = once(300, "Tea");
        assert_eq!(press(calls, "c"), heard("Tea"));
        assert_eq!(agent.join().unwrap(), "c");
        // So is one that has come since.
        let agent = once(400, "Pot");
        assert_eq!(press(calls, "d"), heard("Pot"));
        assert_eq!(agent.join().unwrap(), "d");
        // Not for ever.
        let left = calls.room().left.as_mut().unwrap().called.take();
        assert!(left.is_some());
        assert_eq!(calls.last(), None, "one listens");
        assert_eq!(press(calls, "e"), Called::Unheard);
        assert_eq!(calls.last(), Some("Pot".into()));
    }

    /// What one agent does not hear is for the one that came before it.
    #[test]
    fn a_dead_agent_does_not_swallow_a_call() {
        let calls = calls();
        let first = calls.listen(None, "first");
        let second = calls.listen(None, "second");
        assert_eq!(calls.names(), ["second", "first"]);
        // Takes the call, and then nobody reads what it writes, so that it ends.
        let second = thread::spawn(move || app(second.next(|| false)));
        let first = thread::spawn(move || {
            let told = app(first.next(|| false));
            (told, first.next(|| true))
        });
        assert_eq!(press(calls, "a"), heard("first"));
        assert_eq!(second.join().unwrap(), "a");
        assert_eq!(first.join().unwrap(), ("a".into(), News::Left));
    }

    #[test]
    fn an_agent_that_hangs_loses_the_call() {
        let calls = calls();
        let agent = calls.listen(None, "");
        assert_eq!(calls.names(), ["your agent"]);
        // One that has not taken it, and one that has taken it and then says nothing.
        for takes_it in [false, true] {
            let start = Instant::now();
            thread::scope(|scope| {
                if takes_it {
                    scope.spawn(|| assert_eq!(app(agent.next(|| false)), "a"));
                }
                scope.spawn(|| {
                    thread::sleep(Duration::from_millis(200));
                    assert!(calls.turn().is_none(), "one call at a time");
                });
                assert_eq!(press(calls, "a"), Called::Unheard);
            });
            assert!(start.elapsed() >= PATIENCE);
            assert_eq!((calls.names(), calls.last()), (vec![], None));
            // Nobody waits for it once more.
            assert_eq!(press(calls, "b"), Called::Nobody);
            // It goes on, and does not get the old one.
            assert_eq!(agent.next_within(LOOK, || false), News::None);
            assert_eq!(calls.names(), ["your agent"]);
        }
    }

    #[test]
    fn a_client_that_has_left_does_not_listen() {
        let calls = calls();
        let agent = calls.listen(None, "a");
        let waiting = thread::spawn(move || agent.next(|| true));
        assert!(soon(|| calls.names().is_empty()));
        assert_eq!(waiting.join().unwrap(), News::Left);
        assert_eq!(calls.last(), Some("a".into()));
        assert_eq!(press(calls, "a"), Called::Nobody);
    }

    /// When clx is started anew, all of them come back at once.
    #[test]
    fn the_last_to_come_stays_the_last() {
        let calls = calls();
        let _b = calls.listen(Some(200), "b");
        let _a = calls.listen(Some(100), "a");
        let _now = calls.listen(None, "now");
        let _c = calls.listen(Some(300), "c");
        let _wrong_clock = calls.listen(Some(u64::MAX), "later");
        assert_eq!(calls.names(), ["later", "now", "c", "b", "a"]);
    }

    #[test]
    fn a_call_tells_when_it_was() {
        let mut call = call("Kettle");
        call.at += Duration::from_millis(1_798_610_000_123);
        call.until = call.at + PATIENCE;
        let told: serde_json::Value = serde_json::from_str(&call.json()).unwrap();
        let wanted = serde_json::json!({
            "app": "Kettle", "window": "", "at": 1_798_610_000_123_u64, "until": 1_798_610_003_123_u64,
        });
        assert_eq!(told, wanted);
    }
}
