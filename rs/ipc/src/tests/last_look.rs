//! Between the look that finds a thing and the click on it the window can change. Then the click must
//! not get to what is there by then.

use super::scripts::{item, run, Item, Window, GONE};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// An item with an id.
fn known(role: &'static str, name: &str, x: i64, y: i64, id: &str) -> Item {
    (role, name.into(), x, y, format!(r#","id":"{id}""#).leak())
}

/// Files, one under the other, each with a button.
fn files() -> Window {
    let mut items = Vec::new();
    for (nth, name) in ["a.tmp", "keep.txt", "b.tmp"].into_iter().enumerate() {
        let y = 20 * nth as i64;
        items.push(known("Text", name, 0, y, name));
        items.push(known("Button", "Remove", 100, y, &format!("of {name}")));
    }
    Window::of(items)
}

/// The first one goes, and the others move up. That takes clx so long that it has to look again.
fn first_goes(items: &mut Vec<Item>) {
    if items[0].1 == "a.tmp" {
        items.drain(..2);
        items.iter_mut().for_each(|item| item.3 -= 20);
        sleep(Duration::from_millis(350));
    }
}

/// Two clicks in the same place would be a double click, so clx has to wait before the second one.
#[test]
fn what_goes_while_a_click_waits_is_looked_for_again() {
    let mut window = files();
    window.on_ready = Some(first_goes);
    let line = "click first button \"Remove\" beside text \"*.tmp\"";
    let o = run(window, line);
    assert_eq!((o.status, o.clicks()), (0, vec!["110 25"]), "{}", o.err);
    // There is no other one.
    let mut window = files();
    window.on_ready = Some(first_goes);
    let line = "click button \"Remove\" beside text \"a.tmp\"";
    let o = run(window, line);
    assert_eq!((o.status, o.clicks().len()), (1, 0), "{}", o.err);
    assert!(o.err.contains("no text \"a.tmp\""), "{}", o.err);
    // It was not clicked, so the next one is not either. But the others are still there.
    let mut window = files();
    window.on_ready = Some(|items| {
        if items.len() == 6 {
            items.drain(4..);
            sleep(Duration::from_millis(350));
        }
    });
    let o = run(window, "click all button \"Remove\"");
    assert_eq!(o.status, 1, "{}", o.err);
    assert_eq!(o.clicks(), ["110 5", "110 25"]);
    assert!(o.err.contains("did 2 of 3, then stopped"), "{}", o.err);
}

#[test]
fn what_moves_while_a_click_waits_is_clicked_where_it_is() {
    for line in [
        "click button \"Send\"",
        "drag button \"Send\" to text \"Box\"",
    ] {
        let mut window = Window::of(vec![
            known("Button", "Send", 0, 0, "send"),
            known("Text", "Box", 100, 0, "box"),
        ]);
        window.on_ready = Some(|items| {
            if items[0].3 == 0 {
                items.iter_mut().for_each(|item| item.3 = 40);
                sleep(Duration::from_millis(350));
            }
        });
        let o = run(window, line);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{line}");
        let last = o.done.last().unwrap();
        match line.starts_with("drag") {
            true => assert_eq!(last, "drag to 10 45 -> to 110 45"),
            false => assert_eq!(o.clicks(), ["10 45"]),
        }
    }
}

fn page(items: Vec<Item>) -> Window {
    let mut all = vec![("WebArea", "Shop".into(), 0, 0, r#","w":400,"h":300"#)];
    all.extend(items.into_iter().map(|(role, name, x, y, more)| {
        let more: &str = format!(r#"{more},"depth":1"#).leak();
        (role, name, x, y, more)
    }));
    Window::of(all)
}

/// The tree tells of a question that is only laid over the rest, but not that it is on top.
#[test]
fn what_comes_over_it_while_a_click_waits() {
    let mut window = page(vec![known("Button", "More", 0, 0, "more")]);
    window.on_ready = Some(|items| {
        if items.len() == 2 {
            items.push(("Text", "Really?".into(), 0, 0, r#","w":200,"h":100"#));
            sleep(Duration::from_millis(350));
        }
    });
    window.on_hit = Some(|items, _, _, _| (items.len() > 2).then_some("Text \"Really?\""));
    let o = run(window, "click button \"More\"");
    assert_eq!((o.status, o.clicks().len()), (1, 0), "{}", o.err);
    assert!(o.err.contains("would go to Text"), "{}", o.err);
}

/// A page that is busy has not answered yet, and until then the browser goes by the places of
/// things.
#[test]
fn a_browser_can_guess_first() {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let bar = |more| ("Button", "Accept all".into(), 0, 0, more);
    let over = r#","w":300,"h":80"#;
    let beside = r#","w":300,"h":80,"id":"bar""#;
    for (bar, place, status) in [(bar(over), 0, 1), (bar(beside), 100, 0)] {
        ASKED.store(0, SeqCst);
        let mut window = page(vec![known("Button", "Save", 0, place, "save"), bar]);
        window.on_hit = Some(|_, _, _, _| {
            let asked = ASKED.fetch_add(1, SeqCst);
            (asked > 0).then_some("Button \"Accept all\"")
        });
        let o = run(window, "click button \"Save\"");
        assert_eq!(
            (o.status, o.clicks().len()),
            (status, 1 - status as usize),
            "{}",
            o.err
        );
        assert_eq!(
            o.err.contains("would go to Button"),
            status == 1,
            "{}",
            o.err
        );
    }
    // The text over a field, and what is in a button, are parts of it.
    ASKED.store(0, SeqCst);
    let mut window = page(vec![
        known("Button", "Save", 0, 0, "save"),
        ("Text", "Save".into(), 0, 0, r#","depth":2"#),
        ("Text", "now".into(), 0, 0, ""),
    ]);
    window.on_hit = Some(|_, _, _, _| {
        ASKED.fetch_add(1, SeqCst);
        None
    });
    let o = run(window, "click button \"Save\"");
    assert_eq!((o.status, ASKED.load(SeqCst)), (0, 1), "{}", o.err);
}

/// All of the page was made anew.
#[test]
fn what_has_gone_before_the_click_is_looked_for_again() {
    let mut window = page(vec![known("Button", "Save", 0, 0, "old")]);
    window.on_look = Some(|items, looks| {
        if looks == 2 {
            items[1] = ("Button", "Save".into(), 0, 60, r#","id":"new","depth":1"#);
        }
    });
    window.on_hit = Some(|_, id, _, _| (id == "old").then_some(GONE));
    let o = run(window, "click button \"Save\"");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 65"]), "{}", o.err);
}

/// A field that holds the text already looks right before anything has been typed.
#[test]
fn a_field_that_was_right_before() {
    thread_local!(static TYPED: Cell<Option<Instant>> = const { Cell::new(None) });
    let field = |value: &str| {
        let more = format!(r#","value":"{value}","focused":true,"id":"to""#).leak();
        ("TextField", "To".into(), 0, 0, &*more)
    };
    for (to, status) in [("tea", 0), ("team", 1)] {
        TYPED.set(None);
        let mut window = Window::of(vec![field("tea")]);
        window.on_key = Some(|_, line| {
            if line == "k \"tea\"" {
                TYPED.set(Some(Instant::now()));
            }
        });
        window.items[0].4 = field("tea").4;
        // The program is slow, and then takes it in its own way.
        window.on_look = Some(match to {
            "tea" => |_, _| {},
            _ => |items: &mut Vec<Item>, _| {
                let late = |at: Instant| at.elapsed() > Duration::from_millis(400);
                if TYPED.get().is_some_and(late) {
                    items[0].4 = r#","value":"team","focused":true,"id":"to""#;
                }
            },
        });
        let o = run(window, "fill inputbox \"To\" with \"tea\"");
        assert_eq!(o.status, status, "{}", o.err);
    }
}

/// While one of them is looked for in all of the page, another one can come true.
#[test]
fn the_parts_of_a_condition_are_judged_together() {
    let mut window = Window::of(vec![item("Text", "Cart", 0, 0)]);
    window.on_look = Some(|items, looks| {
        if looks == 2 {
            items.push(item("Text", "Sent", 0, 20));
            items.push(item("Text", "Wait", 0, 40));
        }
    });
    let o = run(window, "assert text \"Sent\" or not text \"Wait\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}
