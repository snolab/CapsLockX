//! `clx-do -i`: one line at a time, for a person. A mistake costs only its line.

use crate::clock::sleep;
use crate::run::{Link, Run, Stop};
use crate::script::{duration, Parser, Step, What};
use crate::Conn;
use std::io;
use std::time::Duration;

/// Commands of the prompt itself. They are no part of the language.
pub const HELP: &str = "\
  Write a line of the language and press Enter, for example:  find
  A block (if, repeat) runs when its `end` comes.
  :delay 3s   from now on, wait so long before each line: time to bring another
              window to the front. :delay 0s ends that
  :cancel     forget the open block
  :help       this text; `clx-do --help` has the whole language
  :quit       or Ctrl+D
";

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Heard {
    Done,
    Failed,
    /// A block is open.
    More,
    Quit,
}

pub struct Repl<'a, S: Conn, F> {
    run: Run<'a, S>,
    parser: Parser,
    connect: F,
    /// After a failure clx may refuse the rest of a connection, so take a new one.
    broken: bool,
    /// What a new connection has to be told again.
    modes: Vec<String>,
    delay: Duration,
}

impl<'a, S: Conn, F: FnMut() -> io::Result<S>> Repl<'a, S, F> {
    pub fn new(mut run: Run<'a, S>, modes: Option<String>, connect: F) -> Self {
        run.numbered = false;
        let mut parser = Parser::knowing(&run.variables);
        parser.picky = true;
        Self {
            run,
            parser,
            connect,
            broken: false,
            modes: modes.into_iter().collect(),
            delay: Duration::ZERO,
        }
    }

    pub fn line(&mut self, bytes: &[u8]) -> io::Result<Heard> {
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim();
        if let Some(command) = text.strip_prefix(':') {
            return self.command(command);
        }
        let heard = match self.parser.feed(bytes) {
            Ok(None) => Heard::More,
            Ok(Some(_)) if text.is_empty() || text.starts_with('#') => Heard::Done,
            Ok(Some(step)) => self.perform(&step)?,
            Err(mistake) => {
                writeln!(self.run.err, "! {}", mistake.why)?;
                match self.parser.is_open() {
                    true => {
                        writeln!(self.run.err, "  that line is left out, the block goes on")?;
                        Heard::More
                    }
                    false => Heard::Failed,
                }
            }
        };
        self.run.out.flush()?;
        Ok(heard)
    }

    fn command(&mut self, command: &str) -> io::Result<Heard> {
        let words: Vec<_> = command.split_whitespace().collect();
        match words[..] {
            ["q" | "quit" | "exit"] => return Ok(Heard::Quit),
            ["h" | "help"] => write!(self.run.out, "{HELP}")?,
            ["cancel"] => self.parser.cancel(),
            ["delay", time] if duration(time).is_some() => {
                self.delay = duration(time).unwrap_or_default();
            }
            _ => {
                writeln!(
                    self.run.err,
                    "! there are :delay 3s, :cancel, :help and :quit"
                )?;
                return Ok(Heard::Failed);
            }
        }
        Ok(match self.parser.is_open() {
            true => Heard::More,
            false => Heard::Done,
        })
    }

    fn perform(&mut self, step: &Step) -> io::Result<Heard> {
        if self.broken {
            match (self.connect)().and_then(Link::new) {
                Ok(link) => self.run.link = link,
                Err(e) => {
                    writeln!(self.run.err, "! clx does not answer: {e}")?;
                    return Ok(Heard::Failed);
                }
            }
            self.broken = false;
            for mode in &self.modes {
                let _ = self.run.set_mode(mode)?;
            }
        }
        sleep(self.delay);
        self.run.all_ok = true;
        let ended = self.run.step(step);
        if let Err(Stop::Lost(e)) = &ended {
            writeln!(self.run.err, "! the connection to clx ended: {e}")?;
        }
        if ended.is_err() || !self.run.all_ok {
            self.broken = true;
            return Ok(Heard::Failed);
        }
        match &step.what {
            What::Find(_) | What::Print(_) => return Ok(Heard::Done),
            What::Send(line) if line.starts_with(b"?") || line == b"cfg" => return Ok(Heard::Done),
            What::Mode(mode) => self.modes.push(mode.clone()),
            _ => {}
        }
        // Otherwise nobody could tell that something happened.
        writeln!(self.run.out, "ok")?;
        Ok(Heard::Done)
    }
}
