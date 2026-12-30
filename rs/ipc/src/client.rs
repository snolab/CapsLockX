//! `clx-do`: send lines, print answers, exit.

use crate::repl::{Heard, Repl};
use crate::run::{Link, Run, Stop};
use crate::script::{assignment, settings, Mistake, Parser, Step, Variables};
use crate::{transport, Conn, Endpoint};
use std::io::{self, BufRead, IsTerminal, Write};

const OK: i32 = 0;
const FAILED: i32 = 1;
const NOT_RUNNING: i32 = 2;
/// The time of a `wait` or `click … 5s`, or the tries of a `repeat`, ran out.
const RAN_OUT: i32 = 3;
/// sysexits' EX_USAGE, so a typo is never mistaken for "clx is not running".
const USAGE: i32 = 64;

fn usage(prog: &str) -> String {
    // The name of a setting stays as it is.
    let setting = "Let clx-do read the screen";
    HELP.split(setting)
        .map(|part| part.replace("clx-do", prog))
        .collect::<Vec<_>>()
        .join(setting)
}

const HELP: &str = include_str!("help.txt");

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
pub fn cli(prog: &str, args: &[String]) -> i32 {
    if let [flag, rest @ ..] = args {
        if flag == "--hud" {
            return under_hud(prog, rest);
        }
    }
    let (start, args) = match flags(args) {
        Ok(found) => found,
        Err(why) => {
            eprintln!("{prog}: {why}");
            return USAGE;
        }
    };
    if let [flag] = args {
        if flag == "-i" {
            return at_a_prompt(prog, start);
        }
    }
    let source = match args {
        [flag] if flag == "-h" || flag == "--help" => {
            let _ = writeln!(io::stdout(), "{}", usage(prog));
            return OK;
        }
        [] if io::stdin().is_terminal() => {
            eprintln!("{}", usage(prog));
            return USAGE;
        }
        [] => Ok(Source::Stream(Box::new(io::stdin().lock()))),
        [dash] if dash == "-" => Ok(Source::Stream(Box::new(io::stdin().lock()))),
        [flag, path] if flag == "-f" => match std::fs::read(path) {
            Ok(text) => Source::whole(&text, &start.variables),
            Err(e) => {
                eprintln!("{prog}: {path}: {e}");
                return FAILED;
            }
        },
        [flag, ..] if flag.starts_with('-') => {
            eprintln!("{}", usage(prog));
            return USAGE;
        }
        [first, ..] if first == "cfg" => Source::whole(args.join(" ").as_bytes(), &start.variables),
        // `click` alone would click wherever the pointer is.
        [first, second, ..] if first == "click" && !is_line(second) => {
            eprintln!(
                "{prog}: put the whole line in quotes, as in: {prog} 'click Button \"Save\"'"
            );
            return USAGE;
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
                eprintln!(
                    "{prog}: ${name} is given, but no line has it. In PowerShell and sh, a line \
                     with ${name} has to be in single quotes"
                );
                return USAGE;
            }
            Source::whole(lines.join("\n").as_bytes(), &start.variables)
        }
    };
    let source = match source {
        Ok(source) => source,
        Err(mistake) => {
            let _ = complain(&mut io::stderr(), prog, &mistake);
            return USAGE;
        }
    };

    let stream = match connect(prog) {
        Ok(stream) => stream,
        Err(status) => return status,
    };
    let (out, err) = (&mut io::stdout(), &mut io::stderr());
    converse(stream, start, source, out, err, prog)
}

/// To the clx that runs, or says why not and gives the exit status.
fn connect(prog: &str) -> Result<transport::Stream, i32> {
    let endpoint = Endpoint::from_env().map_err(|e| {
        eprintln!("{prog}: {e}");
        NOT_RUNNING
    })?;
    transport::connect(&endpoint).map_err(|e| {
        if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied {
            eprintln!(
                "{prog}: clx runs as administrator — run this from an administrator terminal"
            );
            return FAILED;
        }
        eprintln!("{prog}: clx is not running, or predates `clx-do` — start it with `clx`");
        eprintln!("{prog}: {}: {e}", endpoint.path.display());
        NOT_RUNNING
    })
}

/// `-i`: reads a line, performs it, and goes on after a mistake.
fn at_a_prompt(prog: &str, start: Start) -> i32 {
    let link = match connect(prog).map(Link::new) {
        Ok(Ok(link)) => link,
        Ok(Err(e)) => {
            eprintln!("{prog}: {e}");
            return FAILED;
        }
        Err(status) => return status,
    };
    let (mut out, mut err) = (io::stdout(), io::stderr());
    let mut run = Run::new(link, &mut out, &mut err, prog);
    run.variables = start.variables;
    if let Some(Ok(Err(why))) = start.mode.as_deref().map(|mode| run.set_mode(mode)) {
        eprintln!("{prog}: {why}");
        return FAILED;
    }
    let again = || transport::connect(&Endpoint::from_env()?);
    let mut repl = Repl::new(run, start.mode, again);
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
}

/// `--mode human --kbd=laptop --mousemode trackpad` in front, also `--speed`, and
/// `--let name=value`.
fn flags(mut args: &[String]) -> Result<(Start, &[String]), String> {
    let mut found = Vec::new();
    let mut variables = Variables::new();
    while let Some(flag) = args.first().and_then(|a| a.strip_prefix("--")) {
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
    let mode = settings(&found.join(" ")).transpose()?;
    Ok((Start { mode, variables }, args))
}

/// `--hud "text" -- command…`, or `--hud "text"` and arguments of this program.
fn under_hud(prog: &str, args: &[String]) -> i32 {
    let command = match args {
        [text, dashes, program, rest @ ..] if dashes == "--" && !text.starts_with('-') => {
            let mut command = std::process::Command::new(program);
            command.args(rest);
            Ok((text, command))
        }
        [text, first, rest @ ..] if first != "--" && !text.starts_with('-') => {
            std::env::current_exe().map(|this| {
                let mut command = std::process::Command::new(this);
                // `clx do` is this program as well.
                command.args(prog.split(' ').skip(1)).arg(first).args(rest);
                (text, command)
            })
        }
        _ => {
            eprintln!("usage: {prog} --hud \"what happens\" -- <command>...");
            return USAGE;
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
    status.unwrap_or_else(|why| {
        eprintln!("{prog}: {why}");
        FAILED
    })
}

/// An argument that can stand for itself, and is not the rest of a `click`.
fn is_line(argument: &str) -> bool {
    argument.contains(char::is_whitespace)
        || ["click", "dbl", "md", "mu", "commit", "end", "else", "find"].contains(&argument)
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
        parser.picky = true;
        let mut steps = Vec::new();
        for line in text.split_inclusive(|b| *b == b'\n') {
            steps.extend(parser.feed(line)?);
        }
        parser.finish()?;
        Ok(Source::Whole(steps))
    }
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
        Ok(Some(Err(why))) => {
            let _ = writeln!(run.err, "{prog}: {why}");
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
        Err(Stop::Failed) => status = FAILED,
        Err(Stop::RanOut) => status = RAN_OUT,
        Err(Stop::Lost(e)) => {
            let answered = run.link.answered;
            let _ = writeln!(
                run.err,
                "{prog}: connection ended after {answered} answered lines: {e}"
            );
            return FAILED;
        }
    }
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
