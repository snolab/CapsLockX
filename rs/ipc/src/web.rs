//! `clx-do` in a web page: the manual at capslockx.com/clx-lang runs the lines with this
//! very interpreter, against a window that is part of the page. Built with
//! `docs/clx-lang/build.sh`. There is no clx, no socket and no thread here; the page
//! answers in the place of clx, and has the clock.

use crate::client::{converse, Source, Start};
use crate::repl::{Heard, Repl};
use crate::run::{Link, Run};
use crate::script::{Mistake, Variables};
use crate::Conn;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[link(wasm_import_module = "page")]
extern "C" {
    /// Milliseconds.
    fn now() -> f64;
    fn pause(ms: f64);
    /// 1 is stdout, 2 stderr.
    fn print(to: u32, text: *const u8, len: usize);
    /// A line for clx. Gives the length of the answer, which `take` then copies.
    fn ask(line: *const u8, len: usize) -> usize;
    fn take(to: *mut u8);
    /// The script or a new connection begins.
    fn connected();
}

#[derive(Debug, Clone, Copy)]
pub struct Instant(f64);

impl Instant {
    pub fn now() -> Self {
        // SAFETY: takes and gives only a number.
        Self(unsafe { now() })
    }
    pub fn elapsed(&self) -> Duration {
        Duration::from_secs_f64((Self::now().0 - self.0).max(0.0) / 1000.0)
    }
}

pub fn sleep(time: Duration) {
    // SAFETY: takes only a number.
    unsafe { pause(time.as_secs_f64() * 1000.0) }
}

struct Out(u32);

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // SAFETY: the page reads `len` bytes from there before it returns.
        unsafe { print(self.0, bytes.as_ptr(), bytes.len()) };
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The page, as if it were a connection to clx.
struct Page {
    line: Vec<u8>,
    answers: Arc<Mutex<VecDeque<u8>>>,
}

impl Page {
    fn connect() -> io::Result<Self> {
        // SAFETY: no arguments.
        unsafe { connected() };
        Ok(Self {
            line: Vec::new(),
            answers: Arc::default(),
        })
    }
}

impl Conn for Page {
    fn duplicate(&self) -> io::Result<Self> {
        Ok(Self {
            line: Vec::new(),
            answers: self.answers.clone(),
        })
    }
    fn finish_writing(&self) -> io::Result<()> {
        Ok(())
    }
    fn peer_gone(&self) -> bool {
        false
    }
    fn set_patience(&self, _: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
    fn peer_finished(&self) -> bool {
        false
    }
}

impl Write for Page {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.line.extend(bytes);
        while let Some(end) = self.line.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.line.drain(..=end).collect();
            // SAFETY: `ask` reads `end` bytes; `take` writes as many as `ask` said.
            let answer = unsafe {
                let mut answer = vec![0; ask(line.as_ptr(), end)];
                take(answer.as_mut_ptr());
                answer
            };
            let mut answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
            answers.extend(answer);
            answers.push_back(b'\n');
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Page {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let mut answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        answers.read(to)
    }
}

type Prompt = Repl<'static, Page, fn() -> io::Result<Page>>;

thread_local! {
    static PROMPT: RefCell<Option<Prompt>> = const { RefCell::new(None) };
}

fn prompt() -> io::Result<Prompt> {
    let link = Link::new(Page::connect()?)?;
    let (out, err) = (Box::leak(Box::new(Out(1))), Box::leak(Box::new(Out(2))));
    Ok(Repl::new(Run::new(link, out, err, "clx-do"), Page::connect))
}

/// Room for a text of the page. The next call with it takes it back.
#[no_mangle]
extern "C" fn room(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// # Safety
/// `text` and `len` are from `room`, once.
unsafe fn given(text: *mut u8, len: usize) -> Box<[u8]> {
    Box::from_raw(std::ptr::slice_from_raw_parts_mut(text, len))
}

/// A line at the prompt: 0 done, 1 failed, 2 a block is open, 3 quit.
///
/// # Safety
/// `text` and `len` are from `room`, once.
#[no_mangle]
unsafe extern "C" fn line(text: *mut u8, len: usize) -> i32 {
    let text = given(text, len);
    PROMPT.with_borrow_mut(|open| {
        if open.is_none() {
            *open = prompt().ok();
        }
        match open.as_mut().map(|prompt| prompt.line(&text)) {
            Some(Ok(Heard::Done)) => 0,
            Some(Ok(Heard::More)) => 2,
            Some(Ok(Heard::Quit)) => {
                *open = None;
                3
            }
            _ => 1,
        }
    })
}

/// A whole script, as `clx-do -f` performs it. Gives the exit status.
///
/// # Safety
/// `text` and `len` are from `room`, once.
#[no_mangle]
unsafe extern "C" fn script(text: *mut u8, len: usize) -> i32 {
    let text = given(text, len);
    let (out, err) = (&mut Out(1), &mut Out(2));
    match Source::whole(&text, &Variables::new()) {
        Ok(source) => match Page::connect() {
            Ok(page) => converse(page, Start::default(), source, out, err, "clx-do"),
            Err(_) => 1,
        },
        Err(Mistake { line, text, why }) => {
            let _ = writeln!(err, "clx-do: line {line}: {why}: {text}");
            64
        }
    }
}
