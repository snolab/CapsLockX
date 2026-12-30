//! Mock Platform for unit tests. Records every call into a shared log.

use crate::access::{Access, Allowed};
use crate::hit::Hit;
use crate::key_code::KeyCode;
use crate::platform::{Area, ArrangeMode, Front, MouseButton, Platform, PttTrayState, Scene};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    KeyDown(KeyCode),
    KeyUp(KeyCode),
    KeyTapExtended(KeyCode),
    MouseMove(i32, i32),
    MouseMoveTo(i32, i32),
    ScrollV(i32),
    ScrollH(i32),
    MouseButton(MouseButton, bool),
    CycleWindows(i32),
    ArrangeWindows(ArrangeMode),
    CloseTab,
    CloseWindow,
    KillWindow,
    SetWindowTransparent(u8),
    RestoreWindow,
    ToggleWindowTopmost,
    SendActiveWindowToBack,
    OnInputLost,
    SwitchToDesktop(u32),
    MoveWindowToDesktop(u32),
    TypeText(String),
    OpenPreferences,
    ShowVoiceOverlay,
    HideVoiceOverlay,
    UpdateVoiceSubtitle(String),
    SetPttTrayState(PttTrayState),
    GetSelectedText,
    GetClipboardText,
    SetClipboardText(String),
    ShowBrainstormOverlay(String),
    HideBrainstormOverlay,
    ShowPromptInput(String, String, String),
    ToggleDarkMode,
    Restart,
    ShowTaken(Area),
    ShowNote(String),
    Reveal(String),
    Pick(String),
    BringToFront(u64),
    OpenApp(String),
    IntroduceAgents { may_close: bool },
}

pub struct MockPlatform {
    pub calls: Mutex<Vec<Call>>,
    pub clipboard: Mutex<String>,
    pub selected: Mutex<String>,
    pub prompt_response: Mutex<Option<String>>,
    /// `None` until something moves the pointer to a known point.
    pub cursor: Mutex<Option<(i32, i32)>>,
    /// Mouse buttons that are down.
    pub down: Mutex<Vec<MouseButton>>,
    /// How many presses there had been, each time that a click was not to belong to them.
    pub begins: Mutex<Vec<usize>>,
    /// What programs may do.
    pub allowed: Mutex<Allowed>,
    pub front: Mutex<Result<Front, String>>,
    /// The windows behind it.
    pub behind: Mutex<Vec<Front>>,
    /// Why the system lets clx do nothing, if so.
    pub unable: Mutex<Option<String>>,
    /// How long it takes to do something.
    pub slow: Mutex<Duration>,
    /// Where the pointer can be, if it has to stay somewhere.
    pub screen: Mutex<Option<Area>>,
    /// A hand moves the pointer there while a press waits.
    pub hand: Mutex<Option<(i32, i32)>>,
    /// Points further right than that, and windows with a higher number, belong to a program that
    /// the system protects from clx.
    pub protected: Mutex<Option<i32>>,
}

/// Why nothing can be done there.
pub const PROTECTED: &str = "no_window: that program is protected";

impl MockPlatform {
    pub fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            clipboard: Mutex::new(String::new()),
            selected: Mutex::new(String::new()),
            prompt_response: Mutex::new(None),
            cursor: Mutex::new(None),
            down: Mutex::new(Vec::new()),
            begins: Mutex::default(),
            allowed: Mutex::new(Allowed {
                act: true,
                read: true,
                capture: true,
                outside: true,
            }),
            front: Mutex::new(Ok(Front {
                also: Vec::new(),
                id: 7,
                app: "Notes".into(),
                title: "Tea".into(),
                area: (100, 50, 400, 300),
            })),
            behind: Mutex::default(),
            unable: Mutex::new(None),
            slow: Mutex::default(),
            screen: Mutex::default(),
            hand: Mutex::default(),
            protected: Mutex::default(),
        }
    }

    fn is_protected(&self, number: i64) -> bool {
        let limit = *self.protected.lock().unwrap();
        limit.is_some_and(|limit| number > limit.into())
    }

    fn log(&self, c: Call) {
        self.calls.lock().unwrap().push(c);
        let slow = *self.slow.lock().unwrap();
        if !slow.is_zero() {
            std::thread::sleep(slow);
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.calls.lock().unwrap().clear();
    }

    pub fn count(&self, pred: impl Fn(&Call) -> bool) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| pred(*c))
            .count()
    }

    /// Poll until `calls()` returns the expected vec or 500ms elapses.
    /// Use this after invoking a module that dispatches its side effects
    /// onto a background thread (e.g. window_manager close/arrange).
    pub fn wait_calls(&self, expected: &[Call]) -> Vec<Call> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        loop {
            let actual = self.calls();
            if actual == expected || std::time::Instant::now() >= deadline {
                return actual;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

impl Default for MockPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for MockPlatform {
    fn key_down(&self, k: KeyCode) {
        self.log(Call::KeyDown(k));
    }
    fn key_up(&self, k: KeyCode) {
        self.log(Call::KeyUp(k));
    }
    fn key_tap_extended(&self, k: KeyCode) {
        self.log(Call::KeyTapExtended(k));
    }
    fn mouse_move(&self, dx: i32, dy: i32) {
        self.log(Call::MouseMove(dx, dy));
    }
    fn mouse_move_to(&self, x: i32, y: i32) -> bool {
        self.log(Call::MouseMoveTo(x, y));
        *self.cursor.lock().unwrap() = Some((x, y));
        true
    }
    fn cursor_pos(&self) -> Option<(i32, i32)> {
        *self.cursor.lock().unwrap()
    }
    fn clamp_to_screens(&self, x: i32, y: i32) -> (i32, i32) {
        match *self.screen.lock().unwrap() {
            Some((left, top, w, h)) => (x.clamp(left, left + w - 1), y.clamp(top, top + h - 1)),
            None => (x, y),
        }
    }
    fn front(&self) -> Result<Front, String> {
        let front = self.front.lock().unwrap().clone()?;
        match self.is_protected(front.id as i64) {
            true => Err(PROTECTED.into()),
            false => Ok(front),
        }
    }
    fn is_in_front(&self, window: &Front) -> bool {
        let front = self.front.lock().unwrap();
        front.as_ref().is_ok_and(|front| front.id == window.id)
    }
    fn screen(&self) -> Result<Area, String> {
        Ok((0, 0, 1000, 800))
    }
    /// Says what it would show, as if that were in it.
    fn read_ocr(&self, of: Scene, area: Area) -> Result<serde_json::Value, String> {
        self.picture(of, area).map(|seen| serde_json::json!([seen]))
    }
    fn picture(&self, of: Scene, area: Area) -> Result<String, String> {
        Ok(match of {
            Scene::Window(front) => format!("window {} {area:?}", front.id),
            Scene::Screen => format!("screen {area:?}"),
        })
    }
    fn show_taken(&self, area: Area) {
        self.log(Call::ShowTaken(area));
    }
    fn show_note(&self, text: &str, _time: Duration) -> Result<(), String> {
        self.log(Call::ShowNote(text.into()));
        Ok(())
    }
    fn introduce_agents(&self, may_close: bool) {
        self.log(Call::IntroduceAgents { may_close });
    }
    fn read_tree(&self, beyond: bool) -> Result<String, String> {
        Ok(if beyond { "whole tree" } else { "tree" }.into())
    }
    fn hit(&self, id: &str, x: i32, y: i32) -> Result<Hit, String> {
        Ok(match id {
            "7" => Hit::Meant,
            "8" => Hit::Around,
            _ => Hit::Other(format!("Text {:?}", format!("{x} {y}"))),
        })
    }
    fn reveal(&self, id: &str) -> Result<(), String> {
        self.log(Call::Reveal(id.into()));
        Ok(())
    }
    fn pick(&self, id: &str) -> Result<(), String> {
        self.log(Call::Pick(id.into()));
        Ok(())
    }
    fn windows(&self) -> Result<Vec<Front>, String> {
        let front = self.front.lock().unwrap().clone();
        let behind = self.behind.lock().unwrap().clone();
        Ok(front.into_iter().chain(behind).collect())
    }
    /// One that is called "stuck" stays where it is, and the program of a "busy" one does not
    /// answer.
    fn bring_to_front(&self, window: &Front) -> Result<(), String> {
        if window.title == "busy" {
            return Err(format!("unclear: {} does not answer", window.app));
        }
        self.log(Call::BringToFront(window.id));
        if window.title == "stuck" {
            return Ok(());
        }
        let mut behind = self.behind.lock().unwrap();
        behind.retain(|other| other.id != window.id);
        let old = std::mem::replace(&mut *self.front.lock().unwrap(), Ok(window.clone()));
        behind.splice(0..0, old);
        Ok(())
    }
    /// It is there at the third look, or never if it is called "Slow".
    fn open_app(&self, name: &str) -> Result<Box<dyn Fn() -> bool>, String> {
        self.log(Call::OpenApp(name.into()));
        let (never, looks) = (name == "Slow", AtomicU32::new(0));
        Ok(Box::new(move || {
            looks.fetch_add(1, Ordering::Relaxed) >= 2 && !never
        }))
    }
    fn allows(&self, what: Access) -> Result<(), String> {
        self.allowed.lock().unwrap().check(what, None)
    }
    fn able(&self, _what: Access) -> Result<(), String> {
        self.unable.lock().unwrap().clone().map_or(Ok(()), Err)
    }
    fn scroll_v(&self, d: i32) {
        self.log(Call::ScrollV(d));
    }
    fn scroll_h(&self, d: i32) {
        self.log(Call::ScrollH(d));
    }
    fn ready_to_press(&self) {
        let presses = self.count(|call| matches!(call, Call::MouseButton(_, true)));
        self.begins.lock().unwrap().push(presses);
        if let Some(to) = *self.hand.lock().unwrap() {
            *self.cursor.lock().unwrap() = Some(to);
        }
    }
    fn can_point_here(&self) -> Result<(), String> {
        let (x, _) = self.cursor_pos().unwrap_or_default();
        match self.is_protected(x.into()) {
            true => Err(PROTECTED.into()),
            false => Ok(()),
        }
    }
    fn mouse_button(&self, b: MouseButton, p: bool) {
        self.log(Call::MouseButton(b, p));
        let mut down = self.down.lock().unwrap();
        down.retain(|held| *held != b);
        if p {
            down.push(b);
        }
    }
    fn mouse_button_is_down(&self, b: MouseButton) -> Option<bool> {
        Some(self.down.lock().unwrap().contains(&b))
    }
    fn cycle_windows(&self, dir: i32) {
        self.log(Call::CycleWindows(dir));
    }
    fn arrange_windows(&self, m: ArrangeMode) {
        self.log(Call::ArrangeWindows(m));
    }
    fn close_tab(&self) {
        self.log(Call::CloseTab);
    }
    fn close_window(&self) {
        self.log(Call::CloseWindow);
    }
    fn kill_window(&self) {
        self.log(Call::KillWindow);
    }
    fn set_window_transparent(&self, a: u8) {
        self.log(Call::SetWindowTransparent(a));
    }
    fn restore_window(&self) {
        self.log(Call::RestoreWindow);
    }
    fn toggle_window_topmost(&self) {
        self.log(Call::ToggleWindowTopmost);
    }
    fn switch_to_desktop(&self, i: u32) {
        self.log(Call::SwitchToDesktop(i));
    }
    fn move_window_to_desktop(&self, i: u32) {
        self.log(Call::MoveWindowToDesktop(i));
    }
    fn type_text(&self, t: &str) {
        self.log(Call::TypeText(t.into()));
    }
    fn can_type(&self, _text: &str) -> Result<(), String> {
        Ok(())
    }
    fn open_preferences(&self) {
        self.log(Call::OpenPreferences);
    }
    fn show_voice_overlay(&self) {
        self.log(Call::ShowVoiceOverlay);
    }
    fn hide_voice_overlay(&self) {
        self.log(Call::HideVoiceOverlay);
    }
    fn update_voice_subtitle(&self, t: &str) {
        self.log(Call::UpdateVoiceSubtitle(t.into()));
    }
    fn set_ptt_tray_state(&self, s: PttTrayState) {
        self.log(Call::SetPttTrayState(s));
    }
    fn get_selected_text(&self) -> String {
        self.log(Call::GetSelectedText);
        self.selected.lock().unwrap().clone()
    }
    fn get_clipboard_text(&self) -> String {
        self.log(Call::GetClipboardText);
        self.clipboard.lock().unwrap().clone()
    }
    fn set_clipboard_text(&self, t: &str) {
        self.log(Call::SetClipboardText(t.into()));
        *self.clipboard.lock().unwrap() = t.into();
    }
    fn show_brainstorm_overlay(&self, t: &str) {
        self.log(Call::ShowBrainstormOverlay(t.into()));
    }
    fn hide_brainstorm_overlay(&self) {
        self.log(Call::HideBrainstormOverlay);
    }
    fn show_prompt_input(&self, title: &str, msg: &str, pre: &str) -> Option<String> {
        self.log(Call::ShowPromptInput(title.into(), msg.into(), pre.into()));
        self.prompt_response.lock().unwrap().clone()
    }
    fn on_input_lost(&self) {
        self.log(Call::OnInputLost);
    }
    fn send_active_window_to_back(&self) {
        self.log(Call::SendActiveWindowToBack);
    }
    fn toggle_dark_mode(&self) {
        self.log(Call::ToggleDarkMode);
    }
    fn restart(&self) {
        self.log(Call::Restart);
    }
}
