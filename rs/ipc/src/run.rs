//! Performs steps on a connection to clx.

use crate::base64;
use crate::clock::{sleep, Instant};
use crate::code::Code;
use crate::json::{list, Json, Object};
use crate::place::clicked_part;
use crate::script::{
    can_be_typed, is_input, is_picture, quoted, quoted_whole, Condition, Fact, Pattern, Sight,
    State, Step, Target, Text, Variables, What, Which, INPUTBOX, NO_PICTURE, NO_TABS, ODD_NAME,
};
use crate::Conn;
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::path::Path;
use std::time::Duration;

/// Between two looks of a `wait`, and a quarter of the time that the last one took,
/// so that waiting does not keep the other app busy.
const PAUSE: Duration = Duration::from_millis(50);
/// No question takes clx so long. Who asks must not wait for ever.
const ANSWER: Duration = Duration::from_secs(40);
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

/// Why something was not done: a word for programs, and a text for people.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub code: Code,
    pub why: String,
}

impl Refusal {
    pub fn new(code: Code, why: impl Into<String>) -> Self {
        let why = why.into();
        Self { code, why }
    }

    /// From the reason that clx gave.
    fn read(reason: &str) -> Self {
        let (code, why) = Code::split(reason);
        Self::new(code, why)
    }

    /// The same code, with more in the text.
    fn told(self, why: impl FnOnce(&str) -> String) -> Self {
        Self::new(self.code, why(&self.why))
    }
}

/// Why a script ended early.
pub enum Stop {
    /// Already reported.
    Failed,
    /// The same, and the line is not written correctly.
    BadLine,
    /// The same, and it was the time or the number of tries that ran out.
    RanOut,
    Lost(io::Error),
}

impl Stop {
    /// `code` was reported.
    fn after(code: Code) -> Self {
        match code {
            Code::BadLine => Stop::BadLine,
            _ => Stop::Failed,
        }
    }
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
    /// For the answer to a question. Anything else can take long: it may have to wait for its
    /// turn, or type slowly.
    pub patience: Option<Duration>,
}

impl<S: Conn> Link<S> {
    pub fn new(stream: S) -> io::Result<Self> {
        Ok(Self {
            to: stream.duplicate()?,
            from: BufReader::new(stream),
            answered: 0,
            patience: Some(ANSWER),
        })
    }

    pub fn ask(&mut self, line: &[u8]) -> io::Result<Result<Option<String>, Refusal>> {
        let limit = self.patience.filter(|_| line.starts_with(b"?"));
        self.from.get_ref().set_patience(limit)?;
        // In one piece: the server would otherwise wait for the rest.
        self.to.write_all(&[line, b"\n"].concat())?;
        let mut answer = Vec::new();
        let read = self.from.read_until(b'\n', &mut answer);
        read.map_err(|e| match (limit, e.kind()) {
            (Some(limit), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                io::Error::new(ErrorKind::TimedOut, format!("no answer within {limit:?}"))
            }
            _ => e,
        })?;
        if answer.pop() != Some(b'\n') {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.answered += 1;
        let answer = String::from_utf8_lossy(&answer);
        Ok(match answer.strip_prefix("ok ") {
            Some(data) => Ok(Some(data.to_owned())),
            None if answer == "ok" => Ok(None),
            None => Err(Refusal::read(
                answer.strip_prefix("err ").unwrap_or(&answer),
            )),
        })
    }

    /// Says goodbye and waits until clx has let go of everything.
    pub fn finish(mut self) {
        if self.to.finish_writing().is_ok() {
            let _ = io::copy(&mut self.from, &mut io::sink());
        }
    }
}

/// What one statement gave, for `--json`.
#[derive(Default)]
pub struct Answer {
    /// Where the statement begins. The lines in a block have others.
    pub line: usize,
    pub failure: Option<Failure>,
    /// Found, clicked, filled or read, also before a failure.
    elements: Option<Vec<Element>>,
    /// The app and the window, where nothing was named.
    place: Option<(String, String)>,
    /// Where a picture is now, and x, y, width and height of what it shows.
    picture: Option<(String, [i64; 4])>,
    /// Not the whole window was read.
    partial: bool,
    value: Option<String>,
    /// What clx answered.
    data: Option<String>,
    /// What was printed.
    out: Vec<String>,
}

pub struct Failure {
    line: usize,
    refusal: Refusal,
    /// Why it was so when the time ran out.
    cause: Option<Code>,
}

impl Answer {
    pub fn of(line: usize) -> Self {
        Self {
            line,
            ..Self::default()
        }
    }

    pub fn fail(&mut self, line: usize, refusal: Refusal, cause: Option<Code>) {
        self.failure.get_or_insert(Failure {
            line,
            refusal,
            cause,
        });
    }

    /// `last` is the line where the statement ends: the one a program waits for.
    pub fn json(&self, last: usize, took: Duration) -> String {
        let mut json = Object::new()
            .raw("line", last)
            .raw("ok", self.failure.is_none());
        if let Some(failure) = &self.failure {
            json = json.text("code", failure.refusal.code.word());
            if let Some(cause) = failure.cause {
                json = json.text("cause", cause.word());
            }
            if failure.line != last {
                json = json.raw("at", failure.line);
            }
            json = json.text("why", &failure.refusal.why);
        }
        json = json.raw("ms", took.as_millis());
        if let Some((app, window)) = &self.place {
            json = json.text("app", app).text("window", window);
        }
        if let Some((file, frame)) = &self.picture {
            json = json.text("file", file).raw("frame", four(frame));
        }
        if let Some(elements) = &self.elements {
            json = json.raw("elements", list(elements.iter().map(Element::json)));
        }
        json = json.flag("partial", self.partial);
        if let Some(value) = &self.value {
            json = json.text("value", value);
        }
        if let Some(data) = &self.data {
            // `? tree` answers JSON already, `? pos` does not.
            json = match data.starts_with(['{', '[']) && Json::parse(data).is_some() {
                true => json.raw("data", crate::json::one_line(data)),
                false => json.text("data", data),
            };
        }
        if !self.out.is_empty() {
            let out = self.out.iter().map(|text| crate::json::as_text(text));
            json = json.raw("out", list(out));
        }
        json.end()
    }
}

pub struct Run<'a, S: Conn> {
    pub link: Link<S>,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub prog: &'a str,
    /// With `--json`, everything goes there instead of to `out` and `err`.
    pub answer: Option<Answer>,
    /// What this connection was told, to tell it to the next one.
    modes: Vec<String>,
    /// A failure ends the script: what follows was written for what should have been
    /// there. For lines that come one by one this begins with the first that looks at
    /// the window.
    pub strict: bool,
    /// When the last line did something.
    acted: Option<Instant>,
    pub variables: Variables,
    pub all_ok: bool,
    /// Errors tell the line. At a prompt there is only one.
    pub numbered: bool,
}

/// What is done to an element.
enum Act<'a> {
    Click(&'a str),
    Type {
        text: &'a str,
        append: bool,
    },
    Read,
    /// Take a picture of it.
    Show,
}

/// Selects everything in a field. The second way is for a field that does not know the
/// first, such as an old one on Windows.
pub const SELECT_ALL: [&[&str]; 2] = match cfg!(target_os = "macos") {
    true => [&["k w-a"], &["k w-up", "k w-s-down"]],
    false => [&["k c-a"], &["k c-home", "k c-s-end"]],
};
/// Goes behind it.
pub const TO_THE_END: &str = match cfg!(target_os = "macos") {
    true => "k w-down",
    false => "k c-end",
};

impl Act<'_> {
    fn fits(&self, element: &Element) -> Result<(), Refusal> {
        let (code, why) = match self {
            Act::Click(_) | Act::Type { .. } if element.covered => (
                Code::Covered,
                "is covered by something else, so nothing was done",
            ),
            Act::Click(_) if element.disabled => (Code::Disabled, "is disabled, so not clicked"),
            Act::Type { .. } if element.disabled => {
                (Code::Disabled, "is disabled, so nothing was typed")
            }
            Act::Type { text, .. } if text.contains('\n') && element.role != "TextArea" => (
                Code::Refused,
                "may have only one line, where a new line sends the form, so nothing was typed",
            ),
            Act::Type { .. } if element.secret => {
                (Code::Refused, "is a password field, so nothing was typed")
            }
            Act::Read if element.secret => {
                (Code::Refused, "is a password field, so it was not read")
            }
            _ => return Ok(()),
        };
        Err(Refusal::new(code, format!("{element} {why}")))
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

/// `now` is `before` with `text` put in somewhere, or without one character if `text` is
/// empty. So nothing was selected when it was typed.
fn was_put_in(before: &str, text: &str, now: &str) -> bool {
    let whole = |t: &str| t.chars().count() < REPORTED;
    let same = before.chars().zip(now.chars()).take_while(|(a, b)| a == b);
    // Where the text begins with what is there anyway, the place can be further left.
    let most: usize = same.map(|(a, _)| a.len_utf8()).sum();
    let places = (0..=most).filter(|at| before.is_char_boundary(*at));
    whole(before)
        && whole(now)
        && places.into_iter().any(|at| {
            let (left, right) = before.split_at(at);
            let right = match text {
                "" => right
                    .char_indices()
                    .nth(1)
                    .map_or("", |(next, _)| &right[next..]),
                _ => right,
            };
            now != before && now == [left, text, right].concat()
        })
}

/// How a condition turned out.
enum Verdict {
    Yes,
    /// And what there is instead.
    No(Refusal),
    /// Cannot be told. If its code [`may_pass`](Code::may_pass), maybe later.
    Unclear(Refusal),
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
            answer: None,
            modes: Vec::new(),
            strict: false,
            acted: None,
            variables: Variables::new(),
            all_ok: true,
            numbered: true,
        }
    }

    pub fn steps(&mut self, steps: &[Step]) -> Result<(), Stop> {
        steps.iter().try_for_each(|step| self.step(step))
    }

    pub fn step(&mut self, step: &Step) -> Result<(), Stop> {
        self.strict |= !matches!(
            step.what,
            What::Send(_) | What::Keys(..) | What::Print(_) | What::Mode(_) | What::Let(..)
        );
        match &step.what {
            What::Keys(verb, text) => {
                let text = self.fill_in(step, |known| text.with(known))?;
                self.send_line(step, format!("{verb} {}", for_clx(&text)).as_bytes())?;
            }
            What::Send(line) => self.send_line(step, line)?,
            What::Let(name, text) => {
                let text = self.fill_in(step, |known| text.with(known))?;
                self.variables.insert(name.clone(), text);
            }
            What::Read {
                target,
                into,
                patience,
            } => {
                let target = self.fill_in(step, |known| target.with(known))?;
                let found =
                    self.find_for(step, Which::Uniq, &target, &Act::Read, *patience, false)?;
                let element = &found.expect("or an error")[0];
                let text = match element.content() {
                    Ok(text) => text,
                    Err(why) => {
                        let why = format!("{} {why}", element.call());
                        return self.fail(step, Refusal::new(Code::Unclear, why));
                    }
                };
                self.did(step, element);
                if let Some(answer) = self.whole_answer(step) {
                    answer.value = Some(text.clone());
                }
                self.variables.insert(into.clone(), text);
            }
            What::Print(text) => {
                let text = self.fill_in(step, |known| text.with(known))?;
                self.say(&text)?;
            }
            What::Capture(sight, file) => return self.capture(step, sight, file),
            What::Fail(text) => {
                let text = self.fill_in(step, |known| text.with(known))?;
                return self.fail(step, Refusal::new(Code::Failed, text));
            }
            What::Mode(mode) => {
                if let Err(refusal) = self.set_mode(mode)? {
                    return self.fail(step, refusal);
                }
            }
            What::Find(target) => {
                let target = self.fill_in(step, |known| target.with(known))?;
                let view = self.look()?;
                let found = view.and_then(|view| Ok((view.found(&target)?, view)));
                let (found, view) = match found {
                    Ok(found) => found,
                    Err(refusal) => return self.fail(step, refusal),
                };
                match self.whole_answer(step) {
                    Some(answer) => {
                        answer.elements = Some(found);
                        answer.partial = view.truncated;
                        let everything = target == Target::default();
                        answer.place = everything.then_some((view.app, view.window));
                    }
                    None => self.say(view.list(&target, &found).trim_end_matches('\n'))?,
                }
            }
            What::Click {
                which,
                target,
                how,
                patience,
                if_exists,
            } => {
                let act = Act::Click(how);
                let target = &self.fill_in(step, |known| target.with(known))?;
                return match self.find_for(step, *which, target, &act, *patience, *if_exists)? {
                    Some(elements) => self.act(step, target, &act, &elements),
                    None => Ok(()),
                };
            }
            What::Type {
                which,
                target,
                text,
                append,
                patience,
                if_exists,
            } => {
                let text = &self.fill_in(step, |known| text.with(known))?;
                if !can_be_typed(text) {
                    return self.fail(step, Refusal::new(Code::Refused, NO_TABS));
                }
                let append = *append;
                let act = Act::Type { text, append };
                let target = &self.fill_in(step, |known| target.with(known))?;
                return match self.find_for(step, *which, target, &act, *patience, *if_exists)? {
                    Some(elements) => self.act(step, target, &act, &elements),
                    None => Ok(()),
                };
            }
            What::Wait(condition, patience) => {
                let condition = self.fill_in(step, |known| condition.with(known))?;
                return self.wait(step, &condition, *patience);
            }
            What::Assert(condition) => {
                let condition = &self.fill_in(step, |known| condition.with(known))?;
                if let Err(refusal) = self.holds(condition)? {
                    let why = |why: &str| format!("{condition} is not true: {why}");
                    return self.fail(step, refusal.told(why));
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
                    if let Err(no) = self.known(step, until)? {
                        let why = |no: &str| {
                            format!("{until} is still not true after {times} times: {no}")
                        };
                        return self.ran_out(step, no.told(why));
                    }
                }
            }
        }
        Ok(())
    }

    fn send_line(&mut self, step: &Step, line: &[u8]) -> Result<(), Stop> {
        match self.link.ask(line)? {
            Ok(None) if line.starts_with(b"w ") => {}
            Ok(None) => self.acted = Some(Instant::now()),
            Ok(Some(data)) => match self.whole_answer(step) {
                Some(answer) => answer.data = Some(data),
                None => self.say(&data)?,
            },
            Err(refusal) => {
                let stop = Stop::after(refusal.code);
                self.report(step.line, refusal, None)?;
                // Every answer of `--json` tells how its line went, so none is passed over.
                if self.strict || self.answer.is_some() {
                    return Err(stop);
                }
            }
        }
        Ok(())
    }

    /// Prints a text, or keeps it for the answer.
    fn say(&mut self, text: &str) -> io::Result<()> {
        match &mut self.answer {
            Some(answer) => answer.out.push(text.to_owned()),
            None => writeln!(self.out, "{text}")?,
        }
        Ok(())
    }

    /// The answer that `step` has for itself: with `--json`, and not within a block.
    fn whole_answer(&mut self, step: &Step) -> Option<&mut Answer> {
        self.answer.as_mut().filter(|a| a.line == step.line)
    }

    /// Something was done to `element`.
    fn did(&mut self, step: &Step, element: &Element) {
        if let Some(answer) = self.whole_answer(step) {
            answer
                .elements
                .get_or_insert_with(Vec::new)
                .push(element.clone());
        }
    }

    /// Puts the values of variables in their places.
    fn fill_in<T>(
        &mut self,
        step: &Step,
        with: impl Fn(&Variables) -> Result<T, String>,
    ) -> Result<T, Stop> {
        match with(&self.variables) {
            Ok(done) => Ok(done),
            Err(why) => self.fail(step, Refusal::new(Code::BadLine, why)),
        }
    }

    fn report(&mut self, line: usize, refusal: Refusal, cause: Option<Code>) -> io::Result<()> {
        self.all_ok = false;
        if let Some(answer) = &mut self.answer {
            answer.fail(line, refusal, cause);
            return Ok(());
        }
        let why = refusal.why;
        match self.numbered {
            true => writeln!(self.err, "{}: line {line}: {why}", self.prog),
            false => writeln!(self.err, "! {why}"),
        }
    }

    fn fail<T>(&mut self, step: &Step, refusal: Refusal) -> Result<T, Stop> {
        let stop = Stop::after(refusal.code);
        self.report(step.line, refusal, None)?;
        Err(stop)
    }

    /// `last` is how it was at the end of the time.
    fn ran_out<T>(&mut self, step: &Step, last: Refusal) -> Result<T, Stop> {
        let refusal = Refusal::new(Code::Timeout, last.why);
        self.report(step.line, refusal, Some(last.code))?;
        Err(Stop::RanOut)
    }

    /// The front window as it is now.
    fn look(&mut self) -> Result<Result<View, Refusal>, Stop> {
        let answer = self.link.ask(b"? tree")?;
        Ok(match answer {
            Ok(tree) => View::read(&tree.unwrap_or_default())
                .ok_or(Refusal::new(Code::Failed, "clx answered something odd")),
            // An older clx has no code for a window that is just opening, or an app that is
            // just coming.
            Err(Refusal {
                code: Code::Failed,
                why,
            }) if why.contains("in front") || why.contains("has no window") => {
                Err(Refusal::new(Code::NoWindow, why))
            }
            Err(refusal) => Err(refusal),
        })
    }

    fn judge(&mut self, condition: &Condition) -> Result<Verdict, Stop> {
        // Needs no look at the window.
        if let Fact::Variable(name, pattern) = &condition.fact {
            let value = self.variables.get(name).cloned().unwrap_or_default();
            return Ok(match pattern.matches(&value) != condition.not {
                true => Verdict::Yes,
                false => {
                    let why = format!("it is {}", quoted(&value));
                    Verdict::No(Refusal::new(Code::NotTrue, why))
                }
            });
        }
        Ok(match self.look()? {
            Ok(view) => view.judge(condition),
            // If there is none in front, that one is not either: it may have been the last.
            Err(refusal)
                if refusal.code == Code::NoWindow && matches!(condition.fact, Fact::Window(_)) =>
            {
                match condition.not {
                    true => Verdict::Yes,
                    false => Verdict::No(refusal),
                }
            }
            Err(refusal) => Verdict::Unclear(refusal),
        })
    }

    /// Whether it holds, and why not. Fails the step if that cannot be told.
    fn known(&mut self, step: &Step, condition: &Condition) -> Result<Result<(), Refusal>, Stop> {
        let condition = &self.fill_in(step, |known| condition.with(known))?;
        match self.judge(condition)? {
            Verdict::Yes => Ok(Ok(())),
            Verdict::No(why) => Ok(Err(why)),
            Verdict::Unclear(refusal) => {
                let why = |why: &str| format!("cannot tell whether {condition}: {why}");
                self.fail(step, refusal.told(why))
            }
        }
    }

    fn holds(&mut self, condition: &Condition) -> Result<Result<(), Refusal>, Stop> {
        Ok(match self.judge(condition)? {
            Verdict::Yes => Ok(()),
            Verdict::No(refusal) | Verdict::Unclear(refusal) => Err(refusal),
        })
    }

    fn wait(&mut self, step: &Step, condition: &Condition, patience: Duration) -> Result<(), Stop> {
        let start = Instant::now();
        loop {
            let looked = Instant::now();
            let last = match self.holds(condition)? {
                Ok(()) => return Ok(()),
                Err(refusal) if refusal.code.may_pass() => refusal,
                Err(refusal) => return self.fail(step, refusal),
            };
            let Some(left) = patience
                .checked_sub(start.elapsed())
                .filter(|l| !l.is_zero())
            else {
                let why = |why: &str| format!("waited {patience:?} in vain for {condition}: {why}");
                return self.ran_out(step, last.told(why));
            };
            sleep((PAUSE + looked.elapsed() / 4).min(left));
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
                Act::Type { .. } | Act::Read if !view.states => Err(too_old()),
                _ => view.pick(which, target),
            });
            let last = match found {
                Ok(elements) => match elements.iter().find_map(|e| act.fits(e).err()) {
                    Some(refusal) => refusal,
                    // Right after the last action things can still be on the move,
                    // and an app can be late to say so.
                    None if restless && before.as_ref() != Some(&elements) => {
                        before = Some(elements);
                        sleep(PAUSE);
                        continue;
                    }
                    None => return Ok(Some(elements)),
                },
                Err(refusal) if refusal.code.may_pass() => refusal,
                Err(refusal) => return self.fail(step, refusal),
            };
            before = None;
            let left = patience.saturating_sub(start.elapsed());
            if left.is_zero() {
                if last.code == Code::NotFound && if_exists {
                    return Ok(None);
                }
                if patience.is_zero() {
                    return self.fail(step, last);
                }
                let why = |why: &str| format!("waited {patience:?} in vain: {why}");
                return self.ran_out(step, last.told(why));
            }
            sleep((PAUSE + looked.elapsed() / 4).min(left));
        }
    }

    /// `mode=human`, until the end of this connection.
    pub fn set_mode(&mut self, mode: &str) -> io::Result<Result<(), Refusal>> {
        let answer = self.link.ask(mode.as_bytes())?;
        if answer.is_ok() {
            self.modes.retain(|known| known != mode);
            self.modes.push(mode.to_owned());
        }
        Ok(answer.map(drop).map_err(|refusal| {
            let why = format!(
                "the clx that runs cannot keep a mode to one script, so nothing was done; update \
                 CapsLockX. (`cfg {mode}` would change it for everybody.) clx says: {}",
                refusal.why
            );
            Refusal::new(Code::NotSupported, why)
        }))
    }

    /// Goes on with another connection: after a failure clx may refuse the rest of one.
    pub fn renew(&mut self, link: Link<S>) -> io::Result<()> {
        self.link = link;
        for mode in &self.modes {
            // It was fine before.
            let _ = self.link.ask(mode.as_bytes())?;
        }
        Ok(())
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
            return self.fail(step, Refusal::new(Code::NotSupported, why));
        }
        self.act_on(step, target, act, &elements[0])?;
        for (done, element) in elements.iter().enumerate().skip(1) {
            let now = self.settled(target)?;
            let gone = || {
                let why = format!("{element} is gone or out of sight");
                Refusal::new(Code::NotFound, why)
            };
            let next = now
                .and_then(|now| {
                    now.into_iter()
                        .find(|now| now.id == element.id && now.same_name(element))
                        .ok_or_else(gone)
                })
                .and_then(|next| act.fits(&next).map(|()| next));
            match next {
                Ok(next) => self.act_on(step, target, act, &next)?,
                Err(refusal) => {
                    let all = elements.len();
                    let why = |why: &str| format!("did {done} of {all}, then stopped: {why}");
                    return self.fail(step, refusal.told(why));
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
            Act::Click(how) => self.click(step, target, how, element)?,
            Act::Type { text, append } => self.type_into(step, target, text, *append, element)?,
            Act::Read | Act::Show => {}
        }
        self.did(step, element);
        Ok(())
    }

    /// A picture, into `file`.
    fn capture(&mut self, step: &Step, sight: &Sight, file: &Text) -> Result<(), Stop> {
        let name = self.fill_in(step, |known| file.with(known))?;
        if !is_picture(&name) {
            return self.fail(step, Refusal::new(Code::BadLine, NO_PICTURE));
        }
        if name.contains(char::is_control) {
            return self.fail(step, Refusal::new(Code::BadLine, ODD_NAME));
        }
        let part = |frame: &[i64; 4]| frame.map(|n| format!(" {n}")).concat();
        let what = match sight {
            Sight::Window => String::new(),
            Sight::Screen => " screen".into(),
            Sight::Part(frame) => part(&frame.map(i64::from)),
            Sight::Element(target) => {
                let target = self.fill_in(step, |known| target.with(known))?;
                let now = Duration::ZERO;
                let found = self.find_for(step, Which::Uniq, &target, &Act::Show, now, false)?;
                let element = &found.expect("or an error")[0];
                self.did(step, element);
                format!(" window{}", part(&element.frame))
            }
        };
        let answer = match self.link.ask(format!("? capture{what}").as_bytes())? {
            Ok(answer) => answer.unwrap_or_default(),
            // An older clx knows only other questions.
            Err(Refusal {
                code: Code::BadLine | Code::Failed,
                why,
            }) if why.contains("`? tree`") => {
                let why = "the clx that runs takes no pictures; update CapsLockX";
                return self.fail(step, Refusal::new(Code::NotSupported, why));
            }
            Err(refusal) => return self.fail(step, refusal),
        };
        let Some(picture) = Picture::read(&answer) else {
            return self.fail(
                step,
                Refusal::new(Code::Failed, "clx answered something odd"),
            );
        };
        if let Err(e) = keep(Path::new(&name), &picture.png) {
            let why = format!("cannot write {name}: {e}");
            return self.fail(step, Refusal::new(Code::Failed, why));
        }
        let [x, y, w, h] = picture.frame;
        match self.whole_answer(step) {
            Some(answer) => {
                // The program that reads this can be somewhere else.
                let whole = std::path::absolute(&name).unwrap_or_else(|_| name.into());
                let whole = whole.to_string_lossy().into_owned();
                answer.picture = Some((whole, picture.frame));
                answer.place = picture.place;
            }
            None => self.say(&format!("{name}  {w} x {h} at {x} {y}"))?,
        }
        Ok(())
    }

    fn click(
        &mut self,
        step: &Step,
        target: &Target,
        how: &str,
        element: &Element,
    ) -> Result<(), Stop> {
        let seen = Instant::now();
        let (x, y) = element.point();
        // `m -5 -5` is a distance.
        let to = if x < 0 || y < 0 { "to " } else { "" };
        self.send(step, &format!("m {to}{x} {y}"))?;
        // A hand needs its time. The target must still be there then.
        if seen.elapsed() > STALE {
            let still = match self.look()? {
                Ok(view) => view
                    .same(target, element)
                    .is_some_and(|now| !now.disabled && !now.covered),
                Err(refusal) => return self.fail(step, refusal),
            };
            if !still {
                let why = format!("{element} changed meanwhile, so not clicked");
                return self.fail(step, Refusal::new(Code::NoEffect, why));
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
                return self.fail(step, Refusal::new(Code::NoEffect, why));
            }
        }
        self.send(step, format!("click {how}").trim_end())
    }

    /// Replaces what is in a field, or adds to it. Types only while that field has the focus.
    fn type_into(
        &mut self,
        step: &Step,
        target: &Target,
        text: &str,
        append: bool,
        element: &Element,
    ) -> Result<(), Stop> {
        self.click(step, target, "", element)?;
        let Ok(focused) = self.follow(target, element, |now| now.focused)? else {
            let why = format!("{element} did not get the focus, so nothing was typed");
            return self.fail(step, Refusal::new(Code::NoEffect, why));
        };
        let before = focused.value.unwrap_or_default();
        let (whole, ways) = match append {
            true => (before.clone() + text, &[&[TO_THE_END][..]][..]),
            false => (text.to_owned(), &SELECT_ALL[..]),
        };
        let is_in = |now: &Element| now.focused && holds_text(now.value.as_deref(), &whole);
        let mut now = None;
        for (nth, keys) in ways.iter().enumerate() {
            for key in *keys {
                self.send(step, key)?;
            }
            match text {
                "" if append => {}
                "" => self.send(step, "k backspace")?,
                text => self.type_text(step, target, text, element)?,
            }
            let another = nth + 1 < ways.len();
            let nothing_selected = |now: &Element| {
                let value = now.value.as_deref().unwrap_or_default();
                another && now.focused && was_put_in(&before, text, value)
            };
            let good = |now: &Element| is_in(now) || nothing_selected(now);
            match self.follow(target, element, good)? {
                Ok(now) if is_in(&now) => return Ok(()),
                Ok(_) => {}
                Err(last) => {
                    now = last;
                    break;
                }
            }
        }
        let now = now.map_or("cannot be found any more".into(), |now| {
            format!(
                "holds {}",
                quoted_whole(now.value.as_deref().unwrap_or_default())
            )
        });
        let why = format!("typed, but {} {now}", element.call());
        self.fail(step, Refusal::new(Code::NoEffect, why))
    }

    /// Types where the focus is, which is in `element`.
    fn type_text(
        &mut self,
        step: &Step,
        target: &Target,
        text: &str,
        element: &Element,
    ) -> Result<(), Stop> {
        if !self.is_human()? {
            return self.send(step, &format!("k {}", for_clx(text)));
        }
        // A hand takes so long that the focus can go elsewhere meanwhile.
        let mut done = 0;
        for part in parts(text) {
            let there = self
                .look()?
                .ok()
                .and_then(|view| view.again(target, element));
            if !there.is_some_and(|now| now.focused) {
                let all = text.chars().count();
                let why = format!(
                    "{} lost the focus after {done} of {all} characters, so the rest was not \
                     typed",
                    element.call()
                );
                return self.fail(step, Refusal::new(Code::NoEffect, why));
            }
            self.send(step, &format!("k {}", for_clx(part)))?;
            done += part.chars().count();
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
    ) -> Result<Result<Element, Option<Element>>, Stop> {
        let start = Instant::now();
        loop {
            let now = self
                .look()?
                .ok()
                // A field can grow with its text, and then its middle moves.
                .and_then(|view| view.again(target, element));
            let now = match now {
                Some(now) if good(&now) => return Ok(Ok(now)),
                now => now,
            };
            if start.elapsed() > SETTLE {
                return Ok(Err(now));
            }
            sleep(PAUSE);
        }
    }

    /// What matches once two looks in a row see the same.
    fn settled(&mut self, target: &Target) -> Result<Result<Vec<Element>, Refusal>, Stop> {
        let start = Instant::now();
        let mut before = None;
        loop {
            sleep(PAUSE * 2);
            let now = match self.look()? {
                Ok(view) if view.truncated => {
                    let why = format!("the window changed{}", view.partly());
                    Err(Refusal::new(Code::Unclear, why))
                }
                Ok(view) => view.all(target),
                Err(refusal) => Err(refusal),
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
            Err(refusal) => self.fail(step, refusal),
        }
    }
}

/// What `? capture` answers.
struct Picture {
    /// The app and the window, if it shows only that.
    place: Option<(String, String)>,
    frame: [i64; 4],
    png: Vec<u8>,
}

impl Picture {
    fn read(answer: &str) -> Option<Self> {
        let answer = Json::parse(answer)?;
        let text = |key| answer.get(key).and_then(Json::text);
        let Json::List(frame) = answer.get("frame")? else {
            return None;
        };
        let frame: Vec<i64> = frame
            .iter()
            .flat_map(Json::number)
            .map(|n| n as i64)
            .collect();
        let png = base64::decode(text("png")?)?;
        Some(Self {
            place: text("app")
                .zip(text("window"))
                .map(|(a, w)| (a.into(), w.into())),
            frame: frame.try_into().ok()?,
            png: Some(png).filter(|png| png.starts_with(b"\x89PNG\r\n\x1a\n"))?,
        })
    }
}

/// Writes all of it or nothing, for nobody else to read: it can show anything.
fn keep(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}", std::process::id()));
    let part = file.with_file_name(name);
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    let mut to = how.open(&part)?;
    let written = to.write_all(bytes);
    drop(to);
    let written = written.and_then(|()| std::fs::rename(&part, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

fn four(frame: &[i64; 4]) -> String {
    list(frame.map(|n| n.to_string()))
}

fn too_old() -> Refusal {
    Refusal::new(Code::NotSupported, OLD)
}

// ── What is in the window ────────────────────────────────────────────────────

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
    /// Another window lies on its middle.
    covered: bool,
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
                Some(state) => write!(f, " {state}")?,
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
    /// `x` and `y` are where a click on it goes, as `m` and `find` have it.
    fn json(&self) -> String {
        let (x, y) = self.point();
        let mut json = Object::new()
            .text("role", &self.role)
            .text("name", &self.name)
            .raw("x", x)
            .raw("y", y)
            .raw("frame", four(&self.frame));
        if self.nth > 0 {
            json = json.raw("nth", self.nth);
        }
        match (self.switch(), &self.value) {
            (Some(State::Mixed), _) => json = json.raw("mixed", true),
            (Some(state), _) => json = json.raw("on", state == State::On),
            (None, Some(value)) => json = json.text("value", value),
            (None, None) => {}
        }
        if let Some(sort) = &self.sort {
            json = json.text("sort", sort);
        }
        json.flag("disabled", self.disabled)
            .flag("focused", self.focused)
            .flag("secret", self.secret)
            .flag("covered", self.covered)
            .end()
    }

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
            covered: is("covered"),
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

    /// What it holds, or else what it is called.
    fn content(&self) -> Result<String, String> {
        if let Some(state) = self.switch() {
            return Ok(state.to_string());
        }
        let text = match &self.value {
            Some(value) => value,
            // An empty field has no value, and its name is only its label.
            None if is_input(&self.role) => "",
            None => &self.name,
        };
        match text.chars().count() < REPORTED {
            true => Ok(text.to_owned()),
            false => Err(format!(
                "holds {REPORTED} characters or more, and clx tells only the first {REPORTED}, \
                 so it was not read"
            )),
        }
    }

    /// The middle of one is within the height of the other.
    fn in_row_of(&self, other: &Self) -> bool {
        let covers = |a: &Self, b: &Self| {
            let [_, y, _, h] = a.frame;
            (y..=y + h).contains(&b.centre().1)
        };
        covers(self, other) || covers(other, self)
    }

    fn centre(&self) -> (i64, i64) {
        let [x, y, w, h] = self.frame;
        (x + w / 2, y + h / 2)
    }

    /// Where a click on it goes.
    fn point(&self) -> (i64, i64) {
        let [x, y, w, h] = clicked_part(&self.role, self.frame);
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

    /// On, off, or mixed: a checkbox for several things that are not all the same.
    fn switch(&self) -> Option<State> {
        // On Windows a button can stay pressed, and a tab can be the open one.
        let can = [
            "CheckBox",
            "RadioButton",
            "Switch",
            "MenuItem",
            "Button",
            "TabItem",
        ];
        let can = can.contains(&self.role.as_str());
        match self.value.as_deref() {
            Some("1") if can => Some(State::On),
            Some("0") if can => Some(State::Off),
            Some("2") if self.role == "CheckBox" => Some(State::Mixed),
            _ => None,
        }
    }

    /// `Err` if it has nothing of that kind.
    fn is(&self, state: &State) -> Result<bool, Refusal> {
        let sort = self.sort.as_deref();
        Ok(match state {
            State::On | State::Off | State::Mixed => match self.switch() {
                Some(now) => now == *state,
                None => {
                    let why = format!("{self} is nothing that can be on or off");
                    return Err(Refusal::new(Code::NotSupported, why));
                }
            },
            State::Ascending => sort == Some("ascending"),
            State::Descending => sort == Some("descending"),
            State::Enabled => !self.disabled,
            State::Disabled => self.disabled,
            State::Focused => self.focused,
            State::Value(pattern) => match &self.value {
                Some(value) => pattern.matches(value),
                None if self.secret => {
                    let why = format!("{self} is a password field");
                    return Err(Refusal::new(Code::Refused, why));
                }
                // Its name is only its label.
                None if is_input(&self.role) => pattern.matches(""),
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
    fn all(&self, target: &Target) -> Result<Vec<Element>, Refusal> {
        let mut found = self.matching(target);
        if let Some(anchor) = &target.beside {
            let anchor = self.only(anchor)?;
            // What it lies in, such as the whole row or list, is not beside it.
            found.retain(|e| !e.holds(&anchor) && !anchor.holds(e) && e.in_row_of(&anchor));
        }
        Ok(found)
    }

    fn matching(&self, target: &Target) -> Vec<Element> {
        let role = |e: &Element| match &target.role {
            Some(role) if role.eq_ignore_ascii_case("StaticText") => e.role == "Text",
            Some(role) if role.eq_ignore_ascii_case(INPUTBOX) => is_input(&e.role),
            Some(role) => role.eq_ignore_ascii_case(&e.role),
            // Nobody means the window itself with only a name.
            None => target.name.is_none() || e.role != "WindowButton",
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
        let mut now = self.all(target).ok()?.into_iter();
        now.find(|now| now.same_name(element) && now.centre() == element.centre())
    }

    /// `element` as it is now, wherever it is now.
    fn again(&self, target: &Target, element: &Element) -> Option<Element> {
        let by_id = |now: &Element| now.id.is_some() && now.id == element.id;
        let mut now = self.all(target).ok()?.into_iter();
        now.find(by_id).or_else(|| self.same(target, element))
    }

    fn partly(&self) -> &'static str {
        match self.truncated {
            true => "; only a part of the window was read (too much in it, or the app was busy)",
            false => "",
        }
    }

    /// Not there, or not in what was read of the window.
    fn missing(&self, target: &Target) -> Refusal {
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
            true => Refusal::new(Code::Unclear, why + self.partly()),
            false => Refusal::new(Code::NotFound, why),
        }
    }

    /// The one that is meant.
    pub fn only(&self, target: &Target) -> Result<Element, Refusal> {
        let found = self.all(target)?;
        if let Some(nth) = target.nth {
            return match found.get(nth - 1) {
                // Those before it may be among what was not read.
                Some(_) if self.truncated && nth > 1 => Err(Refusal::new(
                    Code::Unclear,
                    format!("cannot tell which one is #{nth}{}", self.partly()),
                )),
                Some(element) => Ok(element.clone()),
                None => Err(self.missing(target)),
            };
        }
        match &found[..] {
            [] => Err(self.missing(target)),
            [_] if self.truncated => Err(Refusal::new(
                Code::Unclear,
                format!(
                    "found {target}, but there may be more{}. Add `#1` for the first that was \
                     read",
                    self.partly()
                ),
            )),
            [element] => Ok(element.clone()),
            _ => Err(Refusal::new(
                Code::Ambiguous,
                format!(
                    "{} elements match {target}: {}. Name one of them exactly, add `#1`, `#2`, \
                     …, or click `first`, `last` or `all`",
                    found.len(),
                    listed(&found)
                ),
            )),
        }
    }

    /// What to click.
    fn pick(&self, which: Which, target: &Target) -> Result<Vec<Element>, Refusal> {
        if which == Which::Uniq {
            return self.only(target).map(|element| vec![element]);
        }
        let mut found = self.all(target)?;
        if found.is_empty() {
            return Err(self.missing(target));
        }
        if self.truncated {
            let why = format!("cannot tell all that match {target}{}", self.partly());
            return Err(Refusal::new(Code::Unclear, why));
        }
        match which {
            Which::First => found.truncate(1),
            Which::Last => drop(found.drain(..found.len() - 1)),
            Which::Uniq | Which::All => {}
        }
        Ok(found)
    }

    /// What `find` finds: everything if `target` names nothing.
    fn found(&self, target: &Target) -> Result<Vec<Element>, Refusal> {
        if target == &Target::default() {
            return Ok(self.elements.clone());
        }
        let mut found = self.all(target)?;
        if let Some(nth) = target.nth {
            found = found.into_iter().skip(nth - 1).take(1).collect();
        }
        match found.is_empty() {
            true => Err(self.missing(target)),
            false => Ok(found),
        }
    }

    /// One line for each that was `found`.
    fn list(&self, target: &Target, found: &[Element]) -> String {
        let mut out = String::new();
        if target == &Target::default() {
            let _ = writeln!(out, "app {}", quoted(&self.app));
            let _ = writeln!(out, "window {}", quoted(&self.window));
        }
        for element in found {
            let (x, y) = element.point();
            let _ = writeln!(out, "{element}  at {x} {y}");
        }
        if self.truncated {
            let _ = writeln!(out, "# {}", self.partly().trim_start_matches("; "));
        }
        out
    }

    fn judge(&self, condition: &Condition) -> Verdict {
        let is = |why: String| Refusal::new(Code::NotTrue, why);
        let (yes, why) = match &condition.fact {
            Fact::App(name) => (
                name.matches(&self.app),
                is(format!("it is {}", self.place())),
            ),
            Fact::Window(name) => (
                name.matches(&self.window),
                is(format!("it is {}", self.place())),
            ),
            Fact::Element(target, None) => {
                let found = match self.all(target) {
                    Ok(found) => found,
                    // Without the row there is nothing in it.
                    Err(refusal) if refusal.code == Code::NotFound => Vec::new(),
                    Err(refusal) => return Verdict::Unclear(refusal),
                };
                let there = match target.nth {
                    Some(nth) => found.len() >= nth,
                    None => !found.is_empty(),
                };
                match there {
                    true => (true, is(format!("there is {}", listed(&found)))),
                    false => match self.missing(target) {
                        missing if missing.code == Code::NotFound => (false, missing),
                        unclear => return Verdict::Unclear(unclear),
                    },
                }
            }
            Fact::Variable(..) => unreachable!("judged without a window"),
            Fact::Element(..) if !self.states => return Verdict::Unclear(too_old()),
            Fact::Element(target, Some(state)) => match self.only(target) {
                Ok(element) => match element.is(state) {
                    Ok(yes) => (yes, is(format!("it is {element}"))),
                    Err(refusal) => return Verdict::Unclear(refusal),
                },
                Err(refusal) => return Verdict::Unclear(refusal),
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
