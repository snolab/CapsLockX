//! `clx-do --json`: one JSON object for every statement, for programs.
//!
//! As it is read from stdin, every line gets one, so that a program can write a line
//! and read a line. A failure costs everything after it until the line `resume`: what
//! follows was written for what should have been there.

use crate::client::{status_of, BAD_LINE, FAILED, NOT_RUNNING, OK};
use crate::clock::Instant;
use crate::code::Code;
use crate::json::Object;
use crate::run::{Answer, Link, Refusal, Run, Stop};
use crate::script::{Mistake, Parser, Step};
use crate::Conn;
use std::io::{self, BufRead, Write};

/// Goes on after a failure.
pub const RESUME: &str = "resume";

/// A line that was not performed.
pub fn refused(line: Option<usize>, refusal: &Refusal) -> String {
    let mut json = Object::new();
    if let Some(line) = line {
        json = json.raw("line", line);
    }
    json.raw("ok", false)
        .text("code", refusal.code.word())
        .text("why", &refusal.why)
        .end()
}

pub fn mistaken(mistake: &Mistake) -> String {
    let refusal = Refusal::new(Code::BadLine, mistake.why.clone());
    refused(Some(mistake.line), &refusal)
}

/// Performs one statement. Gives its object, and the exit status that it stands for.
fn perform<S: Conn>(run: &mut Run<S>, step: &Step) -> (String, i32) {
    let start = Instant::now();
    run.answer = Some(Answer::of(step.line));
    let ended = run.step(step);
    let mut answer = run.answer.take().unwrap_or_default();
    let status = match ended {
        Ok(()) if answer.failure.is_none() => OK,
        Ok(()) => FAILED,
        Err(stop) => {
            if let Stop::Lost(e) = &stop {
                let why = format!("the connection to clx ended: {e}");
                answer.fail(step.line, Refusal::new(Code::Lost, why), None);
            }
            status_of(&stop)
        }
    };
    (answer.json(step.last, start.elapsed()), status)
}

/// All of `steps`, up to the first that fails. Gives the exit status.
pub fn whole<S: Conn>(run: &mut Run<S>, steps: &[Step], out: &mut dyn Write) -> io::Result<i32> {
    for step in steps.iter().filter(|step| !step.is_remark()) {
        let (json, status) = perform(run, step);
        writeln!(out, "{json}")?;
        if status != OK {
            return Ok(status);
        }
    }
    Ok(OK)
}

/// The lines of `input` as they come. Gives the exit status of the first failure.
pub fn stream<S: Conn>(
    run: &mut Run<S>,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    mut connect: impl FnMut() -> io::Result<S>,
) -> io::Result<i32> {
    let mut parser = Parser::knowing(&run.variables);
    parser.picky = true;
    let (mut first, mut bytes) = (OK, Vec::new());
    // The line that failed, unless `resume` came since.
    let mut failed = None;
    let mut again = |run: &mut Run<S>| connect().and_then(Link::new).and_then(|l| run.renew(l));
    let mut cut_off = false;
    for line in 1.. {
        bytes.clear();
        if input.read_until(b'\n', &mut bytes)? == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim();
        let remark = text.is_empty() || text.starts_with('#');
        let fine = |more: bool| {
            let json = Object::new().raw("line", line).raw("ok", true);
            (json.flag("open", more).end(), OK)
        };
        let (json, status) = if text == RESUME {
            parser.cancel();
            match if cut_off { again(run) } else { Ok(()) } {
                Ok(()) => {
                    (failed, cut_off) = (None, false);
                    fine(false)
                }
                Err(e) => {
                    let why = format!("clx does not answer: {e}");
                    let refusal = Refusal::new(Code::NotRunning, why);
                    (refused(Some(line), &refusal), NOT_RUNNING)
                }
            }
        } else if let Some(failed) = failed.filter(|_| !remark) {
            let why = format!("line {failed} failed; `{RESUME}` goes on after it");
            let refusal = Refusal::new(Code::Skipped, why);
            // Not a failure of its own.
            (refused(Some(line), &refusal), OK)
        } else {
            parser.line = line - 1;
            match parser.feed(&bytes) {
                Ok(None) => fine(true),
                Ok(Some(step)) if step.is_remark() => fine(false),
                Ok(Some(step)) => perform(run, &step),
                Err(mistake) => {
                    parser.cancel();
                    (mistaken(&mistake), BAD_LINE)
                }
            }
        };
        writeln!(out, "{json}")?;
        out.flush()?;
        if status != OK {
            failed = Some(line);
            first = if first == OK { status } else { first };
            // A mouse button that was held must not wait for `resume`, and clx may refuse
            // the rest of this connection.
            cut_off = again(run).is_err();
        }
    }
    if let (Err(mistake), None) = (parser.finish(), failed) {
        writeln!(out, "{}", mistaken(&mistake))?;
        first = if first == OK { BAD_LINE } else { first };
    }
    Ok(first)
}
