//! Just enough JSON to read what `? tree` answers, because this crate has no
//! dependencies.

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
