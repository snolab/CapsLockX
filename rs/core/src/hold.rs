//! Holding a mouse button on behalf of a script.
//!
//! A button that stays down makes the computer unusable, so everything here is
//! about letting go: when the line that moves the pointer fails, when the owner
//! takes the mouse, and after [`LIMIT`]. A [`Hold`] cannot watch itself between
//! lines; [`crate::control`] does that. [`drag`] needs no watching, because it
//! never returns with the button down.

use std::time::{Duration, Instant};

use crate::effects::{scroll, Point};
use crate::human::{Dice, Path, Strokes};
use crate::on_time::OnTime;
use crate::platform::{MouseButton, Platform};

/// Longest time a button stays down.
pub const LIMIT: Duration = Duration::from_secs(30);

/// The pointer this far from where the script put it, in either direction, was
/// moved by somebody else. Less than that is rounding, or a hand at rest.
const SLACK: i32 = 3;

/// How long the system may take to show what was just posted.
const ARRIVAL: Duration = Duration::from_millis(100);

/// A `drag` moves this far per step, within the limits on the number of steps.
const STEP: f64 = 12.0;
const STEPS: std::ops::RangeInclusive<i32> = 15..=80;
const STEP_TIME: Duration = Duration::from_millis(10);
/// A hand is followed this closely: 125 times a second, like a USB mouse.
const FRAME: Duration = Duration::from_millis(8);
/// Pause after the press and before the release, so that the application sees a
/// grab and a drop rather than a flick.
const DWELL: Duration = Duration::from_millis(80);

/// How things are done: `clx-do cfg mode=...`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    /// A movement is one jump. A `drag` goes in even steps, slow enough for
    /// applications to follow.
    #[default]
    Normal,
    /// As a hand does it, see [`crate::human`].
    Human,
    /// No step and no pause anywhere, also where an application may need one.
    God,
}

impl Pace {
    pub fn name(self) -> &'static str {
        match self {
            Pace::Normal => "normal",
            Pace::Human => "human",
            Pace::God => "god",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Pace::Normal, Pace::Human, Pace::God]
            .into_iter()
            .find(|pace| pace.name() == name)
    }
}

/// Which hand model is used where the pace is human. Kept apart from the pace, so that
/// one can be set without the other, in any order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keyboard {
    /// [`crate::rhythm`]
    #[default]
    Laptop,
}

/// The same for the pointer and for scrolling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pointer {
    /// [`crate::human`]: a far way in several strokes, scrolling that runs out.
    #[default]
    Trackpad,
}

/// A button that is down. Every way out must go through [`Hold::release`].
#[derive(Debug)]
#[must_use = "the button stays down until `release`"]
pub struct Hold {
    button: MouseButton,
    since: Instant,
    /// Where the script put the pointer. `None` where that cannot be read, and
    /// then the owner's movements cannot be noticed either.
    at: Option<(i32, i32)>,
    /// The system was seen reporting the button as down, so when it says "up"
    /// later, somebody else let it go.
    seen_down: bool,
}

impl Hold {
    /// Press `button` where the pointer is.
    pub fn press(platform: &dyn Platform, button: MouseButton) -> Result<Self, String> {
        // A button let go a moment ago may still show as down.
        if !wait_until(|| platform.mouse_button_is_down(button) != Some(true)) {
            return Err("that mouse button is already down".into());
        }
        let at = platform.cursor_pos();
        platform.mouse_button(button, true);
        let seen_down = platform.mouse_button_is_down(button).is_some()
            && wait_until(|| platform.mouse_button_is_down(button) == Some(true));
        Ok(Self {
            button,
            since: Instant::now(),
            at,
            seen_down,
        })
    }

    pub fn button(&self) -> MouseButton {
        self.button
    }

    /// Why the button must not stay down any longer, if so.
    pub fn check(&self, platform: &dyn Platform) -> Result<(), String> {
        if self.since.elapsed() >= LIMIT {
            return Err(format!(
                "the button was down for {} seconds, which is the limit",
                LIMIT.as_secs()
            ));
        }
        undisturbed(platform, self.at)?;
        if self.seen_down && platform.mouse_button_is_down(self.button) == Some(false) {
            return Err("interrupted: somebody else let the button go".into());
        }
        Ok(())
    }

    /// Move with the button down, and see the pointer arrive.
    pub fn move_to(&mut self, platform: &dyn Platform, x: i32, y: i32) -> Result<(), String> {
        self.check(platform)?;
        let to = jump(platform, (x, y), self.at.is_some())?;
        self.at = self.at.map(|_| to);
        Ok(())
    }

    /// [`Hold::move_to`] as a hand does it. It takes a second or so, and asks
    /// `go_on` all the way.
    pub fn stroll_to(
        &mut self,
        platform: &dyn Platform,
        x: i32,
        y: i32,
        go_on: &dyn Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(start) = self.at else {
            return self.move_to(platform, x, y);
        };
        let end = platform.clamp_to_screens(x, y);
        walk(start, end, go_on, &mut |step| match step {
            Some((x, y)) => self.move_to(platform, x, y),
            None => self.check(platform),
        })
    }

    /// [`Hold::stroll_to`], relative to where the script last put the pointer.
    pub fn stroll_by(
        &mut self,
        platform: &dyn Platform,
        dx: i32,
        dy: i32,
        go_on: &dyn Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        match self.at {
            Some((x, y)) => {
                let (x, y) = (x.saturating_add(dx), y.saturating_add(dy));
                self.stroll_to(platform, x, y, go_on)
            }
            None => self.move_by(platform, dx, dy),
        }
    }

    /// [`Hold::move_to`], relative to where the script last put the pointer.
    pub fn move_by(&mut self, platform: &dyn Platform, dx: i32, dy: i32) -> Result<(), String> {
        match self.at {
            Some((x, y)) => self.move_to(platform, x.saturating_add(dx), y.saturating_add(dy)),
            None => {
                self.check(platform)?;
                platform.mouse_move_by(dx, dy);
                Ok(())
            }
        }
    }

    pub fn release(self, platform: &dyn Platform) {
        platform.mouse_button(self.button, false);
    }
}

/// Why a [`drag`] did not happen.
#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    /// Nothing was pressed.
    BeforePress(String),
    /// Stopped on the way to the start, or on the way from there, and then
    /// something may have been dragged half the way. The button is up.
    Halfway(String),
}

pub const NO_POINTS: &str =
    "not_supported: points on the screen are not available on this platform; `m +10 -5` is";

const STUCK: &str = "no_effect: the system does not let the pointer move";

/// Why [`Platform::mouse_move_to`] did not move the pointer.
pub(crate) fn not_moved(platform: &dyn Platform) -> &'static str {
    match platform.cursor_pos() {
        Some(_) => STUCK,
        None => NO_POINTS,
    }
}

/// Press at `from`, move to `to` at `pace`, release. `go_on` is asked at every
/// step whether anybody still wants this.
pub fn drag(
    platform: &dyn Platform,
    from: Point,
    to: Point,
    button: MouseButton,
    pace: Pace,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), Failed> {
    let before = |why: &str| Failed::BeforePress(why.into());
    let here = platform.cursor_pos().ok_or_else(|| before(NO_POINTS))?;
    go_on().map_err(Failed::BeforePress)?;
    let start = destination(platform, from, here).map_err(Failed::BeforePress)?;
    let end = destination(platform, to, start).map_err(Failed::BeforePress)?;
    if pace == Pace::Human {
        stroll(platform, Point::To(start.0, start.1), go_on).map_err(Failed::Halfway)?;
    } else if start != here {
        jump(platform, start, true).map_err(Failed::BeforePress)?;
    }

    ready(platform).map_err(Failed::BeforePress)?;
    let mut hold = Hold::press(platform, button).map_err(Failed::BeforePress)?;
    let result = glide(&mut hold, platform, start, end, pace, go_on);
    hold.release(platform);
    result.map_err(Failed::Halfway)
}

/// Where a line sends the pointer. A point has to be on a screen, or a click there would be a
/// click somewhere else. A distance may end at the edge.
fn destination(platform: &dyn Platform, to: Point, here: (i32, i32)) -> Result<(i32, i32), String> {
    let (x, y) = to.resolve(here);
    if let Point::To(..) = to {
        on_screen(platform, (x, y))?;
    }
    Ok(platform.clamp_to_screens(x, y))
}

/// Why nothing can point there, if so. Where the screens are not known everything is fine.
pub fn on_screen(platform: &dyn Platform, (x, y): (i32, i32)) -> Result<(), String> {
    match platform.clamp_to_screens(x, y) == (x, y) {
        true => Ok(()),
        false => Err(format!("no_effect: {x} {y} is outside of the screens")),
    }
}

fn glide(
    hold: &mut Hold,
    platform: &dyn Platform,
    start: (i32, i32),
    end: (i32, i32),
    pace: Pace,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let dwell = |hold: &Hold| {
        let time = match pace {
            Pace::Normal => DWELL,
            Pace::God => return Ok(()),
            Pace::Human => Dice::new().millis(90.0, 220.0),
        };
        let until = Instant::now() + time;
        while Instant::now() < until {
            std::thread::sleep(STEP_TIME);
            go_on()?;
            hold.check(platform)?;
        }
        Ok::<(), String>(())
    };
    let _on_time = OnTime::start();
    dwell(hold)?;
    match pace {
        Pace::Normal => {}
        Pace::Human => {
            hold.stroll_to(platform, end.0, end.1, go_on)?;
            return dwell(hold);
        }
        Pace::God => return hold.move_to(platform, end.0, end.1),
    }
    let (dx, dy) = (end.0 as f64 - start.0 as f64, end.1 as f64 - start.1 as f64);
    let steps = ((dx.hypot(dy) / STEP).ceil() as i32).clamp(*STEPS.start(), *STEPS.end());
    for i in 1..=steps {
        go_on()?;
        let part = i as f64 / steps as f64;
        hold.move_to(
            platform,
            (start.0 as f64 + dx * part).round() as i32,
            (start.1 as f64 + dy * part).round() as i32,
        )?;
        std::thread::sleep(STEP_TIME);
    }
    dwell(hold)
}

/// Move with no button down, as a hand does it.
pub fn stroll(
    platform: &dyn Platform,
    to: Point,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    go_on()?;
    let Some(start) = platform.cursor_pos() else {
        // Where nobody can say where the pointer is, no path can start there.
        match to {
            Point::Here => {}
            Point::By(dx, dy) => platform.mouse_move_by(dx, dy),
            Point::To(x, y) => {
                jump(platform, (x, y), false)?;
            }
        }
        return Ok(());
    };
    let end = destination(platform, to, start)?;
    let mut at = start;
    walk(start, end, go_on, &mut |step| {
        undisturbed(platform, Some(at))?;
        if let Some(to) = step {
            at = jump(platform, to, true)?;
        }
        Ok(())
    })
}

/// Click like a finger: a moment before, during and between.
pub fn tap(
    platform: &dyn Platform,
    button: MouseButton,
    times: u32,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let mut dice = Dice::new();
    let here = ready(platform)?;
    for _ in 0..times {
        std::thread::sleep(dice.millis(50.0, 120.0));
        go_on()?;
        undisturbed(platform, here)?;
        let hold = Hold::press(platform, button)?;
        std::thread::sleep(dice.millis(45.0, 100.0));
        hold.release(platform);
    }
    Ok(())
}

/// Scroll like two fingers. `look` is asked all the way whether to go on, and
/// has to notice an owner who moves the pointer: it decides what scrolls.
pub fn swipe(
    platform: &dyn Platform,
    dx: i32,
    dy: i32,
    look: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    platform.can_point_here()?;
    let mut dice = Dice::new();
    let _on_time = OnTime::start();
    for (way, sideways) in [(dy, false), (dx, true)] {
        for (nth, (length, time)) in Strokes::new(way, &mut dice).each.into_iter().enumerate() {
            if nth > 0 {
                let rest = Instant::now() + dice.millis(60.0, 180.0);
                while Instant::now() < rest {
                    std::thread::sleep(FRAME);
                    look()?;
                }
            }
            let begin = Instant::now();
            let mut done = 0;
            while done != length {
                next_frame(begin);
                look()?;
                let elapsed = begin.elapsed();
                let target = match elapsed >= time {
                    true => length,
                    false => (length as f64 * Strokes::part(elapsed, time)) as i32,
                };
                // In twos, because Windows counts 5 for 2 pixels, in whole numbers.
                let step = target - done;
                let step = if target == length { step } else { step / 2 * 2 };
                if step != 0 {
                    let (dx, dy) = if sideways { (step, 0) } else { (0, step) };
                    scroll(platform, dx, dy);
                    done += step;
                }
            }
        }
    }
    Ok(())
}

/// [`swipe`] with no button down, for as long as the pointer stays.
pub fn free_swipe(
    platform: &dyn Platform,
    dx: i32,
    dy: i32,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let at = platform.cursor_pos();
    swipe(platform, dx, dy, &|| {
        go_on()?;
        undisturbed(platform, at)
    })
}

/// Sleep until the next whole [`FRAME`] since `begin`.
fn next_frame(begin: Instant) {
    let since = begin.elapsed().as_nanos();
    let left = FRAME.as_nanos() - since % FRAME.as_nanos();
    std::thread::sleep(Duration::from_nanos(left as u64));
}

/// Take a hand's way from `start` to `end`. `step` gets every point of it, and
/// `None` when it is time to look but not to move.
fn walk(
    start: (i32, i32),
    end: (i32, i32),
    go_on: &dyn Fn() -> Result<(), String>,
    step: &mut dyn FnMut(Option<(i32, i32)>) -> Result<(), String>,
) -> Result<(), String> {
    if start == end {
        return step(None);
    }
    let mut dice = Dice::new();
    let path = Path::new(start, end, &mut dice);
    let begin = Instant::now();
    let mut last = start;
    let _on_time = OnTime::start();
    while begin.elapsed() < path.time {
        next_frame(begin);
        go_on()?;
        let next = path.at(begin.elapsed());
        step((next != last).then_some(next))?;
        last = next;
    }
    step(Some(end))
}

/// Move at once, and where the pointer can be read (`seen`), see it arrive.
fn jump(platform: &dyn Platform, to: (i32, i32), seen: bool) -> Result<(i32, i32), String> {
    let to = platform.clamp_to_screens(to.0, to.1);
    let before = platform.cursor_pos();
    if !platform.mouse_move_to(to.0, to.1) {
        return Err(not_moved(platform).into());
    }
    if seen && !wait_until(|| near(platform.cursor_pos(), to)) {
        // It can be there, so if it is not, somebody has moved it on. Unless it never moved.
        if platform.cursor_pos() == before {
            return Err(STUCK.into());
        }
        undisturbed(platform, Some(to))?;
    }
    Ok(to)
}

/// Waits until a press is a click of its own. Returns where the pointer is, which a hand must not
/// have moved meanwhile.
pub(crate) fn ready(platform: &dyn Platform) -> Result<Option<(i32, i32)>, String> {
    let here = platform.cursor_pos();
    platform.ready_to_press();
    undisturbed(platform, here)?;
    platform.can_point_here()?;
    Ok(here)
}

/// Whether the pointer is still `at` that place, where that can be known.
pub(crate) fn undisturbed(platform: &dyn Platform, at: Option<(i32, i32)>) -> Result<(), String> {
    let Some(at) = at else {
        return Ok(());
    };
    let now = platform.cursor_pos();
    if near(now, at) {
        return Ok(());
    }
    let now = now.map_or("nowhere".into(), |(x, y)| format!("{x} {y}"));
    Err(format!(
        "interrupted: somebody else moved the pointer, from {} {} to {now}",
        at.0, at.1
    ))
}

fn near(pos: Option<(i32, i32)>, at: (i32, i32)) -> bool {
    pos.is_some_and(|(x, y)| {
        (x as i64 - at.0 as i64).abs() <= SLACK as i64
            && (y as i64 - at.1 as i64).abs() <= SLACK as i64
    })
}

fn wait_until(done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + ARRIVAL;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_platform::{Call, MockPlatform};
    use crate::KeyCode;
    use std::cell::Cell;
    use std::sync::Mutex;

    const LEFT_DOWN: Call = Call::MouseButton(MouseButton::Left, true);
    const LEFT_UP: Call = Call::MouseButton(MouseButton::Left, false);

    fn at(x: i32, y: i32) -> MockPlatform {
        let p = MockPlatform::new();
        *p.cursor.lock().unwrap() = Some((x, y));
        p
    }

    fn plain_drag(p: &MockPlatform, from: Point, to: Point) -> Result<(), Failed> {
        drag(p, from, to, MouseButton::Left, Pace::Normal, &|| Ok(()))
    }

    #[test]
    fn a_drag_presses_moves_in_steps_and_releases() {
        let p = at(0, 0);
        plain_drag(&p, Point::To(10, 20), Point::To(310, 20)).unwrap();
        let calls = p.calls();
        assert_eq!(calls[..2], [Call::MouseMoveTo(10, 20), LEFT_DOWN]);
        assert_eq!(
            calls[calls.len() - 2..],
            [Call::MouseMoveTo(310, 20), LEFT_UP]
        );
        assert!(calls.len() > 15, "{calls:?}");
    }

    #[test]
    fn the_end_of_a_drag_is_relative_to_its_start() {
        let p = at(5, 5);
        plain_drag(&p, Point::By(10, 0), Point::By(-15, 40)).unwrap();
        assert_eq!(p.cursor_pos(), Some((0, 45)));
    }

    #[test]
    fn a_drag_stops_when_the_owner_moves_the_mouse() {
        let p = at(0, 0);
        let step = Cell::new(0);
        let failed = drag(
            &p,
            Point::Here,
            Point::To(300, 0),
            MouseButton::Left,
            Pace::Normal,
            &|| {
                step.set(step.get() + 1);
                if step.get() == 15 {
                    *p.cursor.lock().unwrap() = Some((90, 200));
                }
                Ok(())
            },
        );
        assert!(matches!(&failed, Err(Failed::Halfway(why)) if why.contains("moved the pointer")));
        assert_eq!(p.calls().last(), Some(&LEFT_UP));
        assert_eq!(p.cursor_pos(), Some((90, 200)), "the owner's pointer stays");
    }

    /// Sent anywhere, its pointer goes to one place, or stays where it is.
    struct Stubborn(Mutex<(i32, i32)>, Option<(i32, i32)>);

    impl Platform for Stubborn {
        fn key_down(&self, _: KeyCode) {}
        fn key_up(&self, _: KeyCode) {}
        fn mouse_move(&self, _: i32, _: i32) {}
        fn scroll_v(&self, _: i32) {}
        fn scroll_h(&self, _: i32) {}
        fn mouse_button(&self, _: MouseButton, _: bool) {}
        fn cursor_pos(&self) -> Option<(i32, i32)> {
            Some(*self.0.lock().unwrap())
        }
        fn mouse_move_to(&self, _: i32, _: i32) -> bool {
            let mut at = self.0.lock().unwrap();
            *at = self.1.unwrap_or(*at);
            true
        }
    }

    #[test]
    fn a_pointer_that_is_elsewhere_was_moved_on_by_somebody() {
        for (goes, answer) in [
            (Some((301, 198)), "ok"),
            (
                Some((90, 200)),
                "interrupted: somebody else moved the pointer",
            ),
            (None, "no_effect: "),
        ] {
            let p = Stubborn(Mutex::new((5, 5)), goes);
            let why = jump(&p, (300, 200), true).map(|_| "ok".to_owned());
            let why = why.unwrap_or_else(|why| why);
            assert!(why.starts_with(answer), "{why}");
        }
    }

    /// Its pointer cannot be moved to a point.
    struct Pinned(Option<(i32, i32)>);

    impl Platform for Pinned {
        fn key_down(&self, _: KeyCode) {}
        fn key_up(&self, _: KeyCode) {}
        fn mouse_move(&self, _: i32, _: i32) {}
        fn scroll_v(&self, _: i32) {}
        fn scroll_h(&self, _: i32) {}
        fn mouse_button(&self, _: MouseButton, _: bool) {}
        fn cursor_pos(&self) -> Option<(i32, i32)> {
            self.0
        }
    }

    #[test]
    fn a_pointer_that_cannot_move_is_no_missing_feature() {
        let move_to = |p: &Pinned| jump(p, (300, 200), true).unwrap_err();
        assert_eq!(move_to(&Pinned(Some((5, 5)))), STUCK);
        assert_eq!(move_to(&Pinned(None)), NO_POINTS);
    }

    #[test]
    fn a_human_drag_takes_a_while_and_arrives() {
        let p = at(0, 0);
        let begin = Instant::now();
        let to = Point::To(400, 0);
        drag(&p, Point::Here, to, MouseButton::Left, Pace::Human, &|| {
            Ok(())
        })
        .unwrap();
        // Two pauses and the quickest push. What the way looks like is tested in `human`.
        assert!(begin.elapsed() > Duration::from_millis(230));
        let calls = p.calls();
        assert_eq!((&calls[0], calls.last()), (&LEFT_DOWN, Some(&LEFT_UP)));
        assert_eq!(calls[calls.len() - 2], Call::MouseMoveTo(400, 0));
        let between = |c: &&Call| matches!(c, Call::MouseMoveTo(x, _) if (1..400).contains(x));
        assert!(calls.iter().filter(between).count() > 2, "{calls:?}");
    }

    #[test]
    fn a_human_walks_to_the_start_of_a_drag_too() {
        let p = at(0, 0);
        let (from, to) = (Point::To(200, 0), Point::By(100, 0));
        drag(&p, from, to, MouseButton::Left, Pace::Human, &|| Ok(())).unwrap();
        let calls = p.calls();
        let press = calls.iter().position(|c| *c == LEFT_DOWN).unwrap();
        assert!(press > 5, "{calls:?}");
        assert_eq!(calls[press - 1], Call::MouseMoveTo(200, 0));
        assert_eq!(p.cursor_pos(), Some((300, 0)));
    }

    #[test]
    fn nothing_is_pressed_when_the_owner_moves_before_the_start() {
        let p = at(0, 0);
        // On the way, not after a fixed time: a quick hand can press before that.
        let owner = || {
            if p.cursor_pos() != Some((0, 0)) {
                *p.cursor.lock().unwrap() = Some((90, 300));
            }
            Ok(())
        };
        let (from, to) = (Point::To(400, 0), Point::By(100, 0));
        let failed = drag(&p, from, to, MouseButton::Left, Pace::Human, &owner);
        assert!(matches!(&failed, Err(Failed::Halfway(why)) if why.contains("moved the pointer")));
        assert!(!p.calls().contains(&LEFT_DOWN));
    }

    #[test]
    fn a_god_drags_without_steps_or_pauses() {
        let p = at(0, 0);
        let begin = Instant::now();
        let (from, to) = (Point::To(10, 0), Point::To(900, 0));
        drag(&p, from, to, MouseButton::Left, Pace::God, &|| Ok(())).unwrap();
        assert!(begin.elapsed() < DWELL);
        let (start, end) = (Call::MouseMoveTo(10, 0), Call::MouseMoveTo(900, 0));
        assert_eq!(p.calls(), [start, LEFT_DOWN, end, LEFT_UP]);
    }

    #[test]
    fn a_swipe_scrolls_in_small_steps_and_exactly_that_far() {
        let p = at(0, 0);
        free_swipe(&p, -90, 700, &|| Ok(())).unwrap();
        let (mut down, mut right, mut steps) = (0, 0, 0);
        for call in p.calls() {
            match call {
                Call::ScrollV(d) => down -= d,
                Call::ScrollH(d) => right += d * crate::effects::RIGHT,
                other => panic!("{other:?}"),
            }
            steps += 1;
        }
        assert_eq!((right, down), (-90, 700));
        assert!(steps > 40, "{steps}");
    }

    #[test]
    fn a_swipe_stops_when_the_owner_moves() {
        let p = at(0, 0);
        let begin = Instant::now();
        let owner = || {
            if begin.elapsed() > Duration::from_millis(100) {
                *p.cursor.lock().unwrap() = Some((90, 300));
            }
            Ok(())
        };
        assert!(free_swipe(&p, 0, 3000, &owner)
            .unwrap_err()
            .contains("moved the pointer"));
    }

    #[test]
    fn a_human_click_holds_the_button_for_a_moment() {
        let p = at(0, 0);
        let begin = Instant::now();
        tap(&p, MouseButton::Left, 2, &|| Ok(())).unwrap();
        assert!(begin.elapsed() > Duration::from_millis(180));
        assert_eq!(p.calls(), [LEFT_DOWN, LEFT_UP, LEFT_DOWN, LEFT_UP]);
    }

    #[test]
    fn a_human_drag_stops_for_the_owner_too() {
        let p = at(0, 0);
        // Not after a fixed time: the dice can make the whole drag shorter than that.
        let owner = || {
            if p.cursor_pos() != Some((0, 0)) {
                *p.cursor.lock().unwrap() = Some((90, 300));
            }
            Ok(())
        };
        let to = Point::To(400, 0);
        let failed = drag(&p, Point::Here, to, MouseButton::Left, Pace::Human, &owner);
        assert!(matches!(&failed, Err(Failed::Halfway(why)) if why.contains("moved the pointer")));
        assert_eq!(p.calls().last(), Some(&LEFT_UP));
        assert_eq!(p.cursor_pos(), Some((90, 300)));
    }

    #[test]
    fn a_drag_stops_when_nobody_wants_it() {
        let p = at(0, 0);
        let asked = Cell::new(0);
        let gone = || {
            asked.set(asked.get() + 1);
            match asked.get() {
                1 => Ok(()),
                _ => Err("gone".to_string()),
            }
        };
        let failed = drag(
            &p,
            Point::Here,
            Point::To(300, 0),
            MouseButton::Left,
            Pace::Normal,
            &gone,
        );
        assert_eq!(failed, Err(Failed::Halfway("gone".into())));
        assert_eq!(p.calls(), [LEFT_DOWN, LEFT_UP]);
    }

    #[test]
    fn a_button_somebody_holds_is_left_alone() {
        let p = at(0, 0);
        p.mouse_button(MouseButton::Left, true);
        p.clear();
        assert!(matches!(
            plain_drag(&p, Point::Here, Point::To(9, 9)),
            Err(Failed::BeforePress(_))
        ));
        assert_eq!(p.calls(), []);
    }

    #[test]
    fn somebody_elses_release_and_the_time_limit_end_a_hold() {
        let p = at(0, 0);
        let mut hold = Hold::press(&p, MouseButton::Left).unwrap();
        assert_eq!(hold.check(&p), Ok(()));
        p.mouse_button(MouseButton::Left, false);
        assert!(hold.check(&p).unwrap_err().contains("let the button go"));
        p.mouse_button(MouseButton::Left, true);
        if let Some(long_ago) = Instant::now().checked_sub(LIMIT) {
            hold.since = long_ago;
            assert!(hold.check(&p).unwrap_err().contains("limit"));
        }
        hold.release(&p);
    }

    #[test]
    fn small_movements_are_not_the_owner_and_do_not_add_up() {
        let p = at(100, 100);
        let mut hold = Hold::press(&p, MouseButton::Left).unwrap();
        *p.cursor.lock().unwrap() = Some((102, 99));
        hold.move_by(&p, 50, 0).unwrap();
        assert_eq!(p.cursor_pos(), Some((150, 100)));
        hold.release(&p);
    }
}
