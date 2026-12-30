//! Just enough JSON to read what `? tree` answers and to write what `--json` does,
//! because this crate has no dependencies.

use std::fmt::{Display, Write as _};
use std::iter::Peekable;
use std::str::Chars;

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Option<Json> {
        let mut chars = text.chars().peekable();
        let value = value(&mut chars, 0)?;
        space(&mut chars);
        chars.next().is_none().then_some(value)
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Json::Number(n) => Some(*n),
            _ => None,
        }
    }
}

type Input<'a> = Peekable<Chars<'a>>;

fn space(input: &mut Input) {
    while input.next_if(|c| c.is_ascii_whitespace()).is_some() {}
}

fn value(input: &mut Input, depth: usize) -> Option<Json> {
    if depth > 32 {
        return None;
    }
    space(input);
    match input.peek()? {
        '"' => string(input).map(Json::Text),
        '[' => {
            let mut list = Vec::new();
            items(input, ']', |input| {
                list.push(value(input, depth + 1)?);
                Some(())
            })?;
            Some(Json::List(list))
        }
        '{' => {
            let mut fields = Vec::new();
            items(input, '}', |input| {
                let key = string(input)?;
                space(input);
                input.next_if_eq(&':')?;
                fields.push((key, value(input, depth + 1)?));
                Some(())
            })?;
            Some(Json::Object(fields))
        }
        _ => {
            let mut word = String::new();
            while let Some(c) =
                input.next_if(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            {
                word.push(c);
            }
            match word.as_str() {
                "null" => Some(Json::Null),
                "true" => Some(Json::Bool(true)),
                "false" => Some(Json::Bool(false)),
                number => number.parse().ok().map(Json::Number),
            }
        }
    }
}

/// What is between an opening bracket and `close`, separated by commas.
fn items(
    input: &mut Input,
    close: char,
    mut item: impl FnMut(&mut Input) -> Option<()>,
) -> Option<()> {
    input.next();
    space(input);
    if input.next_if_eq(&close).is_some() {
        return Some(());
    }
    loop {
        space(input);
        item(input)?;
        space(input);
        match input.next()? {
            ',' => {}
            c if c == close => return Some(()),
            _ => return None,
        }
    }
}

fn string(input: &mut Input) -> Option<String> {
    input.next_if_eq(&'"')?;
    let mut out = String::new();
    loop {
        match input.next()? {
            '"' => return Some(out),
            '\\' => out.push(match input.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let mut code = hex(input)?;
                    if (0xd800..0xdc00).contains(&code) {
                        input.next_if_eq(&'\\')?;
                        input.next_if_eq(&'u')?;
                        let low = hex(input)?.checked_sub(0xdc00)?;
                        code = 0x10000 + ((code - 0xd800) << 10) + low;
                    }
                    char::from_u32(code)?
                }
                other => other,
            }),
            c => out.push(c),
        }
    }
}

fn hex(input: &mut Input) -> Option<u32> {
    (0..4).try_fold(0, |code, _| Some(code * 16 + input.next()?.to_digit(16)?))
}

/// An object, written field by field.
pub struct Object(String);

impl Object {
    pub fn new() -> Self {
        Self("{".into())
    }

    /// `value` is JSON already.
    pub fn raw(mut self, key: &str, value: impl Display) -> Self {
        let comma = if self.0.len() > 1 { "," } else { "" };
        let _ = write!(self.0, "{comma}\"{key}\":{value}");
        self
    }

    pub fn text(self, key: &str, value: &str) -> Self {
        self.raw(key, as_text(value))
    }

    /// Only if there is something to say.
    pub fn flag(self, key: &str, is: bool) -> Self {
        match is {
            true => self.raw(key, true),
            false => self,
        }
    }

    pub fn end(mut self) -> String {
        self.0.push('}');
        self.0
    }
}

/// The numbers of a frame.
pub fn four(frame: &[i64; 4]) -> String {
    list(frame.map(|n| n.to_string()))
}

pub fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}

/// U+2028, U+2029 and U+0085 end a line for some readers.
fn may_end_a_line(c: char) -> bool {
    c > '~' && c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// JSON from elsewhere. Outside of texts such characters are not allowed in it anyway.
pub fn one_line(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        match may_end_a_line(c) {
            true => write!(out, "\\u{:04x}", c as u32).unwrap_or_default(),
            false => out.push(c),
        }
    }
    out
}

/// In quotes, on one line.
pub fn as_text(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() || may_end_a_line(c) => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
