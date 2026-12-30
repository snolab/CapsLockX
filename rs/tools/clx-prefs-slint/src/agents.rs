//! The window that shows how to connect an agent, `clx agents-window`. CLX+M opens it while
//! nobody listens, see `capslockx_core::calls`.

use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};

use crate::{exit_with_parent, fit_to_screen, load_config, save_switch, switches, AgentsWindow};

/// What this window has from the clx it belongs to.
pub struct Clx {
    /// For the agent.
    pub prompt: String,
    pub elevated: bool,
    /// Whether it has worked.
    pub copy: Box<dyn Fn(&str) -> bool>,
    /// It asks another process.
    pub listening: Box<dyn Fn() -> Listening + Send>,
}

#[derive(Default)]
pub struct Listening {
    /// Who listens now, the one that is called first in front.
    pub names: Vec<String>,
    /// Who listened last, if nobody does.
    pub last: Option<String>,
}

pub fn run(clx: Clx) -> Result<(), Box<dyn std::error::Error>> {
    exit_with_parent();
    let win = AgentsWindow::new()?;
    win.set_prompt(clx.prompt.trim_end().into());
    win.set_elevated(clx.elevated);
    show_agents(&win, &Listening::default());
    show_switches(&win);

    let answer = Rc::new(Timer::default());
    let weak = win.as_weak();
    win.on_copy(move || {
        let copied = (clx.copy)(&clx.prompt);
        let Some(win) = weak.upgrade() else { return };
        win.set_copy_says(match copied {
            true => "Copied".into(),
            false => "Not copied: another program uses the clipboard. Try again".into(),
        });
        let weak = weak.clone();
        let back = move || {
            if let Some(win) = weak.upgrade() {
                win.set_copy_says("Copy".into());
            }
        };
        let time = if copied { 1500 } else { 5000 };
        answer.start(TimerMode::SingleShot, Duration::from_millis(time), back);
    });
    win.on_clx_do_toggled(|key, on| save_switch(&key, on));

    // The tray menu and the preferences change the same switches.
    let look = Timer::default();
    let weak = win.as_weak();
    look.start(TimerMode::Repeated, Duration::from_millis(500), move || {
        if let Some(win) = weak.upgrade() {
            show_switches(&win);
        }
    });

    let weak = win.as_weak();
    std::thread::spawn(move || loop {
        let listening = (clx.listening)();
        let shown = weak.upgrade_in_event_loop(move |win| show_agents(&win, &listening));
        if shown.is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    });

    fit_to_screen();
    win.run()?;
    Ok(())
}

/// As the file has them now.
fn show_switches(win: &AgentsWindow) {
    let (settings, problem) = load_config();
    let [act, read, capture, whole_screen] = switches(&settings);
    win.set_problem(problem.into());
    win.set_clx_do_act(act);
    win.set_clx_do_read(read);
    win.set_clx_do_capture(capture);
    win.set_clx_do_whole_screen(whole_screen);
}

fn show_agents(win: &AgentsWindow, Listening { names, last }: &Listening) {
    let (agents, mut call) = match (&names[..], last) {
        ([], None) => (
            "No agent is connected yet. It shows up here as soon as it listens.".to_owned(),
            String::new(),
        ),
        ([], Some(last)) => (
            format!(
                "{last} does not listen now. Tell it to wait for your call, or give the text to \
                 another agent."
            ),
            String::new(),
        ),
        (names, _) => (
            format!("Connected: {}", names.join(", ")),
            "Press CapsLock+M, or Space+M, when it should look at what you have in front of you."
                .to_owned(),
        ),
    };
    if let [first, _, ..] = &names[..] {
        call += &format!(" That calls {first}, the last one that came.");
    }
    win.set_agents(agents.into());
    win.set_call(call.into());
}
