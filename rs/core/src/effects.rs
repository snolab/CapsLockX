//! Performing the lines of the clx language.
//!
//! What they are and what they mean is in [`clx_ipc::effect`], which `clx-do` shares, and in
//! `docs/clx-lang/language.md`. A plugin writes them to its stdout (`lab/plugins`), and the
//! draft for key bindings has them as its action half (`lab/clx-keys`). `clx-do` sends them
//! over a local socket, see [`crate::control`]. All want the same executor, which is why it
//! lives here rather than in an adapter.
//!
//! **Effects, not domains.** Every verb says *what to do* and none says *why*. That is what
//! lets CLX host a plugin without learning what the plugin is for: otoji emits
//! `k "the words"` and CLX types them, knowing nothing about speech.
//!
//! [`Effect::Retype`] is the one verb that needs the executor to remember something, and it
//! is here rather than in the plugin for a reason: only CLX knows what it actually injected. A
//! plugin doing its own backspace arithmetic would have to guess.

use std::time::Duration;

pub use clx_ipc::effect::{parse, Button, Effect, Key, Modifier, Point};
use unicode_segmentation::UnicodeSegmentation;

use crate::hold;
use crate::key_code::KeyCode;
use crate::platform::{MouseButton, Platform};

impl From<Key> for KeyCode {
    fn from(key: Key) -> Self {
        match key {
            Key::Enter => KeyCode::Enter,
            Key::Tab => KeyCode::Tab,
            Key::Space => KeyCode::Space,
            Key::Escape => KeyCode::Escape,
            Key::Backspace => KeyCode::Backspace,
            Key::Delete => KeyCode::Delete,
            Key::Left => KeyCode::Left,
            Key::Right => KeyCode::Right,
            Key::Up => KeyCode::Up,
            Key::Down => KeyCode::Down,
            Key::Home => KeyCode::Home,
            Key::End => KeyCode::End,
            Key::PageUp => KeyCode::PageUp,
            Key::PageDown => KeyCode::PageDown,
            Key::Insert => KeyCode::Insert,
            Key::CapsLock => KeyCode::CapsLock,
            Key::F(n) => KeyCode::from_fn_number(n).expect("`parse` knows only f1 to f12"),
            Key::Modifier(one) => one.into(),
            Key::Char(c) => KeyCode::giving(c),
        }
    }
}

/// The left one, as always.
impl From<Modifier> for KeyCode {
    fn from(one: Modifier) -> Self {
        match one {
            Modifier::Ctrl => KeyCode::LCtrl,
            Modifier::Shift => KeyCode::LShift,
            Modifier::Alt => KeyCode::LAlt,
            Modifier::Win => KeyCode::LWin,
        }
    }
}

impl From<Button> for MouseButton {
    fn from(button: Button) -> Self {
        match button {
            Button::Left => MouseButton::Left,
            Button::Right => MouseButton::Right,
            Button::Middle => MouseButton::Middle,
        }
    }
}

/// What a platform takes for `k c-s-x`.
pub(crate) fn combination(key: Key, mods: &[Modifier]) -> (KeyCode, Vec<KeyCode>) {
    (key.into(), mods.iter().map(|one| (*one).into()).collect())
}

/// What can be known before anything is done.
pub(crate) fn can_do(platform: &dyn Platform, effect: &Effect) -> Result<(), String> {
    match effect {
        Effect::Key { key, mods, .. } => {
            let (key, mods) = combination(*key, mods);
            platform.can_tap(key, &mods)
        }
        Effect::Type(text) | Effect::Retype(text) => platform.can_type(text),
        Effect::MouseTo { x, y } => hold::on_screen(platform, (*x, *y)),
        _ => Ok(()),
    }
}

/// Taps it so often. `go_on` is asked in between.
pub(crate) fn tap(
    platform: &dyn Platform,
    key: Key,
    mods: &[Modifier],
    times: u32,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let (key, mods) = combination(key, mods);
    for nth in 0..times {
        if nth > 0 {
            go_on()?;
        }
        platform.key_tap_with_mods(key, &mods, 1);
        platform.let_them_read();
    }
    Ok(())
}

/// Clicks so often where the pointer is. `go_on` is asked in between.
pub(crate) fn click(
    platform: &dyn Platform,
    button: Button,
    times: u32,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let here = hold::ready(platform)?;
    for nth in 0..times {
        if nth > 0 {
            go_on()?;
            hold::undisturbed(platform, here)?;
        }
        platform.mouse_button(button.into(), true);
        platform.mouse_button(button.into(), false);
        platform.let_them_read();
    }
    Ok(())
}

/// A wheel counts up as positive on every system, and [`Effect::Scroll`] down.
/// Sideways, macOS counts left as positive and the others right.
pub(crate) const RIGHT: i32 = if cfg!(target_os = "macos") { -1 } else { 1 };

/// Pixels. Windows cuts off what is more than that in one event.
const SCROLL_AT_ONCE: i32 = 6400;

/// Scroll at once: `dx` to the right, `dy` down.
pub(crate) fn scroll(platform: &dyn Platform, dx: i32, dy: i32) {
    for (mut left, sideways) in [(dy, false), (dx, true)] {
        while left != 0 {
            let step = left.clamp(-SCROLL_AT_ONCE, SCROLL_AT_ONCE);
            match sideways {
                true => platform.scroll_h(step * RIGHT),
                false => platform.scroll_v(-step),
            }
            left -= step;
        }
    }
}

/// `retype` erases no more characters than this. A change that large is no correction but
/// another sentence.
const MOST_ERASED: usize = 256;

/// A platform taps no key more often in one go.
const ERASED_AT_ONCE: usize = 128;

/// Executes effects, remembering just enough to revise its own output.
///
/// The only state is the text of the current run — what [`Effect::Retype`]
/// diffs against. Everything else is stateless.
#[derive(Default)]
pub struct Runner {
    typed: String,
}

impl Runner {
    pub fn new() -> Self {
        Self::default()
    }

    /// `text` was typed by somebody else on behalf of this script, so that
    /// `retype` can go on from it.
    pub fn was_typed(&mut self, text: &str) {
        self.typed = text.to_owned();
    }

    /// `effect` comes next. After a key or a click the cursor can be anywhere, and `retype`
    /// would erase what somebody else wrote there.
    pub fn next_is(&mut self, effect: &Effect) {
        let cursor_stays = match effect {
            Effect::Key { .. }
            | Effect::Click { .. }
            | Effect::Drag { .. }
            | Effect::ButtonDown(_)
            | Effect::Open { .. }
            | Effect::Switch(_)
            | Effect::Pick(_)
            | Effect::Commit => false,
            Effect::Type(_)
            | Effect::Retype(_)
            | Effect::MouseMove { .. }
            | Effect::MouseTo { .. }
            | Effect::ButtonUp(_)
            | Effect::Scroll { .. }
            | Effect::Reveal(_)
            | Effect::Wait(_)
            | Effect::Tell(_)
            | Effect::Comment => true,
        };
        if !cursor_stays {
            self.typed.clear();
        }
    }

    /// One line of a plugin. A bad one costs only itself, not the rest of what the plugin says,
    /// so the log is all that tells about it.
    pub fn perform_line(&mut self, line: &str, platform: &dyn Platform) {
        let done = parse(line).and_then(|effect| self.perform(&effect, platform));
        if let Err(why) = done {
            eprintln!("[CLX] not performed: {}: {why}", redact(line));
        }
    }

    /// Perform one effect, or say why not.
    ///
    /// `Wait` blocks the calling thread, so drive this somewhere that can
    /// afford to block: never the keyboard hook.
    pub fn perform(&mut self, effect: &Effect, platform: &dyn Platform) -> Result<(), String> {
        can_do(platform, effect)?;
        self.next_is(effect);
        let go_on = || Ok(());
        match effect {
            Effect::Key { key, mods, times } => tap(platform, *key, mods, *times, &go_on)?,
            Effect::Type(text) => {
                platform.type_lines(text);
                self.was_typed(text);
            }
            Effect::Retype(text) => {
                // A plugin gets no answer, and what somebody has dictated must not be lost.
                let same = match self.can_become(text) {
                    Ok(()) => self.back_to(text, platform, &go_on)?,
                    Err(why) => {
                        eprintln!("[CLX] {why}. The text is typed behind the old one instead");
                        0
                    }
                };
                platform.type_lines(&text[same..]);
                self.was_typed(text);
            }
            Effect::Commit | Effect::Comment => {}
            Effect::Tell(text) => platform.show_note(text, reading_time(text))?,
            Effect::MouseMove { dx, dy } => platform.mouse_move_by(*dx, *dy),
            Effect::MouseTo { x, y } => {
                if !platform.mouse_move_to(*x, *y) {
                    return Err(hold::not_moved(platform).into());
                }
            }
            Effect::Click { button, times } => click(platform, *button, *times, &go_on)?,
            Effect::Drag { from, to, button } => {
                let pace = hold::Pace::Normal;
                let done = hold::drag(platform, *from, *to, (*button).into(), pace, &go_on);
                done.map_err(|failed| match failed {
                    hold::Failed::BeforePress(why) | hold::Failed::Halfway(why) => why,
                })?;
            }
            Effect::Scroll { dx, dy } => {
                platform.can_point_here()?;
                scroll(platform, *dx, *dy);
            }
            Effect::Wait(time) => std::thread::sleep(*time),
            // Somebody has to let go of a button when the script does not, and what is a
            // success for the others takes a while to see.
            Effect::ButtonDown(_)
            | Effect::ButtonUp(_)
            | Effect::Open { .. }
            | Effect::Switch(_)
            | Effect::Reveal(_)
            | Effect::Pick(_) => {
                return Err("not_supported: this works through clx-do only".into());
            }
        }
        Ok(())
    }

    /// Whether what was typed is near enough to `next` to be changed into it.
    pub fn can_become(&self, next: &str) -> Result<(), String> {
        match self.differs_from(next).1.len() {
            0..=MOST_ERASED => Ok(()),
            more => Err(format!(
                "refused: `retype` would have to erase {more} characters, and does so with at \
                 most {MOST_ERASED}"
            )),
        }
    }

    /// Backspace what `next` does not begin with, however much that is. `go_on` is asked in
    /// between. Returns how many bytes of `next` are there already; the rest is for the caller
    /// to type.
    pub fn back_to(
        &mut self,
        next: &str,
        platform: &dyn Platform,
        go_on: &dyn Fn() -> Result<(), String>,
    ) -> Result<usize, String> {
        let (same, others) = self.differs_from(next);
        // How much is there before each piece, from the end.
        let mut left = self.typed.len();
        let mut steps = Vec::new();
        for piece in others.rchunks(ERASED_AT_ONCE) {
            left -= piece.iter().map(|one| one.len()).sum::<usize>();
            steps.push((piece.len(), left));
        }
        for (nth, (count, left)) in steps.into_iter().enumerate() {
            if nth > 0 {
                go_on()?;
            }
            platform.key_tap_n(KeyCode::Backspace, count as i32);
            self.typed.truncate(left);
        }
        Ok(same)
    }

    /// How many bytes at the start are as in `next`, and what comes then. In what people see as
    /// one character, because one Backspace takes all of it.
    fn differs_from(&self, next: &str) -> (usize, Vec<&str>) {
        let ones: Vec<&str> = self.typed.graphemes(true).collect();
        let same = ones.iter().zip(next.graphemes(true));
        let same = same.take_while(|(old, new)| *old == new).count();
        let bytes = ones[..same].iter().map(|one| one.len()).sum();
        (bytes, ones[same..].to_vec())
    }
}

/// How long a note stays, so that one can read it.
pub fn reading_time(text: &str) -> Duration {
    let time = Duration::from_millis(1500 + 60 * text.chars().count() as u64);
    time.clamp(Duration::from_secs(3), Duration::from_secs(12))
}

/// Parse and perform every line of a stream.
///
/// This is the plugin host in one function: give it a plugin's stdout and it
/// turns what the plugin wanted into what actually happens, without either side
/// knowing anything about the other's purpose.
pub fn perform_stream(reader: impl std::io::BufRead, platform: &dyn Platform) {
    let mut runner = Runner::new();
    for line in reader.lines() {
        let Ok(line) = line else { break };
        runner.perform_line(&line, platform);
    }
}

/// A line for the log, without what it carries.
///
/// A plugin may type anything, also a password. One quote too much in it, and the line cannot be
/// read, so it must not be repeated. The verb is what makes the message useful, and only what
/// is a verb is printed.
fn redact(line: &str) -> String {
    let line = line.trim();
    let verb = line.split_whitespace().next().unwrap_or_default();
    let rest = line.len() - verb.len();
    match clx_ipc::effect::VERBS.contains(&verb) {
        true if rest == 0 => format!("`{verb}`"),
        true => format!("`{verb}` and {} more bytes", rest - 1),
        false => format!("a line of {} bytes", line.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_platform::{Call, MockPlatform};
    use std::cell::Cell;

    fn run(script: &str) -> MockPlatform {
        let p = MockPlatform::new();
        perform_stream(std::io::Cursor::new(script), &p);
        p
    }

    fn perform(line: &str, platform: &dyn Platform) -> Result<(), String> {
        Runner::new().perform(&parse(line)?, platform)
    }

    #[test]
    fn a_combination_of_keys() {
        use KeyCode::{Char, Enter, Equal, LAlt, LCtrl, LShift, LWin, C, D1, F12};
        for (line, keys) in [
            ("k enter", &[Enter][..]),
            ("k c-c", &[LCtrl, C]),
            ("k c-s-a-w-f12", &[LCtrl, LShift, LAlt, LWin, F12]),
            ("k shift", &[LShift]),
            ("k ;", &[Char(';')]),
            // Shift is a part of these, but not twice.
            ("k !", &[LShift, D1]),
            ("k c-+", &[LCtrl, LShift, Equal]),
            ("k s-+", &[LShift, Equal]),
            ("k w-:", &[LWin, LShift, Char(';')]),
        ] {
            let down = keys.iter().map(|key| Call::KeyDown(*key));
            let up = keys.iter().rev().map(|key| Call::KeyUp(*key));
            let calls: Vec<Call> = down.chain(up).collect();
            assert_eq!(run(line).calls(), calls, "{line}");
        }
    }

    #[test]
    fn a_character_without_a_key_is_told() {
        let p = MockPlatform::new();
        for (line, hint) in [("k é", "; to type it: `k \"é\"`"), ("k c-水 x3", "held")] {
            let why = perform(line, &p).unwrap_err();
            assert!(why.starts_with("not_supported: no key"), "{why}");
            assert!(why.ends_with(hint), "{why}");
        }
        assert_eq!(p.calls(), []);
        let why = crate::platform::no_key_gives;
        assert!(why('"', false, true).ends_with(r#": `k "\""`"#));
        assert!(why('é', false, false).ends_with("gives `é`"));
    }

    #[test]
    fn a_key_can_be_tapped_many_times() {
        // Each time all of it, so that Alt is let go before the next one.
        for (once, often) in [("k a-tab", "k a-tab x3"), ("click r", "click r x3")] {
            let once = run(once).calls();
            assert_eq!(run(often).calls(), vec![once; 3].concat(), "{often}");
        }
    }

    #[test]
    fn a_plugin_can_tell_but_not_open() {
        let p = run(concat!(
            "tell \"the tea is ready\"\n",
            "open app \"Notes\"\n",
            "switch to app \"Notes\"\n",
            "reveal 7\n",
            "pick 7\n",
            "md\n",
            "mu\n",
        ));
        assert_eq!(p.calls(), [Call::ShowNote("the tea is ready".into())]);
    }

    #[test]
    fn a_new_line_is_a_key() {
        let p = run("k \"one\\ntwo\\n\"");
        let [down, up] = [Call::KeyDown, Call::KeyUp].map(|key| key(KeyCode::Enter));
        let text = |t: &str| Call::TypeText(t.into());
        let enter = [down, up];
        assert_eq!(
            p.calls(),
            [&[text("one")], &enter[..], &[text("two")], &enter].concat()
        );
    }

    #[test]
    fn a_note_stays_until_one_has_read_it() {
        let time = |length| reading_time(&"x".repeat(length)).as_secs();
        assert_eq!((time(0), time(100), time(1000)), (3, 7, 12));
    }

    #[test]
    fn a_byte_order_mark_does_not_eat_the_first_effect() {
        // PowerShell, among others, writes a BOM when asked for UTF-8. Without
        // tolerance here, a plugin's opening line silently does nothing and
        // nothing in any log says why.
        let p = run("\u{feff}k \"hi\"");
        assert_eq!(p.calls(), [Call::TypeText("hi".into())]);
    }

    #[test]
    fn comments_and_blanks_do_nothing() {
        assert_eq!(run("# just a comment\n\n   \n").calls(), []);
    }

    #[test]
    fn what_a_platform_cannot_do_is_told() {
        /// The trait's defaults, as on Linux.
        struct RelativeOnly;
        impl Platform for RelativeOnly {
            fn key_down(&self, _: KeyCode) {}
            fn key_up(&self, _: KeyCode) {}
            fn mouse_move(&self, _: i32, _: i32) {}
            fn scroll_v(&self, _: i32) {}
            fn scroll_h(&self, _: i32) {}
            fn mouse_button(&self, _: MouseButton, _: bool) {}
        }
        let p = RelativeOnly;
        for line in [
            "m 10 20",
            "drag cur -> 5 5",
            "tell \"tea\"",
            "k \"水\"",
            "retype \"水\"",
        ] {
            let why = perform(line, &p).unwrap_err();
            assert!(why.starts_with("not_supported: "), "{line}: {why}");
        }
        for line in ["m +1 +1", "k ;", "k \"it's `~\\\":\"", "click x2"] {
            assert_eq!(perform(line, &p), Ok(()), "{line}");
        }
    }

    #[test]
    fn a_point_has_to_be_on_a_screen_but_a_distance_ends_at_the_edge() {
        let p = MockPlatform::new();
        *p.screen.lock().unwrap() = Some((0, 0, 1000, 800));
        *p.cursor.lock().unwrap() = Some((900, 100));
        for line in [
            "m 1000 100",
            "m to -1 5",
            "drag 1000 100 -> 5 5",
            "drag 5 5 -> 5 800",
        ] {
            let why = perform(line, &p).unwrap_err();
            assert!(why.starts_with("no_effect: "), "{why}");
            assert!(why.contains("outside of the screens"), "{why}");
        }
        assert_eq!(p.calls(), []);
        assert_eq!(perform("m 999 799", &p), Ok(()));
        assert_eq!(perform("drag 900 700 -> +500 0", &p), Ok(()));
        assert_eq!(p.cursor_pos(), Some((999, 700)));
    }

    #[test]
    fn a_plugin_can_drag() {
        let p = MockPlatform::new();
        *p.cursor.lock().unwrap() = Some((0, 0));
        perform("drag cur -> 40 0 r", &p).unwrap();
        let press = Call::MouseButton(MouseButton::Right, true);
        assert_eq!(p.calls().first(), Some(&press));
        assert!(p.down.lock().unwrap().is_empty());
        assert_eq!(p.cursor_pos(), Some((40, 0)));
    }

    #[test]
    fn a_wheel_turns_as_far_as_it_says() {
        assert_eq!(run("scroll down").calls(), [Call::ScrollV(-48)]);
        assert_eq!(run("scroll up 45px").calls(), [Call::ScrollV(45)]);
        assert_eq!(run("scroll right 1").calls(), [Call::ScrollH(16 * RIGHT)]);
        // More than one event can say.
        let far = [6400, 6400, 3200].map(|step| Call::ScrollV(-step));
        assert_eq!(run("scroll down 1000").calls(), far);
        let far = [6400, 1].map(|step| Call::ScrollH(-step * RIGHT));
        assert_eq!(run("scroll left 6401px").calls(), far);
    }

    #[test]
    fn a_stream_performs_in_order_and_survives_a_bad_line() {
        let p = run("k enter\nnonsense verb\nk \"hi\"\n");
        let calls = p.calls();
        // The bad line is skipped; the good ones on either side still happen.
        assert_eq!(calls.last(), Some(&Call::TypeText("hi".into())));
        assert_eq!(calls.len(), 3, "a key goes down and up: {calls:?}");
    }

    fn typed_and_erased(p: &MockPlatform) -> (String, usize) {
        let mut text = String::new();
        let mut erased = 0;
        for c in p.calls() {
            match c {
                Call::TypeText(t) => text.push_str(&t),
                Call::KeyDown(KeyCode::Backspace) => erased += 1,
                _ => {}
            }
        }
        (text, erased)
    }

    /// What `retype` does after `before`: what it types, and how much it erases.
    fn retyped(before: &str, next: &str) -> (String, usize) {
        let p = MockPlatform::new();
        let mut runner = Runner::new();
        for line in before.lines() {
            let _ = runner.perform(&parse(line).unwrap(), &p);
        }
        p.clear();
        runner.perform(&Effect::Retype(next.into()), &p).unwrap();
        typed_and_erased(&p)
    }

    #[test]
    fn retype_revises_only_the_differing_suffix() {
        // The shape every streaming recogniser produces: a draft, then a fix.
        let draft = "k \"hello worl\"";
        assert_eq!(retyped(draft, "hello world"), ("d".into(), 0));
        assert_eq!(retyped(draft, "hello word"), ("d".into(), 1));
        assert_eq!(retyped(draft, "hello worl"), (String::new(), 0));
        assert_eq!(retyped(draft, ""), (String::new(), 10));
        assert_eq!(retyped(draft, "Hello"), ("Hello".into(), 10));
        assert_eq!(retyped("", "hello"), ("hello".into(), 0));
        let twice = "k \"tea\"\nretype \"teas\"";
        assert_eq!(retyped(twice, "team"), ("m".into(), 1));
    }

    /// One Backspace takes a whole character, of however many parts.
    #[test]
    fn retype_counts_what_people_see() {
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f466}";
        let draft = format!("k \"e\u{301}{family}水🇯🇵\"");
        assert_eq!(retyped(&draft, ""), (String::new(), 4));
        let next = format!("e\u{301}{family}");
        assert_eq!(retyped(&draft, &next), (String::new(), 2));
        // The first part of both is the same.
        assert_eq!(retyped("k \"e\u{301}\"", "e"), ("e".into(), 1));
        assert_eq!(retyped("k \"e\"", "e\u{301}"), ("e\u{301}".into(), 1));
    }

    /// The cursor may be somewhere else then, and Backspace would eat what the user wrote.
    #[test]
    fn retype_forgets_the_text_after_a_key_or_a_click() {
        for (between, erased) in [
            ("commit", 0),
            ("k enter", 0),
            ("k left x2", 0),
            ("click", 0),
            ("drag cur -> +5 0", 0),
            ("m 5 5", 5),
            ("m +1 0", 5),
            ("scroll down", 5),
            ("w 1ms", 5),
            ("tell \"wait\"", 5),
            ("# a note", 5),
            // No key gives it, so nothing was done.
            ("k é", 5),
        ] {
            let before = format!("k \"draft\"\n{between}");
            assert_eq!(retyped(&before, "tea"), ("tea".into(), erased), "{between}");
        }
    }

    #[test]
    fn a_wild_revision_refuses_to_backspace_through_the_document() {
        for (length, erased) in [(MOST_ERASED, MOST_ERASED), (MOST_ERASED + 1, 0)] {
            let draft = format!("k \"{}\"", "x".repeat(length));
            assert_eq!(retyped(&draft, "tea"), ("tea".into(), erased));
        }
    }

    /// All of it, although a platform taps no key more often than 128 times in one go.
    #[test]
    fn a_long_revision_goes_in_steps_and_can_be_stopped() {
        let p = MockPlatform::new();
        let mut runner = Runner::new();
        let text = format!("ab{}", "é".repeat(200));
        runner.was_typed(&text);
        let asked = Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            Err("locked".to_owned())
        };
        assert_eq!(runner.back_to("a", &p, &stop), Err("locked".into()));
        assert_eq!((asked.get(), typed_and_erased(&p).1), (1, 128));
        // It knows what is left.
        p.clear();
        assert_eq!(runner.back_to("a", &p, &|| Ok(())), Ok(1));
        assert_eq!(typed_and_erased(&p).1, 201 - 128);
    }

    #[test]
    fn a_streaming_plugin_reads_naturally() {
        // What otoji would emit across one utterance.
        let p = run(concat!(
            "k \"the quick brown\"\n",
            "retype \"the quick brown fox\"\n",
            "retype \"The quick brown fox.\"\n",
            "commit\n"
        ));
        let (text, _) = typed_and_erased(&p);
        assert!(text.contains("The quick brown fox."), "got {text:?}");
    }

    #[test]
    fn a_log_does_not_repeat_what_a_line_carries() {
        for (line, told) in [
            (r#"k "hunter2 is not the password"#, "`k` and 28 more bytes"),
            ("k hunter2", "`k` and 7 more bytes"),
            (" commit ", "`commit`"),
            (r#"k"hunter2""#, "a line of 10 bytes"),
            ("hunter2", "a line of 7 bytes"),
            ("", "a line of 0 bytes"),
        ] {
            assert_eq!(redact(line), told);
        }
    }
}
