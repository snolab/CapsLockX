//! The lines that `clx-do` understands itself: those that name an element, wait, decide or
//! repeat. Everything else goes to clx as it is.

use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::time::Duration;

use crate::code::Code;
use crate::compose::plain;
use crate::time::duration;

/// So long a program has to start, if the line does not say. Nothing else has a time by itself.
const START: Duration = Duration::from_secs(15);
/// The variable with the code of what went wrong last, as `not_found`.
pub const LAST_ERROR: &str = "LAST_ERROR";
/// Variables that begin so are only set by clx-do itself, also those of a later version.
const OUR_NAMES: [&str; 2] = ["LAST_", "CLX_"];
/// No line clicks more often.
const MOST_CLICKS: u32 = 1000;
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
    pub ending: Ending,
}

/// What can stand at the end of a line that looks at the window: `timeout 2s if exists`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Ending {
    /// For so long it is tried again. Without any, the line works at once or not at all.
    pub patience: Duration,
    pub forgives: Forgives,
}

/// The failures after which a script goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Forgives {
    #[default]
    None,
    /// `if exists`: what the line names is not there.
    Absence,
    /// `if possible`: whatever went wrong.
    All,
}

impl Forgives {
    pub fn does(self, code: Code) -> bool {
        match self {
            Forgives::None => false,
            Forgives::Absence => code == Code::NotFound,
            // These are about the script itself, or nothing can follow them.
            Forgives::All => !matches!(
                code,
                Code::BadLine | Code::Interrupted | Code::Skipped | Code::NotRunning | Code::Lost
            ),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum What {
    /// For clx.
    Send(Vec<u8>),
    Find {
        /// Also what is out of view.
        all: bool,
        target: Target,
    },
    Click {
        which: Which,
        target: Target,
        /// `r x2`, as clx takes it.
        how: String,
    },
    Type {
        which: Which,
        target: Target,
        text: Text,
        /// After what is there, instead of in its place.
        append: bool,
    },
    /// An entry of a list that opens.
    Choose {
        entry: Pattern,
        target: Target,
    },
    /// A switch, whatever it is now.
    Turn {
        on: bool,
        which: Which,
        target: Target,
    },
    /// `scroll to`: brings into view what is out of it.
    Reveal {
        which: Which,
        target: Target,
    },
    Drag {
        from: Target,
        to: Target,
    },
    /// Brings a program to the front, and starts it if it does not run.
    Open(Text),
    /// Brings a window to the front, or one of a program.
    Switch(Fact),
    Wait(AnyOf),
    Assert(AnyOf),
    If {
        condition: AnyOf,
        then: Vec<Step>,
        otherwise: Vec<Step>,
    },
    Repeat {
        times: u32,
        until: Option<AnyOf>,
        body: Vec<Step>,
    },
    Print(Text),
    Fail(Text),
    Let(String, Text),
    /// What an element holds, into a variable.
    Read {
        which: Which,
        target: Target,
        into: String,
    },
    /// `k`, `retype` or `tell`, with a text that is put together first.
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
    match known.get(name) {
        Some(value) => Ok(value.clone()),
        None if name == LAST_ERROR => Ok(String::new()),
        None => Err(format!("${name} has no value yet")),
    }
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

/// Conditions with `or` between them. It is enough if one holds.
#[derive(Debug, Clone, PartialEq)]
pub struct AnyOf(pub Vec<Condition>);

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

impl What {
    /// It names something on the screen. So it can have an ending, and `$LAST_ERROR` tells how
    /// it went.
    pub fn looks(&self) -> bool {
        matches!(
            self,
            What::Wait(_)
                | What::Find { .. }
                | What::Click { .. }
                | What::Type { .. }
                | What::Choose { .. }
                | What::Turn { .. }
                | What::Reveal { .. }
                | What::Drag { .. }
                | What::Open(_)
                | What::Switch(_)
                | What::Assert(_)
                | What::Read { .. }
                | What::Capture(..)
        )
    }

    /// What the line can take instead of the only one.
    pub fn choices(&self) -> &'static str {
        match self {
            Self::Click { .. } | Self::Type { .. } | Self::Turn { .. } => {
                ", or take `first`, `last` or `all`"
            }
            Self::Read { .. } | Self::Reveal { .. } => ", or take `first` or `last`",
            _ => "",
        }
    }

    /// It scrolls to what it is about. If it needs several things, one of them could push another
    /// out of view.
    pub fn scrolls(&self) -> bool {
        matches!(
            self,
            Self::Click { .. } | Self::Type { .. } | Self::Turn { .. } | Self::Choose { .. }
        )
    }
}

/// The window that `switch to` means, as clx reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place(Fact);

impl Place {
    /// `window "Order*"` or `app "Notes"`
    pub fn read(text: &str) -> Option<Self> {
        let mut words = Words(tokens(text).ok()?.into_iter().peekable());
        let place = words.place().ok()?;
        words.end().ok()?;
        // Whoever sends it knows the variables. An unknown one must not name anything.
        place.with(&Variables::new()).ok().map(Self)
    }

    pub fn fits(&self, app: &str, window: &str) -> bool {
        match &self.0 {
            Fact::App(name) => name.matches(app),
            Fact::Window(name) => name.matches(window),
            _ => false,
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub role: Option<String>,
    pub name: Option<Pattern>,
    /// The how-manieth of several, from 1.
    pub nth: Option<usize>,
    /// In the same row as each of these.
    pub beside: Vec<Target>,
    /// Part of this one, such as a list or a group.
    pub within: Option<Box<Target>>,
    pub near: Near,
}

/// Whether something counts that has only a role like the one that is asked for, see `is_alike`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Near {
    /// If nothing there has exactly the role.
    #[default]
    IfNone,
    Never,
    /// As much as what has exactly the role.
    Always,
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
    /// Marked, as a file or a row.
    Selected,
    Value(Pattern),
}

impl State {
    pub fn switched(on: bool) -> Self {
        match on {
            true => State::On,
            false => State::Off,
        }
    }

    /// Browsers do not tell it at first.
    pub fn takes_time(&self) -> bool {
        matches!(
            self,
            State::On
                | State::Off
                | State::Mixed
                | State::Ascending
                | State::Descending
                | State::Selected
        )
    }
}

/// A quoted text in which `*` stands for anything.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    source: String,
    /// The texts between the stars, as they are compared. One text: no star.
    parts: Vec<String>,
    /// If a variable is in it, `source` and `parts` come from these once that is known.
    pieces: Vec<Piece>,
}

impl Pattern {
    /// `source` is what stands between the quotes.
    fn new(source: &str) -> Result<Self, String> {
        let mut parts = vec![String::new()];
        let mut chars = source.chars();
        while let Some(c) = chars.next() {
            match c {
                '*' => parts.push(String::new()),
                '\\' => parts.last_mut().unwrap().push(escaped(chars.next())?),
                c => parts.last_mut().unwrap().push(c),
            }
        }
        let mut parts: Vec<String> = parts.iter().map(|part| plain(part).into_owned()).collect();
        // Nor do the spaces around a text count.
        parts[0] = parts[0].trim_start().to_owned();
        let last = parts.last_mut().unwrap();
        last.truncate(last.trim_end().len());
        Ok(Self {
            source: source.to_owned(),
            parts,
            pieces: Vec::new(),
        })
    }

    /// `"Page " $n " of *"`
    fn joined(pieces: Vec<Piece>) -> Result<Self, String> {
        // What stands in quotes is looked at now, so that a mistake is found before anything is done.
        for piece in &pieces {
            if let Piece::Plain(source) = piece {
                Self::new(source)?;
            }
        }
        Ok(Self {
            source: String::new(),
            parts: vec![String::new()],
            pieces,
        })
    }

    /// There is a variable in it.
    fn varies(&self) -> bool {
        !self.pieces.is_empty()
    }

    /// A star in a variable is just a star.
    fn with(&self, known: &Variables) -> Result<Self, String> {
        if !self.varies() {
            return Ok(self.clone());
        }
        let source = |piece: &Piece| match piece {
            Piece::Plain(source) => Ok(source.clone()),
            Piece::Variable(name) => value_of(name, known).map(|value| {
                let value = quoted_whole(&value);
                value[1..value.len() - 1].to_owned()
            }),
        };
        let source: Result<String, String> = self.pieces.iter().map(source).collect();
        Self::new(source?.trim())
    }

    /// For what something is called: many things have no name, and an empty
    /// variable must not pick one of them.
    pub fn naming(&self, known: &Variables) -> Result<Self, String> {
        for piece in &self.pieces {
            if let Piece::Variable(name) = piece {
                if value_of(name, known)?.trim().is_empty() {
                    return Err(format!("${name} is empty, so it names nothing"));
                }
            }
        }
        self.with(known)
    }

    pub fn matches(&self, text: &str) -> bool {
        let text = plain(text);
        let text = text.trim();
        let (first, rest) = self.parts.split_first().unwrap();
        let Some((last, middle)) = rest.split_last() else {
            return text == first;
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

    /// Whether a longer text that begins with `text` could match.
    pub fn could_match(&self, text: &str) -> bool {
        let text = plain(text);
        let (text, first) = (text.trim_start(), &self.parts[0][..]);
        first.starts_with(text) || self.parts.len() > 1 && text.starts_with(first)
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
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek();
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '"' | '\\' | '*' => out.extend(['\\', c]),
            // Else it could look like a variable.
            '$' if next.is_some_and(|c| c.is_ascii_alphabetic() || *c == '_') => {
                out.extend(['\\', c]);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What `\n` and the like stand for.
fn escaped(c: Option<char>) -> Result<char, String> {
    Ok(match c {
        Some('n') => '\n',
        Some('t') => '\t',
        Some(c @ ('"' | '\'' | '\\' | '*' | '$')) => c,
        c => {
            let c = c.map_or(String::new(), String::from);
            return Err(format!(
                "`\\{c}` stands for nothing; for a backslash write `\\\\`"
            ));
        }
    })
}

impl Target {
    pub fn with(&self, known: &Variables) -> Result<Self, String> {
        let beside = self.beside.iter().map(|other| other.with(known));
        let within = self.within.as_ref().map(|whole| whole.with(known));
        Ok(Self {
            role: self.role.clone(),
            name: self.name.as_ref().map(|n| n.naming(known)).transpose()?,
            nth: self.nth,
            beside: beside.collect::<Result<_, _>>()?,
            within: within.transpose()?.map(Box::new),
            near: self.near,
        })
    }

    /// Only the very role counts where that was so for `seen`, which is the same with its names
    /// filled in. The next time it can be about another name.
    fn pin_as(&mut self, seen: &Self) {
        if !self.varies() {
            self.near = seen.near;
        }
        for (mine, seen) in self.others_mut().zip(seen.others()) {
            mine.pin_as(seen);
        }
    }

    fn varies(&self) -> bool {
        self.name.as_ref().is_some_and(Pattern::varies) || self.others().any(Target::varies)
    }

    /// It is only `text`, and any will do.
    pub fn is_any_text(&self) -> bool {
        self.name.is_none() && self.is_text()
    }

    pub fn is_text(&self) -> bool {
        let names = ["Text", "StaticText"];
        let role = self.role.as_ref();
        role.is_some_and(|role| names.iter().any(|name| name.eq_ignore_ascii_case(role)))
    }

    /// All that is in or beside something.
    pub fn is_nameless(&self) -> bool {
        self.role.is_none() && self.name.is_none()
    }

    /// Nothing says where it is.
    pub fn stands_alone(&self) -> bool {
        self.beside.is_empty() && self.within.is_none()
    }

    /// What stands after `beside` and `in`.
    fn others(&self) -> impl Iterator<Item = &Target> {
        self.beside.iter().chain(self.within.as_deref())
    }

    pub fn others_mut(&mut self) -> impl Iterator<Item = &mut Target> {
        self.beside.iter_mut().chain(self.within.as_deref_mut())
    }

    /// Has a `#2` in it.
    pub fn counts(&self) -> bool {
        self.nth.is_some() || self.others().any(Target::counts)
    }

    /// ` beside text "tea" in list "Files"`, or nothing.
    pub fn rest(&self) -> String {
        let within = self.within.as_ref().map(|w| format!(" in {w}"));
        let mut within = within.unwrap_or_default();
        let mut rest = String::new();
        for anchor in &self.beside {
            // As it was written: `in` holds for what stands before it.
            if anchor.within.is_none() {
                rest += &std::mem::take(&mut within);
            }
            let alone = Target {
                within: None,
                ..anchor.clone()
            };
            let _ = write!(rest, " beside {alone}");
        }
        rest + &within
    }
}

impl Fact {
    pub fn with(&self, known: &Variables) -> Result<Self, String> {
        Ok(match self {
            Fact::App(name) => Fact::App(name.naming(known)?),
            Fact::Window(name) => Fact::Window(name.naming(known)?),
            Fact::Element(target, Some(State::Value(value))) => {
                Fact::Element(target.with(known)?, Some(State::Value(value.with(known)?)))
            }
            Fact::Element(target, state) => Fact::Element(target.with(known)?, state.clone()),
            Fact::Variable(name, value) => {
                value_of(name, known)?;
                Fact::Variable(name.clone(), value.with(known)?)
            }
        })
    }
}

impl Condition {
    pub fn with(&self, known: &Variables) -> Result<Self, String> {
        Ok(Self {
            not: self.not,
            fact: self.fact.with(known)?,
        })
    }

    /// It is about how something is, such as `checkbox "Wrap" on`. A number is one of those that
    /// can be seen.
    pub fn is_about_a_state(&self) -> bool {
        matches!(&self.fact, Fact::Element(target, Some(_)) if !target.counts())
    }

    /// Has a `#2` in it.
    pub fn counts(&self) -> bool {
        matches!(&self.fact, Fact::Element(target, _) if target.counts())
    }

    /// Goes on with what a look at `seen` has found, which is the same with its names filled in.
    pub fn pin_as(&mut self, seen: &Self) {
        if let (Fact::Element(mine, _), Fact::Element(seen, _)) = (&mut self.fact, &seen.fact) {
            mine.pin_as(seen);
        }
    }
}

impl AnyOf {
    pub fn with(&self, known: &Variables) -> Result<Self, String> {
        let all = self.0.iter().map(|one| one.with(known));
        all.collect::<Result<_, _>>().map(Self)
    }

    pub fn pin_as(&mut self, seen: &Self) {
        for (mine, seen) in self.0.iter_mut().zip(&seen.0) {
            mine.pin_as(seen);
        }
    }

    /// Asks only whether something is there.
    fn is_only_about_being_there(&self) -> bool {
        let is_so = |one: &Condition| {
            let is_state = matches!(one.fact, Fact::Element(_, Some(_)) | Fact::Variable(..));
            !one.not && !is_state
        };
        self.0.iter().all(is_so)
    }

    /// Has one about a variable. That does not change while a line waits.
    fn knows_a_variable(&self) -> bool {
        let is_one = |one: &Condition| matches!(one.fact, Fact::Variable(..));
        self.0.iter().any(is_one)
    }
}

impl fmt::Display for AnyOf {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (at, one) in self.0.iter().enumerate() {
            let or = if at > 0 { " or " } else { "" };
            write!(f, "{or}{one}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.pieces.is_empty() {
            return write!(f, "\"{}\"", self.source);
        }
        let pieces = self.pieces.iter().map(|piece| match piece {
            Piece::Plain(source) => format!("\"{source}\""),
            Piece::Variable(name) => format!("${name}"),
        });
        write!(f, "{}", pieces.collect::<Vec<_>>().join(" "))
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut words = Vec::new();
        words.extend(self.role.clone());
        words.extend(self.name.as_ref().map(|n| n.to_string()));
        words.extend(self.nth.map(|n| format!("#{n}")));
        let all = words.join(" ") + &self.rest();
        write!(f, "{}", all.trim_start())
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
            State::Selected => write!(f, "selected"),
            State::Value(pattern) => write!(f, "value {pattern}"),
        }
    }
}

impl Fact {
    /// What to do if that app or window has to be in front.
    pub fn how(&self) -> String {
        format!("`switch to {self}` brings it there, if it is open")
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.not {
            write!(f, "not ")?;
        }
        write!(f, "{}", self.fact)
    }
}

impl fmt::Display for Fact {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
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

    fn comes(&self, wanted: &str) -> bool {
        matches!(self.0.clone().next(), Some(Token::Word(word)) if word == wanted)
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
        self.text_as(after, |text| {
            Ok(text.replace("\\\"", "\"").replace("\\'", "'"))
        })
    }

    fn text_as(
        &mut self,
        after: &str,
        read: fn(&str) -> Result<String, String>,
    ) -> Result<Text, String> {
        let mut pieces = Vec::new();
        loop {
            if let Some(text) = self.quoted() {
                pieces.push(Piece::Plain(read(&text)?));
            } else if let Some(name) = self.variable() {
                pieces.push(Piece::Variable(name));
            } else if pieces.is_empty() {
                return Err(format!("`{after}` needs a text in quotes"));
            } else {
                return Ok(Text(pieces));
            }
        }
    }

    fn name(&mut self) -> Result<Option<Pattern>, String> {
        let mut pieces = Vec::new();
        loop {
            if let Some(name) = self.variable() {
                pieces.push(Piece::Variable(name));
            } else if let Some(text) = self.quoted() {
                // More likely something has been forgotten between them.
                if matches!(pieces.last(), Some(Piece::Plain(_))) {
                    return Err("two names stand one after the other; is something missing \
                                between them?"
                        .into());
                }
                pieces.push(Piece::Plain(text));
            } else {
                break;
            }
        }
        match &pieces[..] {
            [] => Ok(None),
            [Piece::Plain(text)] => Pattern::new(text).map(Some),
            _ => Pattern::joined(pieces).map(Some),
        }
    }

    fn pattern(&mut self, after: &str) -> Result<Pattern, String> {
        self.name()?
            .ok_or(format!("`{after}` needs a name in quotes"))
    }

    /// `Button "Delete" beside Text "tea" in List "Files"`. `in` is about all that stands before
    /// it: here the text has to be in the list as well.
    fn target(&mut self) -> Result<Target, String> {
        let target = self.plain_target()?;
        self.placed(target)
    }

    /// `target` with what stands behind it: `beside Text "tea" in List "Files"`
    fn placed(&mut self, mut target: Target) -> Result<Target, String> {
        loop {
            if self.word("beside") {
                let mut anchor = self.plain_target()?;
                // What stands in a row is a cell here and a text there. The same words elsewhere
                // in the window must not hide that.
                if anchor.is_text() && anchor.nth.is_none() {
                    anchor.near = Near::Always;
                }
                target.beside.push(anchor);
            } else if self.word("in") {
                if target.within.is_some() {
                    return Err("only one `in` fits: name the nearest thing that it is in".into());
                }
                let whole = Some(Box::new(self.plain_target()?));
                for anchor in &mut target.beside {
                    anchor.within.clone_from(&whole);
                }
                target.within = whole;
            } else {
                return Ok(target);
            }
        }
    }

    fn plain_target(&mut self) -> Result<Target, String> {
        let target = Target {
            role: self.role()?,
            name: self.name()?,
            nth: self.read(|w| w.strip_prefix('#')?.parse().ok().filter(|n| *n > 0)),
            ..Target::default()
        };
        if target.role.is_none() && target.name.is_none() {
            return Err("name an element, such as `Button \"Save\"`".into());
        }
        Ok(target)
    }

    fn role(&mut self) -> Result<Option<String>, String> {
        let word = match self.0.peek() {
            Some(Token::Word(word)) if can_be_role(word) => word.clone(),
            _ => return Ok(None),
        };
        self.0.next();
        role_called(&word).map(Some)
    }

    /// `r x2`, each once.
    fn how(&mut self) -> Result<String, String> {
        let (mut button, mut times) = (None, None);
        while let Some(word) = self.read(click_word) {
            let one = match word.starts_with('x') {
                true => &mut times,
                false => &mut button,
            };
            if let Some(before) = one.replace(word.clone()) {
                return Err(format!("say either `{before}` or `{word}`, not both"));
            }
        }
        let wrong = |word: &String| !is_often(word);
        if times.as_ref().is_some_and(wrong) {
            return Err(format!("click once to {MOST_CLICKS} times: `x2`"));
        }
        let how: Vec<String> = [button, times].into_iter().flatten().collect();
        Ok(how.join(" "))
    }

    /// `app "Notes"` or `window "Tea"`
    fn place(&mut self) -> Result<Fact, String> {
        match () {
            () if self.word("app") => Ok(Fact::App(self.pattern("app")?)),
            () if self.word("window") => Ok(Fact::Window(self.pattern("window")?)),
            () => Err(PLACE.into()),
        }
    }

    fn conditions(&mut self) -> Result<AnyOf, String> {
        let mut all = vec![self.condition()?];
        while self.word("or") {
            all.push(self.condition()?);
        }
        if self.word("and") {
            let how = "there is only `or` between conditions; if both have to hold, write a \
                       line for each, or one `if` within the other";
            return Err(how.into());
        }
        Ok(AnyOf(all))
    }

    fn condition(&mut self) -> Result<Condition, String> {
        let not = self.word("not");
        let names_place = |t: &Token| matches!(t, Token::Word(w) if w == "app" || w == "window");
        let fact = if self.0.peek().is_some_and(names_place) {
            self.place()?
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

    /// `timeout 2s if exists`, each once, in any order. The word `timeout` can be left out.
    fn ending(&mut self) -> Result<(Option<Duration>, Forgives), String> {
        let (mut patience, mut forgives) = (None, Forgives::None);
        loop {
            let is_named = patience.is_none() && self.word("timeout");
            let time = self.read(duration);
            if is_named && time.is_none() {
                return Err("write a time after it: `timeout 2s`".into());
            }
            if time.is_some() {
                if patience.is_some() {
                    return Err("a time is one word, with the larger unit first: `1m30s`".into());
                }
                patience = time;
            } else if forgives == Forgives::None && self.word("if") {
                forgives = match () {
                    () if self.word("exists") => Forgives::Absence,
                    () if self.word("possible") => Forgives::All,
                    () => {
                        let how = "only `if exists` or `if possible` can stand at the end; for \
                                   more use `if` … `end`";
                        return Err(how.into());
                    }
                };
            } else {
                return Ok((patience, forgives));
            }
        }
    }

    /// Nothing is left but an ending.
    fn comes_ending(&self) -> bool {
        match self.0.clone().next() {
            Some(Token::Word(word)) => {
                word == "timeout" || word == "if" || duration(&word).is_some()
            }
            next => next.is_none(),
        }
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

pub(crate) const WHICH: [(&str, Which); 4] = [
    ("uniq", Which::Uniq),
    ("first", Which::First),
    ("last", Which::Last),
    ("all", Which::All),
];

fn which(word: &str) -> Option<Which> {
    let known = WHICH.iter().find(|(name, _)| *name == word);
    known.map(|(_, which)| *which)
}

/// Besides `value "text"`.
pub(crate) const STATES: [(&str, State); 9] = [
    ("on", State::On),
    ("off", State::Off),
    ("mixed", State::Mixed),
    ("ascending", State::Ascending),
    ("descending", State::Descending),
    ("enabled", State::Enabled),
    ("disabled", State::Disabled),
    ("focused", State::Focused),
    ("selected", State::Selected),
];

fn state(word: &str) -> Option<State> {
    let known = STATES.iter().find(|(name, _)| *name == word);
    known.map(|(_, state)| state.clone())
}

/// Not one of the words that can stand where a role can.
fn can_be_role(word: &str) -> bool {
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
                | "exists"
                | "until"
                | "with"
                | "into"
                | "beside"
                | "from"
                | "timeout"
                | "possible"
        )
        && click_word(word).is_none()
}

/// The roles that can be written in any case: what the systems have, and `find` prints.
const ROLES: [&str; 66] = [
    "Browser",
    "BusyIndicator",
    "Button",
    "Cell",
    "CheckBox",
    "ColorWell",
    "Column",
    "ComboBox",
    "DateField",
    "DateTimeArea",
    "Dialog",
    "DisclosureTriangle",
    "DockItem",
    "Document",
    "Drawer",
    "Grid",
    "Group",
    "Handle",
    "Header",
    "HeaderItem",
    "Heading",
    "HelpTag",
    "Image",
    "Incrementor",
    "LayoutArea",
    "LayoutItem",
    "LevelIndicator",
    "Link",
    "List",
    "ListItem",
    "ListMarker",
    "Matte",
    "Menu",
    "MenuBar",
    "MenuButton",
    "MenuItem",
    "Outline",
    "PopUpButton",
    "Popover",
    "ProgressIndicator",
    "RadioButton",
    "RadioGroup",
    "RelevanceIndicator",
    "Row",
    "Ruler",
    "RulerMarker",
    "ScrollArea",
    "ScrollBar",
    "Sheet",
    "Slider",
    "SplitGroup",
    "Splitter",
    "StaticText",
    "StatusBar",
    "Switch",
    "TabGroup",
    "TabItem",
    "Table",
    "Text",
    "TextArea",
    "TextField",
    "TimeField",
    "TitleBar",
    "Toolbar",
    "TreeItem",
    "WebArea",
];

/// The role that `word` names. Every other word in small letters is free for what a later
/// version may need, and a slip of the pen must not look like something that is not there.
fn role_called(word: &str) -> Result<String, String> {
    let small = word.to_ascii_lowercase();
    let known = |role: &&&str| role.eq_ignore_ascii_case(word);
    let ours = ["ValueIndicator", "WindowButton", INPUTBOX];
    if ROLES.iter().chain(&ours).any(|role| known(&role)) {
        return Ok(word.to_owned());
    }
    let short = SHORT.iter().find(|(short, _)| *short == small);
    if let Some((_, role)) = short {
        return Ok((*role).to_owned());
    }
    if matches!(&small[..], "window" | "app") {
        return Err(format!("`{small}` is written in small letters"));
    }
    // As `find` prints it: a program can have roles of its own.
    if word.starts_with(|c: char| c.is_ascii_uppercase()) {
        return Ok(word.to_owned());
    }
    let elsewhere = ELSEWHERE
        .iter()
        .find(|(names, _)| names.contains(&&small[..]));
    let near = || {
        let all = ROLES.iter().map(|role| role.to_ascii_lowercase());
        let near = all.map(|role| (distance(&small, &role), role)).min();
        near.filter(|(far, _)| *far <= 2).map(|(_, role)| role)
    };
    let better = elsewhere.map(|(_, role)| (*role).to_owned()).or_else(near);
    Err(match better {
        Some(role) => format!("`{word}` is no role; write `{role}`"),
        None => format!("`{word}` is no role; `find` prints what there is, such as Button"),
    })
}

/// Short words for roles.
const SHORT: [(&str, &str); 4] = [
    ("btn", "button"),
    ("chkbox", "checkbox"),
    ("txt", "text"),
    ("tab", "tabitem"),
];

/// What others call a role.
const ELSEWHERE: [(&[&str], &str); 13] = [
    (
        &[
            "textbox",
            "input",
            "edit",
            "field",
            "searchbox",
            "searchfield",
        ],
        INPUTBOX,
    ),
    (&["dropdown", "select", "choice", "popup"], "popupbutton"),
    (&["listbox", "listview"], "list"),
    (&["option", "item", "file"], "listitem"),
    (&["tree", "treeview"], "outline"),
    (&["radio"], "radiobutton"),
    (&["toggle", "togglebutton"], "checkbox"),
    (&["img", "icon", "picture"], "image"),
    (&["hyperlink", "anchor"], "link"),
    (&["label", "statictext", "paragraph"], "text"),
    (&["progressbar", "progress"], "progressindicator"),
    (&["spinbutton", "spinner", "stepper"], "incrementor"),
    (&["columnheader", "column_header"], "headeritem"),
];

/// How many letters have to be put in, taken out or changed to make one word of the other.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut above = i;
        row[0] = i + 1;
        for (j, y) in b.bytes().enumerate() {
            let here = (above + usize::from(x != y)).min(row[j].min(row[j + 1]) + 1);
            above = std::mem::replace(&mut row[j + 1], here);
        }
    }
    row[b.len()]
}

/// Programs and systems disagree about what these are. So each stands for the others too, if
/// nothing that is called so has exactly that role.
const ALIKE: [&[&str]; 9] = [
    &[
        "Text",
        "Heading",
        "ListItem",
        "Row",
        "Cell",
        "TreeItem",
        "HeaderItem",
    ],
    // The entries of an open list.
    &["MenuItem", "ListItem"],
    &["Button", "MenuButton"],
    &["PopUpButton", "ComboBox", "MenuButton"],
    &["CheckBox", "Switch"],
    &["TabItem", "RadioButton"],
    &["TextField", "TextArea", "ComboBox"],
    &["Dialog", "Sheet", "Group"],
    // To Safari a list without bullets is only a group.
    &["List", "Table", "Outline", "Group"],
];

/// These stand for the others too, but not the other way round: a checkbox is no button that one
/// could look for by that word.
const ALSO: [(&[&str], &[&str]); 2] = [
    // One can open a menu, stay pressed, fold something out, or sort a column.
    (
        &["Button", "MenuButton"],
        &[
            "PopUpButton",
            "CheckBox",
            "DisclosureTriangle",
            "HeaderItem",
        ],
    ),
    // Only macOS tells the text on it.
    (&["Text"], &["Link"]),
];

/// Whether something with the role `other` can be what `role` means.
pub fn is_alike(role: &str, other: &str) -> bool {
    let is_in = |roles: &[&str]| roles.iter().any(|it| it.eq_ignore_ascii_case(role));
    let each = ALIKE.iter().map(|alike| (*alike, *alike));
    let mut all = each.chain(ALSO).filter(|(means, _)| is_in(means));
    all.any(|(_, alike)| alike.contains(&other))
}

/// Stands for everything that a text can be typed into.
pub const INPUTBOX: &str = "inputbox";

pub fn is_input(role: &str) -> bool {
    ["TextField", "TextArea", "ComboBox"]
        .iter()
        .any(|input| input.eq_ignore_ascii_case(role))
}

/// What `click` takes besides an element: a button, or how often. Must be all that clx knows.
fn click_word(word: &str) -> Option<String> {
    let is_button = matches!(word, "l" | "left" | "r" | "right" | "m" | "middle");
    (is_button || says_how_often(word)).then(|| word.to_owned())
}

/// `x` and a number, whether so many are possible or not.
fn says_how_often(word: &str) -> bool {
    let times = word.strip_prefix('x').unwrap_or_default();
    !times.is_empty() && times.bytes().all(|c| c.is_ascii_digit())
}

/// `x2`
fn is_often(word: &str) -> bool {
    let times = word.strip_prefix('x').and_then(|n| n.parse().ok());
    times.is_some_and(|times: u32| (1..=MOST_CLICKS).contains(&times))
}

// ── Lines and blocks ─────────────────────────────────────────────────────────

/// Puts lines together to steps.
#[derive(Default)]
pub struct Parser {
    /// How many there were.
    pub line: usize,
    open: Vec<Open>,
    /// Variables that have been given a value further up.
    pub variables: HashSet<String>,
}

struct Open {
    step: Step,
    in_else: bool,
}

/// What a line does to the structure.
enum Line {
    Step(What, Ending),
    Begin(What, Ending),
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

    /// For the same lines from the start, with all variables that they have.
    pub fn again(self) -> Self {
        Self {
            variables: self.variables,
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
        let step = |what, ending| Step {
            line,
            last: line,
            text: text.clone(),
            what,
            ending,
        };
        let understood = read(&text).map_err(mistake)?;
        let mut needed = used(&text);
        let given = match &understood {
            Some(Line::Step(What::Let(name, _), _)) => {
                needed.remove(0);
                Some(name)
            }
            Some(Line::Step(What::Read { into, .. }, _)) => {
                needed.pop();
                Some(into)
            }
            _ => None,
        };
        if let Some(name) = given.filter(|name| is_ours(name)) {
            let [last, clx] = OUR_NAMES;
            let why =
                format!("${name} is for clx-do itself, as all that begin with {last} or {clx}");
            return Err(mistake(why));
        }
        let is_known = |name: &String| name == LAST_ERROR || self.variables.contains(name);
        let is_meant = |name: &&String| is_known(name) || is_ours(name);
        if let Some(name) = in_quotes(&text).iter().find(is_meant) {
            let why = format!(
                "within quotes, `${name}` is not the variable. It goes outside of them: `\"text \" \
                 ${name}`"
            );
            // In the name of a picture a backslash is only a backslash.
            let is_picture = text.starts_with("capture");
            return Err(mistake(match is_picture {
                true => why,
                false => format!("{why}. `\\${name}` is just these characters"),
            }));
        }
        let unknown = needed.iter().find(|name| !is_known(name));
        if let (Some(name), Some(_)) = (unknown, &understood) {
            return Err(mistake(match is_ours(name) {
                true => format!("clx-do has no ${name}, only ${LAST_ERROR}"),
                false => format!("${name} has no value yet; `let ${name} = \"text\"` gives it one"),
            }));
        }
        self.variables.extend(given.cloned());
        let done = match understood {
            None => {
                let verb = text.split_whitespace().next().unwrap_or_default();
                let known = verb.is_empty() || verb.starts_with(['#', '?']);
                if !known && !FOR_CLX.contains(&verb) {
                    let instead = instead(verb).map(|line| format!("; write {line}"));
                    return Err(mistake(format!(
                        "`{verb}` is no line that clx-do knows{}",
                        instead.unwrap_or_default()
                    )));
                }
                if ends_in_vain(&text) {
                    return Err(mistake(NOT_THERE.into()));
                }
                crate::effect::check(&text).map_err(mistake)?;
                step(What::Send(bytes.to_vec()), Ending::default())
            }
            Some(Line::Step(what, ending)) => step(what, ending),
            Some(Line::Begin(what, ending)) => {
                if self.open.len() >= MOST_DEPTH {
                    return Err(mistake("too many blocks inside each other".into()));
                }
                self.open.push(Open {
                    step: step(what, ending),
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

/// The first words of the lines that clx performs. It has some more that only clx-do writes, see
/// [`crate::effect::VERBS`].
pub(crate) const FOR_CLX: [&str; 14] = [
    "k", "retype", "commit", "m", "hover", "md", "mu", "drag", "click", "dbl", "scroll", "w",
    "tell", "cfg",
];

/// The first words of the lines that are understood here.
pub(crate) const VERBS: [&str; 25] = [
    "find", "click", "choose", "turn", "fill", "type", "read", "scroll", "drag", "open", "switch",
    "capture", "wait", "waitfor", "assert", "if", "else", "end", "repeat", "let", "print", "fail",
    "tell", "k", "retype",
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
        "echo" | "say" | "log" => "`print \"text\"`, or `tell \"text\"` for the user",
        "notify" | "message" | "note" | "alert" => "`tell \"text\"`",
        "expect" => "`assert button \"Name\"`",
        "select" | "pick" | "selectoption" => "`choose \"Entry\" in popupbutton \"Name\"`",
        "check" | "uncheck" | "toggle" => "`turn on checkbox \"Name\"`, or `turn off …`",
        "launch" | "start" | "run" => "`open app \"Name\"`",
        "activate" | "focus" | "raise" => "`switch to window \"Title\"`",
        "scrollintoview" | "scroll_to" | "scrollto" | "reveal" => "`scroll to button \"Name\"`",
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

/// What looks like a variable within the quotes of a line.
fn in_quotes(line: &str) -> Vec<String> {
    let mut names = Vec::new();
    if line.starts_with('#') {
        return names;
    }
    let mut is_file = false;
    for token in tokens(line).unwrap_or_default() {
        let Token::Quoted(text) = token else {
            is_file |= line.starts_with("capture") && token == Token::Word("to".into());
            continue;
        };
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && !is_file {
                chars.next();
            }
            if c == '$' {
                let mut word = String::from(c);
                let is_part = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
                word.extend(std::iter::from_fn(|| chars.next_if(is_part)));
                names.extend(variable(&word).map(str::to_owned));
            }
        }
    }
    names
}

/// `name=value`, as after `--let`.
pub fn assignment(text: &str) -> Option<(String, String)> {
    let (name, value) = text.split_once('=')?;
    let good = variable(&format!("${name}")).is_some() && !is_ours(name);
    good.then(|| (name.to_owned(), value.to_owned()))
}

fn is_ours(name: &str) -> bool {
    OUR_NAMES.iter().any(|ours| name.starts_with(ours))
}

/// Whether a line for clx has an ending that only lines for clx-do can have.
fn ends_in_vain(line: &str) -> bool {
    let tokens = tokens(line).unwrap_or_default();
    let is = |t: &Token, word: &str| matches!(t, Token::Word(w) if w == word);
    match &tokens[..] {
        [.., before, last] if is(before, "if") => is(last, "exists") || is(last, "possible"),
        [.., before, Token::Word(time)] => is(before, "timeout") && duration(time).is_some(),
        _ => false,
    }
}

/// The endings that fit `what`, with the time that such a line has by itself.
fn ending_of(what: &What, given: (Option<Duration>, Forgives)) -> Result<Ending, String> {
    let (patience, forgives) = given;
    let time = match what {
        What::Wait(_) if patience.is_none() => return Err(HOW_LONG.into()),
        What::Open(_) => START,
        What::Wait(_)
        | What::Find { .. }
        | What::Click { .. }
        | What::Type { .. }
        | What::Choose { .. }
        | What::Turn { .. }
        | What::Reveal { .. }
        | What::Drag { .. }
        | What::Switch(_)
        | What::Assert(_)
        | What::Read { .. }
        | What::Capture(..) => Duration::ZERO,
        What::If { condition, .. } => match forgives {
            _ if patience.is_some() && condition.knows_a_variable() => {
                return Err(CONSTANT.into());
            }
            Forgives::None => Duration::ZERO,
            _ => return Err("an `if` has an `else` for that".into()),
        },
        _ if given == (None, Forgives::None) => Duration::ZERO,
        What::Repeat { .. } => {
            return Err("a `repeat` ends after so many times, and has no other ending".into())
        }
        _ => return Err(NOT_THERE.into()),
    };
    if let (What::Assert(condition), Some(_)) = (what, patience) {
        if condition.knows_a_variable() {
            return Err(CONSTANT.into());
        }
    }
    if let (What::Assert(condition), Forgives::Absence) = (what, forgives) {
        if condition.is_only_about_being_there() {
            return Err(NEVER_FAILS.into());
        }
    }
    Ok(Ending {
        patience: patience.unwrap_or(time),
        forgives,
    })
}

const NOT_THERE: &str = "`timeout`, `if exists` and `if possible` are for lines that name an \
                         element, an app or a window";
const CONSTANT: &str = "a variable does not change while a line waits";
const NEVER_FAILS: &str =
    "with `if exists` this `assert` says nothing: it goes on whether that is \
                           there or not. Leave the ending out, or write `if …` and `end` around \
                           what is only for the one case";
const HOW_LONG: &str = "say for how long at most, with a time at the end: `5s`, `1m30s`";

/// `None` if the line is for clx.
fn read(line: &str) -> Result<Option<Line>, String> {
    let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let plain = |what| Ok(Some(Line::Step(what, Ending::default())));
    if let Some(settings) = settings(line) {
        return plain(What::Mode(settings?));
    }
    if let Some(verb) = ["k", "retype", "tell"].into_iter().find(|v| *v == verb) {
        // A key is for clx. It can be a quote, or `$`.
        if verb == "k" && !rest.contains(['"', '\'', '$']) || is_quote(rest) {
            return Ok(None);
        }
        let mut words = Words(tokens(rest)?.into_iter().peekable());
        let what = What::Keys(verb, words.text(verb)?);
        ending_of(&what, words.ending()?)?;
        words.end()?;
        return plain(what);
    }
    let for_clx = match verb {
        "scroll" => !rest.trim_start().starts_with("to "),
        // Between two points, not in a name.
        "drag" => tokens(rest).is_ok_and(|tokens| {
            tokens
                .iter()
                .any(|t| matches!(t, Token::Word(word) if word.contains("->")))
        }),
        verb => !VERBS.contains(&verb),
    };
    if for_clx {
        return Ok(None);
    }
    let mut words = Words(tokens(rest)?.into_iter().peekable());
    let what = match verb {
        "find" => {
            let all = words.word("all");
            let target = match () {
                () if words.comes_ending() => Target::default(),
                // All that is there.
                () if words.comes("in") || words.comes("beside") => {
                    words.placed(Target::default())?
                }
                () if words.comes("app") || words.comes("window") => return Err(IN_FRONT.into()),
                () if words.comes("first") || words.comes("last") => return Err(ALL_THAT.into()),
                () => words.target()?,
            };
            if all && target.counts() {
                return Err(SEEN_ONLY.into());
            }
            What::Find { all, target }
        }
        "click" => {
            let plain = |t: &Token| matches!(t, Token::Word(w) if click_word(w).is_some());
            if words.0.clone().all(|t| plain(&t)) {
                return Ok(None);
            }
            let (which, target) = words.choice()?;
            let how = words.how()?;
            What::Click { which, target, how }
        }
        "choose" => {
            let entry = words.pattern("choose")?;
            if !words.word("in") {
                return Err("write `choose \"Entry\" in popupbutton \"Name\"`".into());
            }
            What::Choose {
                entry,
                target: words.target()?,
            }
        }
        "turn" => {
            let on = match words.word("on") {
                false if !words.word("off") => {
                    return Err("write `turn on checkbox \"Name\"`, or `turn off …`".into())
                }
                on => on,
            };
            let (which, target) = words.choice()?;
            What::Turn { on, which, target }
        }
        "scroll" => {
            words.word("to");
            let (which, target) = words.choice()?;
            if target.counts() {
                return Err(SEEN_ONLY.into());
            }
            if which == Which::All {
                return Err("only one can be brought up: `scroll to first …`".into());
            }
            What::Reveal { which, target }
        }
        "drag" => {
            let how = "write `drag text \"a\" to group \"b\"`, or `drag 10 20 -> 300 20`";
            let from = words.target().map_err(|_| how)?;
            if !words.word("to") {
                return Err(how.into());
            }
            What::Drag {
                from,
                to: words.target()?,
            }
        }
        "open" => {
            if !words.word("app") {
                return Err("write `open app \"Name\"`".into());
            }
            What::Open(words.text("app")?)
        }
        "switch" => {
            if !words.word("to") {
                return Err(PLACE.into());
            }
            What::Switch(words.place()?)
        }
        "let" => {
            let how = "write `let $name = \"text\"`";
            let name = words.variable().ok_or(how)?;
            if !words.word("=") {
                return Err(how.into());
            }
            What::Let(name, words.text("let")?)
        }
        "read" => {
            let how = "write `read inputbox \"Name\" into $name`";
            if words.word("value") {
                return Err(how.into());
            }
            let (which, target) = words.choice()?;
            if which == Which::All {
                return Err("a variable holds only one: `read first …`".into());
            }
            let into = match words.word("into") {
                true => words.variable(),
                false => None,
            };
            What::Read {
                which,
                target,
                into: into.ok_or(how)?,
            }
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
            What::Capture(sight, file)
        }
        "type" | "fill" => {
            let append = verb == "type";
            let before = match append {
                true => Some(words.text(verb).map_err(|_| ADDS)?),
                false => None,
            };
            if append && !words.word("into") {
                return Err(ADDS.into());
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
            What::Type {
                which,
                target,
                text,
                append,
            }
        }
        "wait" | "waitfor" => {
            let condition = words
                .conditions()
                .map_err(|why| format!("{why}. To only pause: `w 500ms`"))?;
            if condition.knows_a_variable() {
                return Err(CONSTANT.into());
            }
            What::Wait(condition)
        }
        "assert" => What::Assert(words.conditions()?),
        "if" => What::If {
            condition: words.conditions()?,
            then: Vec::new(),
            otherwise: Vec::new(),
        },
        "else" | "end" => {
            words.end()?;
            return Ok(Some(match verb {
                "else" => Line::Else,
                _ => Line::End,
            }));
        }
        "repeat" => {
            let times = words
                .read(|w| w.parse().ok())
                .filter(|n| (1..=MOST_TIMES).contains(n))
                .ok_or(format!("say how often, 1 to {MOST_TIMES}: `repeat 3`"))?;
            let until = match words.word("until") {
                true => Some(words.conditions()?),
                false => None,
            };
            What::Repeat {
                times,
                until,
                body: Vec::new(),
            }
        }
        text => {
            let said = words.text(text)?;
            match text {
                "print" => What::Print(said),
                _ => What::Fail(said),
            }
        }
    };
    let ending = ending_of(&what, words.ending()?)?;
    words.end()?;
    Ok(Some(match what {
        What::If { .. } | What::Repeat { .. } => Line::Begin(what, ending),
        _ => Line::Step(what, ending),
    }))
}

/// Nothing but a quote, or a sign, and maybe how often: the key of it.
fn is_quote(rest: &str) -> bool {
    let mut words = rest.split_whitespace();
    let (key, times) = (words.next().unwrap_or_default(), words.next());
    let key = key.rsplit_once('-').map_or(key, |(_, key)| key);
    matches!(key, "\"" | "'" | "$") && times.is_none_or(says_how_often) && words.next().is_none()
}

const ADDS: &str =
    "write `type \"text\" into inputbox \"Name\"` to add to what is there, or `fill \
                    inputbox \"Name\" with \"text\"` to replace it";
const ALL_THAT: &str = "`find` prints all that match, so it takes no `first` or `last`";
const IN_FRONT: &str = "the first two lines of `find` are the app and the window in front";
const SEEN_ONLY: &str =
    "`#2` counts what can be seen, so it cannot name what is out of view; use a \
                         name, `beside` or `in`";
const PLACE: &str = "write `switch to window \"Title\"`, or `switch to app \"Name\"`";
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

fn unescape(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => escaped(chars.next())?,
            c => c,
        });
    }
    Ok(out)
}
