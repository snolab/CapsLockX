//! Raw input requests a probe; it never authorizes replacement on its own.
#[derive(Default)]
pub struct HookHealth {
    raw: u64,
    hooks: u64,
    stale: u64,
}
impl HookHealth {
    pub fn needs_probe(&mut self, raw: u64, hooks: u64) -> bool {
        let delta = raw.saturating_sub(self.raw);
        let alive = hooks != self.hooks;
        self.raw = raw;
        self.hooks = hooks;
        if alive {
            self.stale = 0;
            return false;
        }
        self.stale = self.stale.saturating_add(delta);
        if self.stale < 4 {
            return false;
        }
        self.stale = 0;
        true
    }
}
/// Blocked injections / inaccessible desktops are inconclusive, not failures.
pub fn confirmed_missing(results: [Option<bool>; 2]) -> bool {
    results == [Some(false), Some(false)]
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_does_not_probe() {
        let mut h = HookHealth::default();
        for _ in 0..100 {
            assert!(!h.needs_probe(0, 0));
        }
    }
    #[test]
    fn accumulates_sparse_physical_events() {
        let mut h = HookHealth::default();
        assert!(!h.needs_probe(1, 0));
        assert!(!h.needs_probe(2, 0));
        assert!(!h.needs_probe(3, 0));
        assert!(h.needs_probe(4, 0));
        assert!(!h.needs_probe(4, 0));
    }
    #[test]
    fn callback_progress_clears_suspicion() {
        let mut h = HookHealth::default();
        assert!(!h.needs_probe(3, 0));
        assert!(!h.needs_probe(100, 1));
        assert!(!h.needs_probe(103, 1));
        assert!(h.needs_probe(104, 1));
    }
    #[test]
    fn only_two_delivered_unanswered_probes_authorize_replacement() {
        for first in [None, Some(false), Some(true)] {
            for second in [None, Some(false), Some(true)] {
                assert_eq!(
                    confirmed_missing([first, second]),
                    first == Some(false) && second == Some(false)
                );
            }
        }
    }
}
