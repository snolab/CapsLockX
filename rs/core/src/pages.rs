//! When a browser tells about its page.
//!
//! Chrome, Edge, Firefox and all that is built on them do that only after somebody has asked, and
//! then a little later. Until then a window looks as if it had no page, and as if nothing were
//! missing.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// So long after the first look nobody believes that a program has no page, if it has never told
/// about one. One that has just started takes up to 4 seconds.
const DOUBTS: Duration = Duration::from_secs(8);
/// A browser throws a click away that comes right after a new page, because that can put something
/// under the pointer that nobody wanted to click on. Firefox does so for 0.1 seconds, and until it
/// has painted the page a few times.
const NEW: Duration = Duration::from_millis(200);

/// Of the programs that show pages.
#[derive(Default)]
pub struct Pages {
    programs: HashMap<u32, Program>,
    /// When a page was seen first, by the `id` that `? tree` gives it.
    first: HashMap<String, Instant>,
}

#[derive(Default)]
struct Program {
    /// It has told about a page before.
    tells: bool,
    /// Windows without one, and when that was seen first.
    without: HashMap<u64, Instant>,
}

impl Program {
    fn is_believed(&self, since: Instant, now: Instant) -> bool {
        self.tells || now.duration_since(since) >= DOUBTS
    }
}

/// What clx has seen of them.
pub fn known() -> MutexGuard<'static, Pages> {
    static KNOWN: LazyLock<Mutex<Pages>> = LazyLock::new(Mutex::default);
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

impl Pages {
    /// Whether to wait for the page of this window.
    pub fn may_come(&self, pid: u32, window: u64, now: Instant) -> bool {
        self.programs.get(&pid).is_none_or(|program| {
            let since = program.without.get(&window);
            since.is_none_or(|since| !program.is_believed(*since, now))
        })
    }

    /// After a look at it. Returns whether its page is still missing.
    pub fn is_missing(&mut self, pid: u32, window: u64, has_page: bool, now: Instant) -> bool {
        // Most of them have ended by now.
        if self.programs.len() > 100 && !self.programs.contains_key(&pid) {
            self.programs.clear();
        }
        let program = self.programs.entry(pid).or_default();
        if has_page {
            program.tells = true;
            program.without.remove(&window);
            return false;
        }
        let since = *program.without.entry(window).or_insert(now);
        !program.is_believed(since, now)
    }

    /// Says `new` of the pages in the answer to `? tree` that have only just come. `seen`: when
    /// that look began.
    pub fn mark_new(&mut self, items: &mut [Value], seen: Instant, now: Instant) {
        for item in items.iter_mut().filter(|item| item["role"] == "WebArea") {
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            if self.first.len() > 1000 && !self.first.contains_key(id) {
                self.first.clear();
            }
            let first = *self.first.entry(id.to_owned()).or_insert(seen);
            if now.duration_since(first) < NEW {
                item["new"] = true.into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_missing_for_a_while() {
        let (mut pages, start) = (Pages::default(), Instant::now());
        let after = |seconds| start + Duration::from_secs(seconds);
        assert!(pages.may_come(1, 10, start) && pages.is_missing(1, 10, false, start));
        assert!(pages.may_come(1, 10, after(3)) && pages.is_missing(1, 10, false, after(3)));
        // It has none.
        assert!(!pages.may_come(1, 10, after(8)) && !pages.is_missing(1, 10, false, after(8)));
        // Another window of it, and another program
        assert!(pages.may_come(1, 11, after(8)) && pages.may_come(2, 10, after(8)));
    }

    #[test]
    fn a_page_is_new_for_a_moment() {
        let (mut pages, start) = (Pages::default(), Instant::now());
        let mut look = |id: &str, seen, now| {
            let item = |role, id: &str| serde_json::json!({ "role": role, "id": id });
            let mut items = [item("Button", "9"), item("WebArea", id)];
            let after = |ms| start + Duration::from_millis(ms);
            pages.mark_new(&mut items, after(seen), after(now));
            assert!(items[0].get("new").is_none());
            items[1].get("new") == Some(&true.into())
        };
        assert!(look("1", 0, 20) && look("1", 150, 190) && !look("1", 190, 210));
        assert!(look("2", 210, 230) && !look("1", 210, 230));
        // It has been there all the time that it took to read it.
        assert!(!look("3", 300, 900));
    }

    #[test]
    fn who_has_told_about_a_page_is_believed() {
        let (mut pages, now) = (Pages::default(), Instant::now());
        assert!(!pages.is_missing(1, 10, true, now));
        // The page of a new window takes a moment too.
        assert!(pages.may_come(1, 11, now));
        assert!(!pages.is_missing(1, 11, false, now) && !pages.may_come(1, 11, now));
        // It can still come.
        assert!(!pages.is_missing(1, 11, true, now) && pages.may_come(1, 11, now));
    }
}
