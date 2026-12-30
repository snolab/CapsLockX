//! What programs may do through `clx-do`. The user decides, each kind on its own, and all
//! of it is off at first.
//!
//! This is for accidents and for agents that do more than they were asked. It does not
//! stop a harmful program: whatever runs as the user can also change the settings file.
//!
//! The reasons have a code in front, as `clx_ipc::Code` has them.

use std::io::ErrorKind;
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
    /// The picture itself.
    Capture,
    /// What is not in the front window, for one of the last two.
    Outside,
}

/// What the user has switched on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Allowed {
    pub act: bool,
    pub read: bool,
    pub capture: bool,
    /// Alone it allows nothing.
    pub outside: bool,
}

/// The keys in the settings file.
pub const ACT: &str = "clx_do_act";
pub const READ: &str = "clx_do_read";
pub const CAPTURE: &str = "clx_do_capture";
pub const OUTSIDE: &str = "clx_do_whole_screen";

impl Allowed {
    pub const NOTHING: Self = Self {
        act: false,
        read: false,
        capture: false,
        outside: false,
    };

    /// From the settings file as it is now, so that a change counts at once. `None` if it
    /// cannot be read, and then nothing is allowed.
    pub fn from_settings(file: &Path) -> Option<Self> {
        match std::fs::read(file) {
            Ok(text) => serde_json::from_slice(&text).ok().map(|all| Self::of(&all)),
            // There is none yet.
            Err(e) if e.kind() == ErrorKind::NotFound => Some(Self::NOTHING),
            Err(_) => None,
        }
    }

    /// Only `true` is on.
    pub fn of(settings: &serde_json::Value) -> Self {
        let on = |key| settings.get(key).and_then(serde_json::Value::as_bool) == Some(true);
        Self {
            act: on(ACT),
            read: on(READ),
            capture: on(CAPTURE),
            outside: on(OUTSIDE),
        }
    }

    /// Each key of the settings file, and whether it is on.
    pub fn switches(self) -> [(&'static str, bool); 4] {
        [
            (ACT, self.act),
            (READ, self.read),
            (CAPTURE, self.capture),
            (OUTSIDE, self.outside),
        ]
    }

    pub fn any(self) -> bool {
        self.act || self.read || self.capture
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
            Access::Capture => (
                self.capture,
                "taking pictures",
                CAPTURE,
                "Let clx-do take pictures of the front window",
            ),
            Access::Outside => (
                self.outside,
                "seeing more than the front window",
                OUTSIDE,
                "Let clx-do see the whole screen",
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
        let (read, pictures) = match self.outside {
            true => ("read the whole screen", "take pictures of the whole screen"),
            false => ("read the screen", "take pictures"),
        };
        let words = [
            (self.act, "type and click"),
            (self.read, read),
            (self.capture, pictures),
        ];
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

    /// The user turned everything off, but the file still says `file`. If it cannot be read,
    /// give what counted until now.
    pub fn although(&self, file: Allowed) {
        *self.said() = Some(file).filter(|file| file.any());
    }

    /// The file was changed after all.
    pub fn forget(&self) {
        *self.said() = None;
    }

    /// What counts while the file says `file`, `None` if it cannot be read. As soon as it says
    /// something else, the file counts again.
    pub fn over(&self, file: Option<Allowed>) -> Allowed {
        let Some(file) = file else {
            return Allowed::NOTHING;
        };
        let mut said = self.said();
        if *said == Some(file) {
            return Allowed::NOTHING;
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
        let act = Allowed {
            act: true,
            ..Default::default()
        };
        let both = Allowed { read: true, ..act };
        let off = TurnedOff::new();
        assert_eq!(off.over(Some(both)), both);
        off.although(both);
        assert_eq!(off.over(Some(both)), Allowed::NOTHING);
        // It cannot be read for a moment, and that is no change.
        assert_eq!(off.over(None), Allowed::NOTHING);
        assert_eq!(off.over(Some(both)), Allowed::NOTHING);
        // Somebody changed the file.
        assert_eq!(off.over(Some(act)), act);
        assert_eq!(off.over(Some(both)), both);
        off.although(both);
        off.forget();
        assert_eq!(off.over(Some(both)), both);
    }

    #[test]
    fn only_true_is_on() {
        let file = std::env::temp_dir().join(format!("clx-access-{}.json", std::process::id()));
        let read = |text: &str| {
            std::fs::write(&file, text).unwrap();
            Allowed::from_settings(&file)
        };
        for (key, _) in Allowed::NOTHING.switches() {
            let found = read(&format!(r#"{{"{key}":true,"x":1}}"#)).unwrap();
            let on = found.switches().into_iter().filter(|(_, on)| *on);
            assert_eq!(on.collect::<Vec<_>>(), [(key, true)]);
        }
        for off in [
            "{}",
            r#"{"clx_do_act":"true","clx_do_read":1}"#,
            r#"[{"clx_do_act":true}]"#,
        ] {
            assert_eq!(read(off), Some(Allowed::NOTHING), "{off}");
        }
        for damaged in ["", "{\"clx_do_act\":true"] {
            assert_eq!(read(damaged), None, "{damaged}");
        }
        std::fs::remove_file(&file).unwrap();
        assert_eq!(Allowed::from_settings(&file), Some(Allowed::NOTHING));
    }

    #[test]
    fn each_kind_needs_its_own_switch() {
        for bits in 0..16 {
            let [act, read, capture, outside] = [1, 2, 4, 8].map(|bit| bits & bit != 0);
            let allowed = Allowed {
                act,
                read,
                capture,
                outside,
            };
            for (what, on) in [
                (Access::Keys, act),
                (Access::Pointer, act),
                (Access::Read, read),
                (Access::Ocr, read),
                (Access::Capture, capture),
                (Access::Outside, outside),
            ] {
                assert_eq!(allowed.check(what, None).is_ok(), on, "{what:?}");
            }
            assert_eq!(allowed.any(), act || read || capture);
            assert_eq!(allowed.in_words().is_empty(), !allowed.any());
        }
        let off = Allowed::NOTHING;
        let why = off.check(Access::Keys, None).unwrap_err();
        assert!(why.starts_with("not_allowed: ") && why.contains("\"Let clx-do type and click\""));
        let why = off.check(Access::Read, Some(Path::new("/x/c.json")));
        assert!(why
            .unwrap_err()
            .contains("{\"clx_do_read\": true} into the file /x/c.json"));
    }
}
