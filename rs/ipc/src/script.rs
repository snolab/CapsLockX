//! The lines that `clx-do` understands itself: find, click by name, wait,
//! assert, if, repeat. Everything else goes to clx as it is.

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
        text: String,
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
    Print(String),
    Fail(String),
    /// `mode=human kbd=laptop`, for this script only.
    Mode(String),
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
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub role: Option<String>,
    pub name: Option<Pattern>,
    /// The how-manieth of several, from 1.
    pub nth: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    On,
    Off,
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
    let mut out = String::from("\"");
    for c in text.trim().chars() {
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
        Some(c @ ('"' | '\\' | '*')) => c.into(),
        Some(c) => format!("\\{c}"),
        None => "\\".into(),
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "\"{}\"", self.source)
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut words = Vec::new();
        words.extend(self.role.clone());
        words.extend(self.name.as_ref().map(|n| n.to_string()));
        words.extend(self.nth.map(|n| format!("#{n}")));
        write!(f, "{}", words.join(" "))
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            State::On => write!(f, "on"),
            State::Off => write!(f, "off"),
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
        }
    }
}

// ── Words of a line ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    /// Without the quotes, escapes still in it.
    Quoted(String),
}

fn tokens(line: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut text = String::new();
            loop {
                match chars.next() {
                    None => return Err("a closing \" is missing".into()),
                    Some('"') => break,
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
            out.push(Token::Word(word));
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
            Token::Quoted(_) => return None,
        };
        self.0.next();
        Some(found)
    }

    fn quoted(&mut self) -> Option<String> {
        match self.0.next_if(|t| matches!(t, Token::Quoted(_)))? {
            Token::Quoted(text) => Some(text),
            Token::Word(_) => None,
        }
    }

    fn pattern(&mut self, after: &str) -> Result<Pattern, String> {
        self.quoted()
            .map(|text| Pattern::new(&text))
            .ok_or(format!("`{after}` needs a name in quotes"))
    }

    fn target(&mut self) -> Result<Target, String> {
        let target = Target {
            role: self.read(|w| role(w).then(|| full_role(w).to_owned())),
            name: self.quoted().map(|text| Pattern::new(&text)),
            nth: self.read(|w| w.strip_prefix('#')?.parse().ok().filter(|n| *n > 0)),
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
        } else {
            let target = self.target()?;
            Fact::Element(target, self.state()?)
        };
        Ok(Condition { not, fact })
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
                "`{word}` is not understood here; names go in \"quotes\""
            )),
            Some(Token::Quoted(text)) => Err(format!("\"{text}\" is not understood here")),
        }
    }
}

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
            "not" | "app" | "window" | "value" | "exist" | "exists" | "until" | "with" | "if"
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
fn duration(word: &str) -> Option<Duration> {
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
    line: usize,
    open: Vec<Open>,
    /// A word that nobody knows is a mistake, not a line for clx to refuse later.
    pub picky: bool,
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
    /// A step, once the line completes one.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Option<Step>, Mistake> {
        self.line += 1;
        let line = self.line;
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim_start_matches('\u{feff}').trim().to_owned();
        let mistake = |why: String| Mistake {
            line,
            text: text.clone(),
            why,
        };
        let step = |what| Step {
            line,
            text: text.clone(),
            what,
        };
        let done = match read(&text).map_err(mistake)? {
            None => {
                let verb = text.split_whitespace().next().unwrap_or_default();
                let known = verb.is_empty() || verb.starts_with(['#', '?']);
                if self.picky && !known && !FOR_CLX.contains(&verb) {
                    return Err(mistake(format!("`{verb}` is no line that clx-do knows")));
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
                Some(open) => open.step,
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
const FOR_CLX: [&str; 18] = [
    "k",
    "retype",
    "commit",
    "m",
    "hover",
    "md",
    "mu",
    "drag",
    "click",
    "dbl",
    "scroll",
    "w",
    "cfg",
    "wf",
    "mark",
    "scan",
    "scan_stop",
    "S",
];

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

/// `None` if the line is for clx.
fn read(line: &str) -> Result<Option<Line>, String> {
    let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let known = [
        "find", "click", "wait", "waitfor", "assert", "if", "else", "end", "repeat", "print",
        "fail", "type", "fill",
    ];
    if let Some(settings) = settings(line) {
        return Ok(Some(Line::Step(What::Mode(settings?))));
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
        "type" | "fill" => {
            let (which, mut target) = words.choice()?;
            let role = target.role.get_or_insert_with(|| INPUTBOX.into());
            if !is_input(role) && !role.eq_ignore_ascii_case(INPUTBOX) {
                return Err(format!("`{verb}` needs an inputbox, not a {role}"));
            }
            if !words.word("with") {
                return Err("write `fill inputbox \"Name\" with \"text\"`".into());
            }
            let text = words
                .quoted()
                .ok_or("`with` needs a text in quotes".to_string())?;
            let text = unescape(&text);
            if text.chars().any(|c| c.is_control() && c != '\n') {
                return Err(format!(
                    "a tab would leave the field, so `{verb}` does not type it; use `k tab`"
                ));
            }
            Line::Step(What::Type {
                which,
                target,
                text,
                patience: words.read(duration).unwrap_or_default(),
                if_exists: words.if_exists()?,
            })
        }
        "wait" | "waitfor" => {
            let condition = words
                .condition()
                .map_err(|why| format!("{why}. To only pause: `w 500ms`"))?;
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
            let said = words
                .quoted()
                .ok_or(format!("`{text}` needs a text in quotes"))?;
            let said = unescape(&said);
            Line::Step(match text {
                "print" => What::Print(said),
                _ => What::Fail(said),
            })
        }
    };
    words.end()?;
    Ok(Some(line))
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
