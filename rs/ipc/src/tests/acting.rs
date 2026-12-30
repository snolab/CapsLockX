//! Lines that do several things in one, and what can stand at the end of a line.

use super::scripts::{close_buttons, form, item, mistake, play, run, table, Item, Window};
use crate::run::SELECT_ALL;
use std::cell::Cell;
use std::time::Instant;

const VALUE: fn(&str) -> &'static str = |text| format!(r#","value":"{text}""#).leak();

/// A list that opens below its button when that is clicked, and a button.
fn country() -> Window {
    let mut window = Window::of(vec![
        ("PopUpButton", "Country".into(), 0, 0, VALUE("Japan")),
        item("Button", "France", 100, 0),
    ]);
    window.on_click = Some(|items, x, y| match items.iter().any(is_entry) {
        false if (x, y) == (0, 0) => {
            for (n, name) in ["Japan", "France", "Fiji"].into_iter().enumerate() {
                items.push(item("MenuItem", name, 0, 20 * (n as i64 + 1)));
            }
        }
        true => {
            let chosen = items.iter().find(|i| is_entry(i) && i.3 == y);
            items[0].4 = VALUE(&chosen.expect("an entry").1.clone());
            items.retain(|i| !is_entry(i));
        }
        false => {}
    });
    window.on_key = Some(|items, line| {
        assert_eq!(line, "k esc");
        items.retain(|i| !is_entry(i));
    });
    window
}

fn is_entry(item: &Item) -> bool {
    item.0 == "MenuItem"
}

#[test]
fn chooses_from_a_list_that_opens() {
    let script = "choose \"France\" in popupbutton \"Country\"\n\
                  assert popupbutton \"Country\" value \"France\"";
    let o = run(country(), script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    // Not the button that is called so too.
    let aimed = ["m to 10 45", "m 10 45", "click"];
    assert_eq!(
        (&o.done[..2], &o.done[2..]),
        (
            &["m 10 5".into(), "click".to_string()][..],
            &aimed.map(String::from)[..]
        )
    );
    // It is so already.
    let o = run(country(), "choose \"Japan\" in \"Country\"");
    assert_eq!((o.status, o.done.len()), (0, 0), "{}", o.err);
    let o = run(country(), "let $c = \"Fi\"\nchoose \"Fi*\" in \"Country\"");
    assert_eq!((o.status, &o.done[3][..]), (0, "m 10 65"), "{}", o.err);
}

#[test]
fn tells_what_a_list_has_instead_and_closes_it() {
    let line = "choose \"Peru\" in popupbutton \"Country\"";
    let o = run(country(), line);
    assert_eq!(o.status, 1);
    let has = "no \"Peru\" to choose in PopUpButton \"Country\"";
    assert!(o.err.contains(has), "{}", o.err);
    let has = "it has \"Japan\", \"France\", \"Fiji\"";
    assert!(o.err.contains(has), "{}", o.err);
    assert_eq!(o.done, ["m 10 5", "click", "k esc"]);
}

/// It would catch the next click.
#[test]
fn waits_until_the_list_is_gone() {
    let mut window = country();
    window.items.push(item("Button", "Send", 100, 40));
    window.on_key = Some(|items, line| {
        assert_eq!(line, "k esc");
        for entry in items.iter_mut().filter(|i| is_entry(i)) {
            entry.4 = r#","closes":3"#;
        }
    });
    window.on_look = Some(|items, _| {
        items.retain(|i| !i.4.contains("closes\":0"));
        for entry in items.iter_mut() {
            entry.4 = match entry.4 {
                r#","closes":3"# => r#","closes":2"#,
                r#","closes":2"# => r#","closes":0"#,
                other => other,
            };
        }
    });
    let script = "choose \"Peru\" in \"Country\" if exists\nassert not menuitem";
    let o = run(window, script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}

/// Firefox does so on a Mac.
#[test]
fn a_list_can_miss_the_first_click() {
    let mut window = country();
    window.on_click = Some(
        |items, x, y| match items.iter().filter(|i| is_entry(i)).count() {
            0 if (x, y) == (0, 0) => {
                items.push(item("MenuItem", "Japan", 0, 20));
                items.push(item("MenuItem", "France", 0, 40));
                // It says so nowhere.
                items.push(("MenuItem", "".into(), 0, 900, r#","out":true"#));
            }
            3 => {
                items.truncate(4);
                items[3].4 = r#","focused":true"#;
            }
            _ => {
                items.truncate(2);
                items[0].4 = VALUE("France");
            }
        },
    );
    let o = run(window, "choose \"France\" in popupbutton \"Country\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    let clicks = o.done.iter().filter(|line| *line == "click").count();
    assert_eq!(clicks, 3, "{:?}", o.done);
}

/// A long menu settles only when the wheel stands still. The one beside it stands out then.
#[test]
fn aims_at_an_entry_that_moves() {
    let mut window = country();
    window.on_click = Some(|items, x, y| match (x, y) {
        (0, 0) => {
            items.push(("MenuItem", "Peru".into(), 0, 40, r#","id":"Peru""#));
            items.push(("MenuItem", "France".into(), 0, 60, r#","id":"France""#));
        }
        _ => {
            let taken = items.iter().find(|i| is_entry(i) && i.3 == y);
            let taken = taken.map_or("nothing", |i| if i.1 == "Peru" { "Peru" } else { "France" });
            items.truncate(2);
            items[0].4 = VALUE(taken);
        }
    });
    window.on_move = Some(|items, _, y| {
        if let [_, _, peru, france] = &mut items[..] {
            (peru.3, france.3) = (60, 80);
            for entry in [peru, france] {
                let focused = if entry.3 == y {
                    r#","focused":true"#
                } else {
                    ""
                };
                entry.4 = format!(r#","id":"{}"{focused}"#, entry.1).leak();
            }
        }
    });
    let o = run(window, "choose \"France\" in popupbutton \"Country\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    // It moves on after that, and how often it is aimed at depends on how fast this runs.
    assert_eq!(o.done[2], "m to 10 65");
    assert_eq!(o.clicks()[1..], ["10 85"], "{:?}", o.done);
}

/// Firefox on a Mac calls the box as what is chosen in it.
#[test]
fn a_name_can_tell_what_was_chosen() {
    for (taken, status) in [("France", 0), ("Peru", 1)] {
        let button = ("PopUpButton", "Choose…".into(), 0, 0, r#","id":"box""#);
        let mut window = Window::of(vec![button]);
        window.on_click = Some(match taken {
            "France" => |items, _, _| open_or_take(items, "France"),
            _ => |items, _, _| open_or_take(items, "Peru"),
        });
        let o = run(window, "choose \"France\" in popupbutton");
        assert_eq!(o.status, status, "{taken}: {}", o.err);
        assert_eq!(
            o.err.contains("now it is PopUpButton \"Peru\""),
            status == 1
        );
    }
}

fn open_or_take(items: &mut Vec<Item>, taken: &str) {
    match items.len() {
        1 => items.extend(
            (1..)
                .zip(["Choose…", "Peru", "France"])
                .map(|(n, name)| item("MenuItem", name, 0, 20 * n)),
        ),
        _ => {
            items.truncate(1);
            items[0].1 = taken.into();
        }
    }
}

/// So it is not clicked again.
#[test]
fn a_list_can_stay_open() {
    let mut window = country();
    window.on_click = Some(|items, x, y| match (x, y) {
        (0, 0) => {
            items.push(item("ListItem", "Japan", 0, 20));
            items.push(item("ListItem", "France", 0, 40));
        }
        _ => items[3].4 = r#","selected":true"#,
    });
    let o = run(window, "choose \"France\" in popupbutton \"Country\"");
    let clicks = o.done.iter().filter(|line| *line == "click").count();
    assert_eq!(clicks, 2, "{:?}", o.done);
}

/// It would catch the next click as well.
#[test]
fn waits_until_a_list_has_faded_away() {
    let mut window = country();
    window.on_click = Some(|items, x, y| match (x, y) {
        (0, 0) => items.push(item("MenuItem", "France", 0, 40)),
        _ => {
            items.truncate(2);
            items[0].4 = r#","value":"France","covered":true,"own":true"#;
        }
    });
    window.on_look = Some(|items, n| {
        if n > 6 && items[0].4.contains("covered") {
            items[0].4 = VALUE("France");
        }
    });
    let script = "choose \"France\" in \"Country\"\nclick popupbutton \"Country\"";
    let o = run(window, script);
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
}

/// An entry that a browser on Windows does not show, and one that it does not give either.
#[test]
fn a_program_can_take_what_nobody_can_click() {
    let window = || {
        let mut window = country();
        window.on_click = Some(|items, _, _| {
            let out = r#","id":"p","out":true"#;
            items.push(("ListItem", "Peru".into(), 0, 900, out));
        });
        window
    };
    let o = run(window(), "choose \"Peru\" in \"Country\"");
    // It says nothing about that here, so there is no way to know.
    assert_eq!(o.done, ["m 10 5", "click", "pick p"], "{}", o.err);
    let mut stubborn = window();
    stubborn.refuse = Some(|line, _| line.starts_with("pick").then_some("not_supported: no"));
    let o = run(stubborn, "choose \"Peru\" in \"Country\"");
    assert_eq!(o.status, 1);
}

#[test]
fn an_entry_that_is_not_there_can_be_forgiven() {
    let line = "choose \"Peru\" in \"Country\" if exists\nprint $LAST_ERROR";
    let o = run(country(), line);
    assert_eq!((o.status, o.out.as_str()), (0, "not_found\n"), "{}", o.err);
    assert_eq!(o.done, ["m 10 5", "click", "k esc"]);
}

#[test]
fn no_list_opens() {
    // At its end, as a field that has a list needs it.
    let once = &["m 10 5", "click"][..];
    let twice = &["m 10 5", "click", "m 15 5", "click"][..];
    for (role, clicks) in [("PopUpButton", once), ("ComboBox", twice)] {
        let mut deaf = country();
        deaf.items[0].0 = role;
        deaf.on_click = None;
        let o = run(deaf, "choose \"France\" in \"Country\"");
        assert_eq!(o.status, 1);
        assert!(o.err.contains("no list opened"), "{}", o.err);
        // An empty Esc would close the window.
        assert_eq!(o.done, clicks, "{role}");
    }
}

/// A switch that a click turns, and one that is stuck.
fn switches() -> Window {
    let mut window = Window::of(vec![
        ("CheckBox", "Wrap".into(), 0, 0, VALUE("0")),
        ("CheckBox", "Stuck".into(), 0, 40, VALUE("0")),
        ("CheckBox", "Some".into(), 0, 80, VALUE("2")),
        item("Button", "Send", 0, 120),
    ]);
    window.on_click = Some(|items, _, y| {
        let clicked = items.iter_mut().find(|i| i.3 == y).expect("something");
        clicked.4 = VALUE(match (clicked.4.contains('0'), y) {
            (_, 40) => "0",
            // From mixed to on, and then to off.
            (true, _) => "1",
            _ if clicked.4.contains('2') => "1",
            _ => "0",
        });
    });
    window
}

#[test]
fn turns_only_what_is_not_so_already() {
    for (script, clicks) in [
        ("turn on checkbox \"Wrap\"", 1),
        ("turn on \"Wrap\"\nturn on \"Wrap\"", 1),
        ("turn off \"Wrap\"", 0),
        ("turn on \"Some\"", 1),
        ("turn off \"Some\"", 2),
        ("turn on \"Wrap\"\nturn off \"Wrap\"", 2),
    ] {
        let o = run(switches(), script);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{script}");
        let done = o.done.iter().filter(|line| *line == "click").count();
        assert_eq!(done, clicks, "{script}");
    }
    let o = run(switches(), "turn on \"Send\"");
    assert_eq!((o.status, o.done.len()), (1, 0));
    assert!(o.err.contains("nothing that can be on or off"), "{}", o.err);
    let o = run(switches(), "turn on \"Stuck\"\nk a");
    assert_eq!((o.status, o.done.len()), (1, 2));
    assert!(o.err.contains("clicked, but"), "{}", o.err);
    assert!(mistake("turn \"Wrap\"").contains("turn on"));
}

/// Three rows, of which the last is out of view.
pub fn long_list() -> Window {
    let out = r#","id":"c","out":true,"view":[0,0,20,60]"#;
    Window::of(vec![
        ("Row", "a".into(), 0, 0, r#","id":"a","view":[0,0,20,60]"#),
        ("Row", "b".into(), 0, 40, r#","id":"b","view":[0,0,20,60]"#),
        ("Row", "c".into(), 0, 80, out),
    ])
}

fn into_view(items: &mut [Item], up: i64) {
    for (_, _, _, y, more) in items.iter_mut() {
        *y -= up;
        let id = more.split('"').nth(3).expect("an id");
        let out = if (0..60).contains(&(*y + 5)) {
            ""
        } else {
            r#","out":true"#
        };
        *more = format!(r#","id":"{id}"{out},"view":[0,0,20,60]"#).leak();
    }
}

#[test]
fn scrolls_until_it_can_be_seen() {
    // These need it in view, and do not scroll. And that is said.
    for (line, says) in [
        ("find row \"c\"", true),
        ("drag \"a\" to \"c\"", true),
        ("click \"z\"", false),
        ("click \"a\" beside \"z\"", false),
        ("click row #3", false),
    ] {
        let o = run(long_list(), line);
        assert_eq!((o.status, o.done.len()), (1, 0), "{line}");
        assert_eq!(o.err.contains("; `scroll to "), says, "{line}: {}", o.err);
    }
    for script in [
        "scroll to row \"c\"\nclick \"c\"",
        "click \"c\"",
        "click \"c\" if exists",
        "click all \"c\"",
    ] {
        // The program does it itself.
        let mut window = long_list();
        window.on_reveal = Some(|items, id| {
            assert_eq!(id, "c");
            into_view(items, 40);
            Ok(())
        });
        let o = run(window, script);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{script}");
        assert_eq!(o.done, ["reveal c", "m 10 45", "click"], "{script}");
        // Or the wheel does, over the part that can be seen.
        let mut window = long_list();
        window.on_scroll = Some(into_view);
        let o = run(window, script);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{script}");
        assert_eq!(o.done[..2], ["m to 10 30", "scroll down 45px"], "{script}");
        assert_eq!(o.done[o.done.len() - 1], "click", "{script}");
    }
    // Or nothing does.
    for line in ["scroll to row \"c\"", "click \"c\"", "click \"c\" 50ms"] {
        let o = run(long_list(), &format!("{line} if exists\nk a"));
        assert_ne!(o.status, 0, "{line}");
        assert!(o.clicks().is_empty(), "{line}: {:?}", o.done);
        assert!(o.err.contains("with the wheel"), "{line}: {}", o.err);
        let o = run(
            long_list(),
            &format!("{line} if possible\nprint $LAST_ERROR"),
        );
        let wanted = (0, "out_of_view\n");
        assert_eq!((o.status, o.out.as_str()), wanted, "{line}: {}", o.err);
    }
    // It is there to be seen already.
    let o = run(long_list(), "scroll to \"b\"");
    assert_eq!((o.status, o.done.len()), (0, 0), "{}", o.err);
    let o = run(long_list(), "scroll to \"z\" if exists\nscroll to \"z\"");
    assert_eq!((o.status, o.done.len()), (1, 0), "{}", o.err);
    assert!(o.err.contains("line 2: no \"z\""), "{}", o.err);
}

/// What one has to scroll to is there as well.
#[test]
fn conditions_look_at_everything() {
    for line in [
        "wait row \"c\" timeout 50ms",
        "assert \"c\"",
        "assert \"c\" enabled",
        "repeat 2 until \"c\"\n  fail \"not seen\"\nend",
        "if not \"c\"\n  fail \"not seen\"\nend",
        "read \"c\" into $name\nassert $name is \"c\"",
    ] {
        let o = run(long_list(), line);
        assert_eq!((o.status, o.done.len()), (0, 0), "{line}: {}", o.err);
    }
    for (line, why) in [
        ("assert not \"c\"", "there is Row \"c\", out of view"),
        ("wait not \"c\" 50ms", "out of view"),
        ("repeat 2 until not \"c\"\nend", "out of view"),
        ("assert \"c\" disabled", "it is Row \"c\""),
        ("assert row #3", "no row #3"),
        ("read row #3 into $name", "no row #3"),
    ] {
        let o = run(long_list(), line);
        assert_ne!(o.status, 0, "{line}");
        assert!(o.err.contains(why), "{line}: {}", o.err);
    }
    // More than one look can take.
    let mut window = long_list();
    window.more = r#","states":true,"truncated":true"#;
    let o = run(window, "assert \"c\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}

/// A wide table that has been scrolled to the right, so that nobody sees the names.
#[test]
fn what_it_is_beside_can_be_out_of_view() {
    let out = r#","out":true,"view":[0,0,200,100]"#;
    let window = || {
        let row = |(name, y): (&str, i64)| {
            let first = ("Text", name.to_owned(), -90, y, out);
            let more = if y > 100 { out } else { "" };
            [first, ("Button", "Edit".into(), 100, y, more)]
        };
        let rows = [("Ann", 0), ("Bob", 20), ("Cid", 120)];
        Window::of(rows.into_iter().flat_map(row).collect())
    };
    let o = run(window(), "click button \"Edit\" beside text \"Bob\"");
    assert_eq!((o.status, o.clicks()), (0, vec!["110 25"]), "{}", o.err);
    for (line, why) in [
        (
            "click button \"Edit\" beside text \"*\"",
            "2 elements match",
        ),
        (
            "click button \"Edit\" beside text \"Cid\"",
            "is out of view",
        ),
        (
            "click all button \"Edit\" beside text \"Cid\"",
            "is out of view",
        ),
        (
            "click button \"Edit\" beside text \"Dan\"",
            "no text \"Dan\"",
        ),
        (
            "click button \"Edit\" #1 beside text \"Ann\"",
            "no text \"Ann\"",
        ),
        ("click text \"Ann\"", "is out of view"),
    ] {
        let o = run(window(), line);
        assert_eq!((o.status, o.clicks().len()), (1, 0), "{line}");
        assert!(o.err.contains(why), "{line}: {}", o.err);
    }
}

/// A list that scrolls within a page, with another one below it. Where the list goes on, though
/// nobody sees that, the other one is.
#[test]
fn what_a_box_hides_is_beside_nothing_else() {
    let out = r#","out":true,"view":[0,0,200,200]"#;
    let window = Window::of(vec![
        ("Text", "Ann".into(), 0, 100, out),
        ("Button", "Call".into(), 50, 100, out),
        item("Text", "Bob", 0, 102),
        item("Button", "Remove", 50, 102),
    ]);
    let script = "assert button \"Call\" beside text \"Ann\"\n\
                  assert button \"Remove\" beside text \"Bob\"\n\
                  assert not button \"Remove\" beside text \"Ann\"\n\
                  assert not button \"Call\" beside text \"Bob\"";
    let o = run(window, script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}

#[test]
fn says_how_much_more_there_is() {
    let list = "app \"Demo\"\nwindow \"Demo – one\"\nRow \"a\"  at 10 5\nRow \"b\"  at 10 45\n";
    let o = run(long_list(), "find");
    assert_eq!(
        o.out,
        format!("{list}# 1 more out of view, see `find all`\n")
    );
    let o = run(long_list(), "find row \"a\"");
    assert_eq!(o.out, "Row \"a\"  at 10 5\n");
    let o = run(long_list(), "find all");
    assert_eq!(o.out, format!("{list}Row \"c\"  out of view\n"));
    let o = run(
        long_list(),
        "find all \"c\" if exists\nfind all \"z\" if exists",
    );
    assert_eq!((o.status, o.out.as_str()), (0, "Row \"c\"  out of view\n"));
    assert!(mistake("find all row \"c\" #2").contains("counts what can be seen"));
}

/// A page that has been scrolled: its first row is where the tabs of the browser are, and the
/// second one lies under a bar that stays at the top. Nobody can see that, but it is told.
#[test]
fn what_lies_over_a_row_is_not_in_it() {
    let view = r#","view":[0,40,200,100]"#;
    let deep = |n: i64, out: &str| &*format!(r#","depth":{n}{out}{view}"#).leak();
    let mut items = vec![
        item("Button", "Close tab", 100, 10),
        ("WebArea", "Club".into(), 0, 40, r#","w":200,"h":100"#),
        ("Text", "8 approved".into(), 60, 50, deep(1, "")),
        (
            "Table",
            "People".into(),
            0,
            0,
            r#","depth":1,"w":200,"h":130"#,
        ),
    ];
    let rows = [("Ann", 10), ("Bob", 50), ("Cid", 90)];
    for (name, y) in rows {
        let more = deep(2, if y < 40 { r#","out":true"# } else { "" });
        items.push(("Text", name.into(), 0, y, more));
        items.push(("Button", "Approve".into(), 100, y, more));
    }
    let window = || Window::of(items.clone());
    for (line, there) in [
        ("find all button beside text \"Ann\"", "Button \"Approve\""),
        (
            "find all text beside button \"Approve\"",
            "Text \"Ann\" Text \"Bob\" Text \"Cid\"",
        ),
        ("find text beside text \"Bob\"", "Text \"8 approved\""),
        ("find button beside text \"Bob\"", "Button \"Approve\""),
        // Buttons for a row can be laid over it when the pointer comes.
        (
            "find button beside text \"8 approved\"",
            "Button \"Approve\"",
        ),
    ] {
        let o = run(window(), line);
        let names: Vec<_> = o
            .out
            .lines()
            .filter_map(|l| l.split_once(" beside "))
            .collect();
        let names: Vec<_> = names.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.join(" "), there, "{line}: {}", o.err);
    }
}

/// macOS tells the text in a cell or on a link as well, Windows only the cell or the link.
#[test]
fn text_alone_finds_the_same_on_all_systems() {
    // How deep, role, name, y. What is in something is as large as that.
    let windows = [
        (0, "Heading", "Fruits", 0),
        (0, "Link", "Help", 20),
        (0, "ListItem", "apple", 40),
        (0, "ListItem", "Ann Archive", 60),
        (1, "Text", "Ann", 60),
        (1, "Button", "Archive", 60),
        (0, "HeaderItem", "Name", 80),
        (0, "Cell", "tea.txt", 100),
        (0, "Cell", "Open", 120),
        (1, "Button", "Open", 120),
        (0, "Text", "Total", 140),
    ];
    let mac = [
        (0, "Heading", "Fruits", 0),
        (1, "StaticText", "Fruits", 0),
        (0, "Link", "Help", 20),
        (1, "StaticText", "Help", 20),
        (0, "ListItem", "apple", 40),
        (1, "StaticText", "apple", 40),
        (0, "ListItem", "Ann Archive", 60),
        (1, "StaticText", "Ann", 60),
        (1, "Button", "Archive", 60),
        (0, "HeaderItem", "Name", 80),
        (1, "StaticText", "Name", 80),
        (0, "Cell", "tea.txt", 100),
        (1, "StaticText", "tea.txt", 100),
        (0, "Cell", "Open", 120),
        (1, "Button", "Open", 120),
        (0, "Group", "Total", 140),
        (1, "StaticText", "Total", 140),
    ];
    let shown = "Heading \"Fruits\" ListItem \"apple\" Text \"Ann\" HeaderItem \"Name\" \
                 Cell \"tea.txt\" Text \"Total\"";
    for items in [&windows[..], &mac[..]] {
        let item = |(at, (deep, role, name, y)): (usize, &(i64, _, &str, i64))| {
            let more = format!(r#","depth":{deep},"id":"{at}""#).leak();
            (*role, name.to_string(), 0, *y, &*more)
        };
        let window = || Window::of(items.iter().enumerate().map(item).collect());
        let o = run(window(), "find all text");
        let names: Vec<_> = o
            .out
            .lines()
            .filter_map(|l| l.split_once("  at "))
            .collect();
        let names: Vec<_> = names.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.join(" "), shown, "{}", o.err);
        let o = run(
            window(),
            "read last text into $last\nprint $last\nfind cell \"tea*\"",
        );
        assert_eq!(o.out, "Total\nCell \"tea.txt\"  at 10 105\n", "{}", o.err);
        // By its name also what is on a link, which `text` alone leaves out.
        let o = run(window(), "find text \"Help\"");
        assert_eq!(o.status, 0, "{}", o.err);
    }
}

/// As Safari tells it: a button is larger than its cell, and the text on a link begins a point
/// higher than the link.
#[test]
fn find_lists_each_thing_once() {
    let window = || {
        Window::of(vec![
            ("ListItem", "pear".into(), 0, 0, r#","w":200,"id":"1""#),
            ("Link", "pear".into(), 0, 1, r#","depth":1,"id":"2""#),
            (
                "StaticText",
                "pear".into(),
                0,
                0,
                r#","depth":2,"w":21,"id":"3""#,
            ),
            ("Cell", "Open".into(), 0, 40, r#","id":"4""#),
            (
                "Button",
                "Open".into(),
                -3,
                38,
                r#","depth":1,"w":26,"h":14,"id":"5""#,
            ),
            (
                "Cell",
                "Size".into(),
                0,
                60,
                r#","sort":"ascending","id":"6""#,
            ),
            (
                "Button",
                "Size".into(),
                0,
                60,
                r#","depth":1,"w":10,"id":"7""#,
            ),
            (
                "CheckBox",
                "Sugar".into(),
                0,
                80,
                r#","w":10,"value":"0","id":"8""#,
            ),
            ("StaticText", " Sugar".into(), 30, 80, r#","id":"9""#),
        ])
    };
    let o = run(window(), "find");
    let shown = "Link \"pear\"  at 10 6\nButton \"Open\"  at 10 45\n\
                 Button \"Size\"  at 5 65\nCell \"Size\" ascending  at 10 65\n\
                 CheckBox \"Sugar\" off  at 5 85\n";
    assert_eq!(
        o.out
            .split_once("\"\n")
            .unwrap()
            .1
            .split_once('\n')
            .unwrap()
            .1,
        shown
    );
    for (line, place) in [
        ("click \"pear\"", "10 5"),
        ("click button \"Open\"", "10 45"),
        ("click \"Open\"", "10 45"),
        // The text of a checkbox is still there for who asks for it.
        ("click text \"Sugar\"", "40 85"),
    ] {
        let o = run(window(), line);
        assert_eq!(o.clicks(), [place], "{line}: {}", o.err);
    }
    // What a cell has in it is not beside it.
    let o = run(window(), "find beside button \"Open\"");
    assert_eq!(o.status, 1, "{}", o.out);
    let o = run(window(), "find text");
    assert_eq!(o.out, "", "{}", o.err);
    // So does a line that names what is called nearly so.
    let o = run(window(), "click button \"open\"");
    assert!(
        o.err.trim_end().ends_with("; similar: Button \"Open\""),
        "{}",
        o.err
    );
}

/// `#2` is the second that can be seen, so what is out of view has no number.
#[test]
fn only_what_can_be_seen_has_a_number() {
    let out = r#","out":true"#;
    let window = || {
        Window::of(vec![
            ("Button", "Cut".into(), 0, -40, out),
            item("Button", "Cut", 0, 0),
            item("Button", "Cut", 0, 40),
            ("Button", "Cut".into(), 0, 400, out),
        ])
    };
    let o = run(window(), "find all button");
    let hidden = "Button \"Cut\"  out of view\n";
    let seen = "Button \"Cut\" #1  at 10 5\nButton \"Cut\" #2  at 10 45\n";
    assert_eq!(o.out, format!("{hidden}{seen}{hidden}"));
    let o = run(window(), "click button \"Cut\" #2");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 45"]), "{}", o.err);
}

/// Its middle is where the second row is, and still it comes before the first.
#[test]
fn a_table_comes_before_its_rows() {
    let mut all = vec![("Table", "Teas".into(), 0, 0, r#","w":200,"h":70"#)];
    for (n, row) in [["Ada", "Oslo"], ["Bo", "Lima"], ["Cy", "Rome"]]
        .iter()
        .enumerate()
    {
        for (at, name) in row.iter().enumerate() {
            all.push(item("Cell", name, 5 + 60 * at as i64, 5 + 20 * n as i64));
        }
    }
    let o = run(Window::of(all), "find");
    let names: Vec<_> = o
        .out
        .lines()
        .skip(2)
        .map(|l| l.split('"').nth(1).unwrap())
        .collect();
    assert_eq!(names, ["Teas", "Ada", "Oslo", "Bo", "Lima", "Cy", "Rome"]);
}

/// Each of them has to be in its row.
#[test]
fn several_things_tell_which_row_it_is() {
    let row = |y, name, state| {
        [
            item("Text", name, 0, y),
            item("Text", state, 40, y),
            item("Button", "Open", 80, y),
        ]
    };
    let rows = [
        row(0, "Oslo", "new"),
        row(20, "Oslo", "done"),
        row(40, "Lima", "new"),
    ];
    let window = || Window::of(rows.concat());
    let line = "click button \"Open\" beside text \"Oslo\" beside text";
    let o = run(window(), &format!("{line} \"done\""));
    assert_eq!((o.status, o.clicks()), (0, vec!["90 25"]), "{}", o.err);
    let o = run(window(), &format!("{line} \"old\""));
    assert_eq!(o.status, 1);
    assert!(o.err.contains("no text \"old\""), "{}", o.err);
    let o = run(
        window(),
        "read last text beside button \"Open\" #1 into $x\nprint $x",
    );
    assert_eq!((o.status, o.out.as_str()), (0, "new\n"), "{}", o.err);
    let o = run(
        window(),
        "read first text beside text \"new\" into $x\nprint $x",
    );
    assert_eq!((o.status, o.out.as_str()), (0, "Oslo\n"), "{}", o.err);
    assert!(mistake("read all text into $x").contains("only one"));
}

#[test]
fn one_of_several_is_enough() {
    let failed = || {
        let mut window = Window::of(vec![item("Text", "Saving…", 0, 0)]);
        window.on_look = Some(|items, n| {
            if n == 3 {
                items[0].1 = "It could not be saved".into();
            }
        });
        window
    };
    let start = std::time::Instant::now();
    let script = "wait text \"Saved*\" or text \"*could not*\" 9s\n\
                  if text \"Saved*\" or not text \"*could*\"\n\
                  print \"wrong\"\n\
                  else\n\
                  print \"again\"\n\
                  end\n\
                  let $n = \"b\"\n\
                  assert $n is \"a\" or $n is \"b\"\n\
                  repeat 3 until text \"Nothing\" or $n is \"c\"\n\
                  let $n = \"c\"\n\
                  print \"once\"\n\
                  end";
    let o = run(failed(), script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.out, "again\nonce\n");
    assert!(start.elapsed().as_secs() < 8);
    // Each has its reason.
    let o = run(failed(), "assert text \"Tea\" or not text \"Saving…\"");
    assert_eq!(o.status, 1);
    for part in [
        "text \"Tea\" or not text \"Saving…\" is not true: no text \"Tea\"",
        "; and there is Text \"Saving…\"",
    ] {
        assert!(o.err.contains(part), "{}", o.err);
    }
    let o = run(
        failed(),
        "let $n = \"b\"\nassert $n is \"a\" or $n is \"c\"",
    );
    assert!(o.err.contains("$n is \"b\""), "{}", o.err);
    assert!(mistake("wait \"A\" and \"B\" 5s").contains("a line for each"));
    assert!(mistake("wait \"A\" or $n is \"b\" 5s").contains("does not change"));
}

/// A list of any length, with several that are called so.
#[test]
fn scrolls_to_one_of_several() {
    let row = |y, id: &str| {
        let out = if y < 60 { "" } else { r#","out":true"# };
        let more = format!(r#","id":"{id}"{out},"view":[0,0,20,60]"#);
        ("Button", "Remove".into(), 0, y, &*more.leak())
    };
    let window = || {
        let rows = (0..5).map(|n| row(20 + 100 * n, ["a", "b", "c", "d", "e"][n as usize]));
        let mut window = Window::of(rows.collect());
        window.on_reveal = Some(|items, id| {
            let y = items
                .iter()
                .find(|i| i.4.contains(&format!(r#""id":"{id}""#)));
            let up = y.expect("it is there").3 - 20;
            into_view(items, up);
            Ok(())
        });
        window.on_click = Some(|items, _, y| items.retain(|i| i.3 != y));
        window
    };
    let o = run(window(), "scroll to button \"Remove\"");
    assert_eq!((o.status, o.done.len()), (1, 0));
    assert!(o.err.contains("5 elements match"), "{}", o.err);
    let o = run(window(), "scroll to last button \"Remove\"");
    assert_eq!((o.status, &o.done[0][..]), (0, "reveal e"), "{}", o.err);
    // One can be seen, and then only others.
    let o = run(window(), "click \"Remove\"\nclick \"Remove\"");
    assert_eq!((o.status, o.clicks()), (1, vec!["10 25"]), "{}", o.err);
    let hint = "take `first`, `last` or `all`";
    assert!(o.err.contains(hint), "{}", o.err);
    let o = run(window(), "click all \"Remove\"\nassert not \"Remove\"");
    assert_eq!((o.status, o.clicks().len()), (0, 5), "{}", o.err);
    for scroll in ["scroll to first \"Remove\"\n", ""] {
        let script = format!("repeat 9 until not \"Remove\"\n{scroll}click first \"Remove\"\nend");
        let o = run(window(), &script);
        assert_eq!((o.status, o.clicks().len()), (0, 5), "{}", o.err);
    }
    assert!(mistake("scroll to all \"Remove\"").contains("only one"));
}

/// What a line sets off comes a moment later, and the next line does not say that it is not there.
#[test]
fn what_was_set_off_gets_a_moment() {
    // Looks at everything and at what can be seen take turns.
    let window = || {
        let mut window = Window::of(vec![item("Button", "Save", 0, 0)]);
        window.on_look = Some(|items, n| {
            if n == 4 {
                items.push(item("Dialog", "Sure?", 0, 40));
            }
        });
        window
    };
    for next in [
        "click \"Sure?\"",
        "click \"Sure?\" if exists",
        "assert \"Sure?\"",
        "if \"Sure?\"\n  click \"Sure?\"\nend",
        "if not \"Sure?\"\nelse\n  click \"Sure?\"\nend",
        "wait not \"Sure?\" 1s if possible\nclick \"Sure?\"",
    ] {
        let o = run(window(), &format!("click \"Save\"\n{next}"));
        let wanted = if next.starts_with("assert") { 1 } else { 2 };
        assert_eq!(
            (o.status, o.clicks().len()),
            (0, wanted),
            "{next}: {}",
            o.err
        );
    }
    // Nothing was done before, so there is nothing to wait for.
    let o = run(window(), "assert \"Sure?\"");
    assert_eq!(o.status, 1);
}

/// Otherwise its lines would be performed once more, such as a second order.
#[test]
fn a_loop_gives_its_last_line_time() {
    thread_local! {
        static CLICKED: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    // Every page needs 250 ms to come, and until then the button of the last one is still there.
    let mut window = Window::of(vec![item("Button", "Next", 0, 0), item("Text", "1", 0, 20)]);
    window.on_click = Some(|_, _, _| CLICKED.set(Some(Instant::now())));
    window.on_look = Some(|items, _| {
        let since = CLICKED.get().map_or(0, |at| at.elapsed().as_millis());
        if since > 250 {
            CLICKED.set(None);
            let page: usize = items[1].1.parse().expect("a number");
            items[1].1 = (page + 1).to_string();
        }
    });
    let script = "repeat 9 until text \"3\"\n  click \"Next\"\nend\nfind text";
    let o = run(window, script);
    assert_eq!((o.status, o.clicks().len()), (0, 2), "{}", o.err);
    assert!(o.out.contains("\"3\""), "{}", o.out);
}

/// On a Mac one pixel of the wheel moves a menu by a whole entry.
#[test]
fn learns_how_far_the_wheel_goes() {
    let rows = |shift: i64| {
        (0..100).map(move |n| {
            let y = 20 * n - shift;
            let out = if (0..60).contains(&(y + 5)) {
                ""
            } else {
                r#","out":true"#
            };
            let more = format!(r#","id":"{n}"{out},"view":[0,0,20,60]"#);
            ("Row", format!("r{n}"), 0, y, &*more.leak())
        })
    };
    let window = || {
        let mut window = Window::of(rows(0).collect());
        window.on_scroll = Some(|items, far| {
            let shift = (20 * far - items[0].3).clamp(0, 1900);
            for (n, item) in items.iter_mut().enumerate() {
                item.3 = 20 * n as i64 - shift;
                let out = if (0..60).contains(&(item.3 + 5)) {
                    ""
                } else {
                    r#","out":true"#
                };
                item.4 = format!(r#","id":"{n}"{out},"view":[0,0,20,60]"#).leak();
            }
        });
        window
    };
    // The first turn goes beyond the second of them, and then it comes back.
    for row in ["r70", "r30"] {
        let script = format!("scroll to row \"{row}\"\nclick \"{row}\"");
        let o = run(window(), &script);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{row}");
        let turns = o.done.iter().filter(|line| line.starts_with("scroll"));
        assert!(turns.count() < 20, "{row}: {:?}", o.done);
    }
}

/// Chrome does what a shortcut says a moment later.
#[test]
fn writes_once_more_if_a_character_was_lost() {
    let window = |hasty| {
        let mut window = form();
        (window.takes, window.hasty) = (true, hasty);
        window
    };
    let line = "fill first \"City\" with \"tea\"";
    let o = run(window(1), line);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    let select = SELECT_ALL[0][0];
    let twice = ["m 10 5", "click", select, "k \"tea\"", select, "k \"tea\""];
    assert_eq!(o.done, twice);
    let o = run(window(2), line);
    assert_eq!((o.status, o.done.len()), (1, 6));
    assert!(o.err.contains("holds \"ea\""), "{}", o.err);
}

/// The first Esc went to something else.
#[test]
fn asks_a_list_twice_to_go_away() {
    let mut window = country();
    window.refuse = Some(|line, before| {
        (line == "k esc" && before == 0).then_some("failed: something else took it")
    });
    let script = "choose \"Peru\" in \"Country\" if exists\nfind menuitem if exists";
    let o = run(window, script);
    assert_eq!((o.status, o.out.as_str()), (0, ""), "{}", o.err);
}

/// It came late, and then it never stands still.
#[test]
fn clicks_what_does_not_stand_still() {
    let mut window = Window::of(vec![item("Text", "Tea", 0, 0)]);
    window.on_look = Some(|items, n| {
        items.truncate(1);
        if n > 3 {
            items.push(item("Text", &format!("{n} %"), 0, 20));
        }
    });
    let start = Instant::now();
    let o = run(window, "click text \"* %\" 9s");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 25"]), "{}", o.err);
    assert!(start.elapsed().as_secs() < 8, "{:?}", start.elapsed());
}

#[test]
fn a_menu_gets_time_to_go_away() {
    thread_local! { static SINCE: Cell<Option<Instant>> = const { Cell::new(None) } }
    let window = |own: bool, stays: bool| {
        let mut window = Window::of(vec![item("Button", "Send", 0, 0)]);
        window.items[0].4 = match own {
            true => r#","covered":true,"by":"an open menu","own":true"#,
            false => r#","covered":true,"by":"Mail""#,
        };
        if !stays {
            window.on_look = Some(|items, n| {
                if n == 1 {
                    SINCE.set(Some(Instant::now()));
                }
                if SINCE.get().is_some_and(|at| at.elapsed().as_millis() > 200) {
                    items[0].4 = "";
                }
            });
        }
        window
    };
    let o = run(window(true, false), "click \"Send\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    for (own, stays) in [(true, true), (false, false)] {
        let o = run(window(own, stays), "click \"Send\"");
        assert_eq!((o.status, o.done.len()), (1, 0), "{own} {stays}");
        assert!(o.err.contains("covered by"), "{}", o.err);
    }
}

/// Of what somebody wrote there before. It lies on the next field.
#[test]
fn puts_away_the_list_that_a_field_opens() {
    let window = |own: bool| {
        let mut window = form();
        window.takes = true;
        window.on_key = Some(|items, line| match line {
            "k \"tea\"" => {
                items[1].4 = r#","value":"old","covered":true,"own":true"#;
                items.push(item("ListItem", "tea", 0, 20));
            }
            "k esc" => {
                items[1].4 = r#","value":"old""#;
                items.truncate(3);
            }
            _ => {}
        });
        if !own {
            window.on_look = Some(|items, _| {
                if items[1].4.contains("own") {
                    items[1].4 = r#","value":"old","covered":true,"by":"Mail""#;
                }
            });
        }
        window
    };
    let script = "fill first \"City\" with \"tea\"\nfill \"Search \\*\" with \"water\"";
    let o = run(window(true), script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.done.iter().filter(|line| *line == "k esc").count(), 1);
    // Another program lies there, and Esc would close who knows what.
    let o = run(window(false), script);
    assert_eq!(o.status, 1);
    assert!(o.err.contains("covered by \"Mail\""), "{}", o.err);
    assert!(!o.done.iter().any(|line| line == "k esc"));
}

/// Browsers show it for a click as well, before anything is written.
#[test]
fn puts_away_the_list_that_a_click_opens() {
    let window = || {
        let mut window = Window::of(vec![
            ("TextField", "Town".into(), 0, 0, r#","value":"""#),
            item("Button", "Look", 0, 20),
        ]);
        window.takes = true;
        window.on_click = Some(|items, _, y| {
            if y == 0 && items.len() == 2 {
                items[0].4 = r#","value":"","focused":true"#;
                items[1].4 = r#","covered":true,"own":true"#;
                items.push(item("ListItem", "Oslo", 10, 20));
            }
        });
        window.on_key = Some(|items, line| {
            if line == "k esc" {
                items.truncate(2);
                items[1].4 = "";
            }
        });
        window
    };
    let click = "click inputbox \"Town\"\n";
    for between in [
        "",
        "k \"O\"\n",
        "w 1ms\n",
        "type \"O\" into inputbox \"Town\"\n",
    ] {
        let o = run(window(), &format!("{click}{between}click button \"Look\""));
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{between}");
        assert_eq!(o.done.iter().filter(|line| *line == "k esc").count(), 1);
        assert_eq!(o.clicks().pop(), Some("10 25"), "{between}");
    }
    // That opens something else, or somebody knows what to do with the list.
    for lines in ["click inputbox \"Town\" r\n", &format!("{click}k down\n")] {
        let o = run(window(), &format!("{lines}click button \"Look\""));
        assert_eq!(o.status, 1, "{lines}");
        assert!(o.err.contains("is covered by"), "{}", o.err);
        assert!(!o.done.contains(&"k esc".into()), "{lines}");
    }
}

/// Each line can be a call of `clx-do` of its own, and then nobody knows what the last one did.
#[test]
fn puts_away_the_list_that_is_open_at_first() {
    const PAGE: Item = (
        "WebArea",
        String::new(),
        0,
        0,
        r#","w":300,"h":200,"depth":1"#,
    );
    const FIELD: &str = r#","value":"tea","focused":true,"depth":2"#;
    const COVERED: &str = r#","covered":true,"own":true,"depth":2"#;
    let open = |field: &'static str, entry: Item| {
        let mut window = Window::of(vec![
            PAGE,
            ("TextField", "Town".into(), 10, 10, field),
            ("Button", "Look".into(), 10, 30, COVERED),
            entry,
            // Every window on Windows has that.
            ("MenuItem", "System".into(), 400, 0, r#","depth":1"#),
        ]);
        window.on_key = Some(|items, line| {
            if line == "k esc" && items[3].1 != "Stays" {
                items.remove(3);
                items[1].4 = r#","value":"tea","focused":true,"depth":2"#;
                items[2].4 = r#","depth":2"#;
            }
        });
        window
    };
    let entry = |role, name: &str, y, more| (role, name.to_string(), 14, y, more);
    let out = r#","depth":1"#;
    let script = "click button \"Look\"";
    // Such a menu on a Mac covers everything, also what it does not lie on.
    let all = r#","value":"tea","focused":true,"covered":true,"own":true,"depth":2"#;
    for (role, field, y) in [("ListItem", FIELD, 24), ("MenuItem", all, 45)] {
        let o = run(open(field, entry(role, "Teahouse", y, out)), script);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{role}");
        assert_eq!(o.done, ["k esc", "m 20 35", "click"], "{role}");
    }
    let no_focus = r#","value":"tea","depth":2"#;
    for (why, field, entry, times) in [
        ("the field", no_focus, entry("ListItem", "Tea", 24, out), 0),
        (
            "of the page",
            FIELD,
            entry("ListItem", "Tea", 24, r#","depth":2"#),
            0,
        ),
        ("elsewhere", FIELD, entry("ListItem", "Tea", 60, out), 0),
        (
            "after a right click",
            FIELD,
            entry("MenuItem", "Cut", 15, out),
            0,
        ),
        ("stays", FIELD, entry("ListItem", "Stays", 24, out), 1),
    ] {
        let o = run(open(field, entry), script);
        assert_eq!(o.status, 1, "{why}");
        assert!(o.err.contains("is covered by"), "{why}: {}", o.err);
        assert_eq!(o.done, vec!["k esc"; times], "{why}");
    }
}

/// Systems and browsers have other names for the same thing.
#[test]
fn a_role_stands_for_its_relatives() {
    let window = || {
        Window::of(vec![
            item("Row", "tea.txt", 0, 0),
            item("CheckBox", "Bold", 0, 20),
            item("TabItem", "General", 0, 40),
            item("StaticText", "Name", 0, 60),
            item("ListItem", "Name", 0, 80),
            item("Button", "Send", 0, 100),
        ])
    };
    for (line, status) in [
        ("click text \"tea.txt\"", 0),
        ("click listitem \"tea.*\"", 0),
        ("click button \"Bold\"", 0),
        ("click radiobutton \"General\"", 0),
        ("click tab \"General\"", 0),
        // Exactly this comes first.
        ("click text \"Name\"", 0),
        ("click listitem \"Name\"", 0),
        // There are two that could be it.
        ("click row \"Name\"", 1),
        ("click checkbox \"Send\"", 1),
        ("click menuitem \"tea.txt\"", 1),
        ("click switch \"Bold\"", 0),
        ("assert not text \"tea.txt\"", 1),
        // Only for something with a name.
        ("click heading", 1),
        ("assert not cell", 0),
    ] {
        let o = run(window(), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
    }
}

#[test]
fn a_thing_and_its_text_are_listed_once() {
    let inner = |role, name: &str, y, more| (role, name.to_string(), 0, y, more);
    let o = run(
        Window::of(vec![
            item("Row", "tea.txt", 0, 0),
            inner("StaticText", "tea.txt", 0, r#","depth":1"#),
            item("Button", "Send", 0, 20),
            inner("StaticText", "Send", 20, r#","depth":1,"enabled":false"#),
            item("StaticText", "Send", 0, 40),
        ]),
        "find",
    );
    let listed: Vec<_> = o.out.lines().skip(2).collect();
    let rows = [
        "Row \"tea.txt\"  at 10 5",
        "Button \"Send\"  at 10 25",
        // It says more than the button.
        "Text \"Send\" #1 disabled  at 10 25",
        "Text \"Send\" #2  at 10 45",
    ];
    assert_eq!(listed, rows);
}

#[test]
fn drags_one_thing_to_another() {
    let window = || {
        let covered = ("Group", "Shelf".into(), 0, 80, r#","covered":true"#);
        Window::of(vec![
            item("Text", "a", 0, 0),
            item("Group", "Box", 0, 40),
            covered,
        ])
    };
    let o = run(window(), "drag text \"a\" to group \"Box\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.done, ["m 10 5", "drag to 10 5 -> to 10 45"]);
    for line in ["drag \"a\" to \"Shelf\"", "drag \"b\" to \"Box\""] {
        let o = run(window(), line);
        assert_eq!((o.status, o.done.len()), (1, 0), "{line}: {}", o.err);
    }
    // Between points, as before.
    let o = run(window(), "drag 10 20 -> 300 20");
    assert_eq!(o.done, ["drag 10 20 -> 300 20"]);
    assert!(mistake("drag \"a\"").contains("write `drag"));
}

#[test]
fn programs_and_windows_come_to_the_front() {
    let script = "let $n = \"No\"\nopen app $n \"tes\"\nopen app \"Mail\" timeout 2s\n\
                  switch to window \"Tea*\"\nswitch to app \"Notes\" 1s\ntell \"hi \" $n";
    let o = run(table(), script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    let lines = [
        "open app \"Notes\" 15000ms",
        "open app \"Mail\" 2000ms",
        "switch to window \"Tea*\"",
        "switch to app \"Notes\"",
        "tell \"hi No\"",
    ];
    assert_eq!(o.done, lines);
    assert!(mistake("open \"Notes\"").contains("open app"));
    assert!(mistake("switch to \"Notes\"").contains("switch to"));
}

#[test]
fn a_window_that_comes_later() {
    let mut window = table();
    window.refuse = Some(|line, times| {
        let late = line.starts_with("switch") && times < 3;
        late.then_some("not_found: no window \"Tea\"; there are \"Notes\"")
    });
    let o = run(window, "switch to window \"Tea\" timeout 3s");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    let mut window = table();
    window.refuse = Some(|line, _| line.starts_with("switch").then_some("not_found: no window"));
    let script = "switch to window \"Tea\" timeout 200ms if exists\nprint $LAST_ERROR\n\
                  switch to window \"Tea\" timeout 200ms";
    let o = run(window, script);
    assert_eq!((o.status, o.out.as_str()), (3, "not_found\n"));
    assert!(o.err.contains("waited 200ms in vain"), "{}", o.err);
}

#[test]
fn an_element_within_another() {
    let within = r#","depth":1"#;
    let window = || {
        Window::of(vec![
            item("Group", "Home", 0, 0),
            ("Button", "Edit".into(), 0, 20, within),
            item("Group", "Work", 0, 40),
            ("Button", "Edit".into(), 0, 60, within),
        ])
    };
    let o = run(window(), "click button \"Edit\" in group \"Work\"");
    assert_eq!(
        (o.status, &o.done[..]),
        (0, &["m 10 65".to_string(), "click".into()][..])
    );
    for (line, status) in [
        ("click button \"Edit\"", 1),
        ("click button \"Edit\" in \"Play\" if exists", 0),
        // Of both groups.
        ("click button \"Edit\" in group", 1),
        ("click first button \"Edit\" in group", 0),
        ("click button \"Edit\" in group #2", 0),
        ("click button \"Edit\" in group #3 if exists", 0),
        ("assert not button \"Send\" in group \"Work\"", 0),
        ("assert button in group \"Home\"", 0),
    ] {
        let o = run(window(), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
    }
}

/// Several can be called so. What counts is which of them has the one that is meant.
#[test]
fn one_of_several_has_it() {
    let within = r#","depth":1"#;
    let window = |buttons: &[i64]| {
        let mut items = vec![
            item("List", "Kinds", 0, 0),
            ("ListItem", "tea".into(), 0, 10, within),
            item("Table", "Basket", 0, 40),
            ("Cell", "tea".into(), 0, 50, within),
            ("Cell", "milk".into(), 0, 70, within),
        ];
        items.extend(
            buttons
                .iter()
                .map(|y| ("Button", "Remove".into(), 40, *y, within)),
        );
        Window::of(items)
    };
    let line = "click button \"Remove\" beside text \"tea\"";
    let o = run(window(&[50, 70]), line);
    assert_eq!(
        (o.status, &o.done[..1]),
        (0, &["m 50 55".to_string()][..]),
        "{}",
        o.err
    );
    let o = run(window(&[10, 50, 70]), line);
    assert_eq!((o.status, o.done.len()), (1, 0));
    assert!(
        o.err.contains("2 elements match button \"Remove\""),
        "{}",
        o.err
    );
    for (line, status) in [
        ("click button \"Remove\" beside text \"tea\" #2", 0),
        ("click button \"Remove\" beside text \"tea\" #1", 1),
        (
            "click button \"Remove\" beside text \"coffee\" if exists",
            0,
        ),
        ("click all button \"Remove\" in table", 0),
        ("assert text \"tea\" in table \"Basket\"", 0),
        ("assert not text \"milk\" in list", 0),
    ] {
        let o = run(window(&[50, 70]), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
    }
}

/// Firefox on a Mac does not tell what a list is called, and many other programs neither.
#[test]
fn a_field_is_called_like_the_text_beside_it() {
    let nameless = |role, x, y| (role, String::new(), x, y, r#","label":"""#);
    let window = || {
        Window::of(vec![
            item("Text", "Country", 0, 0),
            ("PopUpButton", "Japan".into(), 30, 0, VALUE("Japan")),
            item("Text", "City", 60, 0),
            nameless("TextField", 90, 0),
            item("Text", "Comment", 0, 20),
            nameless("TextArea", 0, 32),
            item("CheckBox", "", 30, 60),
            item("Text", "News", 60, 60),
            item("CheckBox", "", 90, 60),
            item("Text", "Sugar", 120, 60),
        ])
    };
    for (what, at) in [
        ("popupbutton \"Country\"", "m 40 5"),
        ("combobox \"Country\"", "m 40 5"),
        ("button \"Country\"", "m 40 5"),
        ("inputbox \"Ci*\"", "m 100 5"),
        ("inputbox \"Comment\"", "m 10 37"),
        ("text \"Country\"", "m 10 5"),
        ("\"Country\"", "m 10 5"),
    ] {
        let o = run(window(), &format!("click {what}"));
        assert_eq!((o.status, &o.done[0][..]), (0, at), "{what}: {}", o.err);
    }
    // Something is between them, or it is another kind of thing. The text of a checkbox is
    // behind it, so it cannot be told which one is meant.
    for what in [
        "inputbox \"Country\"",
        "popupbutton \"City\"",
        "checkbox \"News\"",
    ] {
        let o = run(window(), &format!("assert not {what}"));
        assert_eq!(o.status, 0, "{what}: {}", o.err);
    }
    // Who has the name is meant, and not who could have it.
    let mut both = window();
    both.items.push(item("PopUpButton", "Country", 200, 0));
    let o = run(both, "click popupbutton \"Country\"");
    assert_eq!((o.status, &o.done[0][..]), (0, "m 210 5"), "{}", o.err);
}

#[test]
fn what_is_selected() {
    let window = || {
        Window::of(vec![
            ("Row", "a".into(), 0, 0, r#","selected":true"#),
            ("Row", "b".into(), 0, 40, r#","selected":false"#),
            item("Row", "c", 0, 80),
        ])
    };
    for (line, status) in [
        ("assert row \"a\" selected", 0),
        ("assert not row \"b\" selected", 0),
        ("assert row \"b\" selected", 1),
        // Nobody knows.
        ("assert row \"c\" selected", 1),
        ("assert not row \"c\" selected", 1),
    ] {
        let o = run(window(), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
    }
    let o = run(window(), "find row \"a\"");
    assert_eq!(o.out, "Row \"a\" selected  at 10 5\n");
}

#[test]
fn a_program_can_have_several_names() {
    let window = || {
        let mut window = table();
        window.more = r#","states":true,"also":["Demo Browser","demo"]"#;
        window
    };
    for (line, status) in [
        ("assert app \"Demo\"", 0),
        ("assert app \"Demo Browser\"", 0),
        ("assert not app \"demo\"", 1),
        ("assert app \"Browser\"", 1),
    ] {
        let o = run(window(), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
    }
}

/// Chrome says only after two seconds whether something is on.
#[test]
fn a_browser_gets_time_to_tell_what_is_on() {
    let window = || {
        let items = vec![
            item("RadioButton", "News", 0, 0),
            item("Button", "Save", 0, 40),
        ];
        let mut window = Window::of(items);
        window.wakes = 3;
        window.on_look = Some(|items, look| {
            if look > 3 {
                items[0].4 = VALUE("1");
            }
        });
        window
    };
    for (lines, out) in [
        ("find radiobutton", "RadioButton \"News\" on  at 10 5\n"),
        ("read radiobutton \"News\" into $a\nprint $a", "on\n"),
        ("assert radiobutton \"News\" on", ""),
        ("turn on radiobutton \"News\"", ""),
        ("if radiobutton \"News\" off\nprint \"off\"\nend", ""),
        // Nobody has to wait for that.
        ("click button \"Save\"\nassert radiobutton \"News\"", ""),
    ] {
        let o = run(window(), lines);
        assert_eq!((o.status, &o.out[..]), (0, out), "{lines}: {}", o.err);
    }
    let o = run(window(), "click button \"Save\"");
    assert_eq!(o.done, ["m 10 45", "click"]);
}

#[test]
fn a_menu_tells_only_what_has_a_mark() {
    let window = || {
        let marked = ("MenuItem", "Ruler".into(), 0, 0, VALUE("1"));
        Window::of(vec![marked, item("MenuItem", "Wrap", 0, 40)])
    };
    for (line, status) in [
        ("assert menuitem \"Ruler\" on", 0),
        ("assert menuitem \"Wrap\" off", 0),
        ("assert not menuitem \"Wrap\" on", 0),
        ("assert menuitem \"Wrap\" on", 1),
    ] {
        let o = run(window(), line);
        assert_eq!(o.status, status, "{line}: {}", o.err);
    }
}

fn covered() -> Window {
    let mut window = table();
    let by = r#","covered":true,"by":"Other""#;
    window.items.push(("Button", "Save".into(), 0, 40, by));
    window
}

#[test]
fn an_ending_says_what_may_go_wrong() {
    for (line, status, error) in [
        ("click \"Save\"", 1, ""),
        ("click \"Save\" if exists", 1, ""),
        ("click \"Save\" if possible", 0, "covered"),
        ("click \"Gone\" if exists", 0, "not_found"),
        ("click \"Gone\" if possible", 0, "not_found"),
        // Why it was so in the end, and not that the time ran out.
        ("click \"Gone\" timeout 100ms if exists", 0, "not_found"),
        ("click \"Gone\" if exists timeout 100ms", 0, "not_found"),
        ("click \"Gone\" 100ms if possible", 0, "not_found"),
        ("click \"Save\" timeout 100ms if possible", 0, "covered"),
        ("click \"Save\" timeout 100ms if exists", 3, ""),
        ("click \"Memory\" if exists", 0, ""),
        ("find \"Gone\" if exists", 0, "not_found"),
        ("find \"Gone\" timeout 100ms", 3, ""),
        ("wait \"Gone\" timeout 100ms if exists", 0, "not_found"),
        ("wait not \"Save\" timeout 100ms if possible", 0, "not_true"),
        ("assert \"Gone\" enabled if exists", 0, "not_found"),
        ("assert \"Save\" disabled if exists", 1, ""),
        ("assert \"Save\" disabled timeout 100ms", 3, ""),
        ("turn on \"Memory\" if possible", 0, "not_supported"),
        ("drag \"Memory\" to \"Gone\" if exists", 0, "not_found"),
        ("fill \"Gone\" with \"tea\" if exists", 0, "not_found"),
        ("capture \"Gone\" to \"no.png\" if exists", 0, "not_found"),
    ] {
        let o = run(covered(), &format!("{line}\nprint \"<\" $LAST_ERROR \">\""));
        let out = o.out.lines().last().unwrap_or_default().to_owned();
        let expected = if status == 0 {
            format!("<{error}>")
        } else {
            String::new()
        };
        assert_eq!((o.status, out), (status, expected), "{line}: {}", o.err);
        assert_eq!(o.err.is_empty(), status == 0, "{line}: {}", o.err);
    }
}

#[test]
fn the_last_error_stays_until_the_next_line_that_may_fail() {
    let script = r#"
        print "<" $LAST_ERROR ">"
        click "Save" if possible
        k esc
        if $LAST_ERROR is "covered"
          print "in the way: " $LAST_ERROR
        end
        read "Gone" into $x if exists
        print $LAST_ERROR " <" $x ">"
        click "Memory" if possible
        if $LAST_ERROR is ""
          print "fine"
        end
    "#;
    for stream in [false, true] {
        let o = play(covered(), script, stream);
        assert_eq!((o.status, o.err.as_str()), (0, ""));
        assert_eq!(o.out, "<>\nin the way: covered\nnot_found <>\nfine\n");
        let done = o.done.iter().map(|line| line.trim());
        let done: Vec<_> = done.filter(|line| !line.is_empty()).collect();
        assert_eq!(done, ["k esc", "m 110 5", "click"]);
    }
    // Also a line that has no ending says how it went.
    let script = "click \"Gone\" if exists\nclick \"Memory\"\nprint \"<\" $LAST_ERROR \">\"";
    assert_eq!(run(table(), script).out, "<>\n");
}

#[test]
fn some_failures_are_never_forgiven() {
    for reason in [
        "interrupted: somebody used the mouse",
        "skipped: stopped before this",
    ] {
        let mut window = table();
        window.refuse = Some(match reason.starts_with("in") {
            true => |line, _| (line == "click").then_some("interrupted: somebody used the mouse"),
            false => |line, _| (line == "click").then_some("skipped: stopped before this"),
        });
        let o = run(window, "click \"Memory\" if possible\nk a");
        assert_eq!((o.status, o.done.len()), (1, 1), "{reason}: {}", o.err);
    }
    // A mistake in the script.
    let script = "let $x = \"\"\nclick $x if possible\nk a";
    let o = run(table(), script);
    assert_eq!((o.status, o.done.len()), (64, 0), "{}", o.err);
    // Some were clicked, so it is not true that nothing was there.
    let mut window = close_buttons();
    window.on_click = Some(|items, _, _| items.truncate(1));
    let line = "click all button \"Close\"";
    assert_eq!(run(window, &format!("{line} if exists")).status, 1);
}

#[test]
fn an_if_can_wait() {
    let late = || {
        let mut window = table();
        window.on_look = Some(|items, n| {
            if n == 3 {
                items.push(item("Button", "Update", 0, 40));
            }
        });
        window
    };
    let script =
        |time: &str| format!("if button \"Update\"{time}\nprint \"yes\"\nelse\nprint \"no\"\nend");
    for (time, out) in [("", "no\n"), (" timeout 3s", "yes\n"), (" 3s", "yes\n")] {
        let o = run(late(), &script(time));
        assert_eq!((o.status, o.out.as_str()), (0, out), "{time}: {}", o.err);
    }
    let start = std::time::Instant::now();
    let o = run(table(), &script(" timeout 300ms"));
    assert_eq!((o.status, o.out.as_str()), (0, "no\n"), "{}", o.err);
    assert!(start.elapsed().as_millis() >= 300);
    let o = run(
        late(),
        "find button \"Update\" timeout 3s\nassert \"Update\" enabled 1s",
    );
    assert_eq!(o.out, "Button \"Update\"  at 10 45\n", "{}", o.err);
}

#[test]
fn the_time_is_for_the_whole_line() {
    let mut window = form();
    window.items.push(item("Group", "Box", 0, 90));
    let start = std::time::Instant::now();
    let o = run(window, "drag \"Gone\" to \"Box\" timeout 400ms");
    assert_eq!(o.status, 3, "{}", o.err);
    assert!(start.elapsed().as_millis() < 800);
}
