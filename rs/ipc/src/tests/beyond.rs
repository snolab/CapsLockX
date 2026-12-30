//! What can be seen is not all that is there, and what was seen may be different by now.

use super::scripts::{item, run, Item, Window};
use super::scrolling::{at, reveals, turn, window, VIEW};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// When something was done to the window. Its hooks run in another thread.
struct Since(Mutex<Option<Instant>>);

impl Since {
    const fn never() -> Self {
        Self(Mutex::new(None))
    }

    fn now(&self) {
        *self.0.lock().unwrap() = Some(Instant::now());
    }

    fn is_over(&self, millis: u64) -> bool {
        let at = *self.0.lock().unwrap();
        at.is_some_and(|at| at.elapsed() > Duration::from_millis(millis))
    }
}

/// Three rows of a wide table. It was scrolled to the right, so the names are out of view.
fn wide(role: &'static str, state: &str) -> Vec<Item> {
    let mut items = Vec::new();
    for (nth, name) in ["a.tmp", "keep.txt", "b.tmp"].into_iter().enumerate() {
        let y = 30 * nth as i64;
        let out = format!(r#","id":"{name}","out":true{VIEW}"#).leak();
        items.push(("Text", name.into(), -100, y, &*out));
        let id = format!("of {name}");
        items.push((role, "Remove".into(), 100, y, at(&id, y, state)));
    }
    items
}

/// Every line can do with names that are out of view, also right after another one.
#[test]
fn the_name_of_a_row_can_be_out_of_view() {
    for (script, clicks) in [
        ("click button \"Remove\" beside text \"b.tmp\"", 1),
        ("k a\nclick button \"Remove\" beside text \"b.tmp\"", 1),
        (
            "click button \"Remove\" beside text \"a.tmp\"\n\
             click button \"Remove\" beside text \"b.tmp\" timeout 2s if possible",
            2,
        ),
        ("click all button \"Remove\" beside text \"*.tmp\"", 2),
        (
            "mode=human\nclick button \"Remove\" beside text \"b.tmp\"",
            1,
        ),
        ("find button \"Remove\" beside text \"b.tmp\"", 0),
        (
            "drag button \"Remove\" beside text \"b.tmp\" to button beside text \"keep.txt\"",
            0,
        ),
    ] {
        let mut window = Window::of(wide("Button", ""));
        // A hand takes its time, so the window is looked at once more.
        window.on_move = Some(|_, _, _| sleep(Duration::from_millis(350)));
        let o = run(window, script);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{script}");
        assert_eq!(o.clicks().len(), clicks, "{script}: {:?}", o.done);
        assert!(!o.clicks().contains(&"110 35"), "{script}: {:?}", o.done);
        assert!(!script.starts_with("find") || o.out.contains("at 110 65"));
        let last = o.done.last().map(String::as_str);
        assert!(!script.starts_with("drag") || last == Some("drag to 110 65 -> to 110 35"));
    }
    let mut boxes = Window::of(wide("CheckBox", r#","value":"0""#));
    boxes.on_click = Some(|items, _, y| {
        let clicked = items.iter_mut().find(|i| i.2 == 100 && i.3 == y);
        let clicked = clicked.expect("on something");
        clicked.4 = clicked.4.replace("\"0\"", "\"1\"").leak();
    });
    let script = "turn on all checkbox \"Remove\" beside text \"*.tmp\"\n\
                  assert checkbox \"Remove\" beside text \"keep.txt\" off";
    let o = run(boxes, script);
    assert_eq!((o.status, o.clicks().len()), (0, 2), "{}", o.err);
}

/// The name of the first one has been scrolled away, but not its button.
#[test]
fn a_card_that_is_half_out_of_view_is_one_of_them() {
    let cards = || {
        let card = |name: &str, y, out: &str| {
            let more = format!(r#","id":"{name}","w":180,"h":70{out}{VIEW}"#);
            ("Group", name.to_owned(), 0, y, &*more.leak())
        };
        let buy = |id, y| ("Button", "Buy".into(), 100, y, at(id, y, r#","depth":1"#));
        window(vec![
            card("Green tea", -50, r#","out":true"#),
            buy("one", 5),
            card("Black tea", 25, ""),
            buy("two", 80),
        ])
    };
    let o = run(cards(), "click button \"Buy\" in group \"* tea\"");
    assert_eq!((o.status, o.clicks().len()), (1, 0), "{:?}", o.done);
    assert!(o.err.contains("2 elements match"), "{}", o.err);
    for (line, clicks) in [
        (
            "click first button \"Buy\" in group \"* tea\"",
            &["110 10"][..],
        ),
        ("click last button \"Buy\" in group \"* tea\"", &["110 85"]),
        ("click button \"Buy\" in group \"Black tea\"", &["110 85"]),
        (
            "click all button \"Buy\" in group \"* tea\"",
            &["110 10", "110 85"],
        ),
    ] {
        let o = run(cards(), line);
        assert_eq!(
            (o.status, &o.clicks()[..]),
            (0, clicks),
            "{line}: {}",
            o.err
        );
    }
    let texts = [5, 40, 75, 130].map(|y| {
        let more = at(&format!("t{y}"), y, "");
        ("Text", format!("line {y}"), 0, y, more)
    });
    let o = run(
        window(texts.to_vec()),
        "read last text \"line *\" into $it\nprint $it",
    );
    assert_eq!((o.status, o.out.as_str()), (0, "line 130\n"), "{}", o.err);
}

/// What a line has set off comes a moment later, and not where one can see it.
#[test]
fn a_loop_ends_with_what_comes_out_of_view() {
    static SENT: Since = Since::never();
    let mut window = window(vec![("Button", "Send".into(), 0, 0, at("send", 0, ""))]);
    window.on_click = Some(|items, _, _| {
        SENT.now();
        items.truncate(1);
        items.push(("Text", "Sending".into(), 0, 20, at("busy", 20, "")));
    });
    window.on_look = Some(|items, _| {
        if items.len() == 2 && items[1].1 == "Sending" && SENT.is_over(300) {
            items[1] = ("Text", "Thank you".into(), 0, 900, at("done", 900, ""));
        }
    });
    let script = "repeat 5 until text \"Thank you\"\n  click button \"Send\"\n  \
                  wait not text \"Sending\" 5s\nend";
    let o = run(window, script);
    assert_eq!((o.status, o.clicks().len()), (0, 1), "{}", o.err);
}

/// It tells only later what the line before has done. Turning it on then would turn it off.
#[test]
fn a_state_can_be_late() {
    static CLICKED: Since = Since::never();
    let boxes = ["Select all", "Ann", "Bob"].into_iter().enumerate();
    let boxes = boxes.map(|(nth, name)| {
        let y = 30 * nth as i64;
        ("CheckBox", name.to_owned(), 0, y, r#","value":"0""#)
    });
    let mut window = Window::of(boxes.collect());
    window.on_click = Some(|items, _, y| {
        assert_eq!(y, 0, "only the first one is clicked: {items:?}");
        CLICKED.now();
    });
    window.on_look = Some(|items, _| {
        if CLICKED.is_over(200) {
            items.iter_mut().for_each(|i| i.4 = r#","value":"1""#);
        }
    });
    let script = "click checkbox \"Select all\"\nturn on checkbox \"Ann\"\n\
                  turn on all checkbox\nread checkbox \"Ann\" into $ann\nprint $ann";
    let o = run(window, script);
    assert_eq!((o.status, o.out.as_str()), (0, "on\n"), "{}", o.err);
}

/// Something comes in above, and the list and its entries are further down than a moment ago.
#[test]
fn a_list_can_move_before_the_click() {
    fn country(items: &mut [Item]) -> &mut Item {
        items.iter_mut().find(|i| i.0 == "PopUpButton").unwrap()
    }
    let list = || {
        let button = ("Button", "Delete account".into(), 0, 0, r#","id":"delete""#);
        let list = (
            "PopUpButton",
            "Country".into(),
            0,
            40,
            r#","id":"list","value":"Kenya""#,
        );
        let mut window = Window::of(vec![button, list]);
        window.on_click = Some(|items, _, y| {
            let clicked = items.iter().find(|i| i.3 == y).expect("on something");
            let (role, name) = (clicked.0, clicked.1.clone());
            match role {
                "PopUpButton" => {
                    for (nth, name) in ["Japan", "Kenya"].into_iter().enumerate() {
                        let id = format!(r#","id":"{name}""#).leak();
                        items.push(("MenuItem", name.into(), 0, y + 20 * (nth as i64 + 1), id));
                    }
                }
                "MenuItem" => {
                    items.retain(|i| i.0 != "MenuItem");
                    country(items).4 = format!(r#","id":"list","value":"{name}""#).leak();
                }
                _ => panic!("{name} was clicked"),
            }
        });
        window
    };
    for at in 2..6 {
        static MOVES: AtomicUsize = AtomicUsize::new(0);
        MOVES.store(at, SeqCst);
        let mut window = list();
        window.on_look = Some(|items, looks| {
            if looks == MOVES.load(SeqCst) {
                items.iter_mut().for_each(|i| i.3 += 40);
            }
        });
        let o = run(window, "choose \"Japan\" in popupbutton \"Country\"");
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{at}: {:?}", o.done);
    }
}

/// The page is scrolled between two looks.
#[test]
fn a_list_can_leave_the_view_before_the_click() {
    for nth in 2..5 {
        static LEAVES: AtomicUsize = AtomicUsize::new(0);
        LEAVES.store(nth, SeqCst);
        let mut window = window(vec![(
            "PopUpButton",
            "Country".into(),
            0,
            20,
            at("list", 20, r#","value":"Kenya""#),
        )]);
        window.on_look = Some(|items, looks| {
            if looks == LEAVES.load(SeqCst) && items.len() == 1 {
                turn(items, 60);
            }
        });
        window.on_click = Some(|items, _, y| {
            assert!((0..100).contains(&y), "a click at {y}");
            let clicked = items.iter().find(|i| i.3 == y).expect("on something").0;
            match clicked {
                "PopUpButton" => {
                    let below = |more: i64| {
                        (
                            y + more,
                            at(["japan", "kenya"][more as usize / 20 - 1], y + more, ""),
                        )
                    };
                    for (name, (y, more)) in [("Japan", below(20)), ("Kenya", below(40))] {
                        items.push(("MenuItem", name.into(), 0, y, more));
                    }
                }
                _ => {
                    items.truncate(1);
                    items[0].4 = at("list", items[0].3, r#","value":"Japan""#);
                }
            }
        });
        let o = run(window, "choose \"Japan\" in popupbutton \"Country\"");
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{nth}: {:?}", o.done);
    }
}

/// More comes into the list right before the click, which then takes another one.
#[test]
fn a_field_that_shows_another_entry() {
    for (role, value) in [
        ("ComboBox", "Kenya"),
        ("ComboBox", ""),
        ("PopUpButton", "Kenya"),
    ] {
        let list = (role, "Country".into(), 0, 0, value_of(value));
        let mut window = Window::of(vec![list]);
        window.on_click = Some(|items, _, y| match y {
            0 if items.len() == 1 => {
                for (nth, name) in ["Jamaica", "Japan", "Jordan"].into_iter().enumerate() {
                    items.push(item("ListItem", name, 0, 20 * (nth as i64 + 1)));
                }
            }
            _ => {
                let taken = items.iter().find(|i| i.3 == y).expect("on something");
                items[0].4 = value_of(&taken.1.clone());
                items.truncate(1);
            }
        });
        window.on_move = Some(|items, _, y| {
            if y == 40 && items.len() == 4 {
                items.insert(2, item("ListItem", "Jan Mayen", 0, 40));
                items[3..].iter_mut().for_each(|i| i.3 += 20);
            }
        });
        let o = run(window, "choose \"Japan\" in \"Country\"");
        assert_eq!(o.status, 1, "{role} {value}: {:?}", o.done);
        assert!(o.err.contains("value \"Jan Mayen\""), "{}", o.err);
    }
}

fn value_of(text: &str) -> &'static str {
    format!(r#","value":"{text}""#).leak()
}

/// It comes a moment after the text, like a list of what was written there before.
#[test]
fn a_question_is_not_answered_by_esc() {
    static TYPED: Since = Since::never();
    static PAUSED: AtomicUsize = AtomicUsize::new(0);
    let field = r#","value":"","focused":true"#;
    let mut window = Window::of(vec![
        ("TextField", "Zip".into(), 0, 0, field),
        item("Button", "Delete old address", 0, 40),
    ]);
    window.takes = true;
    window.on_key = Some(|_, line| {
        assert_ne!(line, "k esc");
        if line.starts_with("k \"") {
            TYPED.now();
        }
    });
    // This window takes no time for a pause.
    window.refuse = Some(|line, _| {
        PAUSED.fetch_add(usize::from(line == "w 200ms"), SeqCst);
        None
    });
    window.on_look = Some(|items, _| {
        let is_late = TYPED.is_over(150) || PAUSED.load(SeqCst) > 0;
        if is_late && items.len() == 2 {
            items[1].4 = r#","covered":true,"own":true,"by":"Keep a copy?""#;
            let more = r#","w":200,"h":100"#;
            items.push(("Dialog", "Keep a copy?".into(), 0, 30, more));
        }
    });
    // Whatever comes first: nothing is clicked through the question.
    window.on_click = Some(|items, _, _| assert_eq!(items.len(), 2));
    let script = "fill inputbox \"Zip\" with \"12345\"\nw 200ms\n\
                  click button \"Delete old address\"";
    let o = run(window, script);
    // That is for the field.
    assert_eq!((o.status, o.clicks()), (1, vec!["10 5"]), "{:?}", o.done);
    assert!(o.err.contains("covered by \"Keep a copy?\""), "{}", o.err);
}

/// Then nobody knows what is further down.
#[test]
fn what_a_look_does_not_reach_is_not_called_missing() {
    let vast = || {
        let mut items = vec![
            ("Button", "Remove".into(), 0, 0, at("one", 0, "")),
            ("Button", "Pay".into(), 0, 340, at("pay", 340, "")),
        ];
        items.push(("Text", "Total".into(), 0, 40, at("total", 40, "")));
        let mut window = window(items);
        window.more = r#","states":true,"truncated":true"#;
        window.on_click = Some(|items, _, _| items.truncate(2));
        window
    };
    for line in [
        "click button \"Nothing\" if exists",
        "if button \"Nothing\"\nend",
        "assert not button \"Nothing\"",
        "wait not button \"Nothing\" 200ms",
        "repeat 9 until not button \"Nothing\"\nend",
        "repeat 9 until not button \"Remove\"\n  click first button \"Remove\"\nend",
        // It could be one of several.
        "click button \"Remove\"",
        "if button \"Remove\" #2\nend",
    ] {
        let o = run(vast(), line);
        assert_ne!(o.status, 0, "{line}: {:?}", o.done);
        assert!(o.err.contains("only a part"), "{line}: {}", o.err);
    }
    // What can be seen has a number, and what is known to be there is there.
    for line in ["click button \"Remove\" #1", "assert button \"Pay\""] {
        let o = run(vast(), line);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{line}");
    }
}

/// The page draws only the rows that one sees, and makes them anew when they come into view.
#[test]
fn what_comes_into_view_can_be_another_one() {
    let mut window = window(vec![
        ("Text", "Bill".into(), 0, 0, at("bill", 0, "")),
        ("Button", "Pay".into(), 0, 340, at("old", 340, "")),
    ]);
    window.on_reveal = Some(|items, id| {
        reveals(items, id)?;
        items[1].4 = at("new", items[1].3, "");
        Ok(())
    });
    let o = run(window, "click button \"Pay\" if exists");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 55"]), "{}", o.err);
}

/// It takes almost as long as clx waits for things to stand still.
#[test]
fn a_look_can_take_long() {
    let mut window = window(vec![("Button", "Pay".into(), 0, 340, at("pay", 340, ""))]);
    window.on_look = Some(|_, looks| {
        if looks % 2 == 0 {
            sleep(Duration::from_millis(1100));
        }
    });
    let o = run(window, "click button \"Pay\" if exists");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 55"]), "{}", o.err);
}

/// A veil lies over the page for a moment, or it takes no clicks while it is busy.
#[test]
fn waits_for_what_it_has_scrolled_to() {
    const PAGE: Item = ("WebArea", String::new(), 0, 0, r#","w":200,"h":100"#);
    for line in [
        "click button \"Pay\" 20s",
        "scroll to button \"Pay\" 20s",
        "click button \"Pay\"",
    ] {
        // So often it is asked for before the veil goes.
        static VEIL: AtomicUsize = AtomicUsize::new(0);
        let is_patient = line.ends_with("20s");
        VEIL.store(if is_patient { 4 } else { 1000 }, SeqCst);
        let mut page = PAGE;
        page.1 = "Shop".into();
        let button = (
            "Button",
            "Pay".into(),
            0,
            340,
            at("pay", 340, r#","depth":1"#),
        );
        let mut window = window(vec![page, button]);
        window.on_reveal = Some(|items, _| {
            items[1] = (
                "Button",
                "Pay".into(),
                0,
                50,
                at("pay", 50, r#","depth":1"#),
            );
            Ok(())
        });
        window.on_hit = Some(|_, _, _, _| {
            let left = VEIL.load(SeqCst);
            VEIL.store(left.saturating_sub(1), SeqCst);
            (left > 0).then_some("Group \"Loading prices\"")
        });
        let o = run(window, line);
        assert_eq!(o.status, i32::from(!is_patient), "{line}: {}", o.err);
        let clicks = usize::from(is_patient && line.starts_with("click"));
        assert_eq!(o.clicks().len(), clicks, "{line}: {:?}", o.done);
    }
    let sends = || {
        let sends = (0..3).map(|nth| {
            let y = 30 * nth;
            ("Button", "Send".into(), 0, y, at(&format!("s{nth}"), y, ""))
        });
        let mut window = window(sends.collect());
        window.on_click = Some(|items, _, _| set(items, r#","enabled":false"#));
        window
    };
    static LEFT: AtomicUsize = AtomicUsize::new(0);
    fn set(items: &mut [Item], more: &str) {
        LEFT.store(5, SeqCst);
        for (nth, item) in items.iter_mut().enumerate() {
            item.4 = at(&format!("s{nth}"), item.3, more);
        }
    }
    let mut busy = sends();
    busy.on_look = Some(|items, _| {
        let left = LEFT.load(SeqCst);
        LEFT.store(left.saturating_sub(1), SeqCst);
        if left == 1 {
            set(items, "");
            LEFT.store(0, SeqCst);
        }
    });
    let o = run(busy, "click all button \"Send\" 20s");
    assert_eq!((o.status, o.clicks().len()), (0, 3), "{}", o.err);
    let o = run(sends(), "click all button \"Send\"");
    assert_eq!((o.status, o.clicks().len()), (1, 1), "{}", o.err);
    assert!(o.err.contains("did 1 of 3"), "{}", o.err);
}

/// The others are scrolled away by the first click, and nobody can bring them back.
#[test]
fn all_can_end_with_what_is_out_of_view() {
    let sends = (0..3).map(|nth| {
        let y = 30 * nth;
        ("Button", "Send".into(), 0, y, at(&format!("s{nth}"), y, ""))
    });
    let mut window = Window::of(sends.collect());
    window.on_click = Some(|items, _, _| {
        for (nth, item) in items.iter_mut().enumerate().skip(1) {
            item.3 += 200;
            item.4 = at(&format!("s{nth}"), item.3, "");
        }
    });
    let o = run(window, "click all button \"Send\"");
    assert_eq!((o.status, o.clicks().len()), (1, 1), "{:?}", o.done);
    assert!(o.err.contains("did 1 of 3"), "{}", o.err);
    assert!(o.err.contains("out of view"), "{}", o.err);
}

/// The page glides, and the next line has to click where it comes to rest.
#[test]
fn scrolling_ends_when_nothing_moves() {
    let mut window = window(vec![("Button", "Pay".into(), 0, 640, at("pay", 640, ""))]);
    window.on_reveal = Some(|items, _| {
        items[0].3 = 90;
        items[0].4 = at("pay", 90, "");
        Ok(())
    });
    window.on_look = Some(|items, _| {
        if (21..=90).contains(&items[0].3) {
            items[0].3 -= 10;
            items[0].4 = at("pay", items[0].3, "");
        }
    });
    let o = run(window, "scroll to button \"Pay\"\nclick button \"Pay\"");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 25"]), "{}", o.err);
}

/// One part of a condition can be true although another one cannot be told.
#[test]
fn a_part_that_nobody_can_tell() {
    let window = |more: &[Item]| {
        let mut items = vec![item("Button", "Play", 0, 0)];
        items.extend_from_slice(more);
        Window::of(items)
    };
    let paid = [item("Text", "Paid", 0, 40)];
    for line in [
        "assert button \"Play\" on or text \"Paid\"",
        "assert text \"Paid\" or button \"Play\" on",
    ] {
        let o = run(window(&paid), line);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{line}");
        let o = run(window(&[]), line);
        assert_eq!(o.status, 1, "{line}");
    }
    let mut late = window(&[]);
    late.on_look = Some(|items, looks| {
        if looks == 7 {
            items.push(item("Text", "Paid", 0, 40));
        }
    });
    let o = run(late, "wait button \"Play\" on or text \"Paid\" 20s");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}

/// Then the click that opens a list closes it.
#[test]
fn a_list_can_be_open_already() {
    let entries = ["Japan", "Kenya"].into_iter().enumerate();
    let entries = entries.map(|(nth, name)| item("MenuItem", name, 0, 20 * (nth as i64 + 1)));
    let list = ("PopUpButton", "Country".into(), 0, 0, value_of("Kenya"));
    let mut window = Window::of([list].into_iter().chain(entries).collect());
    window.on_click = Some(|items, _, y| match (items.len(), y) {
        (3, 0) => items.truncate(1),
        (_, 0) => {
            items.push(item("MenuItem", "Japan", 0, 20));
            items.push(item("MenuItem", "Kenya", 0, 40));
        }
        _ => {
            let taken = items.iter().find(|i| i.3 == y).expect("on something");
            items[0].4 = value_of(&taken.1.clone());
            items.truncate(1);
        }
    });
    let script = "choose \"Japan\" in popupbutton \"Country\"\n\
                  assert popupbutton \"Country\" value \"Japan\"";
    let o = run(window, script);
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
}
