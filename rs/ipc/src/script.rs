//! The lines that `clx-do` understands itself: find, click by name, wait,
//! assert, if, repeat. Everything else goes to clx as it is.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Duration;

/// How long `wait` waits when the line does not say.
const PATIENCE: Duration = Duration::from_secs(5);
/// `repeat` has a limit, and so has the limit.
const MOST_TIMES: u32 = 1000;
/// Blocks inside blocks.
const MOST_DEPTH: usize = 50;

/// One line, or a block with everything up to its `end`.
#[derive(Debug, PartialEq)]
pub struct Step {
    /// Counted from 1.
    pub line: usize,
    /// The line of its `end`, if it is a block.
    pub last: usize,
    pub text: String,
    pub what: What,
}

#[derive(Debug, PartialEq)]
pub enum What {
    /// For clx.
    Send(Vec<u8>),
    Find(Target),
    Click {
        which: Which,
        target: Target,
        /// `r x2`, as clx takes it.
        how: String,
        patience: Duration,
        if_exists: bool,
    },
    Type {
        which: Which,
        target: Target,
        text: Text,
        /// After what is there, instead of in its place.
        append: bool,
        patience: Duration,
        if_exists: bool,
    },
    Wait(Condition, Duration),
    Assert(Condition),
    If {
        condition: Condition,
        then: Vec<Step>,
        otherwise: Vec<Step>,
    },
    Repeat {
        times: u32,
        until: Option<Condition>,
        body: Vec<Step>,
    },
    Print(Text),
    Fail(Text),
    Let(String, Text),
    /// What an element holds, into a variable.
    Read {
        target: Target,
        into: String,
        patience: Duration,
    },
    /// `k` or `retype`, with a text that is put together first.
    Keys(&'static str, Text),
    /// A picture into a file.
    Capture(Sight, Text),
    /// `mode=human kbd=laptop`, for this script only.
    Mode(String),
}

impl Step {
    /// An empty line or a comment.
    pub fn is_remark(&self) -> bool {
        self.text.is_empty() || self.text.starts_with('#')
    }
}

pub type Variables = HashMap<String, String>;

/// Texts and variables, one after the other.
#[derive(Debug, Clone, PartialEq)]
pub struct Text(Vec<Piece>);

#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Plain(String),
    Variable(String),
}

impl Text {
    pub fn with(&self, known: &Variables) -> Result<String, String> {
        let text = |piece: &Piece| match piece {
            Piece::Plain(text) => Ok(text.clone()),
            Piece::Variable(name) => value_of(name, known),
        };
        self.0.iter().map(text).collect()
    }

    fn check(&self, good: impl Fn(&str) -> bool) -> bool {
        self.0
            .iter()
            .all(|p| !matches!(p, Piece::Plain(text) if !good(text)))
    }
}

fn value_of(name: &str, known: &Variables) -> Result<String, String> {
    let value = known.get(name).cloned();
    value.ok_or(format!("${name} has no value yet"))
}

/// What a picture shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Sight {
    /// The front window.
    Window,
    Element(Target),
    /// x, y, width, height
    Part([i32; 4]),
    Screen,
}

/// Which of several matches `click` takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Which {
    Uniq,
    First,
    Last,
    All,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub not: bool,
    pub fact: Fact,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fact {
    App(Pattern),
    Window(Pattern),
    Element(Target, Option<State>),
    /// `$name is "pattern"`
    Variable(String, Pattern),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub role: Option<String>,
    pub name: Option<Pattern>,
    /// The how-manieth of several, from 1.
    pub nth: Option<usize>,
    /// In the same row as this one.
    pub beside: Option<Box<Target>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    On,
    Off,
    /// Of a checkbox that stands for several things: some are on.
    Mixed,
    Ascending,
    Descending,
    Enabled,
    Disabled,
    Focused,
    Value(Pattern),
}

/// A quoted text in which `*` stands for anything.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    source: String,
    /// The texts between the stars. One text: no star.
    parts: Vec<String>,
    /// Then the rest comes from there, once it is known.
    variable: Option<String>,
}

impl Pattern {
    /// `source` is what stands between the quotes.
    fn new(source: &str) -> Self {
        let mut parts = vec![String::new()];
        let mut chars = source.chars();
        while let Some(c) = chars.next() {
            match c {
                '*' => parts.push(String::new()),
                '\\' => parts.last_mut().unwrap().push_str(&escaped(chars.next())),
                c => parts.last_mut().unwrap().push(c),
            }
        }
        Self {
            source: source.to_owned(),
            parts,
            variable: None,
        }
    }

    fn variable(name: String) -> Self {
        Self {
            source: String::new(),
            parts: vec![String::new()],
            variable: Some(name),
        }
    }

    /// A star in a variable is just a star.
    fn with(&self, known: &Variables) -> Result<Self, String> {
        Ok(match &self.variable {
            Some(name) => {
                let source = quoted(&value_of(name, known)?);
                Self::new(&source[1..source.len() - 1])
            }
            None => self.clone(),
        })
    }

    /// For what something is called: many things have no name, and an empty
    /// variable must not pick one of them.
    fn naming(&self, known: &Variables) -> Result<Self, String> {
        match &self.variable {
            Some(name) if value_of(name, known)?.trim().is_empty() => {
                Err(format!("${name} is empty, so it names nothing"))
            }
            _ => self.with(known),
        }
    }

    pub fn matches(&self, text: &str) -> bool {
        let text = text.trim();
        let (first, rest) = self.parts.split_first().unwrap();
        let Some((last, middle)) = rest.split_last() else {
            return text == first.trim();
        };
        let Some(mut text) = text.strip_prefix(first.as_str()) else {
            return false;
        };
        for part in middle {
            match text.find(part.as_str()) {
                Some(at) => text = &text[at + part.len()..],
                None => return false,
            }
        }
        text.ends_with(last.as_str())
    }

    /// The longest text without a star, to look for something similar.
    pub fn gist(&self) -> &str {
        self.parts.iter().max_by_key(|p| p.len()).unwrap()
    }
}

/// `text` as it has to be written between quotes to mean itself.
pub fn quoted(text: &str) -> String {
    quoted_whole(text.trim())
}

/// With the spaces and empty lines around it.
pub fn quoted_whole(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '"' | '\\' | '*' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn escaped(c: Option<char>) -> String {
    match c {
        Some('n') => "\n".into(),
        Some('t') => "\t".into(),
        Some(c @ ('"' | '\'' | '\\' | '*')) => c.into(),
        Some(c) => format!("\\{c}"),
        None => "\\".into(),
    }
}

impl Target {
    pub fn with(&self, known: &Variables) -> Result<Self, String> {
        let beside = self.beside.as_ref().map(|b| b.with(known)).transpose()?;
        Ok(Self {
            role: self.role.clone(),
            name: self.name.as_ref().map(|n| n.naming(known)).transpose()?,
            nth: self.nth,
            beside: beside.map(Box::new),
        })
    }
}

impl Condition {
    pub fn with(&self, known: &Variables) -> Result<Self, String> {
        let fact = match &self.fact {
            Fact::App(name) => Fact::App(name.naming(known)?),
            Fact::Window(name) => Fact::Window(name.naming(known)?),
            Fact::Element(target, Some(State::Value(value))) => {
                Fact::Element(target.with(known)?, Some(State::Value(value.with(known)?)))
            }
            Fact::Element(target, state) => Fact::Element(target.with(known)?, state.clone()),
            Fact::Variable(name, value) => Fact::Variable(name.clone(), value.with(known)?),
        };
        Ok(Self {
            not: self.not,
            fact,
        })
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(name) = &self.variable {
            return write!(f, "${name}");
        }
        write!(f, "\"{}\"", self.source)
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut words = Vec::new();
        words.extend(self.role.clone());
        words.extend(self.name.as_ref().map(|n| n.to_string()));
        words.extend(self.nth.map(|n| format!("#{n}")));
        words.extend(self.beside.as_ref().map(|b| format!("beside {b}")));
        write!(f, "{}", words.join(" "))
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            State::On => write!(f, "on"),
            State::Off => write!(f, "off"),
            State::Mixed => write!(f, "mixed"),
            State::Ascending => write!(f, "ascending"),
            State::Descending => write!(f, "descending"),
            State::Enabled => write!(f, "enabled"),
            State::Disabled => write!(f, "disabled"),
            State::Focused => write!(f, "focused"),
            State::Value(pattern) => write!(f, "value {pattern}"),
        }
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.not {
            write!(f, "not ")?;
        }
        match &self.fact {
            Fact::App(name) => write!(f, "app {name}"),
            Fact::Window(name) => write!(f, "window {name}"),
            Fact::Element(target, None) => write!(f, "{target}"),
            Fact::Element(target, Some(state)) => write!(f, "{target} {state}"),
            Fact::Variable(name, value) => write!(f, "${name} is {value}"),
        }
    }
}

// ── Words of a line ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    /// Without the quotes, escapes still in it.
    Quoted(String),
    /// Without the `$`.
    Variable(String),
}

/// The name in `$name`.
fn variable(word: &str) -> Option<&str> {
    let name = word.strip_prefix('$')?;
    let first = name.chars().next()?;
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (!first.is_ascii_digit() && name.chars().all(fits)).then_some(name)
}

fn tokens(line: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' || c == '\'' {
            // Windows PowerShell drops " from what it hands to a program.
            chars.next();
            let mut text = String::new();
            loop {
                match chars.next() {
                    None => return Err(format!("a closing {c} is missing")),
                    Some(end) if end == c => break,
                    Some('"') => text.push_str("\\\""),
                    Some('\\') => {
                        text.push('\\');
                        text.extend(chars.next());
                    }
                    Some(c) => text.push(c),
                }
            }
            out.push(Token::Quoted(text));
        } else {
            let mut word = String::new();
            while let Some(c) = chars.next_if(|c| !c.is_whitespace() && *c != '"') {
                word.push(c);
            }
            out.push(match variable(&word) {
                Some(name) => Token::Variable(name.to_owned()),
                None => Token::Word(word),
            });
        }
    }
    Ok(out)
}

/// The words that are left of a line.
struct Words(std::iter::Peekable<std::vec::IntoIter<Token>>);

impl Words {
    fn word(&mut self, wanted: &str) -> bool {
        self.0
            .next_if(|t| matches!(t, Token::Word(w) if w == wanted))
            .is_some()
    }

    /// The next word if `read` can make something of it.
    fn read<T>(&mut self, read: impl Fn(&str) -> Option<T>) -> Option<T> {
        let found = match self.0.peek()? {
            Token::Word(word) => read(word)?,
            _ => return None,
        };
        self.0.next();
        Some(found)
    }

    fn quoted(&mut self) -> Option<String> {
        match self.0.next_if(|t| matches!(t, Token::Quoted(_)))? {
            Token::Quoted(text) => Some(text),
            _ => None,
        }
    }

    fn variable(&mut self) -> Option<String> {
        match self.0.next_if(|t| matches!(t, Token::Variable(_)))? {
            Token::Variable(name) => Some(name),
            _ => None,
        }
    }

    /// `"found " $n`
    fn text(&mut self, after: &str) -> Result<Text, String> {
        self.text_as(after, unescape)
    }

    /// The name of a file. `\` is only itself there: `"C:\temp\new.png"` has no tab in it.
    fn file(&mut self, after: &str) -> Result<Text, String> {
        self.text_as(after, |text| text.replace("\\\"", "\"").replace("\\'", "'"))
    }

    fn text_as(&mut self, after: &str, read: fn(&str) -> String) -> Result<Text, String> {
        let mut pieces = Vec::new();
        loop {
            if let Some(text) = self.quoted() {
                pieces.push(Piece::Plain(read(&text)));
            } else if let Some(name) = self.variable() {
                pieces.push(Piece::Variable(name));
            } else if pieces.is_empty() {
                return Err(format!("`{after}` needs a text in quotes"));
            } else {
                return Ok(Text(pieces));
            }
        }
    }

    fn name(&mut self) -> Option<Pattern> {
        let text = self.quoted().map(|text| Pattern::new(&text));
        text.or_else(|| self.variable().map(Pattern::variable))
    }

    fn pattern(&mut self, after: &str) -> Result<Pattern, String> {
        self.name()
            .ok_or(format!("`{after}` needs a name in quotes"))
    }

    fn target(&mut self) -> Result<Target, String> {
        let mut target = self.plain_target()?;
        if self.word("beside") {
            target.beside = Some(Box::new(self.plain_target()?));
        }
        Ok(target)
    }

    fn plain_target(&mut self) -> Result<Target, String> {
        let target = Target {
            role: self.read(|w| role(w).then(|| full_role(w).to_owned())),
            name: self.name(),
            nth: self.read(|w| w.strip_prefix('#')?.parse().ok().filter(|n| *n > 0)),
            beside: None,
        };
        if target.role.is_none() && target.name.is_none() {
            return Err("name an element, such as `Button \"Save\"`".into());
        }
        Ok(target)
    }

    fn condition(&mut self) -> Result<Condition, String> {
        let not = self.word("not");
        let fact = if self.word("app") {
            Fact::App(self.pattern("app")?)
        } else if self.word("window") {
            Fact::Window(self.pattern("window")?)
        } else if self.comes_is() {
            let name = self.variable().expect("just seen");
            self.0.next();
            Fact::Variable(name, self.pattern("is")?)
        } else {
            let target = self.target()?;
            Fact::Element(target, self.state()?)
        };
        Ok(Condition { not, fact })
    }

    /// `$name is`
    fn comes_is(&self) -> bool {
        let mut next = self.0.clone();
        matches!(next.next(), Some(Token::Variable(_)))
            && next.next() == Some(Token::Word("is".into()))
    }

    /// Whether `word` comes before `other`.
    fn comes_first(&self, word: &str, other: &str) -> bool {
        let mut words = self.0.clone().filter_map(|t| match t {
            Token::Word(w) if w == word || w == other => Some(w),
            _ => None,
        });
        words.next().is_some_and(|w| w == word)
    }

    fn state(&mut self) -> Result<Option<State>, String> {
        if self.word("value") {
            return Ok(Some(State::Value(self.pattern("value")?)));
        }
        Ok(self.read(state))
    }

    /// `first Button "Save"`
    fn choice(&mut self) -> Result<(Which, Target), String> {
        let which = self.read(which);
        let target = self.target()?;
        if which.is_some() && target.nth.is_some() {
            return Err("say either `first`, `last`, `all` or `#2`, not both".into());
        }
        Ok((which.unwrap_or(Which::Uniq), target))
    }

    fn if_exists(&mut self) -> Result<bool, String> {
        let there = self.word("if");
        if there && !self.word("exists") && !self.word("exist") {
            return Err("only `if exists` can follow; for more use `if` … `end`".into());
        }
        Ok(there)
    }

    fn end(&mut self) -> Result<(), String> {
        match self.0.next() {
            None => Ok(()),
            Some(Token::Word(word)) => Err(format!(
                "`{word}` is not understood here; names go in {QUOTES}"
            )),
            Some(Token::Quoted(text)) => Err(format!("\"{text}\" is not understood here")),
            Some(Token::Variable(name)) => Err(format!("`${name}` is not understood here")),
        }
    }
}

const QUOTES: &str = match cfg!(windows) {
    true => "'quotes' (Windows PowerShell drops the other kind, \"\")",
    false => "\"quotes\"",
};

fn which(word: &str) -> Option<Which> {
    Some(match word {
        "uniq" => Which::Uniq,
        "first" => Which::First,
        "last" => Which::Last,
        "all" => Which::All,
        _ => return None,
    })
}

fn state(word: &str) -> Option<State> {
    Some(match word {
        "on" => State::On,
        "off" => State::Off,
        "mixed" => State::Mixed,
        "ascending" => State::Ascending,
        "descending" => State::Descending,
        "enabled" => State::Enabled,
        "disabled" => State::Disabled,
        "focused" => State::Focused,
        _ => return None,
    })
}

/// Words that can stand where a role can, so they are no roles.
fn role(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_alphabetic())
        && word.len() > 2
        && state(word).is_none()
        && which(word).is_none()
        && !matches!(
            word,
            "not"
                | "app"
                | "window"
                | "value"
                | "exist"
                | "exists"
                | "until"
                | "with"
                | "into"
                | "beside"
        )
        && button(word).is_none()
}

/// Short words for roles. Only where a role stands, never within a name.
fn full_role(word: &str) -> &str {
    match word.to_ascii_lowercase().as_str() {
        "btn" => "button",
        "chkbox" => "checkbox",
        "txt" => "text",
        _ => word,
    }
}

/// Stands for everything that a text can be typed into.
pub const INPUTBOX: &str = "inputbox";

pub fn is_input(role: &str) -> bool {
    ["TextField", "TextArea", "ComboBox"]
        .iter()
        .any(|input| input.eq_ignore_ascii_case(role))
}

/// What `click` takes besides an element. Must be all that clx knows.
fn button(word: &str) -> Option<String> {
    let times = |w: &str| {
        w.strip_prefix('x')
            .is_some_and(|n| n.parse::<u32>().is_ok())
    };
    let known = matches!(word, "l" | "left" | "r" | "right" | "m" | "middle") || times(word);
    known.then(|| word.to_owned())
}

/// `500ms`, `2.5s`
pub fn duration(word: &str) -> Option<Duration> {
    if let Some(ms) = word.strip_suffix("ms") {
        return ms.parse().ok().map(Duration::from_millis);
    }
    let seconds = word.strip_suffix('s')?.parse().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}

// ── Lines and blocks ─────────────────────────────────────────────────────────

/// Puts lines together to steps.
#[derive(Default)]
pub struct Parser {
    /// How many there were.
    pub line: usize,
    open: Vec<Open>,
    /// A word that nobody knows is a mistake, not a line for clx to refuse later.
    pub picky: bool,
    /// Variables that have been given a value further up.
    pub variables: HashSet<String>,
}

struct Open {
    step: Step,
    in_else: bool,
}

/// What a line does to the structure.
enum Line {
    Step(What),
    Begin(What),
    Else,
    End,
}

/// A line that cannot be understood, and which one.
#[derive(Debug, PartialEq)]
pub struct Mistake {
    pub line: usize,
    pub text: String,
    pub why: String,
}

impl Parser {
    pub fn knowing(known: &Variables) -> Self {
        Self {
            variables: known.keys().cloned().collect(),
            ..Self::default()
        }
    }

    /// A step, once the line completes one.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Option<Step>, Mistake> {
        self.line += 1;
        let line = self.line;
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        // Some programs on Windows write this mark in front of the first line.
        let bytes = bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(bytes);
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim().to_owned();
        let mistake = |why: String| Mistake {
            line,
            text: text.clone(),
            why,
        };
        let step = |what| Step {
            line,
            last: line,
            text: text.clone(),
            what,
        };
        let understood = read(&text).map_err(mistake)?;
        let mut needed = used(&text);
        let given = match &understood {
            Some(Line::Step(What::Let(name, _))) => {
                needed.remove(0);
                Some(name)
            }
            Some(Line::Step(What::Read { into, .. })) => {
                needed.pop();
                Some(into)
            }
            _ => None,
        };
        let unknown = needed.iter().find(|name| !self.variables.contains(*name));
        if let (Some(name), Some(_)) = (unknown, &understood) {
            return Err(mistake(format!(
                "${name} has no value yet; `let ${name} = \"text\"` gives it one"
            )));
        }
        self.variables.extend(given.cloned());
        let done = match understood {
            None => {
                let verb = text.split_whitespace().next().unwrap_or_default();
                let known = verb.is_empty() || verb.starts_with(['#', '?']);
                if self.picky && !known && !FOR_CLX.contains(&verb) {
                    let instead = instead(verb).map(|line| format!("; write {line}"));
                    return Err(mistake(format!(
                        "`{verb}` is no line that clx-do knows{}",
                        instead.unwrap_or_default()
                    )));
                }
                step(What::Send(bytes.to_vec()))
            }
            Some(Line::Step(what)) => step(what),
            Some(Line::Begin(what)) => {
                if self.open.len() >= MOST_DEPTH {
                    return Err(mistake("too many blocks inside each other".into()));
                }
                self.open.push(Open {
                    step: step(what),
                    in_else: false,
                });
                return Ok(None);
            }
            Some(Line::Else) => match self.open.last_mut() {
                Some(open) if !open.in_else && matches!(open.step.what, What::If { .. }) => {
                    open.in_else = true;
                    return Ok(None);
                }
                _ => return Err(mistake("`else` without an open `if`".into())),
            },
            Some(Line::End) => match self.open.pop() {
                Some(open) => Step {
                    last: line,
                    ..open.step
                },
                None => return Err(mistake("`end` without an open `if` or `repeat`".into())),
            },
        };
        let Some(open) = self.open.last_mut() else {
            return Ok(Some(done));
        };
        match &mut open.step.what {
            What::If { otherwise, .. } if open.in_else => otherwise.push(done),
            What::If { then, .. } => then.push(done),
            What::Repeat { body, .. } => body.push(done),
            _ => unreachable!("only blocks are open"),
        }
        Ok(None)
    }

    /// An `if` or `repeat` waits for its `end`.
    pub fn is_open(&self) -> bool {
        !self.open.is_empty()
    }

    pub fn cancel(&mut self) {
        self.open.clear();
    }

    /// No more lines.
    pub fn finish(&mut self) -> Result<(), Mistake> {
        match self.open.pop() {
            None => Ok(()),
            Some(open) => Err(Mistake {
                line: open.step.line,
                text: open.step.text,
                why: "its `end` is missing".into(),
            }),
        }
    }
}

/// The lines that clx performs, as in `core/src/effects.rs`.
pub(crate) const FOR_CLX: [&str; 13] = [
    "k", "retype", "commit", "m", "hover", "md", "mu", "drag", "click", "dbl", "scroll", "w", "cfg",
];

/// What to write for a word that `clx agent` had, or that another tool has.
fn instead(word: &str) -> Option<&'static str> {
    Some(match word.to_ascii_lowercase().as_str() {
        "wf" | "wait_for" | "waituntil" => "`wait text \"Done\" 5s`",
        "press" | "key" | "keys" | "tap" | "hotkey" | "send" | "enter" | "tab" | "escape" => {
            "`k enter`, or `k c-c` for Ctrl+C"
        }
        "write" | "input" | "text" => "`k \"text\"`, or `fill inputbox \"Name\" with \"text\"`",
        "sleep" | "pause" | "delay" => "`w 500ms`",
        "move" | "mouse" | "mousemove" => "`m 400 300`",
        "doubleclick" | "dblclick" => "`click button \"Name\" x2`",
        "rightclick" => "`click button \"Name\" r`",
        "tree" | "snapshot" | "list" | "elements" => "`find`",
        "ocr" => "`? ocr`",
        "screenshot" | "screencapture" | "picture" | "snap" => "`capture to \"name.png\"`",
        "echo" | "say" | "log" => "`print \"text\"`",
        "expect" | "check" => "`assert button \"Name\"`",
        "set" | "var" => "`let $name = \"text\"`",
        "while" | "for" | "loop" => "`repeat 3 until text \"Done\"`, some lines and `end`",
        "resume" => "nothing: only `clx-do --json -` goes on after a failure",
        _ => return None,
    })
}

/// `mode=human kbd=laptop`, for this script only. `None` if it is no such line.
pub fn settings(line: &str) -> Option<Result<String, String>> {
    let first = line.split_once('=').map(|(key, _)| key);
    if !matches!(first, Some("mode" | "speed" | "kbd" | "mousemode")) {
        return None;
    }
    let mut known = Vec::new();
    for setting in line.split_whitespace() {
        // `speed` is another word for `mode`.
        match setting.split_once('=') {
            Some(("mode" | "speed", name @ ("human" | "normal" | "god"))) => {
                known.push(format!("mode={name}"));
            }
            Some(("kbd", "laptop") | ("mousemode", "trackpad")) => known.push(setting.into()),
            _ => {
                return Some(Err(format!(
                    "`{setting}` is not a setting; there are mode=human, mode=normal, mode=god, \
                     kbd=laptop and mousemode=trackpad"
                )))
            }
        }
    }
    Some(Ok(known.join(" ")))
}

/// The variables that are in a line.
pub(crate) fn used(line: &str) -> Vec<String> {
    let tokens = tokens(line).unwrap_or_default().into_iter();
    let name = |token| match token {
        Token::Variable(name) => Some(name),
        _ => None,
    };
    tokens.filter_map(name).collect()
}

/// `name=value`, as after `--let`.
pub fn assignment(text: &str) -> Option<(String, String)> {
    let (name, value) = text.split_once('=')?;
    variable(&format!("${name}")).map(|name| (name.to_owned(), value.to_owned()))
}

/// `None` if the line is for clx.
fn read(line: &str) -> Result<Option<Line>, String> {
    let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let known = [
        "find", "click", "wait", "waitfor", "assert", "if", "else", "end", "repeat", "print",
        "fail", "type", "fill", "let", "read", "capture",
    ];
    if let Some(settings) = settings(line) {
        return Ok(Some(Line::Step(What::Mode(settings?))));
    }
    if let Some(verb) = ["k", "retype"].into_iter().find(|v| *v == verb) {
        // clx reads `k "text"` itself, but knows no variables and no 'text'.
        let single = rest.trim_start().starts_with('\'');
        let names_one = || rest.split_whitespace().any(|word| variable(word).is_some());
        let tokens = match tokens(rest) {
            // clx takes a stray quote for a text, but would type `$name` as it is.
            Err(_) if !single && !names_one() => return Ok(None),
            tokens => tokens?,
        };
        let is_text = |t: &Token| matches!(t, Token::Quoted(_));
        let several = tokens.len() > 1 && tokens.iter().all(is_text);
        let varies = tokens.iter().any(|t| matches!(t, Token::Variable(_)));
        if !single && !several && !varies {
            return Ok(None);
        }
        let mut words = Words(tokens.into_iter().peekable());
        let text = words.text(verb)?;
        words.end()?;
        return Ok(Some(Line::Step(What::Keys(verb, text))));
    }
    if !known.contains(&verb) {
        return Ok(None);
    }
    let mut words = Words(tokens(rest)?.into_iter().peekable());
    let line = match verb {
        "find" if words.0.peek().is_none() => Line::Step(What::Find(Target::default())),
        "find" => Line::Step(What::Find(words.target()?)),
        "click" => {
            let plain = |t: &Token| matches!(t, Token::Word(w) if button(w).is_some());
            if words.0.clone().all(|t| plain(&t)) {
                return Ok(None);
            }
            let (which, target) = words.choice()?;
            let mut how = Vec::new();
            while let Some(word) = words.read(button) {
                how.push(word);
            }
            Line::Step(What::Click {
                which,
                target,
                how: how.join(" "),
                patience: words.read(duration).unwrap_or_default(),
                if_exists: words.if_exists()?,
            })
        }
        "let" => {
            let how = "write `let $name = \"text\"`";
            let name = words.variable().ok_or(how)?;
            if !words.word("=") {
                return Err(how.into());
            }
            Line::Step(What::Let(name, words.text("let")?))
        }
        "read" => {
            if words.word("value") && !words.word("of") {
                return Err("write `read value of inputbox \"Name\" into $name`".into());
            }
            let target = words.target()?;
            let into = match words.word("into") {
                true => words.variable(),
                false => None,
            };
            Line::Step(What::Read {
                target,
                into: into.ok_or("write `read inputbox \"Name\" into $name`")?,
                patience: words.read(duration).unwrap_or_default(),
            })
        }
        "capture" => {
            let sight = match words.0.peek() {
                Some(Token::Word(word)) if word == "to" => Sight::Window,
                Some(Token::Word(word)) if word == "screen" => {
                    words.0.next();
                    Sight::Screen
                }
                Some(Token::Word(word)) if word.parse::<i32>().is_ok() => {
                    let mut numbers = [0; 4];
                    for number in &mut numbers {
                        *number = words.read(|w| w.parse().ok()).ok_or(PART)?;
                    }
                    match numbers {
                        [_, _, w, h] if w > 0 && h > 0 => Sight::Part(numbers),
                        _ => return Err(PART.into()),
                    }
                }
                Some(_) => Sight::Element(words.target()?),
                None => return Err(PICTURE.into()),
            };
            if !words.word("to") {
                return Err(PICTURE.into());
            }
            let file = words.file("to")?;
            if matches!(file.0.last(), Some(Piece::Plain(end)) if !is_picture(end)) {
                return Err(NO_PICTURE.into());
            }
            Line::Step(What::Capture(sight, file))
        }
        "type" | "fill" => {
            let append = verb == "type" && words.comes_first("into", "with");
            let before = match append {
                true => Some(words.text(verb)?),
                false => None,
            };
            if append && !words.word("into") {
                return Err("write `type \"text\" into inputbox \"Name\"`".into());
            }
            let (which, mut target) = words.choice()?;
            let role = target.role.get_or_insert_with(|| INPUTBOX.into());
            if !is_input(role) && !role.eq_ignore_ascii_case(INPUTBOX) {
                return Err(format!("`{verb}` needs an inputbox, not a {role}"));
            }
            let text = match before {
                Some(text) => text,
                None if words.word("with") => words.text("with")?,
                None => return Err("write `fill inputbox \"Name\" with \"text\"`".into()),
            };
            if !text.check(can_be_typed) {
                return Err(NO_TABS.into());
            }
            Line::Step(What::Type {
                which,
                target,
                text,
                append,
                patience: words.read(duration).unwrap_or_default(),
                if_exists: words.if_exists()?,
            })
        }
        "wait" | "waitfor" => {
            let condition = words
                .condition()
                .map_err(|why| format!("{why}. To only pause: `w 500ms`"))?;
            if matches!(condition.fact, Fact::Variable(..)) {
                return Err("a variable does not change while `wait` waits".into());
            }
            let patience = words.read(duration).unwrap_or(PATIENCE);
            Line::Step(What::Wait(condition, patience))
        }
        "assert" => Line::Step(What::Assert(words.condition()?)),
        "if" => Line::Begin(What::If {
            condition: words.condition()?,
            then: Vec::new(),
            otherwise: Vec::new(),
        }),
        "else" => Line::Else,
        "end" => Line::End,
        "repeat" => {
            let times = words
                .read(|w| w.parse().ok())
                .filter(|n| (1..=MOST_TIMES).contains(n))
                .ok_or(format!("say how often, 1 to {MOST_TIMES}: `repeat 3`"))?;
            let until = match words.word("until") {
                true => Some(words.condition()?),
                false => None,
            };
            Line::Begin(What::Repeat {
                times,
                until,
                body: Vec::new(),
            })
        }
        text => {
            let said = words.text(text)?;
            Line::Step(match text {
                "print" => What::Print(said),
                _ => What::Fail(said),
            })
        }
    };
    words.end()?;
    Ok(Some(line))
}

const PICTURE: &str =
    "write `capture to \"name.png\"`, or `capture button \"Save\" to \"name.png\"`";
const PART: &str = "a part is x y width height: `capture 100 200 400 300 to \"name.png\"`";
pub const NO_PICTURE: &str = "a picture is a PNG, so its name has to end in .png";

pub const ODD_NAME: &str = "there is a tab or a new line in the name of the file. In `let`, \
                            write `\\\\` for a backslash";

pub fn is_picture(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".png")
}

pub const NO_TABS: &str = "a tab would leave the field, so it is not typed; use `k tab`";

pub fn can_be_typed(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() && c != '\n')
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push_str(&escaped(chars.next())),
            c => out.push(c),
        }
    }
    out
}
