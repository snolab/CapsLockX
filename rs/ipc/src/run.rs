//! Performs steps on a connection to clx.

use crate::json::Json;
use crate::script::{
    is_input, quoted, Condition, Fact, Pattern, State, Step, Target, What, Which, INPUTBOX,
};
use crate::Conn;
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Write};
use std::thread;
use std::time::{Duration, Instant};

/// Between two looks of a `wait`, and a quarter of the time that the last one took,
/// so that waiting does not keep the other app busy.
const PAUSE: Duration = Duration::from_millis(50);
/// Something seen longer ago than this may have moved.
const STALE: Duration = Duration::from_millis(300);
/// Until the window has come to rest after a click of `click all`.
const SETTLE: Duration = Duration::from_secs(3);
/// So long after an action, a place counts only if two looks agree on it.
const RESTLESS: Duration = Duration::from_millis(500);
/// `MAX_TEXT` of clx.
const REPORTED: usize = 200;
const OLD: &str = "the clx that runs does not tell states such as on, ascending or focused; \
                   update CapsLockX";
/// How many elements an error names.
const NAMED: usize = 6;

/// Why a script ended early.
pub enum Stop {
    /// Already reported.
    Failed,
    /// The same, and it was the time or the number of tries that ran out.
    RanOut,
    Lost(io::Error),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        Stop::Lost(e)
    }
}

/// The connection, one line at a time.
pub struct Link<S: Conn> {
    to: S,
    from: BufReader<S>,
    pub answered: usize,
}

impl<S: Conn> Link<S> {
    pub fn new(stream: S) -> io::Result<Self> {
        Ok(Self {
            to: stream.duplicate()?,
            from: BufReader::new(stream),
            answered: 0,
        })
    }

    fn ask(&mut self, line: &[u8]) -> io::Result<Result<Option<String>, String>> {
        // In one piece: the server would otherwise wait for the rest.
        self.to.write_all(&[line, b"\n"].concat())?;
        let mut answer = Vec::new();
        self.from.read_until(b'\n', &mut answer)?;
        if answer.pop() != Some(b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.answered += 1;
        let answer = String::from_utf8_lossy(&answer);
        Ok(match answer.strip_prefix("ok ") {
            Some(data) => Ok(Some(data.to_owned())),
            None if answer == "ok" => Ok(None),
            None => Err(answer.strip_prefix("err ").unwrap_or(&answer).to_owned()),
        })
    }

    /// Says goodbye and waits until clx has let go of everything.
    pub fn finish(mut self) {
        if self.to.finish_writing().is_ok() {
            let _ = io::copy(&mut self.from, &mut io::sink());
        }
    }
}

pub struct Run<'a, S: Conn> {
    pub link: Link<S>,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub prog: &'a str,
    /// From the first line that looks at the window on, a failure ends the
    /// script: what follows was written for what should have been there.
    strict: bool,
    /// When the last line did something.
    acted: Option<Instant>,
    pub all_ok: bool,
}

/// What is done to an element.
enum Act<'a> {
    Click(&'a str),
    Type(&'a str),
}

impl Act<'_> {
    fn fits(&self, element: &Element) -> Result<(), &'static str> {
        match self {
            Act::Click(_) if element.disabled => Err("is disabled, so not clicked"),
            Act::Type(_) if element.disabled => Err("is disabled, so nothing was typed"),
            Act::Type(text) if text.contains('\n') && element.role != "TextArea" => {
                Err("may have only one line, where a new line sends the form, so nothing was typed")
            }
            Act::Type(_) if element.secret => Err("is a password field, so nothing was typed"),
            _ => Ok(()),
        }
    }
}

/// Pieces of a dozen characters or a little more. Cut only between two plain ones,
/// so that nothing that belongs together is taken apart.
fn parts(text: &str) -> Vec<&str> {
    let plain = |c: char| matches!(c, ' '..='~' | '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{4e00}'..='\u{9fff}');
    let (mut parts, mut start, mut length, mut last) = (vec![], 0, 0, None);
    for (at, c) in text.char_indices() {
        if length >= 12 && plain(c) && last.is_some_and(plain) {
            parts.push(&text[start..at]);
            (start, length) = (at, 0);
        }
        length += 1;
        last = Some(c);
    }
    parts.push(&text[start..]);
    parts
}

/// `text` as `k` takes it.
fn for_clx(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '"' | '\\' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// clx reports at most the first [`REPORTED`] characters.
fn holds_text(value: Option<&str>, text: &str) -> bool {
    let start = |t: &str| t.chars().take(REPORTED).collect::<String>();
    start(value.unwrap_or_default()) == start(text)
}

/// How a condition turned out.
enum Verdict {
    Yes,
    /// And what there is instead.
    No(String),
    /// Cannot be told now, but maybe later.
    Unclear(String),
    /// Will not get better.
    Broken(String),
}

impl<'a, S: Conn> Run<'a, S> {
    pub fn new(
        link: Link<S>,
        out: &'a mut dyn Write,
        err: &'a mut dyn Write,
        prog: &'a str,
    ) -> Self {
        Self {
            link,
            out,
            err,
            prog,
            strict: false,
            acted: None,
            all_ok: true,
        }
    }

    pub fn steps(&mut self, steps: &[Step]) -> Result<(), Stop> {
        steps.iter().try_for_each(|step| self.step(step))
    }

    pub fn step(&mut self, step: &Step) -> Result<(), Stop> {
        self.strict |= !matches!(step.what, What::Send(_) | What::Print(_) | What::Mode(_));
        match &step.what {
            What::Send(line) => match self.link.ask(line)? {
                Ok(None) if line.starts_with(b"w ") => {}
                Ok(None) => self.acted = Some(Instant::now()),
                Ok(Some(data)) => writeln!(self.out, "{data}")?,
                Err(why) => {
                    self.report(step.line, &why)?;
                    if self.strict {
                        return Err(Stop::Failed);
                    }
                }
            },
            What::Print(text) => writeln!(self.out, "{text}")?,
            What::Fail(text) => return self.fail(step, text),
            What::Mode(mode) => {
                if let Err(why) = self.set_mode(mode)? {
                    return self.fail(step, &why);
                }
            }
            What::Find(target) => match self.look()?.and_then(|view| view.find(target)) {
                Ok(list) => write!(self.out, "{list}")?,
                Err(trouble) => return self.fail(step, &trouble.why()),
            },
            What::Click {
                which,
                target,
                how,
                patience,
                if_exists,
            } => {
                let act = Act::Click(how);
                return match self.find_for(step, *which, target, &act, *patience, *if_exists)? {
                    Some(elements) => self.act(step, target, &act, &elements),
                    None => Ok(()),
                };
            }
            What::Type {
                which,
                target,
                text,
                patience,
                if_exists,
            } => {
                let act = Act::Type(text);
                return match self.find_for(step, *which, target, &act, *patience, *if_exists)? {
                    Some(elements) => self.act(step, target, &act, &elements),
                    None => Ok(()),
                };
            }
            What::Wait(condition, patience) => return self.wait(step, condition, *patience),
            What::Assert(condition) => {
                if let Err(why) = self.holds(condition)? {
                    return self.fail(step, &format!("{condition} is not true: {why}"));
                }
            }
            What::If {
                condition,
                then,
                otherwise,
            } => {
                let holds = self.known(step, condition)?.is_ok();
                return self.steps(if holds { then } else { otherwise });
            }
            What::Repeat { times, until, body } => {
                for _ in 0..*times {
                    if let Some(until) = until {
                        if self.known(step, until)?.is_ok() {
                            return Ok(());
                        }
                    }
                    self.steps(body)?;
                }
                if let Some(until) = until {
                    if let Err(why) = self.known(step, until)? {
                        let why = format!("{until} is still not true after {times} times: {why}");
                        self.report(step.line, &why)?;
                        return Err(Stop::RanOut);
                    }
                }
            }
        }
        Ok(())
    }

    fn report(&mut self, line: usize, why: &str) -> io::Result<()> {
        self.all_ok = false;
        writeln!(self.err, "{}: line {line}: {why}", self.prog)
    }

    fn fail<T>(&mut self, step: &Step, why: &str) -> Result<T, Stop> {
        self.report(step.line, why)?;
        Err(Stop::Failed)
    }

    /// The front window as it is now.
    fn look(&mut self) -> Result<Result<View, Trouble>, Stop> {
        let answer = self.link.ask(b"? tree")?;
        Ok(match answer {
            Ok(tree) => View::read(&tree.unwrap_or_default())
                .ok_or(Trouble::Broken("clx answered something odd".into())),
            // A window that is just opening, or an app that is just coming.
            Err(why) if why.contains("in front") || why.contains("has no window") => {
                Err(Trouble::Unclear(why))
            }
            Err(why) => Err(Trouble::Broken(why)),
        })
    }

    fn judge(&mut self, condition: &Condition) -> Result<Verdict, Stop> {
        Ok(match self.look()? {
            Ok(view) => view.judge(condition),
            Err(trouble) => trouble.into(),
        })
    }

    /// Whether it holds, and why not. Fails the step if that cannot be told.
    fn known(&mut self, step: &Step, condition: &Condition) -> Result<Result<(), String>, Stop> {
        match self.judge(condition)? {
            Verdict::Yes => Ok(Ok(())),
            Verdict::No(why) => Ok(Err(why)),
            Verdict::Unclear(why) | Verdict::Broken(why) => {
                self.fail(step, &format!("cannot tell whether {condition}: {why}"))
            }
        }
    }

    fn holds(&mut self, condition: &Condition) -> Result<Result<(), String>, Stop> {
        Ok(match self.judge(condition)? {
            Verdict::Yes => Ok(()),
            Verdict::No(why) | Verdict::Unclear(why) | Verdict::Broken(why) => Err(why),
        })
    }

    fn wait(&mut self, step: &Step, condition: &Condition, patience: Duration) -> Result<(), Stop> {
        let start = Instant::now();
        loop {
            let looked = Instant::now();
            let why = match self.judge(condition)? {
                Verdict::Yes => return Ok(()),
                Verdict::No(why) | Verdict::Unclear(why) => why,
                Verdict::Broken(why) => return self.fail(step, &why),
            };
            let Some(left) = patience
                .checked_sub(start.elapsed())
                .filter(|l| !l.is_zero())
            else {
                let why = format!("waited {patience:?} in vain for {condition}: {why}");
                self.report(step.line, &why)?;
                return Err(Stop::RanOut);
            };
            thread::sleep((PAUSE + looked.elapsed() / 4).min(left));
        }
    }

    /// What `act` can be done to, all of it, as soon as that is so. `None` if
    /// there is nothing and `if exists` allows that.
    fn find_for(
        &mut self,
        step: &Step,
        which: Which,
        target: &Target,
        act: &Act,
        patience: Duration,
        if_exists: bool,
    ) -> Result<Option<Vec<Element>>, Stop> {
        let start = Instant::now();
        let mut before = None;
        loop {
            let looked = Instant::now();
            // Before the look: a slow one must not outlast the question.
            let restless = self.settling();
            let found = self.look()?.and_then(|view| match act {
                Act::Type(_) if !view.states => Err(Trouble::Broken(OLD.into())),
                _ => view.pick(which, target),
            });
            let mut absent = false;
            let why = match found {
                Ok(elements) => match elements
                    .iter()
                    .find_map(|e| act.fits(e).err().map(|w| (e, w)))
                {
                    Some((element, why)) => format!("{element} {why}"),
                    // Right after the last action things can still be on the move,
                    // and an app can be late to say so.
                    None if restless && before.as_ref() != Some(&elements) => {
                        before = Some(elements);
                        thread::sleep(PAUSE);
                        continue;
                    }
                    None => return Ok(Some(elements)),
                },
                Err(Trouble::Broken(why)) => return self.fail(step, &why),
                Err(trouble) => {
                    absent = matches!(trouble, Trouble::Missing(_));
                    trouble.why()
                }
            };
            before = None;
            let left = patience.saturating_sub(start.elapsed());
            if left.is_zero() {
                if absent && if_exists {
                    return Ok(None);
                }
                if patience.is_zero() {
                    return self.fail(step, &why);
                }
                self.report(step.line, &format!("waited {patience:?} in vain: {why}"))?;
                return Err(Stop::RanOut);
            }
            thread::sleep((PAUSE + looked.elapsed() / 4).min(left));
        }
    }

    /// `mode=human`, until the end of this connection.
    pub fn set_mode(&mut self, mode: &str) -> io::Result<Result<(), String>> {
        let answer = self.link.ask(mode.as_bytes())?;
        Ok(answer.map(drop).map_err(|why| {
            format!(
                "the clx that runs cannot keep a mode to one script, so nothing was done; update \
                 CapsLockX. (`cfg {mode}` would change it for everybody.) clx says: {why}"
            )
        }))
    }

    /// An older clx does not know the question, and types at once in every mode.
    fn is_human(&mut self) -> io::Result<bool> {
        let mode = self.link.ask(b"? mode")?;
        Ok(mode.is_ok_and(|mode| mode.is_some_and(|mode| mode.starts_with("human"))))
    }

    fn settling(&self) -> bool {
        self.acted.is_some_and(|at| at.elapsed() < RESTLESS)
    }

    /// To each of `elements` once. The first act may remove its element or move the
    /// others, so every next one is looked for again.
    fn act(
        &mut self,
        step: &Step,
        target: &Target,
        act: &Act,
        elements: &[Element],
    ) -> Result<(), Stop> {
        if elements.len() > 1 && elements.iter().any(|e| e.id.is_none()) {
            let why = "the clx that runs does not tell which element is which after a click, so \
                       `all` could hit one twice or a wrong one; update CapsLockX, or name \
                       them with `#1`, `#2`, …";
            return self.fail(step, why);
        }
        self.act_on(step, target, act, &elements[0])?;
        for (done, element) in elements.iter().enumerate().skip(1) {
            let now = self.settled(target)?;
            let next = now
                .as_ref()
                .map_err(|why| why.clone())
                .and_then(|now| {
                    now.iter()
                        .find(|now| now.id == element.id && now.same_name(element))
                        .ok_or(format!("{element} is gone or out of sight"))
                })
                .and_then(|next| match act.fits(next) {
                    Ok(()) => Ok(next),
                    Err(why) => Err(format!("{next} {why}")),
                });
            match next {
                Ok(next) => self.act_on(step, target, act, next)?,
                Err(why) => {
                    let why = format!("did {done} of {}, then stopped: {why}", elements.len());
                    return self.fail(step, &why);
                }
            }
        }
        Ok(())
    }

    fn act_on(
        &mut self,
        step: &Step,
        target: &Target,
        act: &Act,
        element: &Element,
    ) -> Result<(), Stop> {
        match act {
            Act::Click(how) => self.click(step, target, how, element),
            Act::Type(text) => self.type_into(step, target, text, element),
        }
    }

    fn click(
        &mut self,
        step: &Step,
        target: &Target,
        how: &str,
        element: &Element,
    ) -> Result<(), Stop> {
        let seen = Instant::now();
        let (x, y) = element.centre();
        self.send(step, &format!("m {x} {y}"))?;
        // A hand needs its time. The target must still be there then.
        if seen.elapsed() > STALE {
            let still = match self.look()? {
                Ok(view) => view.same(target, element).is_some_and(|now| !now.disabled),
                Err(trouble) => return self.fail(step, &trouble.why()),
            };
            if !still {
                let why = format!("{element} changed meanwhile, so not clicked");
                return self.fail(step, &why);
            }
        }
        // The button goes down wherever the pointer is.
        if let Ok(Some(at)) = self.link.ask(b"? pos")? {
            let near =
                |(at, want): (&str, i64)| at.parse().is_ok_and(|at: i64| (at - want).abs() < 3);
            if !at.split(' ').zip([x, y]).all(near) {
                let why = format!(
                    "the pointer is at {at}, not on {element} at {x} {y}, so not clicked. Either \
                     somebody moved it, or that is outside the screen"
                );
                return self.fail(step, &why);
            }
        }
        self.send(step, format!("click {how}").trim_end())
    }

    /// Replaces what is in a field. Types only while that field has the focus.
    fn type_into(
        &mut self,
        step: &Step,
        target: &Target,
        text: &str,
        element: &Element,
    ) -> Result<(), Stop> {
        self.click(step, target, "", element)?;
        if self.follow(target, element, |now| now.focused)?.is_err() {
            let why = format!("{element} did not get the focus, so nothing was typed");
            return self.fail(step, &why);
        }
        self.send(step, "k w-a")?;
        match text {
            "" => self.send(step, "k backspace")?,
            // A hand takes so long that the focus can go elsewhere meanwhile.
            text if self.is_human()? => {
                let mut done = 0;
                for part in parts(text) {
                    let there = self
                        .look()?
                        .ok()
                        .and_then(|view| view.again(target, element));
                    if !there.is_some_and(|now| now.focused) {
                        let all = text.chars().count();
                        let why = format!(
                            "{} lost the focus after {done} of {all} characters, so the rest \
                             was not typed",
                            element.call()
                        );
                        return self.fail(step, &why);
                    }
                    self.send(step, &format!("k {}", for_clx(part)))?;
                    done += part.chars().count();
                }
            }
            text => self.send(step, &format!("k {}", for_clx(text)))?,
        }
        let is_in = |now: &Element| now.focused && holds_text(now.value.as_deref(), text);
        if let Err(now) = self.follow(target, element, is_in)? {
            let now = now.map_or("cannot be found any more".into(), |now| {
                format!("holds {}", quoted(now.value.as_deref().unwrap_or_default()))
            });
            return self.fail(step, &format!("typed, but {} {now}", element.call()));
        }
        Ok(())
    }

    /// Looks at one element until it is as it should be. `Err` with the last
    /// look if it does not become so.
    fn follow(
        &mut self,
        target: &Target,
        element: &Element,
        good: impl Fn(&Element) -> bool,
    ) -> Result<Result<(), Option<Element>>, Stop> {
        let start = Instant::now();
        loop {
            let now = self
                .look()?
                .ok()
                .and_then(|view| view.same(target, element));
            if now.as_ref().is_some_and(&good) {
                return Ok(Ok(()));
            }
            if start.elapsed() > SETTLE {
                return Ok(Err(now));
            }
            thread::sleep(PAUSE);
        }
    }

    /// What matches once two looks in a row see the same.
    fn settled(&mut self, target: &Target) -> Result<Result<Vec<Element>, String>, Stop> {
        let start = Instant::now();
        let mut before = None;
        loop {
            thread::sleep(PAUSE * 2);
            let now = match self.look()? {
                Ok(view) if view.truncated => Err(format!("the window changed{}", view.partly())),
                Ok(view) => Ok(view.all(target)),
                Err(trouble) => Err(trouble.why()),
            };
            if before.as_ref() == Some(&now) && now.is_ok() || start.elapsed() > SETTLE {
                return Ok(now);
            }
            before = Some(now);
        }
    }

    fn send(&mut self, step: &Step, line: &str) -> Result<(), Stop> {
        let answer = self.link.ask(line.as_bytes())?;
        self.acted = Some(Instant::now());
        match answer {
            Ok(_) => Ok(()),
            Err(why) => self.fail(step, &why),
        }
    }
}

// ── What is in the window ────────────────────────────────────────────────────

#[derive(Debug)]
pub enum Trouble {
    /// The whole window was read, and it is not there.
    Missing(String),
    /// More than one, or no window right now, or not all of it was read.
    Unclear(String),
    Broken(String),
}

impl Trouble {
    fn why(self) -> String {
        match self {
            Trouble::Missing(why) | Trouble::Unclear(why) | Trouble::Broken(why) => why,
        }
    }
}

impl From<Trouble> for Verdict {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Missing(why) | Trouble::Unclear(why) => Verdict::Unclear(why),
            Trouble::Broken(why) => Verdict::Broken(why),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    role: String,
    name: String,
    /// x, y, width, height
    frame: [i64; 4],
    value: Option<String>,
    sort: Option<String>,
    disabled: bool,
    focused: bool,
    secret: bool,
    /// The same in every look, for the same thing.
    id: Option<String>,
    /// Among those with the same role and name, from 1. 0 if it is alone.
    nth: usize,
}

/// As a script can name it, and what it is like.
impl std::fmt::Display for Element {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.call())?;
        if let Some(sort) = &self.sort {
            write!(f, " {sort}")?;
        }
        if let Some(value) = &self.value {
            match self.switch() {
                Some(true) => write!(f, " on")?,
                Some(false) => write!(f, " off")?,
                None => write!(f, " value {}", quoted(value))?,
            }
        }
        if self.disabled {
            write!(f, " disabled")?;
        }
        if self.focused {
            write!(f, " focused")?;
        }
        Ok(())
    }
}

impl Element {
    fn read(item: &Json) -> Option<Self> {
        let text = |key| item.get(key).and_then(Json::text).map(str::to_owned);
        let whole = |key| item.get(key).and_then(Json::number).map(|n| n as i64);
        let is = |key| item.get(key) == Some(&Json::Bool(true));
        Some(Self {
            role: match text("role")?.as_str() {
                "StaticText" => "Text".into(),
                role => role.into(),
            },
            // `text` of a field can be what is in it.
            name: text("label").or(text("text"))?,
            frame: [whole("x")?, whole("y")?, whole("w")?, whole("h")?],
            value: text("value"),
            sort: text("sort"),
            disabled: item.get("enabled") == Some(&Json::Bool(false)),
            focused: is("focused"),
            secret: is("secret"),
            id: text("id"),
            nth: 0,
        })
    }

    /// How a script can name it.
    fn call(&self) -> String {
        let mut name = format!("{} {}", self.role, quoted(&self.name));
        if self.nth > 0 {
            let _ = write!(name, " #{}", self.nth);
        }
        name
    }

    fn centre(&self) -> (i64, i64) {
        let [x, y, w, h] = self.frame;
        (x + w / 2, y + h / 2)
    }

    /// `other` lies within it, or in the same place.
    fn holds(&self, other: &Self) -> bool {
        let ([x, y, w, h], [ox, oy, ow, oh]) = (self.frame, other.frame);
        x <= ox && y <= oy && x + w >= ox + ow && y + h >= oy + oh
    }

    fn same_name(&self, other: &Self) -> bool {
        self.role == other.role && self.name == other.name
    }

    fn switch(&self) -> Option<bool> {
        let can = ["CheckBox", "RadioButton", "Switch", "MenuItem"].contains(&self.role.as_str());
        match self.value.as_deref() {
            Some("1") if can => Some(true),
            Some("0") if can => Some(false),
            _ => None,
        }
    }

    /// `Err` if it has nothing of that kind.
    fn is(&self, state: &State) -> Result<bool, String> {
        let sort = self.sort.as_deref();
        let on = || {
            self.switch()
                .ok_or(format!("{self} is nothing that can be on or off"))
        };
        Ok(match state {
            State::On => on()?,
            State::Off => !on()?,
            State::Ascending => sort == Some("ascending"),
            State::Descending => sort == Some("descending"),
            State::Enabled => !self.disabled,
            State::Disabled => self.disabled,
            State::Focused => self.focused,
            State::Value(pattern) => match &self.value {
                Some(value) => pattern.matches(value),
                // Without a title, its value is what it is called by.
                None => pattern.matches(&self.name),
            },
        })
    }
}

#[derive(Debug)]
pub struct View {
    app: String,
    window: String,
    /// Not all of it was read.
    truncated: bool,
    /// clx is new enough to tell what is on, sorted, disabled.
    states: bool,
    elements: Vec<Element>,
}

impl View {
    pub fn read(tree: &str) -> Option<Self> {
        let tree = Json::parse(tree)?;
        let yes = |key| tree.get(key) == Some(&Json::Bool(true));
        let Json::List(items) = tree.get("items")? else {
            return None;
        };
        let mut elements: Vec<Element> = items.iter().filter_map(Element::read).collect();
        merge(&mut elements, Element::same_name);
        in_reading_order(&mut elements);
        for i in 0..elements.len() {
            let same = |e: &&Element| e.same_name(&elements[i]);
            let mut same: Vec<_> = elements.iter().filter(same).cloned().collect();
            if same.len() > 1 && elements[i].nth == 0 {
                in_reading_order(&mut same);
                for (n, one) in same.iter().enumerate() {
                    let known = elements
                        .iter_mut()
                        .find(|e| e.same_name(one) && e.frame == one.frame);
                    known.expect("it came from there").nth = n + 1;
                }
            }
        }
        Some(Self {
            app: tree.get("app")?.text()?.to_owned(),
            window: tree.get("window")?.text()?.to_owned(),
            truncated: yes("truncated"),
            states: yes("states"),
            elements,
        })
    }

    fn place(&self) -> String {
        format!("app {}, window {}", quoted(&self.app), quoted(&self.window))
    }

    /// All that match, without a look at `#n`, from top to bottom.
    fn all(&self, target: &Target) -> Vec<Element> {
        let role = |e: &Element| match &target.role {
            Some(role) if role.eq_ignore_ascii_case("StaticText") => e.role == "Text",
            Some(role) if role.eq_ignore_ascii_case(INPUTBOX) => is_input(&e.role),
            Some(role) => role.eq_ignore_ascii_case(&e.role),
            None => true,
        };
        let name = |e: &Element| target.name.as_ref().is_none_or(|n| n.matches(&e.name));
        let matching = self.elements.iter().filter(|e| role(e) && name(e));
        let mut matching = matching.cloned().collect();
        // A button and the text on it are one thing to click.
        merge(&mut matching, |a, b| a.name == b.name && !a.name.is_empty());
        in_reading_order(&mut matching);
        matching
    }

    /// `element` as it is now, if it is still in its place.
    fn same(&self, target: &Target, element: &Element) -> Option<Element> {
        let mut now = self.all(target).into_iter();
        now.find(|now| now.same_name(element) && now.centre() == element.centre())
    }

    /// `element` as it is now, wherever it is now.
    fn again(&self, target: &Target, element: &Element) -> Option<Element> {
        let by_id = |now: &Element| now.id.is_some() && now.id == element.id;
        let mut now = self.all(target).into_iter();
        now.find(by_id).or_else(|| self.same(target, element))
    }

    fn partly(&self) -> &'static str {
        match self.truncated {
            true => "; only a part of the window was read (too much in it, or the app was busy)",
            false => "",
        }
    }

    fn missing(&self, target: &Target) -> Trouble {
        let mut why = format!("no {target} in the front window ({})", self.place());
        let gist = target.name.as_ref().map(Pattern::gist).unwrap_or_default();
        let gist = gist.trim().to_lowercase();
        let similar: Vec<_> = self
            .elements
            .iter()
            .filter(|e| match gist.is_empty() {
                true => false,
                false => e.name.to_lowercase().contains(&gist),
            })
            .cloned()
            .collect();
        if similar.is_empty() {
            why += "; `clx-do find` lists what is there";
        } else {
            let _ = write!(why, "; similar: {}", listed(&similar));
        }
        match self.truncated {
            true => Trouble::Unclear(why + self.partly()),
            false => Trouble::Missing(why),
        }
    }

    /// The one that is meant.
    pub fn only(&self, target: &Target) -> Result<Element, Trouble> {
        let found = self.all(target);
        if let Some(nth) = target.nth {
            return match found.get(nth - 1) {
                // Those before it may be among what was not read.
                Some(_) if self.truncated && nth > 1 => Err(Trouble::Unclear(format!(
                    "cannot tell which one is #{nth}{}",
                    self.partly()
                ))),
                Some(element) => Ok(element.clone()),
                None => Err(self.missing(target)),
            };
        }
        match &found[..] {
            [] => Err(self.missing(target)),
            [_] if self.truncated => Err(Trouble::Unclear(format!(
                "found {target}, but there may be more{}. Add `#1` for the first that was read",
                self.partly()
            ))),
            [element] => Ok(element.clone()),
            _ => Err(Trouble::Unclear(format!(
                "{} elements match {target}: {}. Name one of them exactly, add `#1`, `#2`, …, \
                 or click `first`, `last` or `all`",
                found.len(),
                listed(&found)
            ))),
        }
    }

    /// What to click.
    fn pick(&self, which: Which, target: &Target) -> Result<Vec<Element>, Trouble> {
        if which == Which::Uniq {
            return self.only(target).map(|element| vec![element]);
        }
        let mut found = self.all(target);
        if found.is_empty() {
            return Err(self.missing(target));
        }
        if self.truncated {
            let why = format!("cannot tell all that match {target}{}", self.partly());
            return Err(Trouble::Unclear(why));
        }
        match which {
            Which::First => found.truncate(1),
            Which::Last => drop(found.drain(..found.len() - 1)),
            Which::Uniq | Which::All => {}
        }
        Ok(found)
    }

    /// One line for each, or everything if `target` names nothing.
    pub fn find(&self, target: &Target) -> Result<String, Trouble> {
        let mut found = match target == &Target::default() {
            true => self.elements.clone(),
            false => self.all(target),
        };
        let mut out = String::new();
        if target == &Target::default() {
            let _ = writeln!(out, "app {}", quoted(&self.app));
            let _ = writeln!(out, "window {}", quoted(&self.window));
        } else if let Some(nth) = target.nth {
            found = found.into_iter().skip(nth - 1).take(1).collect();
        }
        if found.is_empty() && out.is_empty() {
            return Err(self.missing(target));
        }
        for element in found {
            let (x, y) = element.centre();
            let _ = writeln!(out, "{element}  at {x} {y}");
        }
        if self.truncated {
            let _ = writeln!(out, "# {}", self.partly().trim_start_matches("; "));
        }
        Ok(out)
    }

    fn judge(&self, condition: &Condition) -> Verdict {
        let (yes, why) = match &condition.fact {
            Fact::App(name) => (name.matches(&self.app), format!("it is {}", self.place())),
            Fact::Window(name) => (
                name.matches(&self.window),
                format!("it is {}", self.place()),
            ),
            Fact::Element(target, None) => {
                let found = self.all(target);
                let there = match target.nth {
                    Some(nth) => found.len() >= nth,
                    None => !found.is_empty(),
                };
                match there {
                    true => (true, format!("there is {}", listed(&found))),
                    false => match self.missing(target) {
                        Trouble::Missing(why) => (false, why),
                        trouble => return trouble.into(),
                    },
                }
            }
            Fact::Element(..) if !self.states => return Verdict::Broken(OLD.into()),
            Fact::Element(target, Some(state)) => match self.only(target) {
                Ok(element) => match element.is(state) {
                    Ok(yes) => (yes, format!("it is {element}")),
                    Err(why) => return Verdict::Broken(why),
                },
                Err(trouble) => return trouble.into(),
            },
        };
        match yes != condition.not {
            true => Verdict::Yes,
            false => Verdict::No(why),
        }
    }
}

/// Leaves one of those that are the same thing: called the same, one in the other.
/// The inner one stays, because its centre is in both.
fn merge(elements: &mut Vec<Element>, same: impl Fn(&Element, &Element) -> bool) {
    let mut i = 0;
    while i < elements.len() {
        let outer = &elements[i];
        let inner: Vec<usize> = (0..elements.len())
            .filter(|&j| j != i && same(outer, &elements[j]) && outer.holds(&elements[j]))
            .collect();
        if inner.is_empty() {
            i += 1;
            continue;
        }
        let outer = elements.remove(i);
        let alone = inner.len() == 1;
        for j in inner {
            let inner = &mut elements[j - usize::from(j > i)];
            // What is around several says nothing about each of them.
            if !alone && inner.frame != outer.frame {
                continue;
            }
            inner.disabled |= outer.disabled;
            inner.focused |= outer.focused;
            inner.secret |= outer.secret;
            inner.value = inner.value.take().or(outer.value.clone());
            inner.sort = inner.sort.take().or(outer.sort.clone());
            if inner.role == "Text" {
                inner.role.clone_from(&outer.role);
            }
        }
    }
}

/// From top to bottom, and from left to right within a row.
fn in_reading_order(elements: &mut Vec<Element>) {
    elements.sort_by_key(|e| e.centre().1);
    let mut rest = std::mem::take(elements);
    while !rest.is_empty() {
        // The first one makes the row: all whose middle is not below its edge.
        let bottom = rest[0].frame[1] + rest[0].frame[3];
        let end = rest.partition_point(|e| e.centre().1 < bottom).max(1);
        let mut row: Vec<_> = rest.drain(..end).collect();
        row.sort_by_key(|e| e.centre().0);
        elements.append(&mut row);
    }
}

fn listed(elements: &[Element]) -> String {
    let mut names: Vec<_> = elements.iter().take(NAMED).map(|e| e.to_string()).collect();
    if elements.len() > NAMED {
        names.push(format!("and {} more", elements.len() - NAMED));
    }
    names.join(", ")
}
