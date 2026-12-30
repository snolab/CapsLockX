//! What could go wrong without a word: the wrong thing clicked, or something said to be so that
//! nobody can know.

use super::scripts::{form, item, mistake, run, table, Item, Window, AROUND, GONE};
use crate::run::TO_THE_END;
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Instant;

const DEEPER: &str = r#","depth":1"#;

/// An item with an id, for those that move or change.
fn known(role: &'static str, name: &str, x: i64, y: i64, id: &str, more: &str) -> Item {
    let more = format!(r#","id":"{id}"{more}"#).leak();
    (role, name.into(), x, y, more)
}

/// A picture over them comes a moment later than the buttons, and moves them down.
#[test]
fn what_has_just_come_can_still_move() {
    let mut window = Window::of(vec![]);
    window.on_look = Some(|items, n| match n {
        3 => {
            for (n, name) in ["Edit", "Archive", "Delete"].into_iter().enumerate() {
                items.push(known("Button", name, 0, 20 * n as i64, name, ""));
            }
        }
        4 => items.iter_mut().for_each(|i| i.3 += 20),
        _ => {}
    });
    let o = run(window, "click button \"Delete\" timeout 9s");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 65"]), "{}", o.err);
    // The same after a line that waited for it.
    let mut window = Window::of(vec![]);
    window.on_look = Some(|items, n| match n {
        3 => items.push(known("Button", "OK", 0, 0, "ok", "")),
        5 => items[0].3 = 40,
        _ => {}
    });
    let o = run(window, "wait button \"OK\" 9s\nclick button \"OK\"");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 45"]), "{}", o.err);
}

/// Two lists beside each other, with the same height.
fn panes() -> Window {
    Window::of(vec![
        item("List", "Computer", 0, 0),
        ("Text", "tea.txt".into(), 0, 0, DEEPER),
        ("Button", "Delete".into(), 30, 0, DEEPER),
        item("List", "Backup", 100, 0),
        ("Text", "milk.txt".into(), 100, 0, DEEPER),
        ("Button", "Delete".into(), 130, 0, DEEPER),
    ])
}

#[test]
fn in_is_about_all_that_stands_before_it() {
    let line = "click button \"Delete\" beside text \"tea.txt\" in list";
    let o = run(panes(), &format!("{line} \"Backup\" if exists"));
    assert_eq!((o.status, o.done.len()), (0, 0), "{}", o.err);
    let o = run(panes(), &format!("{line} \"Computer\""));
    assert_eq!((o.status, o.clicks()), (0, vec!["40 5"]), "{}", o.err);
    // In the other order the list is only about the button.
    let line = "click button \"Delete\" in list \"Backup\" beside text \"tea.txt\"";
    assert_eq!(run(panes(), line).clicks(), ["140 5"]);
}

/// Buttons with the same name in two groups, and one with another.
fn groups() -> Window {
    let mut items = vec![item("Group", "A", 0, 0)];
    items.extend([0, 20].map(|y| ("Button", "Remove".into(), 0, y, DEEPER)));
    items.push(item("Group", "B", 0, 40));
    items.extend([40, 60, 80].map(|y| ("Button", "Remove".into(), 0, y, DEEPER)));
    items.push(("Button", "Rename".into(), 0, 50, DEEPER));
    Window::of(items)
}

/// Whoever writes down what an error or `find` says gets just that.
#[test]
fn numbers_are_those_that_a_line_takes() {
    let o = run(groups(), "click button \"Remove\" in group \"B\"");
    let all =
        "Button \"Remove\" #1, Button \"Remove\" #2, Button \"Remove\" #3, each in group \"B\"";
    assert!(o.err.contains(all), "{}", o.err);
    assert!(o.err.contains("add `#1`"), "{}", o.err);
    let o = run(groups(), "click button \"Remove\" #3 in group \"B\"");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 85"]), "{}", o.err);
    // Each printed line names what it was printed for.
    for what in [
        "button \"Remove\" in group \"B\"",
        "button \"Re*\"",
        "\"Remove\"",
    ] {
        let o = run(groups(), &format!("find {what}"));
        assert!(o.out.lines().count() > 2, "{what}: {}", o.out);
        for line in o.out.lines() {
            let (name, at) = line.split_once("  at ").unwrap();
            let o = run(groups(), &format!("click {name}"));
            assert_eq!(
                (o.status, o.clicks()),
                (0, vec![at]),
                "{what}, {name}: {}",
                o.err
            );
        }
    }
    // With a star the place in the line is not the number in the name.
    let o = run(groups(), "click button \"Re*\" in group \"B\"");
    assert!(o.err.contains("4 elements match"), "{}", o.err);
    assert!(!o.err.contains("add `#1`"), "{}", o.err);
}

/// A text over buttons that have their text in them.
#[test]
fn the_number_is_that_of_the_button() {
    let mut items = vec![item("Text", "Remove", 0, 0)];
    for y in [20, 40] {
        items.push(item("Button", "Remove", 0, y));
        items.push(("Text", "Remove".into(), 0, y, DEEPER));
    }
    let o = run(Window::of(items), "find \"Remove\"");
    let buttons = "Button \"Remove\" #1  at 10 25\nButton \"Remove\" #2  at 10 45\n";
    assert!(o.out.ends_with(buttons), "{}", o.out);
}

/// What is to be dragged comes on top of the list, and moves the others down.
#[test]
fn drags_only_what_stands_still() {
    let mut window = Window::of(vec![
        known("Row", "Trash", 0, 0, "trash", ""),
        known("Row", "Projects", 0, 20, "projects", ""),
    ]);
    window.on_look = Some(|items, n| {
        if n == 4 {
            items.iter_mut().for_each(|i| i.3 += 20);
            items.push(known("Row", "report.pdf", 0, 0, "report", ""));
        }
    });
    let line = "drag row \"report.pdf\" to row \"Projects\" timeout 9s";
    let o = run(window, line);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.done.last().unwrap(), "drag to 10 5 -> to 10 45");
}

/// The Esc is for the list that typing opened, and not for a question that came after it.
#[test]
fn answers_no_question_by_accident() {
    let window = || {
        let mut window = form();
        window.takes = true;
        window.items.push(item("Button", "Next", 0, 80));
        window.on_key = Some(|items, line| match line {
            "k enter" => {
                items.push(item("Dialog", "Really pay?", 0, 100));
                items[3].4 = r#","covered":true,"own":true,"by":"Really pay?""#;
            }
            "k esc" => panic!("the question was answered"),
            _ => {}
        });
        window
    };
    for between in ["k enter", "k enter\nw 1ms"] {
        let script = format!("fill first \"City\" with \"tea\"\n{between}\nclick \"Next\"");
        let o = run(window(), &script);
        assert_eq!(o.status, 1);
        assert!(o.err.contains("covered by \"Really pay?\""), "{}", o.err);
    }
}

/// Where Enter sends, a second try would send it twice.
#[test]
fn sends_a_message_once() {
    let mut window = form();
    window.items[1] = ("TextArea", "Message".into(), 0, 20, r#","value":"""#);
    window.on_click = Some(|items, _, _| items[1].4 = r#","value":"","focused":true"#);
    window.on_key = Some(|items, line| {
        if line.contains("tea") {
            items[1].4 = r#","value":"the tea is here","focused":true"#;
        }
    });
    let o = run(
        window,
        "fill textarea \"Message\" with \"Hello\\nthe tea is here\"",
    );
    assert_eq!(o.status, 1);
    let typed = o.done.iter().filter(|line| line.contains("Hello")).count();
    assert_eq!(typed, 1, "{:?}", o.done);
}

/// clx tells only the beginning of a very long text, and how long it is.
#[test]
fn knows_how_long_a_text_is() {
    let start = "a".repeat(300);
    let note = |rest: usize| {
        let length = match rest {
            0 => String::new(),
            rest => format!(r#","length":{}"#, 300 + rest),
        };
        let more = format!(r#","value":"{start}"{length},"focused":true"#).leak();
        ("TextArea", "Note".to_string(), 0, 0, &*more)
    };
    let window = |before, after: Option<usize>| {
        let mut window = Window::of(vec![note(before), item("Text", "x", 0, 900)]);
        // Kept there for the key, which cannot carry it.
        window.items[1].4 = after.map_or("", |after| note(after).4);
        window.on_key = Some(|items, line| {
            if line.starts_with("k \"") && !items[1].4.is_empty() {
                items[0].4 = std::mem::take(&mut items[1].4);
            }
        });
        window
    };
    let add = "type \"tea\" into inputbox \"Note\"";
    let fill = format!("fill inputbox \"Note\" with \"{start}{}\"", "b".repeat(50));
    for (what, line, before, after, status) in [
        ("arrives", add, 700, Some(703), 0),
        ("only a part arrives", add, 700, Some(701), 1),
        ("nothing arrives", add, 700, None, 1),
        ("the rest is cut off", &fill, 0, None, 1),
        ("all of it is there", &fill, 0, Some(50), 0),
        ("more is there", &fill, 0, Some(60), 1),
    ] {
        let o = run(window(before, after), line);
        assert_eq!(o.status, status, "{what}: {}", o.err);
        let end = o.done.iter().any(|line| *line == TO_THE_END);
        assert_eq!(end, line == add, "{what}: {:?}", o.done);
    }
    for (line, status, says) in [
        ("read \"Note\" into $a", 1, "clx tells"),
        ("assert \"Note\" value \"a*\"", 1, "clx tells"),
        ("assert not \"Note\" value \"*tea\"", 1, "clx tells"),
        ("assert not \"Note\" value \"b*\"", 0, ""),
    ] {
        let o = run(window(700, None), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
        assert!(o.err.contains(says), "{line}: {}", o.err);
    }
    // Nothing of a long text is left out, only `find` prints less of it.
    let o = run(
        window(0, None),
        "read \"Note\" into $a\nprint $a\nfind \"Note\"",
    );
    let shown = format!("TextArea \"Note\" value \"{}*\" focused", "a".repeat(200));
    let mut lines = o.out.lines();
    assert_eq!(lines.next(), Some(start.as_str()));
    assert!(lines.next().unwrap().starts_with(&shown), "{}", o.out);
}

/// The end of a very long name is not told, and `not` must not say that it is not there.
#[test]
fn a_name_that_was_cut() {
    let window = || {
        let name = format!("The order {}", "of tea ".repeat(40));
        let cut = ("Text", name, 0, 0, r#","more":true"#);
        Window::of(vec![cut, item("Text", "Done", 0, 20)])
    };
    for (line, status) in [
        ("assert \"The order*\"", 0),
        ("assert not \"*has failed*\"", 1),
        ("assert \"*has failed*\"", 1),
        ("assert not \"has failed\"", 0),
        ("assert not button \"*failed\"", 0),
        ("click \"*failed\" if exists", 1),
        ("click \"Done\"", 0),
    ] {
        let o = run(window(), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
    }
    // What `find` prints of it means the same.
    let o = run(window(), "find text \"The*\"");
    let (printed, rest) = o.out.split_once(" (").unwrap();
    assert!(printed.ends_with("*\""), "{printed}");
    assert_eq!(run(window(), &format!("click {printed}")).status, 0);
    // And it says that there is more, and how to see it.
    assert!(rest.starts_with("90 more characters)  at "), "{rest}");
    let how = format!("# to see all of a long text: `read {printed} into $text`, then `print");
    assert!(rest.contains(&how), "{rest}");
}

/// What stands on a page has neither its address nor its focus, also if it is called the same.
#[test]
fn a_page_is_not_its_heading() {
    let page = r#","w":300,"h":200,"value":"https://tea.example","focused":true"#;
    let page = ("WebArea", "Tea shop".into(), 0, 0, page);
    let window = Window::of(vec![page, item("Heading", "Tea shop", 0, 20)]);
    let o = run(window, "find \"Tea shop\"\nassert not \"Tea shop\" focused");
    assert_eq!(o.out, "Heading \"Tea shop\"  at 10 25\n", "{}", o.err);
    assert_eq!(o.status, 0, "{}", o.err);
}

/// With a time, that is also how long the result may take.
#[test]
fn a_switch_can_be_slow() {
    let window = || {
        let mut window = Window::of(vec![("CheckBox", "Sync".into(), 0, 0, r#","value":"0""#)]);
        window.on_click = Some(|items, _, _| items.push(item("Text", "Working", 0, 40)));
        window.on_look = Some(|items, n| {
            if n == 50 {
                items[0].4 = r#","value":"1""#;
            }
        });
        window
    };
    let start = Instant::now();
    let o = run(window(), "turn on checkbox \"Sync\" timeout 20s");
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", start.elapsed());
}

/// A menu closes with the click, and an entry without a mark is one that is off.
#[test]
fn turns_what_is_in_a_menu() {
    let window = || {
        let ruler = ("MenuItem", "Ruler".into(), 0, 0, r#","value":"1""#);
        let mut window = Window::of(vec![ruler, item("MenuItem", "Wrap", 0, 20)]);
        window.on_click = Some(|items, _, _| items.clear());
        window
    };
    for (line, clicks) in [
        ("turn off menuitem \"Ruler\"", 1),
        ("turn on menuitem \"Ruler\"", 0),
        ("turn on menuitem \"Wrap\"", 1),
        ("turn off menuitem \"Wrap\"", 0),
    ] {
        let o = run(window(), line);
        assert_eq!(
            (o.status, o.clicks().len()),
            (0, clicks),
            "{line}: {}",
            o.err
        );
    }
}

#[test]
fn a_window_or_an_app_that_is_not_there() {
    for (line, status, error) in [
        ("assert window \"Order*\" if possible", 0, "not_found"),
        ("wait window \"Order*\" 50ms if exists", 0, "not_found"),
        ("wait app \"Notes\" 50ms if exists", 0, "not_found"),
        ("assert not window \"Demo*\" if exists", 1, ""),
        ("wait not app \"Demo\" 50ms if exists", 3, ""),
        ("wait not app \"Demo\" 50ms if possible", 0, "not_true"),
    ] {
        let o = run(table(), &format!("{line}\nprint \"<\" $LAST_ERROR \">\""));
        let out = match status {
            0 => format!("<{error}>\n"),
            _ => String::new(),
        };
        assert_eq!((o.status, o.out), (status, out), "{line}: {}", o.err);
    }
}

/// A quote and a dollar sign are also characters that a keyboard has.
#[test]
fn a_sign_can_be_tapped_several_times() {
    for line in [
        "k $",
        "k $ x3",
        "k c-$ x2",
        "k \"",
        "k \" x2",
        "k ' x2",
        "k c-' x10",
        "k s-\"",
    ] {
        let o = run(table(), line);
        assert_eq!(
            (o.status, &o.done[..]),
            (0, &[line.to_owned()][..]),
            "{}",
            o.err
        );
    }
    for line in ["k \" x2\"", "k ' x2'"] {
        assert_eq!(run(table(), line).done, ["k \" x2\""], "{line} is a text");
    }
    for line in ["k $ y", "k $ x0", "k $ x2 x3", "k \" x"] {
        assert!(mistake(line).starts_with("1: "), "{line}");
    }
}

/// It would go on whether that is there or not, as if it had looked.
#[test]
fn an_assert_that_cannot_fail() {
    for line in [
        "assert button \"Memory\" if exists",
        "assert button \"Memory\" 2s if exists",
        "assert app \"Notes\" or window \"Order*\" if exists",
    ] {
        assert!(mistake(line).contains("says nothing"), "{line}");
    }
    for line in [
        "assert not button \"Gone\" if exists",
        "assert button \"Memory\" enabled if exists",
        "assert button \"Memory\" or not button \"Gone\" if exists",
        "assert button \"Gone\" if possible",
        "wait button \"Gone\" 50ms if exists",
    ] {
        let o = run(table(), line);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{line}");
    }
}

#[test]
fn a_program_that_is_slow_to_start() {
    let window = || {
        let mut window = table();
        window.refuse = Some(|line, _| {
            let is = line.starts_with("open app");
            is.then_some("timeout: \"Notes\" was started, but has no window in front after 2s")
        });
        window
    };
    let line = "open app \"Notes\" timeout 2s";
    let o = run(window(), &format!("{line} if possible\nprint $LAST_ERROR"));
    assert_eq!((o.status, o.out.as_str()), (0, "no_window\n"), "{}", o.err);
    assert_eq!(run(window(), line).status, 3);
    assert_eq!(run(window(), &format!("{line} if exists")).status, 3);
}

/// Another list lies in the middle of the page, and takes the wheel.
#[test]
fn puts_the_pointer_elsewhere_if_nothing_moves() {
    let mut window = Window::of(vec![
        known(
            "Button",
            "Send",
            0,
            400,
            "send",
            r#","out":true,"view":[0,0,160,200]"#,
        ),
        known("Text", "pointer", 0, 0, "p", ""),
    ]);
    window.on_move = Some(|items, x, _| items[1].2 = x);
    window.on_scroll = Some(|items, far| {
        // It covers the middle only.
        if !(40..110).contains(&items[1].2) {
            items[0].3 -= far;
        }
        let out = if (0..200).contains(&items[0].3) {
            ""
        } else {
            r#","out":true"#
        };
        items[0].4 = format!(r#","id":"send"{out},"view":[0,0,160,200]"#).leak();
    });
    let o = run(window, "scroll to button \"Send\"\nclick \"Send\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
}

/// It looks the same, so it is the same.
#[test]
fn names_are_compared_as_people_read_them() {
    let window = || {
        Window::of(vec![
            item("Text", "12,50\u{a0}€", 0, 0),
            item("Text", "cafe\u{301}.txt", 0, 20),
            item("Text", "\u{304b}\u{3099}.txt", 0, 40),
            item("Text", "one\u{ad}line", 0, 60),
        ])
    };
    for name in [
        "12,50 €",
        "caf\u{e9}.txt",
        "\u{304c}.txt",
        "oneline",
        "12,50\u{202f}€",
    ] {
        let o = run(
            window(),
            &format!("click \"{name}\"\nassert not \"{name}x\""),
        );
        assert_eq!(o.status, 0, "{name}: {}", o.err);
    }
}

#[test]
fn a_variable_without_a_value_is_a_mistake() {
    let script = |line: &str| format!("if button \"None\"\nlet $x = \"a\"\nend\n{line}\nend");
    for line in [
        "if $x is \"\"",
        "if not $x is \"a\"",
        "repeat 2 until $x is \"\"",
    ] {
        let o = run(table(), &script(line));
        assert_eq!(o.status, 64, "{line}");
        assert!(o.err.contains("$x has no value yet"), "{line}: {}", o.err);
    }
    // Nobody can give it one.
    for (line, why) in [
        (
            "print $CLX_VERSION",
            "has no $CLX_VERSION, only $LAST_ERROR",
        ),
        ("print \"$CLX_VERSION\"", "is not the variable"),
        ("click \"$LAST_ERROR\"", "`\\$LAST_ERROR` is just"),
        ("capture to \"$LAST_ERROR.png\"", "outside of them"),
    ] {
        let why_not = mistake(line);
        assert!(why_not.contains(why), "{line}: {why_not}");
        let has_advice = why_not.contains("just these characters");
        assert_eq!(
            has_advice,
            !line.starts_with("capture") && line.contains('"')
        );
    }
    // This one has none at first.
    assert_eq!(run(table(), "assert $LAST_ERROR is \"\"").status, 0);
}

#[test]
fn what_read_gives() {
    let marked = |role, yes, y| {
        let more = format!(r#","selected":{yes}"#).leak();
        (role, format!("{role} {yes}"), 0, y, &*more)
    };
    let window = || {
        Window::of(vec![
            marked("TabItem", true, 0),
            marked("RadioButton", false, 20),
            marked("Row", true, 40),
            ("Slider", "Volume".into(), 0, 60, r#","value":"40""#),
            (
                "PopUpButton",
                "Country".into(),
                0,
                80,
                r#","value":"Japan""#,
            ),
            // With a mark. An entry without one tells nothing about that.
            ("MenuItem", "Wrap".into(), 0, 100, r#","value":"1""#),
            ("MenuItem", "Ruler".into(), 0, 120, ""),
            // As in a table for numbers.
            ("Cell", "B7".into(), 0, 140, r#","value":"12.5""#),
        ])
    };
    for (name, text) in [
        ("Wrap", "Wrap"),
        ("Ruler", "Ruler"),
        ("B7", "12.5"),
        ("TabItem true", "on"),
        ("RadioButton false", "off"),
        ("Row true", "Row true"),
        ("Volume", "40"),
        ("Country", "Japan"),
    ] {
        let o = run(window(), &format!("read \"{name}\" into $a\nprint $a"));
        assert_eq!(
            (o.status, o.out),
            (0, format!("{text}\n")),
            "{name}: {}",
            o.err
        );
    }
}

/// A group in the page is called as the question was, and was there all the time.
#[test]
fn gone_is_gone() {
    let window = || {
        let mut window = Window::of(vec![
            item("Group", "Tips", 0, 0),
            item("Dialog", "Tips", 0, 20),
        ]);
        window.on_look = Some(|items, n| {
            if n == 3 {
                items.truncate(1);
            }
        });
        window
    };
    for script in [
        "wait not dialog \"Tips\" 9s",
        "repeat 9 until not dialog \"Tips\"\nw 1ms\nend",
        "if not dialog \"Tips\" 9s\nelse\nfail \"still there\"\nend",
    ] {
        let o = run(window(), script);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{script}");
    }
    // Whoever has only the group means it.
    let o = run(
        Window::of(vec![item("Group", "Tips", 0, 0)]),
        "assert not dialog \"Tips\"",
    );
    assert_eq!(o.status, 1);
    let why = "there is Group \"Tips\", which counts as dialog too; `in` or `beside` can say";
    assert!(o.err.contains(why), "{}", o.err);
}

/// The same with what is in the two.
#[test]
fn gone_with_the_dialog_it_was_in() {
    let mut window = Window::of(vec![
        item("Group", "Tips", 0, 0),
        ("Button", "Next".into(), 0, 10, DEEPER),
        item("Dialog", "Tips", 0, 40),
        ("Button", "Next".into(), 0, 50, DEEPER),
    ]);
    window.on_look = Some(|items, n| {
        if n == 3 {
            items.truncate(2);
        }
    });
    let o = run(window, "wait not button \"Next\" in dialog \"Tips\" 9s");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}

/// In each round it is about another name, and that one can stand for something else.
#[test]
fn exactly_the_role_holds_for_one_name_only() {
    let window = || {
        let mut window = Window::of(vec![
            item("Text", "Tea", 0, 0),
            item("Heading", "Milk", 0, 20),
        ]);
        window.on_look = Some(|items, n| {
            if n == 2 {
                items.remove(0);
            }
        });
        window
    };
    let script = "let $what = \"Tea\"\n\
                  repeat 3 until not text $what\n\
                  let $what = \"Milk\"\n\
                  end";
    let o = run(window(), script);
    // The rounds ran out.
    assert_eq!(o.status, 3);
    assert!(o.err.contains("there is Heading \"Milk\""), "{}", o.err);
}

/// What can be seen is counted, so the number would be another one after it has scrolled.
#[test]
fn counts_nothing_that_is_out_of_view() {
    assert!(mistake("scroll to button \"Delete\" #7").contains("cannot name what is out of view"));
    let out = r#","out":true"#;
    let window = Window::of(vec![
        ("Button", "Delete".into(), 0, 0, out),
        item("Button", "Delete", 0, 20),
        ("Button", "Delete".into(), 0, 40, out),
    ]);
    let o = run(window, "click button \"Delete\" #2");
    assert_eq!(o.status, 1);
    assert!(!o.err.contains("scroll to"), "{}", o.err);
}

/// A page, with the button that is meant and what lies on it.
fn page(items: &[Item]) -> Window {
    let mut all = vec![item("WebArea", "Shop", 0, 0)];
    all.extend(items.iter().map(|(role, name, x, y, more)| {
        let id = name.to_lowercase();
        known(role, name, *x, *y, &id, &format!(r#"{more},"depth":1"#))
    }));
    Window::of(all)
}

/// Some browsers tell what a page has hidden as if it were there.
#[test]
fn looks_what_is_there_before_a_click_on_a_page() {
    let buy = [item("Button", "Buy", 40, 40)];
    let mut covered = page(&buy);
    covered.on_hit = Some(|_, id, x, y| {
        assert_eq!((id, x, y), ("buy", 50, 45));
        Some("Dialog \"Cookies\"")
    });
    let o = run(covered, "click button \"Buy\" if exists\nk a");
    assert_eq!((o.status, o.clicks().len()), (1, 0));
    let says = "would go to Dialog \"Cookies\"";
    assert!(o.err.contains(says), "{}", o.err);
    // It goes away.
    let mut leaves = page(&buy);
    leaves.items.push(item("Text", "Cookies", 0, 90));
    leaves.on_look = Some(|items, n| {
        if n == 4 {
            items.pop();
        }
    });
    leaves.on_hit = Some(|items, _, _, _| (items.len() > 2).then_some("Dialog \"Cookies\""));
    let o = run(leaves, "click button \"Buy\"");
    assert_eq!((o.status, o.clicks()), (0, vec!["50 45"]), "{}", o.err);
    // Nobody clicks for these.
    let mut read = page(&buy);
    read.on_hit = Some(|_, _, _, _| panic!("asked for nothing"));
    let o = run(
        read,
        "find \"Buy\"\nread \"Buy\" into $a\nassert \"Buy\" enabled",
    );
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    // An older clx cannot tell, and only a page hides things like that.
    for window in [page(&buy), Window::of(buy.to_vec())] {
        let o = run(window, "click \"Buy\"\nclick \"Buy\"");
        assert_eq!((o.status, o.clicks().len()), (0, 2), "{}", o.err);
    }
}

/// The middle of a link that goes on in the next line can be other words.
#[test]
fn clicks_a_link_where_it_is() {
    let script = "click link \"More\"";
    let link = [item("Link", "More", 100, 40)];
    let mut wraps = page(&link);
    wraps.on_hit = Some(|_, _, x, y| ((x, y) != (105, 48)).then_some("Text \"tea\""));
    let o = run(wraps, script);
    assert_eq!((o.status, o.clicks()), (0, vec!["105 48"]), "{}", o.err);
    let mut covered = page(&link);
    covered.on_hit = Some(|_, _, _, _| Some("Text \"tea\""));
    let o = run(covered, script);
    assert_eq!((o.status, o.clicks().len()), (1, 0));
    assert!(o.err.contains("would go to Text \"tea\""), "{}", o.err);
    // Between its lines there is only the paragraph. Another one can let all clicks through.
    let mut wraps = page(&link);
    wraps.on_hit = Some(|_, _, x, y| ((x, y) != (115, 42)).then_some(AROUND));
    let mut lets_through = page(&link);
    lets_through.on_hit = Some(|_, _, _, _| Some(AROUND));
    for (window, place) in [(wraps, "115 42"), (lets_through, "110 45")] {
        let o = run(window, script);
        assert_eq!((o.status, o.clicks()), (0, vec![place]), "{}", o.err);
    }
}

#[test]
fn looks_again_for_what_the_page_has_made_anew() {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let script = "click button \"Buy\"";
    let mut window = page(&[item("Button", "Buy", 40, 40)]);
    window.on_hit = Some(|_, _, _, _| (ASKED.fetch_add(1, SeqCst) == 0).then_some(GONE));
    let o = run(window, script);
    assert_eq!((o.status, o.clicks().len()), (0, 1), "{}", o.err);
    assert!(ASKED.load(SeqCst) > 1);
    let mut window = page(&[item("Button", "Buy", 40, 40)]);
    window.on_hit = Some(|_, _, _, _| Some(GONE));
    let o = run(window, script);
    assert_eq!((o.status, o.clicks().len()), (1, 0));
    assert!(o.err.contains("not there any more"), "{}", o.err);
}

/// A bar at the bottom of a page stays where it is.
#[test]
fn scrolls_out_from_under_a_bar() {
    let mut window = page(&[item("Button", "Buy", 40, 180)]);
    window.items[0].4 = r#","id":"page","view":[0,0,200,200]"#;
    window.on_hit = Some(|items, _, _, _| (items[1].3 > 150).then_some("Group \"Cookies\""));
    window.on_scroll = Some(|items, far| items[1].3 -= far.min(60));
    let script = "scroll to button \"Buy\"\nclick button \"Buy\"";
    let o = run(window, script);
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
    assert!(
        o.done.iter().any(|line| line.starts_with("scroll")),
        "{:?}",
        o.done
    );
}

/// A page of which the browser tells only the question over it, until that is answered. Then there
/// are two rows, of which each click archives one.
fn asking() -> Window {
    const PART: &str = r#","depth":2"#;
    let mut window = page(&[item("Dialog", "", 0, 100)]);
    window
        .items
        .push(("Text", "Archive it?".into(), 0, 100, PART));
    window.items.push(("Button", "Yes".into(), 0, 120, PART));
    window.on_click = Some(|items, x, y| match (x, y) {
        (0, 120) => {
            items.truncate(1);
            for (n, name) in ["Ann", "Bob"].into_iter().enumerate() {
                let y = 20 * (n as i64 + 1);
                items.push(("Text", name.into(), 0, y, DEEPER));
                items.push(("Button", "Archive".into(), 50, y, DEEPER));
            }
        }
        _ => items.retain(|i| i.3 != y),
    });
    window
}

/// The rows behind a question are not gone.
#[test]
fn what_a_question_hides_is_still_there() {
    let hides = "a dialog is open on the page, and the browser hides the rest of it";
    let o = run(asking(), "assert not button \"Archive\"\nk a");
    assert_eq!((o.status, o.done.len()), (1, 0));
    let why = "cannot tell whether not button \"Archive\": ";
    assert!(o.err.contains(&format!("{why}{hides}")), "{}", o.err);
    let says = "until that is closed; it says Text \"Archive it?\", Button \"Yes\"";
    assert!(o.err.contains(says), "{}", o.err);
    let o = run(asking(), "wait not text \"Ann\" 300ms");
    assert_eq!(o.status, 3);
    assert!(o.err.contains(hides), "{}", o.err);
    // A loop does not end by that.
    let o = run(
        asking(),
        "repeat 9 until not button \"Archive\"\nprint \"once\"\nend",
    );
    assert_eq!((o.status, o.out.as_str()), (1, ""));
    assert!(o.err.contains(hides), "{}", o.err);
    // It is not known whether it is there, so nobody goes on as if it were not.
    for line in [
        "click button \"Archive\"",
        "click button \"Archive\" if exists",
        "read text \"Ann\" into $who if exists",
        "assert button \"Archive\"",
        "if button \"Archive\"\nelse\nprint \"none\"\nend",
        "if button \"Archive\" beside text \"Ann\"\nelse\nprint \"none\"\nend",
    ] {
        let o = run(asking(), line);
        assert_eq!((o.status, o.out.as_str()), (1, ""), "{line}");
        assert!(o.err.contains(hides), "{line}: {}", o.err);
    }
    // But a loop that waits for something can be the one that answers the question.
    let script = "repeat 9 until button \"Archive\"\n\
                  click button \"Yes\" in dialog\n\
                  end\n\
                  print $LAST_ERROR \"there\"";
    let o = run(asking(), script);
    assert_eq!((o.status, o.out.as_str()), (0, "there\n"), "{}", o.err);
    let o = run(asking(), "find");
    assert!(o.out.lines().last().unwrap().contains(hides), "{}", o.out);
    // What is in the dialog is known.
    let script = "assert not button \"No\" in dialog\n\
                  click button \"No\" in dialog if exists\n\
                  click button \"Yes\" in dialog\n\
                  assert not dialog\n\
                  assert not text \"Cid\"\n\
                  repeat 9 until not button \"Archive\"\n\
                  click first button \"Archive\"\n\
                  print \"once\"\n\
                  end";
    let o = run(asking(), script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.out, "once\nonce\n");
}

/// A page can have more than the dialog. Then there is nothing hidden.
#[test]
fn a_dialog_beside_the_rest_hides_nothing() {
    for more in [
        ("Text", "Teas".into(), 0, 20, DEEPER),
        ("Text", "Teas".into(), 0, 200, DEEPER),
    ] {
        let mut window = asking();
        let place = if more.3 < 100 { 1 } else { window.items.len() };
        window.items.insert(place, more);
        let o = run(window, "assert not button \"Archive\"");
        assert_eq!((o.status, o.err.as_str()), (0, ""));
    }
}

/// A page shows its button before the program comes that says what it does.
#[test]
fn a_page_gets_time_to_be_complete() {
    thread_local!(static OPENED: Cell<Option<Instant>> = const { Cell::new(None) });
    let open = || {
        OPENED.set(None);
        let page = r#","id":"p","w":400,"h":300,"loading":true"#;
        Window {
            on_look: Some(|items, _| {
                let opened = OPENED.get().unwrap_or_else(Instant::now);
                OPENED.set(Some(opened));
                if opened.elapsed().as_millis() > 300 {
                    items[0].4 = r#","id":"p","w":400,"h":300"#;
                }
            }),
            on_click: Some(|items, _, _| {
                if !items[0].4.contains("loading") {
                    items[1].1 = "Sent".into();
                }
            }),
            ..Window::of(vec![
                ("WebArea", "Form".into(), 0, 0, page),
                ("Button", "Send".into(), 20, 20, r#","id":"b","depth":1"#),
            ])
        }
    };
    let o = run(open(), "click button \"Send\"\nassert button \"Sent\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    // To read it, it need not be complete.
    let o = run(open(), "find");
    assert!(o.out.contains("Button \"Send\"  at 30 25\n"), "{}", o.out);
    assert!(o
        .out
        .ends_with("# the page is still loading, so there can be more in a moment\n"));
    let o = run(open(), "click button \"Cancel\"");
    assert!(o.err.contains("the page is still loading"), "{}", o.err);
    assert_eq!(o.clicks(), [""; 0]);
}

/// Firefox throws away what is clicked in the first moment.
#[test]
fn a_page_that_has_just_come_gets_a_moment() {
    thread_local!(static CAME: Cell<Option<Instant>> = const { Cell::new(None) });
    let open = || {
        CAME.set(None);
        let page = r#","id":"p","w":400,"h":300"#;
        Window {
            on_look: Some(|items, _| {
                CAME.set(CAME.get().or_else(|| Some(Instant::now())));
                let is_new = CAME.get().unwrap().elapsed().as_millis() < 100;
                items[0].4 = match is_new {
                    true => r#","id":"p","w":400,"h":300,"new":true"#,
                    false => r#","id":"p","w":400,"h":300"#,
                };
            }),
            on_click: Some(|items, _, _| {
                if CAME.get().unwrap().elapsed().as_millis() >= 100 {
                    items[1].1 = "Sent".into();
                }
            }),
            on_key: Some(|items, _| {
                if CAME.get().unwrap().elapsed().as_millis() >= 100 {
                    items[1].1 = "Sent".into();
                }
            }),
            ..Window::of(vec![
                ("WebArea", "Form".into(), 0, 0, page),
                ("Button", "Send".into(), 20, 20, r#","id":"b","depth":1"#),
            ])
        }
    };
    let sent = "\nassert button \"Sent\"";
    for first in ["click button \"Send\"", "wait button \"Send\" 1s\nk enter"] {
        let o = run(open(), &format!("{first}{sent}"));
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{first}");
    }
    // It is there. That is no reason to say that there can be more.
    let o = run(open(), "find");
    assert_eq!(
        (
            o.status,
            o.out.contains("Button \"Send\""),
            o.out.contains('#')
        ),
        (0, true, false),
        "{}",
        o.out
    );
    let o = run(open(), "click button \"Cancel\"");
    assert!(!o.err.contains("loading"), "{}", o.err);
}

/// A browser that has just started tells about its page a little later.
#[test]
fn a_page_that_is_not_told_yet_is_waited_for() {
    let open = |pageless| Window {
        pageless,
        on_look: Some(|items, looks| {
            if looks > 4 && items.len() == 1 {
                items.push(("WebArea", "Form".into(), 0, 20, r#","w":400,"h":300"#));
                items.push(("Button", "Send".into(), 20, 40, r#","id":"b","depth":1"#));
            }
        }),
        ..Window::of(vec![item("Button", "Reload", 200, 0)])
    };
    let o = run(open(4), "click button \"Send\"");
    assert_eq!(
        (o.status, o.err.as_str(), o.clicks()),
        (0, "", vec!["30 45"])
    );
    // Only while it is not there, and nobody has to say so.
    let o = run(open(4), "click button \"Cancel\"");
    assert!(o.err.contains("no button \"Cancel\""), "{}", o.err);
    assert!(!o.err.contains("has not told"), "{}", o.err);
}

#[test]
fn a_page_that_is_never_told_is_waited_for_once() {
    let pageless = || Window {
        pageless: usize::MAX,
        ..Window::of(vec![item("Button", "Reload", 200, 0)])
    };
    let why = "the browser has not told about its page yet";
    let start = Instant::now();
    let send = "click button \"Send\" if possible\nprint $LAST_ERROR\n";
    let o = run(pageless(), &format!("{send}{send}click button \"Send\""));
    assert_eq!((o.status, o.out.as_str()), (1, "unclear\nunclear\n"));
    assert!(o.err.contains(why) && !o.err.contains("#1"), "{}", o.err);
    let took = start.elapsed().as_secs_f32();
    assert!((3.0..5.9).contains(&took), "{took}");
    // A line that says for how long it waits does not wait longer.
    let start = Instant::now();
    let o = run(pageless(), "click button \"Send\" 300ms");
    assert!(o.err.contains(why), "{}", o.err);
    assert!(start.elapsed().as_secs_f32() < 2.5);
    // What can be seen can be used.
    let o = run(pageless(), "find button \"Reload\" #1");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}

/// A program that runs can be too busy to come.
#[test]
fn a_busy_program_is_asked_again() {
    let busy = |line: &str, _| {
        // It is given the time that is left.
        let left = line.strip_prefix("open app \"Sheets\" ")?;
        let left: u32 = left.strip_suffix("ms")?.parse().ok()?;
        (left > 4_800).then_some("unclear: Sheets does not answer; it may be busy")
    };
    let window = Window {
        refuse: Some(busy),
        ..table()
    };
    let o = run(window, "open app \"Sheets\" 5s");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    let window = Window {
        refuse: Some(|line, _| {
            let is = line.starts_with("open app");
            is.then_some("unclear: Sheets does not answer; it may be busy")
        }),
        ..table()
    };
    let o = run(window, "open app \"Sheets\" 300ms");
    assert_eq!(o.status, 3);
    let why = "waited 300ms in vain: Sheets does not answer";
    assert!(o.err.contains(why), "{}", o.err);
}

/// Some pages never are.
#[test]
fn a_page_that_never_is_complete_is_waited_for_once() {
    let page = r#","id":"p","w":400,"h":300,"loading":true"#;
    let window = Window::of(vec![
        ("WebArea", "News".into(), 0, 0, page),
        ("Button", "One".into(), 20, 20, r#","id":"b","depth":1"#),
        ("Button", "Two".into(), 20, 60, r#","id":"c","depth":1"#),
    ]);
    let start = Instant::now();
    let o = run(window, "click button \"One\"\nclick button \"Two\"");
    assert_eq!(
        (o.status, o.clicks()),
        (0, vec!["30 25", "30 65"]),
        "{}",
        o.err
    );
    let took = start.elapsed().as_secs_f32();
    assert!((3.0..5.9).contains(&took), "{took}");
}
