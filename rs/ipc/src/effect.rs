//! The lines that clx performs: which are right, and what they mean. For people,
//! `docs/clx-lang/language.md` says the same.
//!
//! clx reads its lines with this, and clx-do asks [`check`] about every line of a script before
//! it sends the first, so that a mistake is found before anything is done.
//!
//! What is refused here can be allowed later. What is allowed means the same for ever.
//!
//! A reason never repeats anything of its line. It can end up in a log, and the line can have a
//! password in it.

use std::time::Duration;

use crate::script::settings;
use crate::{duration, Place};

/// A key, by what it does or by the character that it gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Enter,
    Tab,
    Space,
    Escape,
    Backspace,
    /// Takes away the character after the cursor.
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    CapsLock,
    /// 1 to 12
    F(u8),
    /// Tapped alone, as in `k shift`.
    Modifier(Modifier),
    /// Which key gives it, and whether that takes Shift, is up to the keyboard layout. Never a
    /// capital letter.
    Char(char),
}

/// What is held while a key is tapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Modifier {
    Ctrl,
    Shift,
    /// Option on a Mac.
    Alt,
    /// Cmd on a Mac.
    Win,
}

/// Of the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// A place on the screen, as `m` and `drag` take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// `cur`
    Here,
    /// `+40 -10`, `cur +40 0`
    By(i32, i32),
    /// `400 300`, and `to -400 300` for a screen to the left of the main one or above it
    To(i32, i32),
}

impl Point {
    /// The screen point, for a pointer that is at `here`.
    pub fn resolve(self, here: (i32, i32)) -> (i32, i32) {
        match self {
            Point::Here => here,
            Point::By(dx, dy) => (here.0.saturating_add(dx), here.1.saturating_add(dy)),
            Point::To(x, y) => (x, y),
        }
    }
}

/// What a line does.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// `k enter`, `k c-c`, `k down x5`: tap `key` while `mods` are held.
    Key {
        key: Key,
        mods: Vec<Modifier>,
        times: u32,
    },
    /// `k "text"`
    Type(String),
    /// `retype "text"`: change what the last `k "text"` typed into this. Only the end that
    /// differs is typed again, so a draft becomes a correction with a few keys.
    Retype(String),
    /// `commit`: from here on `retype` has nothing to change, and only types.
    Commit,
    /// `m +40 -10`
    MouseMove { dx: i32, dy: i32 },
    /// `m 400 300`: points on macOS, pixels elsewhere, from the upper left corner of the main
    /// display.
    MouseTo { x: i32, y: i32 },
    /// `click`, `click r x2`, `dbl`: where the pointer is.
    Click { button: Button, times: u32 },
    /// `drag 10 20 -> 300 20 r`
    Drag {
        from: Point,
        to: Point,
        button: Button,
    },
    /// `md`, `md r`: press, and keep it down.
    ButtonDown(Button),
    /// `mu`: let go.
    ButtonUp(Button),
    /// `scroll down 3`: in pixels, `dy` down and `dx` to the right.
    Scroll { dx: i32, dy: i32 },
    /// `w 200ms`
    Wait(Duration),
    /// `tell "it is done"`: a note for the user.
    Tell(String),
    /// `open app "Notes" 5s`
    Open { app: String, patience: Duration },
    /// `switch to window "Tea*"`, `switch to app "Notes"`
    Switch(Place),
    /// `reveal 42.7`: scroll what `? tree all` calls so into view.
    Reveal(String),
    /// `pick 42.7`: take that entry of an open list, also one that nobody can click.
    Pick(String),
    /// `# …`, or an empty line.
    Comment,
}

/// The first words of these lines.
pub const VERBS: [&str; 17] = [
    "k", "retype", "commit", "m", "hover", "click", "dbl", "md", "mu", "drag", "scroll", "w",
    "tell", "open", "switch", "reveal", "pick",
];

/// How often `x` can say.
const MOST_TIMES: u32 = 1000;

/// Lines, or pixels, for one `scroll`.
const MOST_SCROLL: i32 = 100_000;

pub const PIXELS_PER_LINE: i32 = 16;

/// How long `open app` waits if it does not say. The next line is about its window.
const TO_START: Duration = Duration::from_secs(15);

/// The keys that give no character. `f1` to `f12` are there as well.
const NAMES: [(&str, Key); 28] = [
    ("enter", Key::Enter),
    ("return", Key::Enter),
    ("tab", Key::Tab),
    ("space", Key::Space),
    ("esc", Key::Escape),
    ("escape", Key::Escape),
    ("backspace", Key::Backspace),
    ("bs", Key::Backspace),
    ("delete", Key::Delete),
    ("del", Key::Delete),
    ("left", Key::Left),
    ("right", Key::Right),
    ("up", Key::Up),
    ("down", Key::Down),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pgup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("pgdn", Key::PageDown),
    ("insert", Key::Insert),
    ("ins", Key::Insert),
    ("capslock", Key::CapsLock),
    ("shift", Key::Modifier(Modifier::Shift)),
    ("ctrl", Key::Modifier(Modifier::Ctrl)),
    ("alt", Key::Modifier(Modifier::Alt)),
    ("win", Key::Modifier(Modifier::Win)),
    ("cmd", Key::Modifier(Modifier::Win)),
];

/// What other tools call a key.
const ELSEWHERE: [(&[&str], &str); 21] = [
    (&["control", "ctl"], "ctrl"),
    (&["option", "opt"], "alt"),
    (&["command", "super", "meta", "windows"], "cmd"),
    (&["caps", "caps_lock"], "capslock"),
    (&["spacebar"], "space"),
    (&["arrowleft", "leftarrow"], "left"),
    (&["arrowright", "rightarrow"], "right"),
    (&["arrowup", "uparrow"], "up"),
    (&["arrowdown", "downarrow"], "down"),
    (&["page_up", "prior"], "pageup"),
    (&["page_down", "next"], "pagedown"),
    (&["minus", "dash"], "-"),
    (&["plus"], "+"),
    (&["equal", "equals"], "="),
    (&["comma"], ","),
    (&["period", "dot"], "."),
    (&["slash"], "/"),
    (&["backslash"], "\\"),
    (&["semicolon"], ";"),
    (&["quote", "apostrophe"], "'"),
    (&["backquote", "backtick", "grave"], "`"),
];

const NO_SUCH_KEY: &str =
    "no key is called so. There are `enter`, `tab`, `space`, `esc`, `backspace`, `delete`, \
     `left`, `right`, `up`, `down`, `home`, `end`, `pageup`, `pagedown`, `insert`, `capslock`, \
     `shift`, `ctrl`, `alt`, `win` or `cmd`, `f1` to `f12`, and every single character. A text \
     stands in quotes: `k \"hello\"`";

const MODIFIERS: &str =
    "a combination is written like `c-s-t`: `c` is Ctrl, `s` Shift, `a` Alt or Option, `w` Win or \
     Cmd, each once and small, with a `-` behind it";

const POINTS: &str =
    "a point is `400 300`, in whole numbers, or `to -400 300` if one is below 0. A distance has \
     signs: `+10 -5`, `cur +300 0`";

const ESCAPES: &str =
    "a backslash is written `\\\\`; otherwise there are only `\\n`, `\\t`, `\\\"`, `\\'` and `\\*`";

const BUTTONS: &str = "the button of the mouse is `l`, `r` or `m`, once";

/// Whether clx takes this line, and why not. Nothing is done. Whether it can be done on this
/// computer, and now, only clx knows.
pub fn check(line: &str) -> Result<(), String> {
    let line = bare(line);
    if let Some(question) = line.strip_prefix('?') {
        return Question::read(question).map(drop);
    }
    if let Some(known) = settings(line) {
        return known.map(drop);
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    match words[..] {
        ["cfg"] => Ok(()),
        ["cfg", one] if matches!(settings(one), Some(Ok(mode)) if mode.starts_with("mode=")) => {
            Ok(())
        }
        ["cfg", ..] => {
            Err("there are `cfg mode=normal`, `cfg mode=human` and `cfg mode=god`".into())
        }
        _ => parse(line).map(drop),
    }
}

/// Without what does not count around a line. Some programs on Windows write that mark in front
/// of the first one.
fn bare(line: &str) -> &str {
    line.trim_start_matches('\u{feff}').trim()
}

/// What a line does, or why it is not right.
pub fn parse(line: &str) -> Result<Effect, String> {
    let line = bare(line);
    if line.is_empty() || line.starts_with('#') {
        return Ok(Effect::Comment);
    }
    let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim_start();
    let words: Vec<&str> = rest.split_whitespace().collect();
    Ok(match verb {
        "k" => return key_or_text(rest, &words),
        "retype" => Effect::Retype(only_text(rest)?),
        "tell" => Effect::Tell(only_text(rest)?),
        "commit" if words.is_empty() => Effect::Commit,
        "commit" => return Err("`commit` stands alone".into()),
        "m" | "hover" => match point(&words)? {
            Point::To(x, y) => Effect::MouseTo { x, y },
            Point::By(dx, dy) => Effect::MouseMove { dx, dy },
            Point::Here => return Err("the pointer is there already".into()),
        },
        "click" => click(&words)?,
        "dbl" => match words.iter().any(|word| word.starts_with('x')) {
            true => return Err("`dbl` is two clicks; for more of them write `click x3`".into()),
            false => Effect::Click {
                button: button_or_left(&words)?,
                times: 2,
            },
        },
        "md" => Effect::ButtonDown(button_or_left(&words)?),
        "mu" => Effect::ButtonUp(button_or_left(&words)?),
        "drag" => drag(rest)?,
        "scroll" => scroll(&words)?,
        "w" => {
            let time = duration(rest).ok_or("a time is one word: `w 500ms`, `w 1m30s`")?;
            Effect::Wait(time)
        }
        "open" => open(rest)?,
        "switch" => {
            let place = rest.strip_prefix("to ").and_then(Place::read);
            let why = "write `switch to window \"Title\"` or `switch to app \"Name\"`";
            Effect::Switch(place.ok_or(why)?)
        }
        "reveal" if !rest.is_empty() => Effect::Reveal(rest.to_owned()),
        "pick" if !rest.is_empty() => Effect::Pick(rest.to_owned()),
        "wf" => return Err("only clx-do can wait for that: `wait text \"Done\" 5s`".into()),
        "?" => return Err("only clx-do can ask".into()),
        // An older clx says so too, and clx-do knows by these words that it is one.
        _ => return Err("unrecognised effect".into()),
    })
}

fn key_or_text(rest: &str, words: &[&str]) -> Result<Effect, String> {
    // A quote alone is the key with it.
    let is_key = match *words {
        [first] => is_quote(first),
        [first, times] => is_quote(first) && times.strip_prefix('x').and_then(digits).is_some(),
        _ => false,
    };
    if rest.starts_with(['"', '\'']) && !is_key {
        return only_text(rest).map(Effect::Type);
    }
    let (spec, times) = match *words {
        [] => return Err("say which key, as in `k enter`, or type a text: `k \"hello\"`".into()),
        [spec] => (spec, None),
        [spec, times] => (spec, Some(times)),
        _ => return Err("one key in one line; a text stands in quotes: `k \"a b c\"`".into()),
    };
    let (key, mods) = combination(spec)?;
    let times = times.map_or(Ok(1), often)?;
    Ok(Effect::Key { key, mods, times })
}

fn is_quote(word: &str) -> bool {
    matches!(word, "\"" | "'")
}

/// `c-s-x`
fn combination(spec: &str) -> Result<(Key, Vec<Modifier>), String> {
    // The last `-` divides, unless it is the key itself, as in `-` and `c--`.
    let (held, name) = match spec.strip_suffix('-') {
        Some("") => (None, "-"),
        Some(rest) => match rest.strip_suffix('-') {
            Some(held) => (Some(held), "-"),
            None => (Some(rest), ""),
        },
        None => match spec.rsplit_once('-') {
            Some((held, name)) => (Some(held), name),
            None => (None, spec),
        },
    };
    let mut mods = Vec::new();
    for letter in held.into_iter().flat_map(|held| held.split('-')) {
        let one = match letter {
            "c" => Modifier::Ctrl,
            "s" => Modifier::Shift,
            "a" => Modifier::Alt,
            "w" => Modifier::Win,
            _ => return Err(MODIFIERS.into()),
        };
        if mods.contains(&one) {
            return Err(MODIFIERS.into());
        }
        mods.push(one);
    }
    Ok((key(name)?, mods))
}

fn key(name: &str) -> Result<Key, String> {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (None, _) => {
            return Err("behind the last `-` a key is missing; Ctrl and minus is `c--`".into())
        }
        (Some(c), None) if c.is_uppercase() => {
            let why = "a key is written small: `a`, and with Shift `s-a`; `c-a`, and `c-s-a`";
            return Err(why.into());
        }
        (Some(c), None) if !c.is_control() => return Ok(Key::Char(c)),
        _ => {}
    }
    let small = name.to_ascii_lowercase();
    if let Some((_, key)) = NAMES.iter().find(|(name, _)| *name == small) {
        return Ok(*key);
    }
    if let Some(number) = small.strip_prefix('f').filter(|n| digits(n).is_some()) {
        let number = number.parse().ok().filter(|_| !number.starts_with('0'));
        let number = number.filter(|n| (1..=12).contains(n));
        let why = "the function keys are `f1` to `f12`; not every system has more";
        return number.map(Key::F).ok_or_else(|| why.into());
    }
    if small.contains('+') {
        return Err(MODIFIERS.into());
    }
    let same = ELSEWHERE
        .iter()
        .find(|(names, _)| names.contains(&&small[..]));
    let better = same.map(|(_, name)| *name).or_else(|| near(&small));
    Err(match better {
        Some(better) => format!(
            "no key is called so; `{better}` is one. A text stands in quotes: `k \"hello\"`"
        ),
        None => NO_SUCH_KEY.into(),
    })
}

/// The name that somebody may have meant.
fn near(word: &str) -> Option<&'static str> {
    // The longest name has 9 letters.
    if word.len() > 12 {
        return None;
    }
    let all = NAMES.iter().map(|(name, _)| (distance(word, name), *name));
    let (far, name) = all.min()?;
    // One letter of a short name can be wrong, and two of a long one.
    (far * 4 <= name.len() + 1).then_some(name)
}

/// How many letters have to be put in, taken out, changed or swapped to make one of the other.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            rows[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let changed = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
                let least = changed.min(rows[i - 1][j] + 1).min(rows[i][j - 1] + 1);
                match i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    true => least.min(rows[i - 2][j - 2] + 1),
                    false => least,
                }
            };
        }
    }
    rows[a.len()][b.len()]
}

/// `x3`
fn often(word: &str) -> Result<u32, String> {
    let times = word.strip_prefix('x').and_then(digits);
    let times = times.and_then(|n| u32::try_from(n).ok());
    let times = times.filter(|n| (1..=MOST_TIMES).contains(n));
    times.ok_or_else(|| format!("how often is `x1` to `x{MOST_TIMES}`, as in `k down x5`"))
}

/// A number without a sign.
fn digits(word: &str) -> Option<i32> {
    let are_digits = !word.is_empty() && word.bytes().all(|c| c.is_ascii_digit());
    word.parse().ok().filter(|_| are_digits)
}

/// A number with one sign, or none.
fn number(word: &str) -> Option<i32> {
    let is_one = digits(word.strip_prefix(['+', '-']).unwrap_or(word)).is_some();
    word.parse().ok().filter(|_| is_one)
}

/// One text in quotes, and nothing else.
fn only_text(rest: &str) -> Result<String, String> {
    match quoted(rest)? {
        (text, "") => Ok(text),
        _ => Err("nothing can stand behind the text; a quote within it is `\\\"`".into()),
    }
}

/// The text in the quotes that `rest` begins with, and what comes behind them.
fn quoted(rest: &str) -> Result<(String, &str), String> {
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
    let quote = quote.ok_or("a text stands in quotes: `\"hello\"`")?;
    let mut text = String::new();
    let mut chars = rest.char_indices().skip(1);
    while let Some((at, c)) = chars.next() {
        text.push(match c {
            '\\' => match chars.next() {
                Some((_, 'n')) => '\n',
                Some((_, 't')) => '\t',
                Some((_, c @ ('"' | '\'' | '\\' | '*'))) => c,
                _ => return Err(ESCAPES.into()),
            },
            c if c == quote => return Ok((text, rest[at + 1..].trim_start())),
            c => c,
        });
    }
    Err("the quote at the end of the text is missing".into())
}

fn button(word: &str) -> Option<Button> {
    Some(match word {
        "l" | "left" => Button::Left,
        "r" | "right" => Button::Right,
        "m" | "middle" => Button::Middle,
        _ => return None,
    })
}

fn button_or_left(words: &[&str]) -> Result<Button, String> {
    let button = match *words {
        [] => Some(Button::Left),
        [word] => button(word),
        _ => None,
    };
    button.ok_or_else(|| BUTTONS.into())
}

/// A button and how often, each once, in any order.
fn click(words: &[&str]) -> Result<Effect, String> {
    let is_times = |word: &&&str| word.starts_with('x');
    let times: Vec<&str> = words.iter().filter(is_times).copied().collect();
    let others: Vec<&str> = words.iter().filter(|w| !is_times(w)).copied().collect();
    let times = match times[..] {
        [] => 1,
        [one] => often(one)?,
        _ => return Err("say only once how often".into()),
    };
    let button = button_or_left(&others)?;
    Ok(Effect::Click { button, times })
}

fn point(words: &[&str]) -> Result<Point, String> {
    let point = match *words {
        ["cur"] => Some(Point::Here),
        ["cur", dx, dy] => by(dx, dy),
        ["to", x, y] if !x.starts_with('+') && !y.starts_with('+') => {
            number(x).zip(number(y)).map(|(x, y)| Point::To(x, y))
        }
        [x, y] => match digits(x).zip(digits(y)) {
            Some((x, y)) => Some(Point::To(x, y)),
            None => by(x, y),
        },
        _ => None,
    };
    point.ok_or_else(|| POINTS.into())
}

/// A distance. A zero needs no sign if the other number has one.
fn by(dx: &str, dy: &str) -> Option<Point> {
    let signed = |word: &str| word.starts_with(['+', '-']);
    let good = match (signed(dx), signed(dy)) {
        (true, true) => true,
        (true, false) => dy == "0",
        (false, true) => dx == "0",
        (false, false) => false,
    };
    let (dx, dy) = number(dx).zip(number(dy)).filter(|_| good)?;
    Some(Point::By(dx, dy))
}

fn drag(rest: &str) -> Result<Effect, String> {
    let (from, to) = rest.split_once("->").ok_or(
        "write `drag 10 20 -> 300 20`, and the button behind it if it is not the left one",
    )?;
    let from: Vec<&str> = from.split_whitespace().collect();
    let mut to: Vec<&str> = to.split_whitespace().collect();
    let named = to.last().and_then(|word| button(word));
    if named.is_some() {
        to.pop();
    }
    Ok(Effect::Drag {
        from: point(&from)?,
        to: point(&to)?,
        button: named.unwrap_or(Button::Left),
    })
}

fn scroll(words: &[&str]) -> Result<Effect, String> {
    let wrong = || {
        format!(
            "write `scroll down 3` for lines or `scroll down 200px`, at most {MOST_SCROLL}. There \
             are `up`, `left` and `right` as well"
        )
    };
    let (way, far) = match *words {
        [way] => (way, "3"),
        [way, far] => (way, far),
        _ => return Err(wrong()),
    };
    let (far, unit) = match far.strip_suffix("px") {
        Some(pixels) => (pixels, 1),
        None => (far, PIXELS_PER_LINE),
    };
    let far = digits(far).filter(|far| (1..=MOST_SCROLL).contains(far));
    let far = far.ok_or_else(wrong)? * unit;
    let (dx, dy) = match way {
        "down" => (0, far),
        "up" => (0, -far),
        "right" => (far, 0),
        "left" => (-far, 0),
        _ => return Err(wrong()),
    };
    Ok(Effect::Scroll { dx, dy })
}

fn open(rest: &str) -> Result<Effect, String> {
    let wrong = || String::from("write `open app \"Name\"`, or `open app \"Name\" 5s`");
    let rest = rest.strip_prefix("app").ok_or_else(wrong)?;
    let (app, time) = quoted(rest.trim_start())?;
    let patience = match time {
        "" => TO_START,
        time => duration(time).ok_or_else(wrong)?,
    };
    match app.trim().is_empty() {
        true => Err("the program has no name".into()),
        false => Ok(Effect::Open { app, patience }),
    }
}

/// What a line with `?` asks for. It changes nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Question {
    Ping,
    Caps,
    Pos,
    /// Answered when a press of a button is a click of its own.
    Ready,
    Mode,
    /// `beyond`: also what is out of view.
    Tree {
        beyond: bool,
    },
    Hit {
        id: String,
        x: i32,
        y: i32,
    },
    Ocr(Sight),
    Capture(Sight),
    /// With what else stands there: who asks.
    Call(String),
}

/// What a picture is taken of. The numbers are x, y, width and height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    /// The front window.
    Front,
    /// Only as much as there is of the front window.
    Within(i32, i32, i32, i32),
    Part(i32, i32, i32, i32),
    Screen,
}

impl Question {
    /// `question`: what stands behind the `?`.
    pub fn read(question: &str) -> Result<Self, String> {
        let words: Vec<&str> = question.split_whitespace().collect();
        Ok(match words[..] {
            ["ping"] => Question::Ping,
            ["caps"] => Question::Caps,
            ["pos"] => Question::Pos,
            ["ready"] => Question::Ready,
            ["mode"] => Question::Mode,
            ["tree"] => Question::Tree { beyond: false },
            ["tree", "all"] => Question::Tree { beyond: true },
            ["hit", id, x, y] => {
                let point = number(x).zip(number(y));
                let (x, y) = point.ok_or("it is `? hit id x y`, in whole points")?;
                let id = id.to_owned();
                Question::Hit { id, x, y }
            }
            ["ocr", ref of @ ..] => {
                let why = "there are `? ocr`, and `? ocr x y width height` in whole points";
                Question::Ocr(Sight::read(of).ok_or(why)?)
            }
            ["capture", ref of @ ..] => {
                let why = "there are `? capture`, `? capture x y width height` in whole points, \
                           and `? capture screen`";
                Question::Capture(Sight::read(of).ok_or(why)?)
            }
            ["call", ref who @ ..] => Question::Call(who.join(" ")),
            _ => {
                let why = "there are `? caps`, `? ping`, `? pos`, `? mode`, `? tree`, `? ocr`, \
                           `? capture` and `? call`";
                return Err(why.into());
            }
        })
    }
}

impl Sight {
    fn read(words: &[&str]) -> Option<Self> {
        let (within, area) = match words {
            [] => return Some(Self::Front),
            ["screen"] => return Some(Self::Screen),
            ["window", area @ ..] => (true, area),
            area => (false, area),
        };
        let [x, y, w, h] = *area else {
            return None;
        };
        let (x, y) = number(x).zip(number(y))?;
        let size = digits(w).zip(digits(h));
        let (w, h) = size.filter(|(w, h)| *w > 0 && *h > 0)?;
        Some(match within {
            true => Self::Within(x, y, w, h),
            false => Self::Part(x, y, w, h),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(key: Key, mods: &[Modifier]) -> Result<Effect, String> {
        often_tapped(key, mods, 1)
    }

    fn often_tapped(key: Key, mods: &[Modifier], times: u32) -> Result<Effect, String> {
        let mods = mods.to_vec();
        Ok(Effect::Key { key, mods, times })
    }

    fn why(line: &str) -> String {
        let why = parse(line).expect_err(line);
        assert_eq!(check(line), Err(why.clone()), "{line}");
        why
    }

    use Modifier::{Alt, Ctrl, Shift, Win};

    #[test]
    fn a_key_has_a_name_or_is_a_character() {
        for (names, key) in [
            ("enter return Enter RETURN", Key::Enter),
            ("tab", Key::Tab),
            ("space", Key::Space),
            ("esc escape", Key::Escape),
            ("backspace bs", Key::Backspace),
            ("delete del", Key::Delete),
            ("left", Key::Left),
            ("right", Key::Right),
            ("up", Key::Up),
            ("down", Key::Down),
            ("home", Key::Home),
            ("end", Key::End),
            ("pageup pgup PageUp", Key::PageUp),
            ("pagedown pgdn", Key::PageDown),
            ("insert ins", Key::Insert),
            ("capslock CapsLock", Key::CapsLock),
            ("shift", Key::Modifier(Shift)),
            ("ctrl", Key::Modifier(Ctrl)),
            ("alt", Key::Modifier(Alt)),
            ("win cmd", Key::Modifier(Win)),
            ("f1 F1", Key::F(1)),
            ("f12", Key::F(12)),
        ] {
            for name in names.split(' ') {
                assert_eq!(parse(&format!("k {name}")), tap(key, &[]), "{name}");
                let held = format!("k c-s-{name}");
                assert_eq!(parse(&held), tap(key, &[Ctrl, Shift]), "{held}");
            }
        }
        for c in "abcxyz0189`~!@#$%^&*()-_=+[{]}\\|;:'\",<.>/?é水€ß".chars() {
            for (held, mods) in [("", &[][..]), ("c-", &[Ctrl]), ("w-a-", &[Win, Alt])] {
                let line = format!("k {held}{c}");
                assert_eq!(parse(&line), tap(Key::Char(c), mods), "{line}");
                let line = format!("{line} x3");
                assert_eq!(parse(&line), often_tapped(Key::Char(c), mods, 3), "{line}");
            }
        }
        assert_eq!(
            parse("k c-s-a-w-x"),
            tap(Key::Char('x'), &[Ctrl, Shift, Alt, Win])
        );
    }

    #[test]
    fn what_is_no_key_is_told() {
        for line in ["k -c", "k --", "k ---", "k c--c", "k c---", "k -", "k c-"] {
            // `-` alone is minus.
            assert_eq!(parse(line).is_ok(), line == "k -", "{line}");
        }
        assert!(why("k c-").contains("`c--`"));
        for line in ["k A", "k c-A", "k É", "k w-Z x2"] {
            assert!(why(line).contains("small"), "{line}");
        }
        for line in [
            "k ctrl-c",
            "k C-c",
            "k c-c-c",
            "k s-s-a",
            "k x-a",
            "k ctrl+c",
            "k Cmd+Shift+T",
            "k c+c",
        ] {
            assert_eq!(why(line), MODIFIERS, "{line}");
        }
        for line in [
            "k f0",
            "k f13",
            "k f24",
            "k f99",
            "k f01",
            "k f999999999999",
        ] {
            assert!(why(line).contains("`f1` to `f12`"), "{line}");
        }
        for (word, meant) in [
            ("entr", "enter"),
            ("Entre", "enter"),
            ("dwon", "down"),
            ("letf", "left"),
            ("bakspace", "backspace"),
            ("page-down", ""),
            ("page_down", "pagedown"),
            ("pagedwn", "pagedown"),
            ("esk", "esc"),
            ("option", "alt"),
            ("Meta", "cmd"),
            ("ArrowDown", "down"),
            ("plus", "+"),
            ("hello", ""),
            ("f", "f"),
            ("fn", ""),
            ("hi", ""),
            ("numpad0", ""),
            ("a_text_that_has_no_quotes", ""),
        ] {
            let line = format!("k {word}");
            match meant {
                "f" => assert!(parse(&line).is_ok()),
                "" => assert!(!why(&line).contains("is one"), "{}", why(&line)),
                meant => assert!(why(&line).contains(&format!("`{meant}` is one")), "{word}"),
            }
        }
        for line in [
            "k",
            "k a b",
            "k hello world",
            "k a b c",
            "k \u{7}",
            "k e\u{301}",
        ] {
            why(line);
        }
        // Every name that a reason gives is one.
        let names = NO_SUCH_KEY.split('`').skip(1).step_by(2);
        for name in names.filter(|name| !name.contains(' ')) {
            assert!(parse(&format!("k {name}")).is_ok(), "{name}");
        }
        for (_, name) in ELSEWHERE {
            assert!(parse(&format!("k {name}")).is_ok(), "{name}");
        }
    }

    #[test]
    fn a_key_many_times() {
        assert_eq!(parse("k down x5"), often_tapped(Key::Down, &[], 5));
        assert_eq!(
            parse("k  s-tab   x1000 "),
            often_tapped(Key::Tab, &[Shift], 1000)
        );
        for bad in [
            "x0",
            "x1001",
            "5",
            "x",
            "xx",
            "x-1",
            "x+5",
            "X5",
            "x5 x5",
            "x5 x",
            "x99999999999",
            "x1.5",
        ] {
            why(&format!("k down {bad}"));
            why(&format!("click {bad}"));
        }
    }

    #[test]
    fn a_text_stands_in_quotes() {
        for (source, text) in [
            (r#""hi""#, "hi"),
            (r#""""#, ""),
            (r#"" ""#, " "),
            (r#"" x3""#, " x3"),
            (r#""a\nb\tc""#, "a\nb\tc"),
            (r#""\"\'\*\\n""#, "\"'*\\n"),
            (r#""it's 5*3""#, "it's 5*3"),
            (r#"'say "tea"'"#, "say \"tea\""),
            (r#"'it\'s'"#, "it's"),
            (r#""水 \\""#, "水 \\"),
        ] {
            let text = text.to_owned();
            assert_eq!(
                parse(&format!("k {source}")),
                Ok(Effect::Type(text.clone()))
            );
            assert_eq!(
                parse(&format!("retype {source}")),
                Ok(Effect::Retype(text.clone()))
            );
            assert_eq!(parse(&format!("tell  {source} ")), Ok(Effect::Tell(text)));
        }
        for bad in [
            r#""a" + "b""#,
            r#""a" "b""#,
            r#""a"b"#,
            r#""a"b""#,
            r#""a" x2"#,
            r#""C:\dir""#,
            r#""\u0041""#,
            r#""a\"#,
            r#""a\""#,
            r#""a'"#,
            r#""a"#,
            r#"'a"#,
            r#""a" # b"#,
        ] {
            for verb in ["k", "retype", "tell"] {
                why(&format!("{verb} {bad}"));
            }
        }
        for line in ["retype", "tell", "tell tea", "retype \"", "tell '"] {
            why(line);
        }
        // A quote alone is a key.
        assert_eq!(parse("k \""), tap(Key::Char('"'), &[]));
        assert_eq!(parse("k ' x2"), often_tapped(Key::Char('\''), &[], 2));
        assert!(parse("k ' x2'").is_ok_and(|e| e == Effect::Type(" x2".into())));
    }

    #[test]
    fn points_and_distances() {
        for (words, to) in [
            ("400 300", Point::To(400, 300)),
            ("0 0", Point::To(0, 0)),
            ("to 400 300", Point::To(400, 300)),
            ("to -1970 -160", Point::To(-1970, -160)),
            ("+40 -10", Point::By(40, -10)),
            ("+300 0", Point::By(300, 0)),
            ("0 -20", Point::By(0, -20)),
            ("+0 -0", Point::By(0, 0)),
            ("cur +5 +5", Point::By(5, 5)),
            ("cur 0 +5", Point::By(0, 5)),
        ] {
            let moves = match to {
                Point::To(x, y) => Effect::MouseTo { x, y },
                Point::By(dx, dy) => Effect::MouseMove { dx, dy },
                Point::Here => unreachable!(),
            };
            assert_eq!(parse(&format!("m {words}")), Ok(moves.clone()));
            assert_eq!(parse(&format!("hover  {words}")), Ok(moves));
            for (button, name) in [
                (Button::Left, ""),
                (Button::Right, " r"),
                (Button::Middle, " middle"),
            ] {
                let (from, line) = (Point::Here, format!("drag cur -> {words}{name}"));
                assert_eq!(
                    parse(&line),
                    Ok(Effect::Drag { from, to, button }),
                    "{line}"
                );
            }
            assert!(parse(&format!("drag {words}->cur")).is_ok());
        }
        for bad in [
            "",
            "5",
            "5 5 5",
            "-1970 160",
            "400 -3",
            "+5 5",
            "cur 5 5",
            "cur 0 0",
            "cur 5",
            "to +5 5",
            "to 5",
            "to",
            "50% 50%",
            "1.5 2",
            "5,5",
            "--5 +5",
            "+-5 +5",
            "+ +5",
            "0x10 5",
            "99999999999 5",
            "win 5 5",
            "a b",
        ] {
            assert_eq!(why(&format!("m {bad}")), POINTS, "{bad}");
            assert_eq!(why(&format!("drag {bad} -> 5 5")), POINTS, "{bad}");
            assert_eq!(why(&format!("drag 5 5 -> {bad} r")), POINTS, "{bad}");
        }
        why("m cur");
        why("drag 1 2 3 4");
        why("drag 1 2 -> 3 4 r l");
        why("drag 1 2 -> 3 4 -> 5 6");
    }

    #[test]
    fn clicks_have_a_button_and_a_number() {
        let click = |button, times| Ok(Effect::Click { button, times });
        use Button::{Left, Middle, Right};
        for (line, effect) in [
            ("click", click(Left, 1)),
            ("click r", click(Right, 1)),
            ("click x3", click(Left, 3)),
            ("click r x3", click(Right, 3)),
            ("click x1000 middle", click(Middle, 1000)),
            ("dbl", click(Left, 2)),
            ("dbl right", click(Right, 2)),
            ("md", Ok(Effect::ButtonDown(Left))),
            ("md m", Ok(Effect::ButtonDown(Middle))),
            ("mu r", Ok(Effect::ButtonUp(Right))),
        ] {
            assert_eq!(parse(line), effect, "{line}");
        }
        for line in [
            "click r l",
            "click r r",
            "click x2 x2",
            "click \"OK\"",
            "click 5 5",
            "click R",
            "dbl x2",
            "dbl r l",
            "md r l",
            "md x1",
            "mu s-l",
        ] {
            why(line);
        }
    }

    #[test]
    fn scrolling_has_a_direction() {
        let scroll = |dx, dy| Ok(Effect::Scroll { dx, dy });
        assert_eq!(parse("scroll down"), scroll(0, 48));
        assert_eq!(parse("scroll up 1"), scroll(0, -16));
        assert_eq!(parse("scroll right 100000"), scroll(1_600_000, 0));
        assert_eq!(parse("scroll left 45px"), scroll(-45, 0));
        for bad in [
            "",
            "sideways",
            "down 0",
            "down -3",
            "down +3",
            "down 0px",
            "down 5pxpx",
            "down px",
            "down 100001",
            "down 3 3",
            "3 down",
            "down 3 px",
            "down 1.5",
            "to button \"OK\"",
        ] {
            why(&format!("scroll {bad}"));
        }
    }

    #[test]
    fn pauses_and_programs() {
        let wait = |ms| Ok(Effect::Wait(Duration::from_millis(ms)));
        assert_eq!(parse("w 200ms"), wait(200));
        assert_eq!(parse("w 1m30s"), wait(90_000));
        // The last is too long to count.
        for bad in ["", "5", "-1s", "1m 30s", "99999999999999999999y"] {
            why(&format!("w {bad}"));
        }
        let open = |app: &str, seconds| {
            let patience = Duration::from_secs(seconds);
            let app = app.into();
            Ok(Effect::Open { app, patience })
        };
        assert_eq!(parse(r#"open app "Notes""#), open("Notes", 15));
        assert_eq!(parse(r#"open app "Say \"hi\"" 5s"#), open("Say \"hi\"", 5));
        for bad in [
            "",
            "app",
            "app Notes",
            "\"Notes\"",
            "app \"\"",
            "app \"Notes\" 5",
            "app \"Notes\" 5s 5s",
            "app \"a\" \"b\"",
        ] {
            why(&format!("open {bad}"));
        }
        assert!(matches!(
            parse(r#"switch to window "Tea*""#),
            Ok(Effect::Switch(_))
        ));
        why("switch to button \"Tea\"");
        assert_eq!(parse("reveal 42.7"), Ok(Effect::Reveal("42.7".into())));
        assert_eq!(parse("pick 42.7"), Ok(Effect::Pick("42.7".into())));
        why("reveal");
        why("pick");
    }

    #[test]
    fn what_does_nothing_is_right() {
        for line in [
            "",
            "   ",
            "# a note",
            "#k a",
            "\u{feff}",
            "\u{feff}# a note",
        ] {
            assert_eq!(parse(line), Ok(Effect::Comment), "{line:?}");
            assert_eq!(check(line), Ok(()), "{line:?}");
        }
        assert_eq!(parse("\u{feff}k \"hi\""), Ok(Effect::Type("hi".into())));
        assert_eq!(parse("commit"), Ok(Effect::Commit));
        why("commit now");
    }

    #[test]
    fn questions_and_settings_are_checked_too() {
        for line in [
            "? ping",
            "?ping",
            " ? caps ",
            "? pos",
            "? mode",
            "? tree",
            "? tree all",
            "? ready",
            "? hit 42.7 100 -5",
            "? ocr",
            "? ocr -5 0 10 10",
            "? ocr window 1 2 3 4",
            "? capture screen",
            "? call",
            "? call 1767000000 Claude Code",
            "cfg",
            "cfg mode=human",
            "cfg speed=god",
            "mode=human",
            "mode=normal kbd=laptop mousemode=trackpad",
        ] {
            assert_eq!(check(line), Ok(()), "{line}");
        }
        for line in [
            "?",
            "? poz",
            "? tree x",
            "? tree all x",
            "? hit 42.7 a b",
            "? hit 1 2",
            "? ocr 1 2 3",
            "? ocr 1 2 0 4",
            "? ocr 1 2 +3 4",
            "? ocr a b c d",
            "? capture all",
            "? capture screen 1",
            "? capture window",
            "cfg mode=quick",
            "cfg human",
            "cfg kbd=laptop",
            "cfg mode=human mode=god",
            "mode=quick",
            "kbd=piano",
            "mode=human x",
        ] {
            assert!(check(line).is_err(), "{line}");
        }
        assert_eq!(
            Question::read(" ocr window -1 2 3 4"),
            Ok(Question::Ocr(Sight::Within(-1, 2, 3, 4)))
        );
        let who = Question::Call("17 my agent".into());
        assert_eq!(Question::read("call  17  my agent"), Ok(who));
        // Only for who can answer.
        assert!(parse("? tree").is_err());
    }

    #[test]
    fn a_reason_does_not_repeat_the_line() {
        for line in [
            "hunter2",
            "k hunter2",
            "k c-hunter2",
            "k hunter2-c",
            "k hunter2+c",
            "k \"hunter2",
            "k \"a\" hunter2",
            "k \"\\hunter2\"",
            "k a hunter2",
            "k\"hunter2\"",
            "retype hunter2",
            "tell hunter2",
            "m hunter2 5",
            "click hunter2",
            "drag hunter2",
            "scroll hunter2",
            "w hunter2",
            "open hunter2",
            "switch to hunter2",
            "commit hunter2",
        ] {
            assert!(!why(line).contains("unter2"), "{line}");
        }
        for word in [
            "frobnicate",
            "fill inputbox \"Name\" with \"hunter2\"",
            "K a",
        ] {
            assert_eq!(why(word), "unrecognised effect", "{word}");
        }
    }
}
