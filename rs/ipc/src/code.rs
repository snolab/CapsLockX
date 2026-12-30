//! Why a line was not done, as one word for programs. The text after it is for people.
//!
//! clx puts the word in front of its reason: `err not_allowed: typing is off`. An older
//! clx does not, and then it is [`Code::Failed`].

use std::fmt;

macro_rules! codes {
    ($($name:ident $word:literal $about:literal)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Code { $(#[doc = $about] $name,)* }

        impl Code {
            pub const ALL: &'static [Code] = &[$(Code::$name),*];

            pub fn word(self) -> &'static str {
                match self { $(Code::$name => $word),* }
            }

            /// What it means, in a few words.
            pub fn about(self) -> &'static str {
                match self { $(Code::$name => $about),* }
            }
        }
    };
}

codes! {
    NotFound "not_found" "nothing in the front window matches"
    OutOfView "out_of_view" "it is there, but one has to scroll to it first"
    Ambiguous "ambiguous" "several match, and it is not clear which one is meant"
    Unclear "unclear" "only a part could be read, so it cannot be told"
    NoWindow "no_window" "no window that clx can read is in front now"
    Timeout "timeout" "the time or the tries ran out; `cause` is the code of the last look"
    NotTrue "not_true" "what an `assert` says does not hold"
    Disabled "disabled" "it is there, but greyed out"
    Covered "covered" "something else lies on it"
    Refused "refused" "clx-do never does that: read or fill a password field, press Tab or Enter by way of a text"
    NoEffect "no_effect" "tried, but the field or the pointer is not as it should be"
    Interrupted "interrupted" "somebody used the mouse meanwhile"
    Locked "locked" "the screen is locked"
    NotAllowed "not_allowed" "the user has not switched that on in the CapsLockX preferences"
    NoPermission "no_permission" "the system does not let clx do it"
    NotSupported "not_supported" "this system, this version of clx or this element cannot do it"
    BadLine "bad_line" "not written correctly"
    Skipped "skipped" "not done, because a line before it failed"
    NotRunning "not_running" "clx is not running"
    Lost "lost" "the connection to clx ended"
    Failed "failed" "anything else, and `fail`"
}

impl Code {
    /// The reason as clx answers it.
    pub fn because(self, why: impl fmt::Display) -> String {
        format!("{}: {why}", self.word())
    }

    /// The code and the text of a reason.
    pub fn split(reason: &str) -> (Code, &str) {
        let known = reason.split_once(": ").and_then(|(word, why)| {
            let code = Self::ALL.iter().find(|code| code.word() == word)?;
            Some((*code, why))
        });
        known.unwrap_or((Code::Failed, reason))
    }

    /// It can be otherwise a moment later, without anybody changing a setting.
    pub fn may_pass(self) -> bool {
        use Code::*;
        matches!(
            self,
            NotFound | OutOfView | Ambiguous | Unclear | NoWindow | NotTrue | Disabled | Covered
        )
    }
}
