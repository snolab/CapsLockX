//! `clx-do`: send lines, print answers, exit.

use crate::answers;
use crate::clock::now;
use crate::code::Code;
use crate::invite::how_to_write;
use crate::listen::{End, Listener};
use crate::repl::{Heard, Repl};
use crate::run::{Link, Refusal, Run, Stop};
use crate::script::{assignment, settings, Mistake, Parser, Step, Variables};
use crate::{transport, Conn, Endpoint};
use std::io::{self, BufRead, IsTerminal, Write};

pub(crate) const OK: i32 = 0;
pub(crate) const FAILED: i32 = 1;
pub(crate) const NOT_RUNNING: i32 = 2;
/// The time of a `wait` or `click … 5s`, or the tries of a `repeat`, ran out.
const RAN_OUT: i32 = 3;
/// sysexits' EX_USAGE, so a typo is never mistaken for "clx is not running".
const USAGE: i32 = 64;
pub(crate) const BAD_LINE: i32 = USAGE;

/// The exit status of a script that ended so.
pub(crate) fn status_of(stop: &Stop) -> i32 {
    match stop {
        Stop::Failed | Stop::Lost(_) | Stop::Missed(_) => FAILED,
        Stop::BadLine => BAD_LINE,
        Stop::RanOut => RAN_OUT,
        Stop::Forgiven => OK,
    }
}

/// `text`, which speaks of `clx-do`, for a program of another name.
fn as_called(text: &str, prog: &str) -> String {
    // The names of the settings stay as they are, and so does what only `clx-do` can do.
    let stays = |line: &str| line.contains("Let clx-do ") || line.contains("--listen");
    let lines = text.split_inclusive('\n').map(|line| match stays(line) {
        true => line.to_owned(),
        false => line.replace("clx-do", prog),
    });
    lines.collect()
}

const HELP: &str = include_str!("help.txt");
/// For an agent: how to work with this, short, in the form that agents keep such guides.
const SKILL: &str = include_str!("skill.md");
/// The page that defines the language.
const LANGUAGE: &str = include_str!("../../../docs/clx-lang/language.md");

/// cmd knows only double quotes, and Windows PowerShell drops them within an argument.
#[cfg(windows)]
macro_rules! first_line {
    () => {
        "  clx-do \"click button 'Save'\""
    };
}
#[cfg(not(windows))]
macro_rules! first_line {
    () => {
        "  clx-do 'click button \"Save\"'"
    };
}

/// What `clx --help` says about it, on every system.
pub const ABOUT: &str = if cfg!(target_os = "linux") {
    "\
OPERATE THIS COMPUTER BY A SCRIPT OR AN AGENT:
  clx-do 'k c-c' 'm +40 0'         keys, text and pointer movement in the running CapsLockX.
                                   On Linux it cannot see the screen or go to a point yet
  clx-do '? caps'                  what works here, and what is allowed now
  clx-do --json -                  one line in, one JSON result out, for programs
  clx-do --help                    the lines, and all of these ways to call it
  It is off at first. To let programs do that, put {\"clx_do_act\": true} into the file
  ~/.config/CapsLockX/config.json"
} else {
    concat!(
        "\
OPERATE THIS COMPUTER BY A SCRIPT OR AN AGENT, by the names of what is on the screen:
",
        first_line!(),
        "    find, click, fill, read and wait in the running CapsLockX
  clx-do -f steps.clx              lines from a file        clx-do -     as they come on stdin
  clx-do -i                        a prompt, to try one line after the other
  clx-do \"? caps\"                  what works here, and what is allowed now
  clx-do --json -                  one line in, one JSON result out, for programs
  clx-do --skill                   a short guide to give to your agent
  clx-do --help                    the lines, and all of these ways to call it
  clx-do --language                the whole language, on one page
  You decide what programs may do that way: Preferences, \"Let clx-do …\". All of it is off
  at first."
    )
};

/// `clx run <file>`: the same as `clx do -f <file>`.
pub fn cli_run(prog: &str, args: &[String]) -> i32 {
    match args {
        [dash] if dash == "-" => cli(prog, args),
        [path] if !path.starts_with('-') => cli(prog, &["-f".into(), path.clone()]),
        _ => {
            eprintln!("usage: {prog} <file>   (`-` for stdin)");
            USAGE
        }
    }
}

/// The whole command line tool. Returns the exit status.
pub fn cli(prog: &str, given: &[String]) -> i32 {
    // Known before the rest is understood: a program waits for an object also then.
    let json = given.iter().any(|arg| arg == "--json");
    let misused = |why: String| {
        match json {
            true => {
                let refusal = Refusal::new(Code::BadLine, why);
                let _ = writeln!(io::stdout(), "{}", answers::refused(0, &refusal));
            }
            false => eprintln!("{prog}: {why}"),
        }
        USAGE
    };
    let failed = |why: String| {
        match json {
            true => {
                let refusal = Refusal::new(Code::Failed, why);
                let _ = writeln!(io::stdout(), "{}", answers::refused(0, &refusal));
            }
            false => eprintln!("{prog}: {why}"),
        }
        FAILED
    };
    let (start, args) = match flags(given) {
        Ok(found) => found,
        Err(why) => return misused(why),
    };
    let source = match args {
        // It says that nothing is done.
        [flag, ..] if start.check && ["--hud", "-i", "--listen"].contains(&flag.as_str()) => {
            return misused(format!("`--check` is for a script, and not for `{flag}`"));
        }
        [flag, rest @ ..] if flag == "--hud" => {
            let before = &given[..given.len() - args.len()];
            return match under_hud(prog, before, rest) {
                Ok(status) => status,
                Err(Hud::Misused(why)) => misused(why),
                Err(Hud::Failed(why)) => failed(why),
            };
        }
        [flag] if flag == "-i" && !json => return at_a_prompt(prog, start),
        [flag, rest @ ..] if flag == "--listen" => {
            let (once, rest) = match rest {
                [first, rest @ ..] if first == "--once" => (true, rest),
                _ => (false, rest),
            };
            let how = "it is `clx-do --listen \"your name\"`, with `--once` in front of the name";
            let name = match rest {
                [] => "",
                [name] if !name.starts_with('-') => name,
                _ => return misused(how.into()),
            };
            if prog != "clx-do" {
                return misused(
                    "write it with a hyphen, `clx-do --listen`: a clx that is started ends all \
                     others, and this one too"
                        .into(),
                );
            }
            let since = now();
            return listen(
                prog,
                &Listener {
                    name,
                    since,
                    once,
                    json,
                },
            );
        }
        [flag, ..] if flag == "-h" || flag == "--help" => {
            let _ = writeln!(io::stdout(), "{}", as_called(HELP, prog));
            return OK;
        }
        [flag] if flag == "--skill" => {
            let _ = write!(io::stdout(), "{}", guide(prog));
            return OK;
        }
        [flag] if flag == "--language" => {
            let _ = write!(io::stdout(), "{}", as_called(LANGUAGE, prog));
            return OK;
        }
        [flag] if flag == "-V" || flag == "--version" => {
            let _ = writeln!(io::stdout(), "clx-do {}", env!("CARGO_PKG_VERSION"));
            return OK;
        }
        [] if io::stdin().is_terminal() => {
            if json {
                return misused(format!(
                    "there is nothing to do; as in: {prog} --json 'find', or --json - for \
                     lines from stdin"
                ));
            }
            eprintln!("{}", as_called(HELP, prog));
            return USAGE;
        }
        [] => Ok(Source::Stream(Box::new(io::stdin().lock()))),
        [dash] if dash == "-" => Ok(Source::Stream(Box::new(io::stdin().lock()))),
        [flag, path] if flag == "-f" => match std::fs::read(path) {
            Ok(text) => Source::whole(&as_utf8(text), &start.variables),
            Err(e) => return failed(format!("{path}: {e}")),
        },
        [flag, ..] if flag.starts_with('-') => {
            let why = match (flag.as_str(), json) {
                ("-i", true) => "`-i` is for people; for a program it is `--json -`".into(),
                ("--once", _) => "it is `clx-do --listen --once`".into(),
                ("-i" | "-f" | "-" | "--skill" | "--language" | "-V" | "--version", _) => {
                    format!("`{flag}` does not fit with what follows")
                }
                _ => format!("there is no `{flag}`"),
            };
            return misused(format!("{why}. `{prog} --help` shows what there is"));
        }
        [first, ..] if first == "cfg" => Source::whole(args.join(" ").as_bytes(), &start.variables),
        // `click` alone would click wherever the pointer is.
        [first, second, ..] if is_one_line(first, second) => {
            let line = match cfg!(windows) {
                true => "\"click button 'Save'\"",
                false => "'click button \"Save\"'",
            };
            return misused(format!(
                "put the whole line in quotes, as in: {prog} {line}"
            ));
        }
        // Everything else is one line per argument.
        lines => {
            // A shell may have put something else, or nothing, where it stood.
            let names = |line: &String| line.lines().flat_map(crate::script::used).collect();
            let used: Vec<String> = lines
                .iter()
                .flat_map(names as fn(&String) -> Vec<_>)
                .collect();
            if let Some(name) = start.variables.keys().find(|name| !used.contains(name)) {
                return misused(format!(
                    "${name} is given, but no line has it. In PowerShell and sh, a line with \
                     ${name} has to be in single quotes"
                ));
            }
            Source::whole(lines.join("\n").as_bytes(), &start.variables)
        }
    };
    let (out, err) = (&mut io::stdout(), &mut io::stderr());
    let source = match source {
        // Read as a whole, because nothing is done before that.
        Ok(Source::Stream(mut input)) if start.check => {
            let mut text = Vec::new();
            if let Err(e) = input.read_to_end(&mut text) {
                return failed(e.to_string());
            }
            Source::whole(&as_utf8(text), &start.variables)
        }
        source => source,
    };
    let source = match source {
        Ok(_) if start.check => return OK,
        Ok(source) => source,
        Err(mistake) => {
            let _ = match json {
                true => writeln!(out, "{}", answers::mistaken(&mistake)),
                false => complain(err, prog, &mistake),
            };
            return USAGE;
        }
    };
    match (reach(), json) {
        (Ok(stream), true) => {
            let again = || transport::connect(&Endpoint::from_env()?);
            answer(stream, start, source, out, again)
        }
        (Ok(stream), false) => converse(stream, start, source, out, err, prog),
        (Err(refusal), true) => {
            let _ = writeln!(out, "{}", answers::refused(0, &refusal));
            unreached(&refusal)
        }
        (Err(refusal), false) => {
            eprintln!("{prog}: {}", refusal.why);
            unreached(&refusal)
        }
    }
}

/// `--skill`: what an agent reads first.
fn guide(prog: &str) -> String {
    // What stands in front is for the agent that keeps it, and has its own rules.
    let (head, guide) = SKILL.split_once("\n---\n").unwrap_or_default();
    let mut guide = as_called(guide, prog);
    let me = std::env::current_exe().ok().filter(|_| prog == "clx-do");
    let path = std::env::var_os("PATH");
    if let Some(how) = me.and_then(|me| how_to_write(&me, path.as_deref())) {
        // Before the first command.
        guide = guide.replacen("\n## ", &format!("\n{how}\n## "), 1);
    }
    format!("{head}\n---\n{guide}")
}

/// There is a clx, and the system does not let this program connect to it.
pub(crate) fn kept_out(e: &io::Error) -> Refusal {
    let why = match cfg!(windows) {
        true => "clx runs as administrator — run this from an administrator terminal".into(),
        false => format!(
            "this program may not connect to clx ({e}). If it runs in a sandbox, as the commands \
             of some agents do, run it outside of that"
        ),
    };
    Refusal::new(Code::NoPermission, why)
}

/// The clx that runs, or why not.
fn reach() -> Result<transport::Stream, Refusal> {
    let endpoint =
        Endpoint::from_env().map_err(|e| Refusal::new(Code::NotRunning, e.to_string()))?;
    transport::connect(&endpoint).map_err(|e| {
        if e.kind() == io::ErrorKind::PermissionDenied {
            return kept_out(&e);
        }
        let why = "clx is not running, or predates `clx-do` — start it with `clx`";
        let path = endpoint.path.display();
        Refusal::new(Code::NotRunning, format!("{why} ({path}: {e})"))
    })
}

/// The answer of the clx that runs to one line.
pub fn ask(line: &str) -> Result<Option<String>, String> {
    let mut link = reach()
        .and_then(|stream| Link::new(stream).map_err(|e| Refusal::new(Code::Lost, e.to_string())))
        .map_err(|refusal| refusal.why)?;
    match link.ask(line.as_bytes()) {
        Ok(answer) => answer.map_err(|refusal| refusal.why),
        Err(e) => Err(e.to_string()),
    }
}

/// `--listen`: a line for each time that the user presses CLX+M.
fn listen(prog: &str, listener: &Listener) -> i32 {
    let refused = |refusal: &Refusal, status: i32| {
        match listener.json {
            true => {
                let _ = writeln!(io::stdout(), "{}", answers::refused(0, refusal));
            }
            false => eprintln!("{prog}: {}", refusal.why),
        }
        status
    };
    let stream = match reach() {
        Ok(stream) => stream,
        Err(refusal) => return refused(&refusal, unreached(&refusal)),
    };
    // Not on stdout: there every line is a call.
    eprintln!("{prog}: listening. The user calls you with CLX+M (CapsLock+M or Space+M)");
    let again = || transport::connect(&Endpoint::from_env()?);
    match listener.listen(stream, &mut io::stdout(), again) {
        End::Called => OK,
        End::Unread => FAILED,
        End::Refused(refusal) => refused(&refusal, FAILED),
    }
}

fn unreached(refusal: &Refusal) -> i32 {
    match refusal.code {
        Code::NotRunning => NOT_RUNNING,
        _ => FAILED,
    }
}

/// `-i`: reads a line, performs it, and goes on after a mistake.
fn at_a_prompt(prog: &str, start: Start) -> i32 {
    let link = match reach().map(Link::new) {
        Ok(Ok(link)) => link,
        Ok(Err(e)) => {
            eprintln!("{prog}: {e}");
            return FAILED;
        }
        Err(refusal) => {
            eprintln!("{prog}: {}", refusal.why);
            return unreached(&refusal);
        }
    };
    let (mut out, mut err) = (io::stdout(), io::stderr());
    let mut run = Run::new(link, &mut out, &mut err, prog);
    run.variables = start.variables;
    if let Some(Ok(Err(refusal))) = start.mode.map(|mode| run.set_mode(&mode)) {
        eprintln!("{prog}: {}", refusal.why);
        return FAILED;
    }
    let again = || transport::connect(&Endpoint::from_env()?);
    let mut repl = Repl::new(run, again);
    let person = io::stdin().is_terminal();
    if person {
        eprintln!(
            "One line at a time, :help for help, :quit to end.\nThis terminal is the front \
             window now. To work with another, first write  :delay 3s  and after each Enter \
             bring that window to the front."
        );
    }
    let (mut input, mut line, mut heard) = (io::stdin().lock(), Vec::new(), Heard::Done);
    loop {
        if person {
            eprint!(
                "{}",
                if heard == Heard::More {
                    "...> "
                } else {
                    "clx> "
                }
            );
        }
        line.clear();
        heard = match input.read_until(b'\n', &mut line) {
            Ok(0) => Heard::Quit,
            Ok(_) => repl.line(&line).unwrap_or(Heard::Quit),
            Err(_) => Heard::Quit,
        };
        if heard == Heard::Quit {
            return OK;
        }
    }
}

/// What a script begins with.
#[derive(Default)]
pub(crate) struct Start {
    pub mode: Option<String>,
    pub variables: Variables,
    /// Only whether every line is right.
    pub check: bool,
}

/// `--mode human --kbd=laptop --mousemode trackpad` in front, also `--speed`,
/// `--let name=value`, `--json` and `--check`.
fn flags(mut args: &[String]) -> Result<(Start, &[String]), String> {
    let mut found = Vec::new();
    let mut variables = Variables::new();
    let mut check = false;
    while let Some(flag) = args.first().and_then(|a| a.strip_prefix("--")) {
        if ["json", "check"].contains(&flag) {
            check |= flag == "check";
            args = &args[1..];
            continue;
        }
        if flag == "let" {
            let given = args.get(1).and_then(|text| assignment(text));
            variables.extend([given.ok_or("write `--let name=value`")?]);
            args = &args[2..];
            continue;
        }
        let key = flag.split('=').next().unwrap_or_default();
        if !["mode", "speed", "kbd", "mousemode"].contains(&key) {
            break;
        }
        args = &args[1..];
        if flag.contains('=') {
            found.push(flag.to_owned());
        } else {
            let name = args.first().map(String::as_str).unwrap_or_default();
            found.push(format!("{flag}={name}"));
            args = args.get(1..).unwrap_or_default();
        }
    }
    let start = Start {
        mode: settings(&found.join(" ")).transpose()?,
        variables,
        check,
    };
    Ok((start, args))
}

/// Why nothing was started under a panel.
enum Hud {
    Misused(String),
    Failed(String),
}

/// `--hud "text" -- command…`, or `--hud "text"` and arguments of this program, of which
/// some can come `before` it.
fn under_hud(prog: &str, before: &[String], args: &[String]) -> Result<i32, Hud> {
    let command = match args {
        [text, dashes, program, rest @ ..] if dashes == "--" && !text.starts_with('-') => {
            if let Some(flag) = before.first() {
                return Err(Hud::Misused(format!(
                    "`{flag}` is for {prog} and not for the program after `--`"
                )));
            }
            let mut command = std::process::Command::new(program);
            command.args(rest);
            Ok((text, command))
        }
        [text, first, rest @ ..] if first != "--" && !text.starts_with('-') => {
            std::env::current_exe().map(|this| {
                let mut command = std::process::Command::new(this);
                // `clx do` is this program as well.
                command.args(prog.split(' ').skip(1)).args(before);
                command.arg(first).args(rest);
                (text, command)
            })
        }
        _ => {
            let usage = format!("usage: {prog} --hud \"what happens\" -- <command>...");
            return Err(Hud::Misused(usage));
        }
    };
    #[cfg(any(target_os = "macos", windows))]
    let status = command
        .map_err(|e| e.to_string())
        .and_then(|(text, command)| crate::hud::run(text, command));
    #[cfg(not(any(target_os = "macos", windows)))]
    let status: Result<i32, String> = command.map_err(|e| e.to_string()).and_then(|_| {
        Err("`--hud` works on macOS and Windows only so far, so nothing was started".into())
    });
    status.map_err(Hud::Failed)
}

/// Somebody has forgotten the quotes around a line, so the shell made several arguments of it.
pub(crate) fn is_one_line(first: &str, second: &str) -> bool {
    let is_word = |it: &str| !it.is_empty() && it.chars().all(char::is_alphabetic);
    let alone = ["click", "dbl", "md", "mu", "commit", "end", "else", "find"];
    let is_line = second.contains(char::is_whitespace) || alone.contains(&second);
    !is_line && (first == "click" || is_word(first) && is_word(second))
}

pub(crate) enum Source {
    /// Checked to the end before anything is performed.
    Whole(Vec<Step>),
    /// Performed as it arrives.
    Stream(Box<dyn BufRead>),
}

impl Source {
    pub(crate) fn whole(text: &[u8], known: &Variables) -> Result<Self, Mistake> {
        let mut parser = Parser::knowing(known);
        let mut steps = Vec::new();
        let lines = || text.split_inclusive(|b| *b == b'\n');
        for line in lines() {
            steps.extend(parser.feed(line)?);
        }
        parser.finish()?;
        // Within quotes a variable is none, also one that comes only further down.
        let mut again = parser.again();
        lines().try_for_each(|line| again.feed(line).map(drop))?;
        Ok(Source::Whole(steps))
    }
}

/// `>` in Windows PowerShell writes UTF-16, with a mark in front.
pub(crate) fn as_utf8(file: Vec<u8>) -> Vec<u8> {
    let Some(text) = file.strip_prefix(b"\xff\xfe") else {
        return file;
    };
    let units = text.as_chunks().0.iter();
    let units: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
    String::from_utf16_lossy(&units).into_bytes()
}

fn complain(err: &mut dyn Write, prog: &str, mistake: &Mistake) -> io::Result<()> {
    let Mistake { line, text, why } = mistake;
    writeln!(err, "{prog}: line {line}: {why}: {text}")?;
    writeln!(err, "{prog}: `{prog} --help` shows how it is written")
}

/// Perform `source` and report every answer. Returns the exit status.
pub(crate) fn converse<S: Conn>(
    stream: S,
    start: Start,
    source: Source,
    out: &mut dyn Write,
    err: &mut dyn Write,
    prog: &str,
) -> i32 {
    let link = match Link::new(stream) {
        Ok(link) => link,
        Err(e) => {
            let _ = writeln!(err, "{prog}: {e}");
            return FAILED;
        }
    };
    let mut run = Run::new(link, out, err, prog);
    run.variables = start.variables;
    let mut status = OK;
    let ready = match start.mode.map(|mode| run.set_mode(&mode)).transpose() {
        Ok(Some(Err(refusal))) => {
            let _ = writeln!(run.err, "{prog}: {}", refusal.why);
            Err(Stop::Failed)
        }
        Ok(_) => Ok(()),
        Err(e) => Err(Stop::Lost(e)),
    };
    let ended = ready.and_then(|()| match source {
        Source::Whole(steps) => run.steps(&steps),
        Source::Stream(mut input) => stream_steps(&mut run, &mut *input, &mut status),
    });
    let ended = ended.and_then(|()| Ok(run.out.flush()?));
    match ended {
        Ok(()) if status == OK && !run.all_ok => status = FAILED,
        Ok(()) => {}
        Err(Stop::Lost(e)) => {
            let answered = run.link.answered;
            let _ = writeln!(
                run.err,
                "{prog}: connection ended after {answered} answered lines: {e}"
            );
            return FAILED;
        }
        Err(stop) => status = status_of(&stop),
    }
    run.link.finish();
    status
}

/// The same with `--json`. `again` makes a new connection after a failure.
pub(crate) fn answer<S: Conn>(
    stream: S,
    start: Start,
    source: Source,
    out: &mut dyn Write,
    again: impl FnMut() -> io::Result<S>,
) -> i32 {
    let lost = |out: &mut dyn Write, e: io::Error| {
        let refusal = Refusal::new(Code::Lost, format!("the connection to clx ended: {e}"));
        let _ = writeln!(out, "{}", answers::refused(0, &refusal));
        FAILED
    };
    let link = match Link::new(stream) {
        Ok(link) => link,
        Err(e) => return lost(out, e),
    };
    let (mut nowhere, mut nobody) = (io::sink(), io::sink());
    let mut run = Run::new(link, &mut nowhere, &mut nobody, "");
    run.variables = start.variables;
    match start.mode.map(|mode| run.set_mode(&mode)).transpose() {
        Ok(Some(Err(refusal))) => {
            let _ = writeln!(out, "{}", answers::refused(0, &refusal));
            return FAILED;
        }
        Ok(_) => {}
        Err(e) => return lost(out, e),
    }
    let status = match source {
        Source::Whole(steps) => answers::whole(&mut run, &steps, out),
        Source::Stream(mut input) => answers::stream(&mut run, &mut *input, out, again),
    };
    // An error is about stdin or stdout: there is nobody left to tell it.
    let status = status.unwrap_or(FAILED);
    run.link.finish();
    status
}

fn stream_steps<S: Conn>(
    run: &mut Run<S>,
    input: &mut dyn BufRead,
    status: &mut i32,
) -> Result<(), Stop> {
    let mut parser = Parser::knowing(&run.variables);
    let mut line = Vec::new();
    loop {
        line.clear();
        let step = match input.read_until(b'\n', &mut line)? {
            0 => parser.finish().map(|()| None),
            _ => parser.feed(&line),
        };
        match step {
            Ok(Some(step)) => run.step(&step)?,
            Ok(None) if line.is_empty() => return Ok(()),
            Ok(None) => {}
            Err(mistake) => {
                complain(run.err, run.prog, &mistake)?;
                *status = USAGE;
                return Ok(());
            }
        }
    }
}
