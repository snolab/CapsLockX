//! Performs steps on a connection to clx.

use crate::base64;
use crate::clock::{sleep, Instant};
use crate::code::Code;
use crate::compose::plain;
use crate::json::{four, list, Json, Object};
use crate::script::{
    can_be_typed, is_input, is_picture, quoted, quoted_whole, AnyOf, Condition, Fact, Forgives,
    Pattern, Sight, State, Step, Target, Text, Variables, What, Which, LAST_ERROR, NO_PICTURE,
    NO_TABS, ODD_NAME,
};
use crate::time::pretty;
use crate::view::{shortened, too_old, Element, Verdict, View, HOLDS};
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
/// How long a browser that is busy can need to say what is on top at a place.
const ANSWERS: Duration = Duration::from_millis(200);
/// So long after an action, a place counts only if two looks agree on it.
const RESTLESS: Duration = Duration::from_millis(500);
const OLDER: &str = "the clx that runs does not know this line; update CapsLockX";
/// A browser needs some time before it tells what is on.
const WAKES: Duration = Duration::from_secs(4);
/// A list that has not opened by then is opened in another way, and one that is still open
/// so long after a click has missed it.
const OPENS: Duration = Duration::from_millis(800);
/// A menu that somebody has closed is gone by then. Until then it catches the clicks.
const FADES: Duration = Duration::from_millis(600);
/// An entry that has not stood out by then, with the pointer on it, says nothing about that.
const AIMS: Duration = Duration::from_millis(250);
/// A list that has not changed for so long has all its entries.
const COMPLETE: Duration = Duration::from_millis(600);
/// So often the wheel is turned to bring something into view.
const TURNS: usize = 60;
/// A line scrolls so often to something that then is out of view again.
const SCROLLS: usize = 3;
/// And so often it looks once more at everything after its time.
const EXTRA: usize = 5;
/// It is not waited longer for something to stand still.
const MOVES: Duration = Duration::from_secs(1);
/// And not longer for a page to be complete. Some never are.
const LOADS: Duration = Duration::from_secs(3);
/// So long a browser can throw away what is clicked or typed on a page that has just come.
const NEW: Duration = Duration::from_millis(200);

/// Why something was not done: a word for programs, and a text for people.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub code: Code,
    pub why: String,
    /// It is not there to be seen, but a question on the page hides the rest of that.
    pub hidden: bool,
}

impl Refusal {
    pub fn new(code: Code, why: impl Into<String>) -> Self {
        Self {
            code,
            why: why.into(),
            hidden: false,
        }
    }

    /// From the reason that clx gave.
    fn read(reason: &str) -> Self {
        let (code, why) = Code::split(reason);
        Self::new(code, why)
    }

    /// The same code, with more in the text.
    fn told(self, why: impl FnOnce(&str) -> String) -> Self {
        let why = why(&self.why);
        Self { why, ..self }
    }

    /// There is nothing like that to be seen.
    pub fn is_missing(&self) -> bool {
        self.code == Code::NotFound || self.hidden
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
    /// The line failed, and says that the script goes on. Never leaves [`Run::step`].
    Forgiven,
    /// What the line is about has gone or changed before anything was done to it. Never leaves
    /// [`Run::act_when_there`].
    Missed(Refusal),
    Lost(io::Error),
}

impl Stop {
    /// `code` was reported.
    fn after(code: Code) -> Self {
        match code {
            Code::BadLine => Stop::BadLine,
            Code::Timeout => Stop::RanOut,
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
            (Some(limit), ErrorKind::WouldBlock | ErrorKind::TimedOut) => io::Error::new(
                ErrorKind::TimedOut,
                format!("no answer within {}", pretty(limit)),
            ),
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
    /// It failed, and that is allowed.
    forgiven: Option<Refusal>,
    /// Found, clicked, filled or read, also before a failure.
    elements: Option<Vec<Element>>,
    /// The app and the window, where nothing was named.
    place: Option<(String, String)>,
    /// Where a picture is now, and x, y, width and height of what it shows.
    picture: Option<(String, [i64; 4])>,
    /// So many more there are, which one has to scroll to.
    out_of_view: usize,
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
        if let Some(refusal) = &self.forgiven {
            json = json
                .text("last_error", refusal.code.word())
                .text("why", &refusal.why);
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
        if self.out_of_view > 0 {
            json = json.raw("out_of_view", self.out_of_view);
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
    /// When something was last done, or was seen to change.
    acted: Option<Instant>,
    /// The window just before the last lines clicked on a field or wrote into it, if nothing else was
    /// done since, and that field.
    typed: Option<(View, Element)>,
    /// Since when, and for how long, the current line looks.
    tries: Tries,
    /// The clx that runs does not know what is at a point of a page.
    no_hits: bool,
    /// The page that is not complete yet, and since when a line waits for that.
    loading: Option<(String, Instant)>,
    /// It did so for the page of a browser, and in vain.
    waited_for_page: bool,
    pub variables: Variables,
    pub all_ok: bool,
    /// Errors tell the line. At a prompt there is only one.
    pub numbered: bool,
}

/// Where a click goes that is meant for an element.
#[derive(PartialEq)]
enum Hit {
    /// To it.
    Meant,
    /// Only to something that it is in.
    Around,
    /// To something that is called so.
    Other(String),
}

/// What is done to an element.
enum Act<'a> {
    Click(&'a str),
    /// On or off.
    Turn(bool),
    /// Take this from the list that it opens, or is.
    Choose(&'a Pattern),
    /// Let go of something else there.
    Drop,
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
const ADD: [&[&str]; 1] = [&[TO_THE_END]];

impl Act<'_> {
    /// Nothing is left to do.
    fn is_done(&self, element: &Element) -> bool {
        match self {
            Act::Turn(on) => element.is_on() == Some(State::switched(*on)),
            // The name of a menu can be that of an entry, and a text in a field is only typed.
            Act::Choose(entry) => {
                element.role == "PopUpButton" && element.value.is_some() && element.shows(entry)
            }
            _ => false,
        }
    }

    /// Browsers show what somebody wrote into a field before.
    fn can_open_a_list(&self, element: &Element) -> bool {
        let is_plain = |how: &str| how.is_empty() || how.starts_with('x');
        let is_so = match self {
            Act::Type { .. } => true,
            Act::Click(how) => is_plain(how),
            _ => false,
        };
        is_so && is_input(&element.role)
    }

    /// Clicks on it.
    fn touches(&self, element: &Element) -> bool {
        match self {
            Act::Read | Act::Show => false,
            Act::Choose(_) => !HOLDS.contains(&element.role.as_str()),
            _ => true,
        }
    }

    fn fits(&self, element: &Element) -> Result<(), Refusal> {
        if self.is_done(element) {
            return Ok(());
        }
        // One that is out of view is asked about once it can be seen.
        let covered = element.covered && !element.out && self.touches(element);
        let name = element.call();
        let (code, why) = match self {
            Act::Turn(_) if element.is_on().is_none() => (Code::NotSupported, element.no_switch()),
            _ if covered => {
                let what = element.by.as_deref().map(quoted);
                let what = what.unwrap_or("something else".into());
                let why = format!("{name} is covered by {what}, so nothing was done");
                return Err(Refusal::new(Code::Covered, why));
            }
            Act::Click(_) if element.disabled => (Code::Disabled, "is disabled, so not clicked"),
            Act::Turn(_) | Act::Choose(_) if element.disabled => {
                (Code::Disabled, "is disabled, so nothing was done")
            }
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
        Err(Refusal::new(code, format!("{name} {why}")))
    }
}

/// `element` as it is in `view`, with what makes it hard to say whether a click gets to it.
fn noted<'a>(view: &View, element: &'a mut Element) -> &'a mut Element {
    element.seen.is_crowded = view.crowds(element);
    element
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

/// `now` is `before` with `text` put in somewhere, or without one character if `text` is
/// empty. So nothing was selected when it was typed.
fn was_put_in(before: &str, text: &str, now: &str) -> bool {
    let same = before.chars().zip(now.chars()).take_while(|(a, b)| a == b);
    // Where the text begins with what is there anyway, the place can be further left.
    let most: usize = same.map(|(a, _)| a.len_utf8()).sum();
    let mut places = (0..=most).filter(|at| before.is_char_boundary(*at));
    let length = |t: &str| t.len();
    let fits = match text {
        "" => length(now) < length(before),
        _ => length(now) == length(before) + length(text),
    };
    fits && places.any(|at| {
        let (left, right) = before.split_at(at);
        let right = match text {
            "" => right
                .char_indices()
                .nth(1)
                .map_or("", |(next, _)| &right[next..]),
            _ => right,
        };
        now == [left, text, right].concat()
    })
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
            acted: None,
            typed: None,
            tries: Tries::begin(Duration::ZERO),
            no_hits: false,
            loading: None,
            waited_for_page: false,
            variables: Variables::new(),
            all_ok: true,
            numbered: true,
        }
    }

    pub fn steps(&mut self, steps: &[Step]) -> Result<(), Stop> {
        steps.iter().try_for_each(|step| self.step(step))
    }

    pub fn step(&mut self, step: &Step) -> Result<(), Stop> {
        self.tries = Tries::begin(self.settling_for());
        self.tries.patience = step.ending.patience;
        match self.perform(step) {
            // What it says is about the last line that looked at the window.
            Ok(()) if step.what.looks() => self.set_last_error(None),
            Ok(()) => {}
            Err(Stop::Forgiven) => match &step.what {
                // So that it can be used below.
                What::Read { into, .. } => {
                    self.variables.insert(into.clone(), String::new());
                }
                What::Find { .. } => {
                    if let Some(answer) = self.whole_answer(step) {
                        answer.elements.get_or_insert_with(Vec::new);
                    }
                }
                _ => {}
            },
            Err(stop) => return Err(stop),
        }
        Ok(())
    }

    fn perform(&mut self, step: &Step) -> Result<(), Stop> {
        match &step.what {
            What::Open(app) => {
                let app = self.fill_in(step, |known| app.with(known))?;
                let mut left = step.ending.patience;
                loop {
                    let line = format!("open app {} {}ms", for_clx(&app), left.as_millis());
                    let asked = self.link.ask(line.as_bytes())?;
                    self.acted = Some(Instant::now());
                    match asked {
                        Ok(_) => return Ok(()),
                        // It was started, and has no window yet.
                        Err(refusal) if refusal.code == Code::Timeout => {
                            return self.ran_out(step, Refusal::new(Code::NoWindow, refusal.why));
                        }
                        // It runs, and is too busy to come.
                        Err(refusal) if refusal.code == Code::Unclear => {
                            self.again(step, refusal)?;
                            left = self.tries.left(step.ending.patience);
                        }
                        Err(refusal) => return self.fail(step, newer(refusal)),
                    }
                }
            }
            What::Switch(to) => return self.switch(step, to),
            What::Choose { entry, target } => {
                let entry = &self.fill_in(step, |known| entry.naming(known))?;
                return self.act_when_there(step, Which::Uniq, target, &Act::Choose(entry));
            }
            What::Turn { on, which, target } => {
                return self.act_when_there(step, *which, target, &Act::Turn(*on));
            }
            What::Reveal { which, target } => return self.scroll_to(step, *which, target),
            What::Drag { from, to } => return self.drag(step, from, to),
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
                which,
                target,
                into,
            } => {
                let target = self.fill_in(step, |known| target.with(known))?;
                let element = &self.find_for(step, *which, &target, &Act::Read)?[0];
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
            What::Find { all, target } => {
                let target = self.fill_in(step, |known| target.with(known))?;
                let (found, view, far) = loop {
                    match self.list(&target, *all)? {
                        Ok(found) => break found,
                        Err(refusal) => self.again(step, refusal)?,
                    }
                };
                match self.whole_answer(step) {
                    Some(answer) => {
                        answer.elements = Some(found);
                        answer.out_of_view = far.count;
                        answer.partial = view.truncated || far.partly;
                        let everything = target == Target::default();
                        answer.place = everything.then_some((view.app, view.window));
                    }
                    None => {
                        let mut list = view.list(&target, &found);
                        if let Some(far) = far.told() {
                            let _ = write!(list, "# {far}, see `find all`");
                        }
                        self.say(list.trim_end_matches('\n'))?;
                    }
                }
            }
            What::Click { which, target, how } => {
                return self.act_when_there(step, *which, target, &Act::Click(how));
            }
            What::Type {
                which,
                target,
                text,
                append,
            } => {
                let text = &self.fill_in(step, |known| text.with(known))?;
                if !can_be_typed(text) {
                    return self.fail(step, Refusal::new(Code::Refused, NO_TABS));
                }
                let append = *append;
                return self.act_when_there(step, *which, target, &Act::Type { text, append });
            }
            What::Wait(condition) => return self.wait(step, condition),
            What::Assert(condition) if step.ending.patience > Duration::ZERO => {
                return self.wait(step, condition);
            }
            What::Assert(condition) => {
                if let Err(refusal) = self.known(step, &mut condition.clone(), false)? {
                    let condition = self.fill_in(step, |known| condition.with(known))?;
                    let why = |why: &str| format!("{condition} is not true: {why}");
                    return self.fail(step, refusal.told(why));
                }
            }
            What::If {
                condition,
                then,
                otherwise,
            } => {
                let holds = self.comes_true(step, condition)?;
                return self.steps(if holds { then } else { otherwise });
            }
            What::Repeat { times, until, body } => {
                let mut until = until.clone();
                for nth in 0..*times {
                    if let Some(until) = &mut until {
                        if self.known(step, until, true)?.is_ok() {
                            self.has_changed(nth > 0);
                            return Ok(());
                        }
                    }
                    self.steps(body)?;
                }
                if let Some(until) = &mut until {
                    if let Err(no) = self.known(step, until, false)? {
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
        let changes = !line.starts_with(b"w ") && !line.starts_with(b"?");
        // A new line can send a form, and then nothing is as it was before.
        let has_new_line = line.windows(2).any(|two| two == b"\\n");
        let is_text = [&b"k \""[..], b"k '"].iter().any(|k| line.starts_with(k));
        if changes && (!is_text || has_new_line) {
            self.typed = None;
        }
        match self.link.ask(line)? {
            Ok(None) => self.has_changed(changes),
            Ok(Some(data)) => match self.whole_answer(step) {
                Some(answer) => answer.data = Some(data),
                None => self.say(&data)?,
            },
            Err(refusal) => return self.fail(step, refusal),
        }
        Ok(())
    }

    /// The window can still be on the move then.
    fn has_changed(&mut self, yes: bool) {
        if yes {
            self.acted = Some(Instant::now());
        }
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
        let forgiven = step.ending.forgives.does(refusal.code);
        self.give_up(step, refusal, None, forgiven)
    }

    /// The same after a part of it was done, so it is not true that nothing was there.
    fn fail_halfway<T>(&mut self, step: &Step, refusal: Refusal) -> Result<T, Stop> {
        let forgiven = step.ending.forgives == Forgives::All;
        self.give_up(step, refusal, None, forgiven)
    }

    /// `last` is how it was at the end of the time.
    fn ran_out<T>(&mut self, step: &Step, last: Refusal) -> Result<T, Stop> {
        let forgiven = step.ending.forgives.does(last.code);
        let refusal = Refusal::new(Code::Timeout, last.why);
        self.give_up(step, refusal, Some(last.code), forgiven)
    }

    fn give_up<T>(
        &mut self,
        step: &Step,
        refusal: Refusal,
        cause: Option<Code>,
        forgiven: bool,
    ) -> Result<T, Stop> {
        // That the time ran out is nothing new to who gave the time.
        let code = cause.unwrap_or(refusal.code);
        let refusal = match code {
            Code::Ambiguous => refusal.told(|why| format!("{why}{}", step.what.choices())),
            _ => refusal,
        };
        self.set_last_error(Some(code));
        if forgiven {
            if let Some(answer) = self.whole_answer(step) {
                answer.forgiven = Some(Refusal::new(code, refusal.why));
            }
            return Err(Stop::Forgiven);
        }
        let stop = Stop::after(refusal.code);
        self.report(step.line, refusal, cause)?;
        Err(stop)
    }

    /// What `find` prints: what can be seen, or with `all` everything. And how much more there is.
    fn list(&mut self, target: &Target, all: bool) -> Result<Result<Found, Refusal>, Stop> {
        // The name of a row can have been scrolled away, and something can be only like it.
        let look = |run: &mut Self| match all || !target.counts() {
            true => run.with_page(Self::look_beyond),
            false => run.look(),
        };
        let view = match self.awake(look)? {
            Ok(view) => view,
            Err(refusal) => return Ok(Err(refusal)),
        };
        if all || target.counts() {
            let found = view.found(target);
            return Ok(found.map(|found| (found, view, Far::default())));
        }
        let far = Far {
            count: view.count_out_of_view(target),
            partly: view.truncated,
        };
        // What can be seen is never too much for one look.
        if view.truncated {
            if let Ok(view) = self.look()? {
                if let Ok(found) = view.found(target) {
                    return Ok(Ok((found, view, far)));
                }
            }
        }
        Ok(view.seen(target).map(|found| (found, view, far)))
    }

    fn set_last_error(&mut self, code: Option<Code>) {
        let word = code.map_or("", Code::word);
        self.variables.insert(LAST_ERROR.into(), word.into());
    }

    /// Before the next try, or the end of `step` if there is none.
    fn again(&mut self, step: &Step, last: Refusal) -> Result<(), Stop> {
        match last.code.may_pass() && self.tries.pause(step.ending.patience) {
            true => Ok(()),
            false => self.in_vain(step, last),
        }
    }

    /// It was tried for as long as `step` says, and `last` came of it.
    fn in_vain<T>(&mut self, step: &Step, last: Refusal) -> Result<T, Stop> {
        let limit = step.ending.patience;
        if limit.is_zero() || !last.code.may_pass() {
            let hint = match last.code {
                Code::Disabled => "; `timeout 5s` at the end gives it time",
                _ => "",
            };
            return self.fail(step, last.told(|why| format!("{why}{hint}")));
        }
        let why = |why: &str| format!("waited {} in vain: {why}", pretty(limit));
        self.ran_out(step, last.told(why))
    }

    /// The front window as it is now.
    fn look(&mut self) -> Result<Result<View, Refusal>, Stop> {
        self.with_page(|run| run.look_with("? tree"))
    }

    /// The first line in a browser that has just started also waits until that tells about its page.
    fn with_page(
        &mut self,
        look: impl Fn(&mut Self) -> Result<Result<View, Refusal>, Stop>,
    ) -> Result<Result<View, Refusal>, Stop> {
        let start = Instant::now();
        loop {
            let seen = look(self)?;
            let lacks_page = seen.as_ref().is_ok_and(|view| view.lacks_page);
            let is_over = self.waited_for_page || start.elapsed() > LOADS;
            if !lacks_page || is_over || !self.tries.patience.is_zero() {
                self.waited_for_page |= lacks_page && is_over;
                return Ok(seen);
            }
            sleep(PAUSE * 2);
        }
    }

    /// The same, with all that a program tells about what is on, or how a list is sorted.
    fn look_awake(&mut self) -> Result<Result<View, Refusal>, Stop> {
        self.awake(Self::look)
    }

    fn awake(
        &mut self,
        look: impl Fn(&mut Self) -> Result<Result<View, Refusal>, Stop>,
    ) -> Result<Result<View, Refusal>, Stop> {
        let start = Instant::now();
        loop {
            let seen = look(self)?;
            let waking = seen.as_ref().is_ok_and(|view| view.waking);
            if !waking || start.elapsed() > WAKES {
                return Ok(seen);
            }
            sleep(PAUSE * 2);
        }
    }

    /// Also what is out of view.
    fn look_beyond(&mut self) -> Result<Result<View, Refusal>, Stop> {
        Ok(match self.look_with("? tree all")? {
            Ok(mut view) => {
                view.beyond = true;
                Ok(view)
            }
            Err(refusal) if refusal.code == Code::BadLine => {
                Err(Refusal::new(Code::NotSupported, OLDER))
            }
            Err(refusal) => Err(refusal),
        })
    }

    fn look_with(&mut self, question: &str) -> Result<Result<View, Refusal>, Stop> {
        let start = Instant::now();
        let answer = self.link.ask(question.as_bytes())?;
        Ok(match answer {
            Ok(tree) => {
                let view = View::read(&tree.unwrap_or_default(), start);
                self.tries.has_new_page = view.as_ref().is_some_and(|view| view.is_new);
                view.ok_or(Refusal::new(Code::Failed, "clx answered something odd"))
            }
            // An older clx has no code for a window that is just opening, or an app that is
            // just coming.
            Err(Refusal {
                code: Code::Failed,
                why,
                ..
            }) if why.contains("in front") || why.contains("has no window") => {
                Err(Refusal::new(Code::NoWindow, why))
            }
            Err(refusal) => Err(refusal),
        })
    }

    /// Whether one of them holds, and if it does, whether that is sure. What is there is there, but
    /// what is not can be about to come.
    fn judge(&mut self, any: &mut AnyOf) -> Result<(Verdict, bool), Stop> {
        const SURE: (Verdict, bool) = (Verdict::Yes, true);
        let (mut verdicts, mut rest) = (Vec::new(), Vec::new());
        for (at, one) in any.0.iter_mut().enumerate() {
            // Needs no look at the window.
            let Fact::Variable(name, pattern) = &one.fact else {
                rest.push((at, one));
                continue;
            };
            // `$LAST_ERROR` has none at first.
            let value = self.variables.get(name).cloned().unwrap_or_default();
            if pattern.matches(&value) != one.not {
                return Ok(SURE);
            }
            let why = format!("${name} is {}", quoted_whole(&value));
            verdicts.push((at, Verdict::No(Refusal::new(Code::NotTrue, why))));
        }
        if rest.is_empty() {
            return Ok((sum_up(verdicts), true));
        }
        let takes_time = |(_, one): &(usize, &mut Condition)| match &one.fact {
            Fact::Element(_, Some(state)) => state.takes_time(),
            _ => false,
        };
        let seen = match rest.iter().any(takes_time) {
            true => self.look_awake()?,
            false => self.look()?,
        };
        let view = match seen {
            Ok(view) => view,
            Err(refusal) => {
                verdicts.extend(rest.iter().map(|(at, one)| (*at, unseen(one, &refusal))));
                return Ok((sum_up(verdicts), false));
            }
        };
        let judge = |view: &View, one: &mut Condition| {
            if let (Fact::Element(target, _), true) = (&mut one.fact, one.not) {
                view.pin(target);
            }
            view.judge(one)
        };
        let mut parts = Vec::new();
        for (at, one) in rest {
            let verdict = judge(&view, one);
            // How something is can only be told if it is known which one is meant.
            let is_one_of_all = one.is_about_a_state();
            if verdict == Verdict::Yes && !one.not && !is_one_of_all {
                return Ok(SURE);
            }
            let is_missing = view.lacks(one);
            let is_open = is_missing || is_one_of_all;
            parts.push((at, one, verdict, is_missing, is_open));
        }
        self.tries.owes_whole = false;
        // That it is not there is only believed after a look at everything: one can have to scroll
        // to it, and then it is there as well. And there can be another one that is called so.
        let mut open = parts.iter().filter(|(.., is_open)| *is_open);
        let has_to = |(_, one, verdict, ..): &(_, &mut Condition, _, _, _)| {
            one.not || *verdict == Verdict::Yes
        };
        if open.clone().any(has_to) || open.next().is_some() && self.tries.is_whole_due() {
            let whole = self.look_at_all()?;
            // Between two looks one of them can come true, and another one can stop to be so.
            let all = parts.iter_mut().filter(|(_, one, ..)| !one.counts());
            for (_, one, verdict, is_missing, is_open) in all {
                let now = match &whole {
                    Ok(whole) => judge(whole, one),
                    Err(refusal) if *is_open => Verdict::Unclear(refusal.clone()),
                    Err(_) => continue,
                };
                match now {
                    // There is more than one look can take. Then it is the one that can be seen, if
                    // there is one. But nothing is called missing.
                    Verdict::Unclear(why)
                        if why.code == Code::Unclear
                            && !*is_missing
                            && whole.as_ref().is_ok_and(|whole| whole.truncated) => {}
                    Verdict::Yes if !one.not => return Ok(SURE),
                    now => *verdict = now,
                }
            }
        }
        verdicts.extend(parts.into_iter().map(|(at, _, verdict, ..)| (at, verdict)));
        Ok((sum_up(verdicts), false))
    }

    /// The same. But right after something was done, what it has set off can still be on its way.
    /// Until then nobody believes that a thing is not there, or not so.
    fn judge_calmly(&mut self, any: &mut AnyOf) -> Result<Verdict, Stop> {
        loop {
            let settling = self.settling();
            let (verdict, is_sure) = self.judge(any)?;
            let is_final = match &verdict {
                _ if is_sure => true,
                Verdict::Yes | Verdict::No(_) => false,
                Verdict::Unclear(refusal) => !refusal.code.may_pass(),
            };
            if is_final || !settling && !self.tries.owes_whole() {
                return Ok(verdict);
            }
            sleep(PAUSE);
        }
    }

    /// Whether it holds, and why not. Fails the step if that cannot be told. `goes_on`: something
    /// is done if it does not hold, and that can be what answers a question on the page.
    fn known(
        &mut self,
        step: &Step,
        condition: &mut AnyOf,
        goes_on: bool,
    ) -> Result<Result<(), Refusal>, Stop> {
        // The lines of a `repeat` had their own.
        self.tries = Tries::begin(self.settling_for());
        self.tries.patience = step.ending.patience;
        let mut now = self.fill_in(step, |known| condition.with(known))?;
        let verdict = self.judge_calmly(&mut now)?;
        condition.pin_as(&now);
        match verdict {
            Verdict::Yes => Ok(Ok(())),
            Verdict::No(why) => Ok(Err(why)),
            Verdict::Unclear(why) if goes_on && why.hidden => Ok(Err(why)),
            Verdict::Unclear(refusal) => self.fail(step, not_told(refusal, &now)),
        }
    }

    fn wait(&mut self, step: &Step, condition: &AnyOf) -> Result<(), Stop> {
        let condition = &mut self.fill_in(step, |known| condition.with(known))?;
        let limit = step.ending.patience;
        let mut waited = false;
        loop {
            let settling = self.settling();
            let (verdict, is_sure) = self.judge(condition)?;
            let last = match verdict {
                // It can be about to come.
                Verdict::Yes if !is_sure && settling && self.tries.pause(limit) => continue,
                Verdict::Yes => {
                    self.has_changed(waited);
                    // The next line can be a key, and that looks at nothing.
                    if self.tries.has_new_page {
                        sleep(NEW);
                    }
                    return Ok(());
                }
                Verdict::No(refusal) | Verdict::Unclear(refusal) => refusal,
            };
            if !last.code.may_pass() {
                return self.fail(step, last);
            }
            if !self.tries.pause(limit) {
                let vain = format!("waited {} in vain for {condition}", pretty(limit));
                let why = |why: &str| format!("{vain}: {why}");
                return self.ran_out(step, last.told(why));
            }
            waited = true;
        }
    }

    /// Whether it is true before the time is up. Fails the step if that cannot be told.
    fn comes_true(&mut self, step: &Step, condition: &AnyOf) -> Result<bool, Stop> {
        let condition = &mut self.fill_in(step, |known| condition.with(known))?;
        let mut waited = false;
        loop {
            let verdict = self.judge_calmly(condition)?;
            let may_change = match &verdict {
                Verdict::Yes => {
                    self.has_changed(waited);
                    return Ok(true);
                }
                Verdict::No(_) => true,
                Verdict::Unclear(refusal) => refusal.code.may_pass(),
            };
            if may_change && self.tries.pause(step.ending.patience) {
                waited = true;
                continue;
            }
            return match verdict {
                Verdict::Unclear(refusal) => self.fail(step, not_told(refusal, condition)),
                _ => Ok(false),
            };
        }
    }

    fn act_when_there(
        &mut self,
        step: &Step,
        which: Which,
        target: &Target,
        act: &Act,
    ) -> Result<(), Stop> {
        let target = &self.fill_in(step, |known| target.with(known))?;
        let mut missed = 0;
        loop {
            let elements = self.find_for(step, which, target, act)?;
            match self.act(step, target, act, &elements) {
                Err(Stop::Missed(_)) if missed < SCROLLS || self.has_time(step) => missed += 1,
                Err(Stop::Missed(refusal)) => return self.fail(step, refusal),
                done => return done,
            }
        }
    }

    /// What `act` can be done to, all of it, as soon as that is so.
    fn find_for(
        &mut self,
        step: &Step,
        which: Which,
        target: &Target,
        act: &Act,
    ) -> Result<Vec<Element>, Stop> {
        // What the last look has found, and whether it had to be one at everything.
        let (mut before, mut beyond) = (None::<Vec<Element>>, false);
        let (mut waited, mut scrolled) = (false, 0);
        let scrolls = step.what.scrolls();
        let start = Instant::now();
        // Since when it is there.
        let mut since = None;
        loop {
            // Before the look: a slow one must not outlast the question.
            let settling = self.settling();
            let restless = settling || waited;
            let must = beyond && before.is_some();
            let last = match self.find_once(which, target, act, scrolls, must)? {
                Ok((mut elements, view)) => {
                    beyond = view.beyond;
                    let is_done = elements.iter().all(|e| act.is_done(e));
                    match elements.iter().find_map(|e| act.fits(e).err()) {
                        Some(refusal) => {
                            let covered = elements.iter().find(|e| e.covered);
                            if let Some(covered) = covered {
                                if self.put_away(target, covered, &view)? {
                                    continue;
                                }
                            }
                            if covered.is_some_and(|e| e.by_its_own) && start.elapsed() < FADES {
                                sleep(PAUSE);
                                continue;
                            }
                            refusal
                        }
                        None if self.is_loading(&elements, act) => {
                            before = None;
                            sleep(PAUSE);
                            continue;
                        }
                        // A program can be late to say what is on. If the line before has just
                        // switched it on, one more click would switch it off.
                        None if settling && matches!(act, Act::Turn(_)) && !is_done => {
                            before = Some(elements);
                            sleep(PAUSE);
                            continue;
                        }
                        // Right after the last action things can still be on the move, and an app
                        // can be late to say so. And what has just come can still be sliding in.
                        // But some things never stand still.
                        None if restless
                            && before.as_ref() != Some(&elements)
                            && since.get_or_insert_with(Instant::now).elapsed() < MOVES =>
                        {
                            before = Some(elements);
                            sleep(PAUSE);
                            continue;
                        }
                        None if scrolls && elements[0].out && !act.is_done(&elements[0]) => {
                            // To each when it is its turn.
                            if which == Which::All {
                                return Ok(elements);
                            }
                            // It can still come by itself, as a menu does.
                            if self.settling() {
                                sleep(PAUSE);
                                continue;
                            }
                            let element = elements.remove(0);
                            if scrolled < SCROLLS || self.has_time(step) {
                                scrolled += 1;
                                let now = self.bring_up(step, target, element)?;
                                before = now.map(|now| vec![now]);
                                continue;
                            }
                            does_not_stay(&element)
                        }
                        None => match self.what_covers(noted(&view, &mut elements[0]), act)? {
                            None => {
                                let field = &elements[0];
                                match act {
                                    _ if act.can_open_a_list(field) => {
                                        // One click before can have opened it.
                                        let known = self.typed.take();
                                        let known = known.filter(|(_, known)| known.is_one(field));
                                        let new = || (view, field.clone());
                                        self.typed = Some(known.unwrap_or_else(new));
                                    }
                                    // Typing can have opened the list.
                                    Act::Choose(_) => {}
                                    _ => self.typed = None,
                                }
                                return Ok(elements);
                            }
                            // It can be going away.
                            Some(_) if start.elapsed() < FADES => {
                                before = None;
                                sleep(PAUSE);
                                continue;
                            }
                            // Or a bar that stays where it is lies on it, or a box has scrolled it
                            // away and the browser does not say so.
                            Some(refusal) if scrolls && scrolled == 0 => {
                                scrolled = SCROLLS;
                                match self.bring(step, target, elements.remove(0))? {
                                    Ok(now) => {
                                        before = Some(vec![now]);
                                        continue;
                                    }
                                    Err(_) => refusal,
                                }
                            }
                            Some(refusal) => refusal,
                        },
                    }
                }
                Err(refusal) => refusal,
            };
            (before, since) = (None, None);
            self.again(step, last)?;
            waited = true;
        }
    }

    /// One look for what `act` is done to. Of a large page a look at everything takes long, so what
    /// can be seen decides alone if nothing that is out of view could change that: it is what
    /// `target` says and not only like it, there is no name of a row or a list that can have been
    /// scrolled away, and one that can be seen will do. `must`: do not put off the look at
    /// everything.
    fn find_once(
        &mut self,
        which: Which,
        target: &Target,
        act: &Act,
        scrolls: bool,
        must: bool,
    ) -> Result<Result<(Vec<Element>, View), Refusal>, Stop> {
        let seen = match act {
            Act::Turn(_) | Act::Read => self.look_awake()?,
            _ => self.look()?,
        };
        self.tries.owes_whole = false;
        let view = match seen {
            Ok(view) => view,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let has_states = matches!(
            act,
            Act::Type { .. } | Act::Read | Act::Turn(_) | Act::Choose(_)
        );
        if has_states && !view.states {
            return Ok(Err(too_old()));
        }
        // One need not see a thing to read it, and `all` are not only those that can be seen.
        let any = matches!(act, Act::Read) || which == Which::All;
        let there = view.all(target);
        let is_exactly = |there: &Vec<Element>| view.is_exactly(target, there);
        let is_exact = there.as_ref().is_ok_and(is_exactly);
        let found = there.and_then(|there| view.pick_of(there, which, target));
        if target.counts() || !any && target.stands_alone() && is_exact {
            return Ok(found.map(|found| (found, view)));
        }
        let fits = |found: &Vec<Element>| found.iter().all(|e| act.fits(e).is_ok());
        if !must && !found.as_ref().is_ok_and(fits) && !self.tries.is_whole_due() {
            return Ok(found.map(|found| (found, view)));
        }
        let whole = match self.look_at_all()? {
            Ok(whole) => whole,
            Err(refusal) => return Ok(Err(refusal)),
        };
        Ok(match whole.pick_from_all(which, target, any, scrolls) {
            // There is more than one look can take. Then it is the one that can be seen, unless
            // there is a better one among what was read.
            Err(why)
                if why.code == Code::Unclear
                    && whole.truncated
                    && which != Which::All
                    && found.is_ok()
                    && (is_exact || !whole.has_exactly(target)) =>
            {
                found.map(|found| (found, view))
            }
            found => found.map(|found| (found, whole)),
        })
    }

    /// The same as [`Run::look_beyond`], and the line knows how long that took.
    fn look_at_all(&mut self) -> Result<Result<View, Refusal>, Stop> {
        let start = Instant::now();
        let whole = self.look_beyond()?;
        self.tries.whole = Some((Instant::now(), start.elapsed()));
        Ok(whole)
    }

    /// Whether to wait before `act` is done to these: a page shows its buttons before the program
    /// comes that says what they do. A click before that gets to the button, and nothing happens.
    /// And on a page that has only just come a browser can throw it away.
    fn is_loading(&mut self, elements: &[Element], act: &Act) -> bool {
        let is_of_use = |e: &&Element| act.touches(e) && !act.is_done(e);
        let mut pages = elements
            .iter()
            .filter(is_of_use)
            .filter_map(|e| e.loads.as_ref());
        let Some(page) = pages.next() else {
            return false;
        };
        if self.loading.as_ref().is_none_or(|(known, _)| known != page) {
            self.loading = Some((page.clone(), Instant::now()));
        }
        let since = self.loading.as_ref().map(|(_, since)| since.elapsed());
        since.is_some_and(|since| since < LOADS)
    }

    /// Why a click would not get to `element`, though no other window lies on it: something of
    /// the page itself can, and what a box has scrolled away is told by some browsers as if it
    /// were still there. Only the page knows. A link gets the place where a click gets to it.
    fn what_covers(&mut self, element: &mut Element, act: &Act) -> Result<Option<Refusal>, Stop> {
        if element.page.is_none() || !act.touches(element) || act.is_done(element) {
            return Ok(None);
        }
        let middle = match self.what_is_at(element, element.point())? {
            Ok(hit) => hit,
            Err(refusal) => return Ok(Some(refusal)),
        };
        if element.role == "Link" && middle != Hit::Meant {
            for at in element.corners() {
                if self.what_is_at(element, at)? == Ok(Hit::Meant) {
                    element.at = Some(at);
                    return Ok(None);
                }
            }
        }
        let Hit::Other(by) = middle else {
            return Ok(None);
        };
        let why = format!(
            "a click on {} would go to {by}, which is there on the page, so nothing was done. \
             Close that first, or scroll it away",
            element.call()
        );
        Ok(Some(Refusal::new(Code::Covered, why)))
    }

    /// What gets a click there in the place of `element`. Edge and Chrome only guess that, by the
    /// places of things, until the page has answered, and that can be busy. So where there is
    /// something else as well they are asked once more.
    fn what_is_at(
        &mut self,
        element: &Element,
        at: (i64, i64),
    ) -> Result<Result<Hit, Refusal>, Stop> {
        let hit = self.ask_what_is_at(element, at)?;
        if hit == Ok(Hit::Meant) && element.seen.is_crowded && !self.no_hits {
            sleep(ANSWERS);
            return self.ask_what_is_at(element, at);
        }
        Ok(hit)
    }

    fn ask_what_is_at(
        &mut self,
        element: &Element,
        (x, y): (i64, i64),
    ) -> Result<Result<Hit, Refusal>, Stop> {
        let Some(id) = element.id.as_ref().filter(|_| !self.no_hits) else {
            return Ok(Ok(Hit::Meant));
        };
        let answer = match self.link.ask(format!("? hit {id} {x} {y}").as_bytes())? {
            Ok(answer) => Json::parse(&answer.unwrap_or_default()),
            // An older clx does not know the question.
            Err(refusal) if refusal.code == Code::BadLine => {
                self.no_hits = true;
                None
            }
            Err(refusal) if refusal.code == Code::NotSupported => None,
            // It can have gone since the last look.
            Err(refusal) => return Ok(Err(refusal)),
        };
        let told = |key| answer.as_ref().and_then(|answer| answer.get(key));
        Ok(Ok(
            match (told("by").and_then(Json::text), told("around")) {
                (Some(by), _) => Hit::Other(by.to_owned()),
                (None, Some(_)) => Hit::Around,
                (None, None) => Hit::Meant,
            },
        ))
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
        !self.settling_for().is_zero()
    }

    /// The time that `step` gives is not over.
    fn has_time(&self, step: &Step) -> bool {
        !self.tries.left(step.ending.patience).is_zero()
    }

    /// What was done last can have set off something that is still on its way.
    fn settling_for(&self) -> Duration {
        let since = self.acted.map_or(RESTLESS, |at| at.elapsed());
        RESTLESS.saturating_sub(since)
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
        let all = elements.len();
        // Those that no scrolling brings up are said at the end. The others need not wait for it.
        let (mut done, mut unseen) = (0, None);
        'each: for (at, element) in elements.iter().enumerate() {
            let mut missed = 0;
            let refusal = loop {
                let next = match at == 0 && missed == 0 && !element.out {
                    true => Ok(element.clone()),
                    false => self.next_of_all(step, target, act, element)?,
                };
                let next = match next {
                    Ok(next) => next,
                    Err(refusal) => break refusal,
                };
                match self.act_on(step, target, act, &next) {
                    Err(Stop::Missed(refusal)) if done == 0 => {
                        return Err(Stop::Missed(refusal));
                    }
                    Err(Stop::Missed(refusal)) if missed == SCROLLS => break refusal,
                    Err(Stop::Missed(_)) => missed += 1,
                    Err(stop) => return Err(stop),
                    Ok(()) => {
                        self.did(step, &next);
                        done += 1;
                        continue 'each;
                    }
                }
            };
            if refusal.code != Code::OutOfView {
                let why = |why: &str| format!("did {done} of {all}, then stopped: {why}");
                return self.fail_halfway(step, refusal.told(why));
            }
            unseen.get_or_insert(refusal);
        }
        match unseen {
            Some(refusal) if all > 1 => {
                let why = |why: &str| format!("did {done} of {all}: {why}");
                self.fail_halfway(step, refusal.told(why))
            }
            Some(refusal) => self.fail(step, refusal),
            None if all > 1 && matches!(act, Act::Turn(_)) => {
                self.turn_again(step, target, act, elements)
            }
            None => Ok(()),
        }
    }

    /// `element` when it is its turn: as it is now, and in view if something has to be done to it.
    fn next_of_all(
        &mut self,
        step: &Step,
        target: &Target,
        act: &Act,
        element: &Element,
    ) -> Result<Result<Element, Refusal>, Stop> {
        loop {
            let refusal = match self.next_as_it_is(step, target, act, element)? {
                Ok(next) => return Ok(Ok(next)),
                Err(refusal) => refusal,
            };
            // What was done to the one before can have set that off.
            let may_pass = matches!(
                refusal.code,
                Code::Covered | Code::Disabled | Code::NoWindow | Code::Unclear
            );
            if !may_pass || !self.settling() && !self.has_time(step) {
                return Ok(Err(refusal));
            }
            sleep(PAUSE);
        }
    }

    fn next_as_it_is(
        &mut self,
        step: &Step,
        target: &Target,
        act: &Act,
        element: &Element,
    ) -> Result<Result<Element, Refusal>, Stop> {
        let start = Instant::now();
        let mut before = None;
        // Once two looks in a row see the same.
        let next = loop {
            sleep(PAUSE * 2);
            let now = match self.still(target, element)? {
                Ok(now) => now,
                Err(refusal) => return Ok(Err(refusal)),
            };
            if before.as_ref() == Some(&now) || start.elapsed() > SETTLE {
                break now;
            }
            before = Some(now);
        };
        let Some(mut next) = next else {
            let why = format!("{} is gone", element.call());
            return Ok(Err(Refusal::new(Code::NotFound, why)));
        };
        if act.is_done(&next) {
            return Ok(Ok(next));
        }
        if next.out {
            next = match self.bring(step, target, next)? {
                Ok(next) => next,
                Err(refusal) => return Ok(Err(refusal)),
            };
        }
        Ok(match act.fits(&next) {
            Ok(()) => self.what_covers(&mut next, act)?.map_or(Ok(next), Err),
            Err(refusal) => Err(refusal),
        })
    }

    /// One switch can change others, such as the one for all of them. So those that are not so any
    /// more get another turn.
    fn turn_again(
        &mut self,
        step: &Step,
        target: &Target,
        act: &Act,
        elements: &[Element],
    ) -> Result<(), Stop> {
        for is_last in [false, true] {
            sleep(self.settling_for());
            let mut wrong = Vec::new();
            for element in elements {
                let now = self.still(target, element)?.ok().flatten();
                wrong.extend(now.filter(|now| !act.is_done(now)));
            }
            match wrong.first() {
                None => return Ok(()),
                Some(one) if is_last => {
                    let why = format!("clicked, but another one has changed it back: {one}");
                    return self.fail_halfway(step, Refusal::new(Code::NoEffect, why));
                }
                Some(_) => {}
            }
            for element in &wrong {
                let done = match self.next_of_all(step, target, act, element)? {
                    Ok(next) => self.act_on(step, target, act, &next),
                    Err(refusal) => return self.fail_halfway(step, refusal),
                };
                match done {
                    Err(Stop::Missed(refusal)) => return self.fail_halfway(step, refusal),
                    done => done?,
                }
            }
        }
        Ok(())
    }

    /// `element` as it is now, if it still is what `target` names, in view or not. It can have been
    /// scrolled away, or the name of its row, and only a look at everything knows that.
    fn still(
        &mut self,
        target: &Target,
        element: &Element,
    ) -> Result<Result<Option<Element>, Refusal>, Stop> {
        let seen = match self.look()? {
            Ok(view) => view.still(target, element),
            Err(refusal) => return Ok(Err(refusal)),
        };
        if seen.is_some() || target.counts() {
            return Ok(Ok(seen));
        }
        Ok(self.look_beyond()?.map(|view| view.still(target, element)))
    }

    fn act_on(
        &mut self,
        step: &Step,
        target: &Target,
        act: &Act,
        element: &Element,
    ) -> Result<(), Stop> {
        match act {
            Act::Click(how) => {
                let clicked = self.click(step, target, how, element)?;
                clicked.map_err(Stop::Missed)?;
            }
            Act::Type { text, append } => self.type_into(step, target, text, *append, element)?,
            Act::Turn(on) => self.turn(step, target, *on, element)?,
            Act::Choose(entry) => self.choose(step, target, entry, element)?,
            Act::Read | Act::Show | Act::Drop => {}
        }
        Ok(())
    }

    /// Clicks only if it is not so already, and looks whether that did it.
    fn turn(
        &mut self,
        step: &Step,
        target: &Target,
        on: bool,
        element: &Element,
    ) -> Result<(), Stop> {
        let act = Act::Turn(on);
        let mut element = element.clone();
        // One that stands for several things can go from mixed to the wrong side first.
        for nth in 0..2 {
            if act.is_done(&element) {
                return Ok(());
            }
            match self.click(step, target, "", &element)? {
                Ok(()) => {}
                Err(refusal) if nth == 0 => return Err(Stop::Missed(refusal)),
                Err(refusal) => return self.fail_halfway(step, refusal),
            }
            let mixed = element.is_on() == Some(State::Mixed);
            match self.follow(step, target, &element, |now| act.is_done(now))? {
                Ok(_) => return Ok(()),
                // The entry of a menu goes away with it.
                Err(None) if element.role == "MenuItem" => return Ok(()),
                Err(Some(now)) if mixed && now.is_on() != element.is_on() => element = now,
                Err(now) => {
                    let what = element.call();
                    let why = match now {
                        Some(now) => format!("clicked, but {what} is still so: {now}"),
                        None => format!("clicked, but {what} cannot be found any more"),
                    };
                    return self.fail(step, Refusal::new(Code::NoEffect, why));
                }
            }
        }
        let what = element.call();
        let why = format!("clicked twice, but {what} is still so: {element}");
        self.fail(step, Refusal::new(Code::NoEffect, why))
    }

    /// Takes an entry of `list`, which opens for that if it is not open.
    fn choose(
        &mut self,
        step: &Step,
        target: &Target,
        entry: &Pattern,
        list: &Element,
    ) -> Result<(), Stop> {
        let act = Act::Choose(entry);
        if act.is_done(list) {
            return Ok(());
        }
        let now = match self.look_beyond()? {
            Ok(view) => view,
            Err(refusal) => return self.fail(step, refusal),
        };
        // That look can have taken long.
        let seen = list;
        let Some(list) = &now.again(target, list) else {
            let why = format!("{} went away, so nothing was clicked", list.call());
            return self.fail(step, Refusal::new(Code::NoEffect, why));
        };
        if act.is_done(list) {
            return Ok(());
        }
        let is_in_sight = |e: &Element| entry.matches(&e.name) && !e.covered && e.role != list.role;
        // What was typed into a field can have opened its list already.
        let typed = self.typed.take().filter(|(_, field)| field.is_one(list));
        let typed = typed.map(|(before, _)| before);
        let typed = typed.filter(|before| now.choices(list, Some(before)).iter().any(is_in_sight));
        let open = now.choices(list, None).iter().any(is_in_sight);
        let mut before = match typed {
            Some(before) => Some(before),
            None if open || !now.opens(list) => None,
            None if list.out || list.covered || list.disabled || !list.is_at(seen) => {
                let why = format!("{} changed meanwhile, so not clicked", list.call());
                return Err(Stop::Missed(Refusal::new(Code::NoEffect, why)));
            }
            None => {
                let clicked = self.click(step, target, "", list)?;
                clicked.map_err(Stop::Missed)?;
                Some(now)
            }
        };
        let named = Target {
            name: Some(entry.clone()),
            ..Target::default()
        };
        let found = self.entry(step, target, &named, list, &mut before)?;
        let before = before.as_ref();
        let (found, says_by_name) = match found {
            Ok(found) => found,
            Err(refusal) => {
                self.close_list(list, before)?;
                return self.in_vain(step, refusal);
            }
        };
        match &found.id {
            // The program has to take it, where nobody can click it.
            Some(id) if found.out => self.send(step, &format!("pick {id}"))?,
            _ => {
                let Some(aimed) = self.aim(step, &named, &found)? else {
                    let why = format!("{found} went away, so nothing was clicked");
                    return self.fail(step, Refusal::new(Code::NoEffect, why));
                };
                self.click_entry(step, &named, &aimed, (list, before))?;
                // A list that has just opened can miss a click, and it can have moved since.
                let missed = match before {
                    Some(_) => self.not_taken((target, list), (&named, &aimed))?,
                    None => None,
                };
                if let Some(missed) = missed {
                    self.click_entry(step, &named, &missed, (list, before))?;
                    if self.not_taken((target, list), (&named, &missed))?.is_some() {
                        self.close_list(list, before)?;
                        let why = format!("clicked on {found}, but the list is still open");
                        return self.fail(step, Refusal::new(Code::NoEffect, why));
                    }
                }
            }
        }
        // A field can write it in its own way, such as only a part of it.
        let is_about = |value: &str| {
            let (value, name) = (
                value.trim().to_lowercase(),
                found.name.trim().to_lowercase(),
            );
            value.contains(&name) || name.contains(&value)
        };
        // Some lists tell nothing about what was taken: a menu, or a field that is empty again.
        let tells = |now: &Element| match &now.value {
            Some(_) if now.role == "PopUpButton" => true,
            Some(value) if is_input(&now.role) => {
                !value.is_empty() && (now.value == list.value || !is_about(value))
            }
            _ => says_by_name && now.name != list.name,
        };
        let good = |now: &Element| now.shows(entry) || !tells(now);
        // It has a name for that, and that can still come.
        let is_unsure = |now: &Element| says_by_name && now.value.is_none() && !now.shows(entry);
        let start = Instant::now();
        let limit = self.effect_time(step);
        loop {
            let now = self.look()?.ok();
            let now = now.and_then(|view| view.again(target, list));
            let time = start.elapsed();
            match now {
                // The entry of a menu goes away with it.
                None if time > COMPLETE => return Ok(()),
                Some(now) if is_unsure(&now) && time < COMPLETE => sleep(PAUSE),
                // The list fades away, and would catch the next click for as long.
                Some(now) if good(&now) && (!now.covered || time > SETTLE) => return Ok(()),
                Some(now) if time > limit => {
                    let is_so = match (&now.value, &now.name) == (&list.value, &list.name) {
                        true => "it is still",
                        false => "now it is",
                    };
                    let why = format!("clicked on {found}, but {is_so} {now}");
                    return self.fail(step, Refusal::new(Code::NoEffect, why));
                }
                _ => sleep(PAUSE),
            }
        }
    }

    /// If that is not possible any more, the `list` must not stay open.
    fn click_entry(
        &mut self,
        step: &Step,
        named: &Target,
        entry: &Element,
        (list, before): (&Element, Option<&View>),
    ) -> Result<(), Stop> {
        let Err(refusal) = self.click(step, named, "", entry)? else {
            return Ok(());
        };
        self.close_list(list, before)?;
        self.fail_halfway(step, refusal)
    }

    /// Puts the pointer on the entry of a menu. It stands out then, if it is still there: a
    /// menu can move on, and a click would take the one beside it, or what was under it.
    fn aim(
        &mut self,
        step: &Step,
        named: &Target,
        entry: &Element,
    ) -> Result<Option<Element>, Stop> {
        let (mut entry, mut aimed) = (entry.clone(), None);
        let start = Instant::now();
        while entry.role == "MenuItem" && start.elapsed() < AIMS {
            let (x, y) = entry.point();
            if aimed != Some((x, y)) {
                self.send(step, &format!("m to {x} {y}"))?;
                aimed = Some((x, y));
            }
            sleep(PAUSE);
            let Ok(view) = self.look()? else {
                break;
            };
            let Some(now) = view.again(named, &entry) else {
                return Ok(None);
            };
            let is_hit = now.focused && Some(now.point()) == aimed;
            entry = now;
            if is_hit {
                break;
            }
        }
        Ok(Some(entry))
    }

    /// The entry of a list as it is now, if it does not go away soon after a click on it. If one can
    /// choose several of them, it stays, and gets a mark, or `list` shows it.
    fn not_taken(
        &mut self,
        (target, list): (&Target, &Element),
        (named, entry): (&Target, &Element),
    ) -> Result<Option<Element>, Stop> {
        let start = Instant::now();
        let mut last = entry.clone();
        while start.elapsed() < OPENS {
            sleep(PAUSE);
            let Ok(view) = self.look()? else {
                return Ok(None);
            };
            let is_shown = |list: Element| {
                let mut names = named.name.iter();
                names.any(|name| Act::Choose(name).is_done(&list))
            };
            let has_changed =
                |now: &Element| (&now.value, now.selected) != (&entry.value, entry.selected);
            match view.again(named, entry) {
                Some(now) if !has_changed(&now) => last = now,
                _ => return Ok(None),
            }
            if view.again(target, list).is_some_and(is_shown) {
                return Ok(None);
            }
        }
        Ok(Some(last))
    }

    /// A field can open a list of what somebody wrote there before, and that can lie on what
    /// comes next. Puts it away, and says whether there was one. What asks something is no list, and
    /// nobody answers that by accident.
    fn put_away(&mut self, target: &Target, covered: &Element, view: &View) -> Result<bool, Stop> {
        if !covered.by_its_own || self.tries.has_put_away {
            return Ok(false);
        }
        let typed = self.typed.clone();
        let is_list = |now: &View| {
            let has_opened = typed.as_ref().is_some_and(|(before, field)| {
                let was_free = before.again(target, covered).is_some_and(|it| !it.covered);
                was_free && !now.asks_since(before) && !now.opened_for(field, before).is_empty()
            });
            // Or it was there when this script began.
            has_opened || now.has_list_over(covered)
        };
        // It can just have gone, and then something else would get the key.
        if !is_list(view) || !self.look()?.is_ok_and(|now| is_list(&now)) {
            return Ok(false);
        }
        self.typed = None;
        self.tries.has_put_away = true;
        let _ = self.link.ask(b"k esc")?;
        let start = Instant::now();
        self.acted = Some(start);
        while start.elapsed() < SETTLE {
            sleep(PAUSE);
            let now = self.look()?.ok();
            let now = now.and_then(|view| view.again(target, covered));
            if !now.is_some_and(|now| now.covered) {
                break;
            }
        }
        Ok(true)
    }

    /// Puts away what has opened for `list` since `before`, and waits until it is gone: it
    /// would catch the next click.
    fn close_list(&mut self, list: &Element, before: Option<&View>) -> Result<(), Stop> {
        let Some(before) = before else {
            return Ok(());
        };
        let start = Instant::now();
        let mut asked = 0;
        let mut opened: Option<Vec<Element>> = None;
        while start.elapsed() < SETTLE {
            let Ok(now) = self.look()? else {
                break;
            };
            // Only what was there at first: rows that come meanwhile have nothing to do with it.
            let still = match opened.take() {
                Some(mut opened) => {
                    opened.retain(|entry| now.find(entry).is_some());
                    opened
                }
                None => now.opened_for(list, before),
            };
            if still.is_empty() {
                break;
            }
            opened = Some(still);
            // Without a list, Esc would close the window behind it. A Mac can take the first
            // one for the word that was just typed.
            if start.elapsed() >= SETTLE / 3 * asked && asked < 2 {
                let _ = self.link.ask(b"k esc")?;
                self.acted = Some(Instant::now());
                asked += 1;
            }
            sleep(PAUSE);
        }
        Ok(())
    }

    /// The entry of `list` that is called as `named` says, where a click can hit it if that is
    /// possible. And whether `list` is called like one of its entries: then that is the one
    /// that is chosen. `before`: how the window was before the list opened, if it had to. If it was
    /// open already, the click has closed it, and it gets another one.
    fn entry(
        &mut self,
        step: &Step,
        target: &Target,
        named: &Target,
        list: &Element,
        before: &mut Option<View>,
    ) -> Result<Result<(Element, bool), Refusal>, Stop> {
        let start = Instant::now();
        let given = step.ending.patience;
        let limit = SETTLE.max(self.tries.left(given));
        let mut last = None;
        let (mut entries, mut since) = (Vec::new(), start);
        // The text of such a field opens nothing, but what is at its end.
        let mut has_end = before.is_some() && list.role == "ComboBox";
        let mut can_reopen = before.is_some();
        loop {
            sleep(PAUSE);
            let view = match self.look_beyond()? {
                Ok(view) => view,
                Err(refusal) if refusal.code.may_pass() && start.elapsed() < limit => continue,
                Err(refusal) => return Ok(Err(refusal)),
            };
            let now = view.entry(named, list, before.as_ref());
            let names = view.entries(list, before.as_ref());
            let says_by_name = names.contains(&quoted(&list.name));
            let result = |now: Result<Element, _>| Ok(now.map(|entry| (entry, says_by_name)));
            match &now {
                // A list can still be on its way, or not know yet what is possible.
                Ok(entry) if entry.covered || entry.disabled => {}
                Ok(entry) if last.as_ref() != Some(entry) => {}
                Ok(entry) => {
                    let there = self.bring(step, named, entry.clone())?;
                    let stays = |why: &Refusal| {
                        why.code == Code::OutOfView && entry.out && entry.id.is_some()
                    };
                    return result(match there {
                        Err(why) if stays(&why) => Ok(entry.clone()),
                        there => there,
                    });
                }
                Err(refusal) if refusal.code == Code::Ambiguous => return result(now),
                Err(_) => {
                    // Some fields clear themselves there, so only if really nothing came.
                    let patience = OPENS.max(SETTLE.min(given / 2));
                    let is_time = start.elapsed() > patience;
                    let mut list = view.find(list).unwrap_or(list).clone();
                    let known = before.as_ref().filter(|_| is_time);
                    let nothing_came =
                        known.is_some_and(|it| view.elements.iter().all(|e| it.knew(e)));
                    if nothing_came && known.is_some_and(|it| view.has_closed_since(&list, it)) {
                        if std::mem::take(&mut can_reopen) {
                            if let Err(refusal) = self.click(step, target, "", &list)? {
                                return Ok(Err(refusal));
                            }
                            *before = Some(view);
                            continue;
                        }
                    } else if nothing_came && std::mem::take(&mut has_end) {
                        let [x, y, w, h] = list.frame;
                        list.at = Some((x + w - (h / 2).min(w / 2), y + h / 2));
                        if let Err(refusal) = self.click(step, target, "", &list)? {
                            return Ok(Err(refusal));
                        }
                    }
                }
            }
            if names != entries {
                (entries, since) = (names, Instant::now());
            }
            let no_time = self.tries.left(given).is_zero();
            let complete = !entries.is_empty() && since.elapsed() > COMPLETE;
            let is_all = complete || before.is_none() && now.is_err();
            if start.elapsed() > limit || is_all && no_time {
                return result(now.and_then(|entry| {
                    Act::Click("").fits(&entry)?;
                    Ok(entry)
                }));
            }
            last = now.ok();
        }
    }

    /// So long what was done has to show: longer than `step` says if that is very short.
    fn effect_time(&self, step: &Step) -> Duration {
        SETTLE.max(self.tries.left(step.ending.patience))
    }

    /// `scroll to`
    fn scroll_to(&mut self, step: &Step, which: Which, target: &Target) -> Result<(), Stop> {
        let target = &self.fill_in(step, |known| target.with(known))?;
        let (mut before, mut scrolled) = (None, 0);
        loop {
            let restless = self.settling();
            let found = self.look_beyond()?;
            let last = match found.and_then(|view| view.pick(which, target)) {
                Ok(mut found) => {
                    let element = found.remove(0);
                    // What was done last can have set the window in motion, and it only passes by.
                    if restless && before.as_ref() != Some(&element) {
                        before = Some(element);
                        sleep(PAUSE);
                        continue;
                    }
                    if scrolled < SCROLLS || self.has_time(step) {
                        scrolled += 1;
                        if let Some(element) = self.bring_up(step, target, element)? {
                            self.did(step, &element);
                            return Ok(());
                        }
                        continue;
                    }
                    does_not_stay(&element)
                }
                Err(refusal) => refusal,
            };
            self.again(step, last)?;
        }
    }

    /// Scrolls to `element`. `None` if one has to look for it again: the program has made it anew, or
    /// something lies on it that can go away before the time is up.
    fn bring_up(
        &mut self,
        step: &Step,
        target: &Target,
        element: Element,
    ) -> Result<Option<Element>, Stop> {
        match self.bring(step, target, element)? {
            Ok(element) => Ok(Some(element)),
            Err(gone) if gone.code == Code::NotFound => Ok(None),
            Err(refusal) => self.again(step, refusal).map(|()| None),
        }
    }

    /// Why it cannot be seen, if that is so.
    fn what_hides(&mut self, element: &mut Element) -> Result<Option<Refusal>, Stop> {
        if element.out {
            let what = element.call();
            let why = format!("{what} is out of view, and does not come into it with the wheel");
            return Ok(Some(Refusal::new(Code::OutOfView, why)));
        }
        self.what_covers(element, &Act::Click(""))
    }

    /// Scrolls until `element` can be seen. Gives it as it is then.
    fn bring(
        &mut self,
        step: &Step,
        target: &Target,
        mut element: Element,
    ) -> Result<Result<Element, Refusal>, Stop> {
        let Some(mut hidden) = self.what_hides(&mut element)? else {
            return Ok(Ok(element));
        };
        // The program does it itself, if it can.
        if let Some(id) = &element.id {
            let asked = self.link.ask(format!("reveal {id}").as_bytes())?;
            self.acted = Some(Instant::now());
            match asked {
                Ok(_) => {
                    let Some(mut now) = self.follow_beyond(target, &element)? else {
                        return Ok(Err(gone(&element)));
                    };
                    match self.what_hides(&mut now)? {
                        None => return Ok(Ok(now)),
                        Some(refusal) => (element, hidden) = (now, refusal),
                    }
                }
                Err(refusal) if refusal.code == Code::NotSupported => {}
                Err(refusal) => return Ok(Err(refusal)),
            }
        }
        let element = &element;
        // What is in view has only something on it, such as a bar that stays where it is.
        let visible = |element: &Element| {
            let view = if element.out {
                element.view
            } else {
                element.page
            };
            view.filter(|[_, _, w, h]| *w > 0 && *h > 0)
        };
        let Some(mut view) = visible(element) else {
            let what = element.call();
            let why = format!("{what} is out of view, and cannot be scrolled to");
            return Ok(Err(Refusal::new(Code::OutOfView, why)));
        };
        let mut now = element.clone();
        let mut pointer = None;
        let mut around = self.look()?.ok();
        // How far a pixel of the wheel goes. In a menu of a Mac that is a whole entry.
        let mut gain = 1.0;
        let mut stuck = 0;
        let limit = step.ending.patience;
        for _ in 0..TURNS {
            if !limit.is_zero() && self.tries.left(limit).is_zero() {
                break;
            }
            let [x, y, w, h] = view;
            let (cx, cy) = now.centre();
            let upright = cy <= y || cy >= y + h - 1 || !now.out;
            let (far, size) = match upright {
                true => (cy - (y + h / 2), h),
                false => (cx - (x + w / 2), w),
            };
            // What lies on it there lies on the whole page.
            if !now.out && far.abs() < 3 {
                break;
            }
            // The wheel turns what lies under the pointer, and that can be another box within
            // this one. So if nothing moves, it is tried elsewhere.
            let spots = [(8, 8), (1, 8), (15, 8), (8, 2), (8, 14)];
            let spots = spots.map(|(right, down)| (x + w * right / 16, y + h * down / 16));
            let is_taken = |at| around.as_ref().is_some_and(|view| view.takes_the_wheel(at));
            let mut free: Vec<_> = spots.into_iter().filter(|at| !is_taken(*at)).collect();
            if free.is_empty() {
                free.extend(spots);
            }
            let spot = free[(stuck.max(1) - 1).min(free.len() - 1)];
            // The view can grow while it scrolls.
            let is_in = |(px, py)| (x..x + w).contains(&px) && (y..y + h).contains(&py);
            let stays = |at| stuck < 2 && is_in(at) && (at == spot || !is_taken(at));
            if !pointer.is_some_and(stays) {
                self.send(step, &format!("m to {} {}", spot.0, spot.1))?;
                pointer = Some(spot);
            }
            // A little less than what can be seen, so that nothing is skipped.
            let most = (size * 3 / 4).max(1);
            let far = far.clamp(-most, most) as f64;
            let turn = (far.abs() / gain).round().max(1.0);
            let way = match (upright, far > 0.0) {
                (true, true) => "down",
                (true, false) => "up",
                (false, true) => "right",
                (false, false) => "left",
            };
            self.send(step, &format!("scroll {way} {turn}px"))?;
            sleep(PAUSE * 3);
            let seen = match self.look_beyond()? {
                Ok(seen) => seen,
                Err(refusal) => return Ok(Err(refusal)),
            };
            let Some(mut next) = seen.again(target, element) else {
                return Ok(Err(gone(element)));
            };
            if !next.out {
                // It can glide on for a while.
                let Some(mut still) = self.follow_beyond(target, element)? else {
                    return Ok(Err(gone(element)));
                };
                match self.what_hides(&mut still)? {
                    None => return Ok(Ok(still)),
                    Some(refusal) => (next, hidden) = (still, refusal),
                }
            }
            let moved = match upright {
                true => cy - next.centre().1,
                false => cx - next.centre().0,
            } as f64;
            if moved * far > 0.0 {
                gain = (moved.abs() / turn).max(0.2);
            }
            stuck = match moved {
                0.0 => stuck + 1,
                _ => 0,
            };
            if stuck > 3 || stuck > 1 && !next.out {
                break;
            }
            view = visible(&next).unwrap_or(view);
            (now, around) = (next, Some(seen));
        }
        Ok(Err(hidden))
    }

    /// `element`, once it is in view and stands still, or how it is if that takes too long. `None` if
    /// it is gone.
    fn follow_beyond(
        &mut self,
        target: &Target,
        element: &Element,
    ) -> Result<Option<Element>, Stop> {
        let start = Instant::now();
        let (mut before, mut looks) = (None, 0);
        // A look at a large page can take longer than all of that time.
        while start.elapsed() < SETTLE / 2 || looks < 3 {
            sleep(PAUSE);
            let now = self.look_beyond()?.ok();
            let now = now.and_then(|view| view.again(target, element));
            if now.as_ref().is_some_and(|now| !now.out) && now == before {
                return Ok(now);
            }
            (before, looks) = (now, looks + 1);
        }
        Ok(before)
    }

    fn drag(&mut self, step: &Step, from: &Target, to: &Target) -> Result<(), Stop> {
        let ends = [
            self.fill_in(step, |known| from.with(known))?,
            self.fill_in(step, |known| to.with(known))?,
        ];
        let start = Instant::now();
        let [from, to] = loop {
            let mut find = |target, act| {
                let found = self.find_for(step, Which::Uniq, target, act);
                found.map(|mut found| found.remove(0))
            };
            let to = find(&ends[1], &Act::Drop)?;
            let from = find(&ends[0], &Act::Click(""))?;
            let found = [from, to];
            self.point_at(step, found[0].point())?;
            // While one was waited for, the other can have moved.
            let mut stand_still = true;
            for (target, element) in ends.iter().zip(&found) {
                let now = self.still(target, element)?.ok().flatten();
                stand_still &= now.is_some_and(|now| now.is_at(element));
            }
            match stand_still {
                true => break found,
                false if start.elapsed() < self.effect_time(step) => sleep(PAUSE),
                false => {
                    let why = format!("{} or {} keeps moving", found[0], found[1]);
                    return self.fail(step, Refusal::new(Code::NoEffect, why));
                }
            }
        };
        let ((x, y), (to_x, to_y)) = (from.point(), to.point());
        self.send(step, &format!("drag to {x} {y} -> to {to_x} {to_y}"))?;
        self.did(step, &from);
        self.did(step, &to);
        Ok(())
    }

    /// Brings a window to the front. clx looks once, this for as long as it takes.
    fn switch(&mut self, step: &Step, to: &Fact) -> Result<(), Stop> {
        let to = self.fill_in(step, |known| to.with(known))?;
        loop {
            let asked = self.link.ask(format!("switch to {to}").as_bytes())?;
            match asked {
                Ok(_) => {
                    self.acted = Some(Instant::now());
                    return Ok(());
                }
                Err(refusal) => self.again(step, newer(refusal))?,
            }
        }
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
        let answer = loop {
            let mut shown = None;
            let what = match sight {
                Sight::Window => String::new(),
                Sight::Screen => " screen".into(),
                Sight::Part(frame) => part(&frame.map(i64::from)),
                Sight::Element(target) => {
                    let target = self.fill_in(step, |known| target.with(known))?;
                    let element = self
                        .find_for(step, Which::Uniq, &target, &Act::Show)?
                        .remove(0);
                    let what = format!(" window{}", part(&element.frame));
                    shown = Some(element);
                    what
                }
            };
            let refusal = match self.link.ask(format!("? capture{what}").as_bytes())? {
                Ok(answer) => {
                    shown.iter().for_each(|element| self.did(step, element));
                    break answer.unwrap_or_default();
                }
                // An older clx knows only other questions.
                Err(Refusal {
                    code: Code::BadLine | Code::Failed,
                    why,
                    ..
                }) if why.contains("`? tree`") => {
                    let why = "the clx that runs takes no pictures; update CapsLockX";
                    Refusal::new(Code::NotSupported, why)
                }
                Err(refusal) => refusal,
            };
            self.again(step, refusal)?;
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

    /// Where the pointer has to be before the last look at what is there. A press of the button can
    /// have to wait for half a second, so that it does not become a double click with the last one,
    /// and that comes before the look as well.
    fn point_at(&mut self, step: &Step, (x, y): (i64, i64)) -> Result<(), Stop> {
        // `m -5 -5` is a distance.
        let to = if x < 0 || y < 0 { "to " } else { "" };
        self.send(step, &format!("m {to}{x} {y}"))?;
        // An older clx does not know that, and waits after it was told to click.
        let _ = self.link.ask(b"? ready")?;
        Ok(())
    }

    /// The inner error: it has gone or changed since, so nothing was clicked.
    fn click(
        &mut self,
        step: &Step,
        target: &Target,
        how: &str,
        element: &Element,
    ) -> Result<Result<(), Refusal>, Stop> {
        let near = |at: i64, want: i64| (at - want).abs() < 3;
        let mut element = element.clone();
        let mut moved = 0;
        let (x, y) = loop {
            let (x, y) = element.point();
            self.point_at(step, (x, y))?;
            // A hand needs its time, and so does a look at a large page. It must still be there then.
            if element.seen.since.elapsed() <= STALE {
                break (x, y);
            }
            let now = match self.still(target, &element)? {
                Ok(now) => now.filter(|now| !now.disabled && !now.covered && !now.out),
                Err(refusal) => return Ok(Err(refusal)),
            };
            let Some(mut now) = now.filter(|_| moved < SCROLLS) else {
                let why = format!("{} changed meanwhile, so not clicked", element.call());
                return Ok(Err(Refusal::new(Code::NoEffect, why)));
            };
            if let Some(refusal) = self.what_covers(&mut now, &Act::Click(how))? {
                return Ok(Err(refusal));
            }
            let (now_x, now_y) = now.point();
            if near(now_x, x) && near(now_y, y) {
                break (x, y);
            }
            moved += 1;
            element = now;
        };
        // The button goes down wherever the pointer is.
        if let Ok(Some(at)) = self.link.ask(b"? pos")? {
            let is_there = |(at, want): (&str, i64)| at.parse().is_ok_and(|at| near(at, want));
            if !at.split(' ').zip([x, y]).all(is_there) {
                let what = element.call();
                let why = format!(
                    "somebody moved the pointer: it is at {at}, not on {what} at {x} {y}, so \
                     nothing was clicked"
                );
                return self.fail(step, Refusal::new(Code::Interrupted, why));
            }
        }
        self.send(step, format!("click {how}").trim_end())?;
        Ok(Ok(()))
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
        let clicked = self.click(step, target, "", element)?;
        clicked.map_err(Stop::Missed)?;
        let Ok(focused) = self.follow(step, target, element, |now| now.focused)? else {
            let what = element.call();
            let why = format!("{what} did not get the focus, so nothing was typed");
            return self.fail(step, Refusal::new(Code::NoEffect, why));
        };
        // clx tells only the beginning of a very long text, and how long it is.
        let length = |of: &Element| of.length.unwrap_or(of.text().chars().count());
        let before = focused.text().to_owned();
        let (whole, all, ways) = match append {
            true if focused.length.is_some() => (before.clone(), length(&focused), &ADD[..]),
            true => (before.clone() + text, length(&focused), &ADD[..]),
            false => (text.to_owned(), 0, &SELECT_ALL[..]),
        };
        let all = all + text.chars().count();
        // Then it shows nothing that this is in it afterwards.
        let is_in_already = plain(&before) == plain(&whole);
        let is_in = |now: &Element| {
            let same = match now.length {
                Some(_) => whole.starts_with(now.text()) && length(now) == all,
                None => plain(now.text()) == plain(&whole),
            };
            now.focused && same
        };
        // Where a new line sends the text, it would be sent twice.
        let (mut nth, mut once_more) = (0, !append && !text.contains('\n'));
        let now = loop {
            for key in ways[nth] {
                self.send(step, key)?;
            }
            // Chrome can select everything only after the first character has come.
            sleep(if once_more || append {
                PAUSE
            } else {
                PAUSE * 6
            });
            match text {
                "" if append => {}
                "" => self.send(step, "k backspace")?,
                text => self.type_text(step, target, text, element)?,
            }
            let another = nth + 1 < ways.len();
            let nothing_selected = |now: &Element| {
                let is_whole = focused.length.or(now.length).is_none();
                another && now.focused && is_whole && was_put_in(&before, text, now.text())
            };
            let good = |now: &Element| is_in(now) || nothing_selected(now);
            let took_some = |now: &Element| now.focused && now.text() != before;
            if is_in_already {
                sleep(self.settling_for());
            }
            // Edge takes the first key for itself while it shows what was written there before.
            let sent = Instant::now();
            let is_as_before = |now: &Element| {
                let is_first = text.is_empty() && !append && once_more;
                is_first && sent.elapsed() > RESTLESS && now.focused && now.text() == before
            };
            let good = |now: &Element| good(now) || is_as_before(now);
            match self.follow(step, target, element, good)? {
                Ok(now) if is_in(&now) => return Ok(()),
                Ok(now) if is_as_before(&now) => once_more = false,
                Ok(_) => nth += 1,
                Err(Some(now)) if once_more && took_some(&now) => once_more = false,
                Err(last) => break last,
            }
        };
        let now = now.map_or("cannot be found any more".into(), |now| {
            format!("holds {}", shortened(now.text(), quoted_whole))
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
        step: &Step,
        target: &Target,
        element: &Element,
        good: impl Fn(&Element) -> bool,
    ) -> Result<Result<Element, Option<Element>>, Stop> {
        let start = Instant::now();
        let limit = self.effect_time(step);
        // Since when it cannot be found.
        let mut gone = None;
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
            let since = match now {
                Some(_) => None,
                None => Some(gone.unwrap_or_else(Instant::now)),
            };
            gone = since;
            // A menu has closed.
            let left = element.role == "MenuItem" && gone.is_some_and(|at| at.elapsed() > COMPLETE);
            if left || start.elapsed() > limit {
                return Ok(Err(now));
            }
            sleep(PAUSE);
        }
    }

    fn send(&mut self, step: &Step, line: &str) -> Result<(), Stop> {
        let answer = self.link.ask(line.as_bytes())?;
        self.acted = Some(Instant::now());
        match answer {
            Ok(_) => Ok(()),
            Err(refusal) => self.fail(step, newer(refusal)),
        }
    }
}

/// When a line began to look, and when it did so last.
struct Tries {
    start: Instant,
    last: Instant,
    /// So long it tries at least, for what the line before has set off.
    settle: Duration,
    /// The time that the line gives.
    patience: Duration,
    /// When the last look at everything ended, and how long it took.
    whole: Option<(Instant, Duration)>,
    /// The last look should have been one at everything, and was not.
    owes_whole: bool,
    /// So often it looked once more for that after the time was up.
    extra: usize,
    /// In the last look a page had only just come.
    has_new_page: bool,
    /// This line has pressed Esc for a list that lay on something.
    has_put_away: bool,
}

impl Tries {
    fn begin(settle: Duration) -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            settle,
            patience: Duration::ZERO,
            whole: None,
            owes_whole: false,
            extra: 0,
            has_new_page: false,
            has_put_away: false,
        }
    }

    /// Of a large page that takes long, so while a line waits it is done only now and then.
    fn is_whole_due(&mut self) -> bool {
        let since = |(end, took): (Instant, Duration)| end.elapsed() > took * 3;
        self.owes_whole = !self.whole.is_none_or(since);
        !self.owes_whole
    }

    /// Whether one more look is needed before anything is said. That is one at everything.
    fn owes_whole(&mut self) -> bool {
        // What comes and goes all the time could need one more for ever.
        if !std::mem::take(&mut self.owes_whole) || self.extra == EXTRA {
            return false;
        }
        self.extra += 1;
        self.whole = None;
        true
    }

    fn left(&self, limit: Duration) -> Duration {
        limit.max(self.settle).saturating_sub(self.start.elapsed())
    }

    /// Some time before the next look, and a quarter of what the last one took, so that
    /// waiting does not keep the other app busy. `false`, and at once, if `limit` is over.
    fn pause(&mut self, limit: Duration) -> bool {
        let left = self.left(limit);
        if left.is_zero() {
            return self.owes_whole();
        }
        sleep((PAUSE + self.last.elapsed() / 4).min(left));
        self.last = Instant::now();
        true
    }
}

/// What `find` prints, the look that has shown it, and how much more there is.
type Found = (Vec<Element>, View, Far);

/// How much of what is asked for one has to scroll to.
#[derive(Default)]
struct Far {
    count: usize,
    /// There can be more: it was too much for one look.
    partly: bool,
}

impl Far {
    fn told(&self) -> Option<String> {
        match (self.count, self.partly) {
            (0, false) => None,
            (0, true) => Some("there can be more out of view, too much for one look".into()),
            (count, false) => Some(format!("{count} more out of view")),
            (count, true) => Some(format!("{count} more out of view, or even more than that")),
        }
    }
}

fn gone(element: &Element) -> Refusal {
    Refusal::new(Code::NotFound, format!("{} is gone", element.call()))
}

fn does_not_stay(element: &Element) -> Refusal {
    let why = format!("{} does not stay in view", element.call());
    Refusal::new(Code::OutOfView, why)
}

fn not_told(refusal: Refusal, condition: &AnyOf) -> Refusal {
    refusal.told(|why| format!("cannot tell whether {condition}: {why}"))
}

/// What is known of `one` if no window could be looked at, because of `refusal`.
fn unseen(one: &Condition, refusal: &Refusal) -> Verdict {
    // If there is none in front, that one is not either: it may have been the last.
    let is_known = refusal.code == Code::NoWindow && matches!(one.fact, Fact::Window(_));
    let refusal = refusal.clone();
    match one.not {
        _ if !is_known => Verdict::Unclear(refusal),
        true => Verdict::Yes,
        false => Verdict::No(refusal.told(|why| format!("{why}; {}", one.fact.how()))),
    }
}

/// It is enough if one of them holds. If none does, every reason counts, in the order of the line.
fn sum_up(mut verdicts: Vec<(usize, Verdict)>) -> Verdict {
    let (mut whys, mut unclear) = (Vec::new(), Vec::new());
    verdicts.sort_by_key(|(at, _)| *at);
    for (_, verdict) in verdicts {
        match verdict {
            Verdict::Yes => return Verdict::Yes,
            Verdict::No(why) => whys.push(why),
            Verdict::Unclear(why) => {
                unclear.push(why.clone());
                whys.push(why);
            }
        }
    }
    let texts: Vec<_> = whys.iter().map(|why| &why.why[..]).collect();
    // As long as one of them can still come true, it is worth waiting.
    let told_by = |all: &[Refusal]| {
        let may_pass = all.iter().chain(&whys).find(|why| why.code.may_pass());
        let code = may_pass
            .or(all.first())
            .map_or(Code::NotTrue, |why| why.code);
        Refusal::new(code, texts.join("; and "))
    };
    match unclear.is_empty() {
        true => Verdict::No(told_by(&whys)),
        false => Verdict::Unclear(Refusal {
            hidden: unclear.iter().all(|why| why.hidden),
            ..told_by(&unclear)
        }),
    }
}

/// For a line that is right, but that the clx that runs has not learned yet.
fn newer(refusal: Refusal) -> Refusal {
    match refusal.why.contains("unrecognised effect") {
        true => Refusal::new(Code::NotSupported, OLDER),
        false => refusal,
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
