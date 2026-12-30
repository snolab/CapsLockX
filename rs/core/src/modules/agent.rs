//! CLX+M calls the agent that listens, see [`crate::calls`]. If none does, and always with
//! Shift, it shows how to connect one, or hides that again.
//!
//! clx has no agent of its own. Any agent that can run a command can use `clx-do`.

use std::sync::Arc;
use std::time::Duration;

use crate::calls::{Call, Called, Calls};
use crate::key_code::{KeyCode, Modifiers};
use crate::platform::Platform;

/// The few words about who was called.
const NOTED: Duration = Duration::from_millis(1500);

pub struct AgentModule {
    platform: Arc<dyn Platform>,
    calls: &'static Calls,
}

impl AgentModule {
    pub fn new(platform: Arc<dyn Platform>) -> Self {
        Self::with(platform, Calls::shared())
    }

    fn with(platform: Arc<dyn Platform>, calls: &'static Calls) -> Self {
        Self { platform, calls }
    }

    pub fn on_key_down(&self, key: KeyCode, mods: &Modifiers) -> bool {
        if key != KeyCode::M {
            return false;
        }
        let (platform, calls, introduce) = (self.platform.clone(), self.calls, mods.shift);
        // It waits for the agent, and this is the thread that all keys go through.
        let work = move || {
            if introduce {
                return platform.introduce_agents(true);
            }
            let note = |text: String| {
                let _ = platform.show_note(&text, NOTED);
            };
            // One at a time: whoever waits for something to happen presses again.
            let Some(turn) = calls.turn() else { return };
            match calls.call(&turn, || Call::now(platform.as_ref())) {
                Called::Heard(name) => note(format!("Called {name}")),
                Called::AtWork(name) => note(format!("{name} was called already")),
                // Some seconds later, so not what closes a window that is open.
                Called::Unheard => platform.introduce_agents(false),
                Called::Nobody => platform.introduce_agents(true),
            }
        };
        let _ = std::thread::Builder::new()
            .name("clx-call".into())
            .spawn(work);
        true
    }

    pub fn is_mapped_key(&self, key: KeyCode) -> bool {
        key == KeyCode::M
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::Allowed;
    use crate::calls::News;
    use crate::test_platform::{Call as Did, MockPlatform};

    fn module() -> (AgentModule, Arc<MockPlatform>, &'static Calls) {
        let platform = Arc::new(MockPlatform::new());
        let calls: &'static Calls = Box::leak(Box::default());
        (AgentModule::with(platform.clone(), calls), platform, calls)
    }

    /// The same keys close it.
    const TOGGLED: Did = Did::IntroduceAgents { may_close: true };

    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
        win: false,
    };

    #[test]
    fn shows_how_to_connect_an_agent_if_none_listens() {
        let (module, platform, _) = module();
        assert!(module.on_key_down(KeyCode::M, &Modifiers::default()));
        assert_eq!(platform.wait_calls(&[TOGGLED]), [TOGGLED]);
        for other in [KeyCode::A, KeyCode::B, KeyCode::Escape] {
            assert!(!module.on_key_down(other, &Modifiers::default()));
            assert!(!module.is_mapped_key(other));
        }
    }

    #[test]
    fn calls_the_agent_that_listens() {
        let (module, platform, calls) = module();
        let agent = calls.listen(None, "Tea");
        let front = |news| match news {
            News::Call(call) => call.front,
            other => panic!("{other:?}"),
        };
        let listening = std::thread::spawn(move || {
            let first = agent.next(|| false);
            (front(first), front(agent.next(|| false)))
        });
        assert!(module.on_key_down(KeyCode::M, &Modifiers::default()));
        let note = [Did::ShowNote("Called Tea".into())];
        assert_eq!(platform.wait_calls(&note), note);
        // The window in front has a name only for programs that may read it.
        *platform.allowed.lock().unwrap() = Allowed::NOTHING;
        platform.clear();
        assert!(module.on_key_down(KeyCode::M, &Modifiers::default()));
        let (first, second) = listening.join().unwrap();
        assert_eq!(first, Some(("Notes".into(), "Tea".into())));
        assert_eq!(second, None);
        // That one ended without having heard it. The window does not close by a call.
        let shown = [Did::IntroduceAgents { may_close: false }];
        assert_eq!(platform.wait_calls(&shown), shown);
    }

    #[test]
    fn says_so_while_the_agent_is_at_work() {
        let (module, platform, calls) = module();
        let agent = calls.listen(None, "Tea");
        let once = std::thread::spawn(move || {
            agent.next(|| false);
            agent.heard();
        });
        assert!(module.on_key_down(KeyCode::M, &Modifiers::default()));
        let note = [Did::ShowNote("Called Tea".into())];
        assert_eq!(platform.wait_calls(&note), note);
        once.join().unwrap();
        platform.clear();
        assert!(module.on_key_down(KeyCode::M, &Modifiers::default()));
        let note = [Did::ShowNote("Tea was called already".into())];
        assert_eq!(platform.wait_calls(&note), note);
    }

    #[test]
    fn pressing_again_does_not_call_again() {
        let (module, platform, calls) = module();
        // It hangs, and the user presses again.
        let _agent = calls.listen(None, "Tea");
        assert!(module.on_key_down(KeyCode::M, &Modifiers::default()));
        // Not by `turn`: who tries it has it for a moment, and then the call is not made.
        while !calls.is_calling() {
            std::thread::yield_now();
        }
        assert!(module.on_key_down(KeyCode::M, &Modifiers::default()));
        assert!(module.on_key_down(KeyCode::M, &SHIFT));
        assert_eq!(platform.wait_calls(&[TOGGLED]), [TOGGLED]);
        std::thread::sleep(std::time::Duration::from_secs(4));
        // Nobody has heard the call. That does not close what the user has opened meanwhile.
        let shown = [TOGGLED, Did::IntroduceAgents { may_close: false }];
        assert_eq!(platform.wait_calls(&shown), shown);
    }

    #[test]
    fn shift_shows_it_also_while_one_listens() {
        let (module, platform, calls) = module();
        let _agent = calls.listen(None, "Tea");
        assert!(module.on_key_down(KeyCode::M, &SHIFT));
        assert_eq!(platform.wait_calls(&[TOGGLED]), [TOGGLED]);
    }
}
