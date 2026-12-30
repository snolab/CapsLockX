//! What programs may do through `clx-do`. The user decides, each kind on its own, and all
//! of it is off at first.
//!
//! This is for accidents and for agents that do more than they were asked. It does not
//! stop a harmful program: whatever runs as the user can also change the settings file.
//!
//! The reasons have a code in front, as `clx_ipc::Code` has them.

use std::path::Path;
use std::sync::Mutex;

/// A kind of thing that a program can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Keys and text, which go to what is in front.
    Keys,
    /// The pointer with its buttons and its wheel.
    Pointer,
    /// Names and texts of the front window, from accessibility.
    Read,
    /// Texts in the picture of it.
    Ocr,
}

/// What the user has switched on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Allowed {
    pub act: bool,
    pub read: bool,
}

/// The keys in the settings file.
pub const ACT: &str = "clx_do_act";
pub const READ: &str = "clx_do_read";

impl Allowed {
    /// From the settings file as it is now, so that a change counts at once. What cannot
    /// be read is off.
    pub fn from_settings(file: &Path) -> Self {
        let settings = std::fs::read(file)
            .ok()
            .and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok());
        let on = |key| settings.as_ref().and_then(|s| s.get(key)?.as_bool()) == Some(true);
        Self {
            act: on(ACT),
            read: on(READ),
        }
    }

    pub fn any(self) -> bool {
        self.act || self.read
    }

    /// If not, what the user can do about it. `file` is where that is written on a system
    /// without a page for it.
    pub fn check(self, what: Access, file: Option<&Path>) -> Result<(), String> {
        let (on, about, key, switch) = match what {
            Access::Keys | Access::Pointer => (
                self.act,
                "typing and clicking",
                ACT,
                "Let clx-do type and click",
            ),
            Access::Read | Access::Ocr => (
                self.read,
                "reading the screen",
                READ,
                "Let clx-do read the screen",
            ),
        };
        let how = match file {
            _ if on => return Ok(()),
            None => format!("turn on \"{switch}\" in the CapsLockX preferences"),
            // Often there is no such file yet, so all of its text.
            Some(file) => format!("put {{\"{key}\": true}} into the file {}", file.display()),
        };
        Err(format!(
            "not_allowed: {about} is off for programs. Only the user decides that, and can {how}"
        ))
    }

    /// In words, for the menu: "type and click, read the screen".
    pub fn in_words(self) -> String {
        let words = [(self.act, "type and click"), (self.read, "read the screen")];
        let on = words.iter().filter(|(on, _)| *on);
        on.map(|(_, words)| *words).collect::<Vec<_>>().join(", ")
    }
}

/// Turning everything off counts even if the settings file cannot be changed.
#[derive(Debug, Default)]
pub struct TurnedOff(Mutex<Option<Allowed>>);

impl TurnedOff {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn said(&self) -> std::sync::MutexGuard<'_, Option<Allowed>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The user turned everything off, but the file still says `file`.
    pub fn although(&self, file: Allowed) {
        *self.said() = Some(file).filter(|file| file.any());
    }

    /// The file was changed after all.
    pub fn forget(&self) {
        *self.said() = None;
    }

    /// What counts while the file says `file`. As soon as it says something else, the file
    /// counts again.
    pub fn over(&self, file: Allowed) -> Allowed {
        let mut said = self.said();
        if *said == Some(file) {
            return Allowed::default();
        }
        *said = None;
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turned_off_without_a_file_that_can_be_changed() {
        let (both, act) = (
            Allowed {
                act: true,
                read: true,
            },
            Allowed {
                act: true,
                read: false,
            },
        );
        let off = TurnedOff::new();
        assert_eq!(off.over(both), both);
        off.although(both);
        assert_eq!(off.over(both), Allowed::default());
        assert_eq!(off.over(both), Allowed::default());
        // Somebody changed the file.
        assert_eq!(off.over(act), act);
        assert_eq!(off.over(both), both);
        off.although(both);
        off.forget();
        assert_eq!(off.over(both), both);
    }

    #[test]
    fn only_true_is_on() {
        let file = std::env::temp_dir().join(format!("clx-access-{}.json", std::process::id()));
        let read = |text: &str| {
            std::fs::write(&file, text).unwrap();
            Allowed::from_settings(&file)
        };
        let both = |act, read| Allowed { act, read };
        assert_eq!(read(r#"{"clx_do_act":true}"#), both(true, false));
        assert_eq!(read(r#"{"clx_do_read":true,"x":1}"#), both(false, true));
        for off in [
            "",
            "{}",
            "{\"clx_do_act\":true",
            r#"{"clx_do_act":"true","clx_do_read":1}"#,
            r#"[{"clx_do_act":true}]"#,
        ] {
            assert_eq!(read(off), both(false, false), "{off}");
        }
        std::fs::remove_file(&file).unwrap();
        assert_eq!(Allowed::from_settings(&file), Allowed::default());
    }

    #[test]
    fn each_kind_needs_its_own_switch() {
        for (act, read) in [(false, false), (true, false), (false, true), (true, true)] {
            let allowed = Allowed { act, read };
            assert_eq!(allowed.check(Access::Keys, None).is_ok(), act);
            assert_eq!(allowed.check(Access::Pointer, None).is_ok(), act);
            assert_eq!(allowed.check(Access::Read, None).is_ok(), read);
            assert_eq!(allowed.check(Access::Ocr, None).is_ok(), read);
            assert_eq!(allowed.any(), act || read);
            assert_eq!(allowed.in_words().is_empty(), !allowed.any());
        }
        let off = Allowed::default();
        let why = off.check(Access::Keys, None).unwrap_err();
        assert!(why.starts_with("not_allowed: ") && why.contains("\"Let clx-do type and click\""));
        let why = off.check(Access::Read, Some(Path::new("/x/c.json")));
        assert!(why
            .unwrap_err()
            .contains("{\"clx_do_read\": true} into the file /x/c.json"));
    }
}
