//! `choose`: which list is meant, what is an entry of it, and what may be clicked for it.

use super::scripts::{form, item, run, Item, Window};
use std::cell::Cell;

const DEEPER: &str = r#","depth":1"#;

fn value(text: &str) -> &'static str {
    format!(r#","value":"{text}""#).leak()
}

/// An item with an id, for those that change.
fn known(role: &'static str, name: &str, x: i64, y: i64, id: &str, more: &str) -> Item {
    let more = format!(r#","id":"{id}"{more}"#).leak();
    (role, name.into(), x, y, more)
}

fn is_menu(item: &Item) -> bool {
    item.0 == "MenuItem"
}

/// Opens below a click at the left end of the window, and closes with one that takes an entry.
fn menu(items: &mut Vec<Item>, x: i64, y: i64, names: &[&str]) {
    match items.iter().any(is_menu) {
        false if (x, y) == (0, 0) => {
            for (n, name) in (1..).zip(names) {
                items.push(item("MenuItem", name, 0, 20 * n));
            }
        }
        _ => items.retain(|i| !is_menu(i)),
    }
}

/// Two boxes with the same name. A program on Windows tells their entries also while they are
/// closed, as out of view.
fn basket() -> Window {
    let entry = |name, id, y| known("ListItem", name, 40, y, id, r#","depth":1,"out":true"#);
    let mut window = Window::of(vec![
        item("Text", "Tea", 0, 0),
        known("PopUpButton", "Qty", 40, 0, "tea", r#","value":"1""#),
        entry("1", "tea1", 900),
        item("Text", "Milk", 0, 40),
        known("PopUpButton", "Qty", 40, 40, "milk", r#","value":"1""#),
        entry("1", "milk1", 900),
        entry("2", "milk2", 920),
    ]);
    window.on_pick = Some(|items, id| {
        let (list, chosen) = id.split_at(id.len() - 1);
        let list = items
            .iter_mut()
            .find(|i| i.4.contains(&format!("\"{list}\"")));
        let more = format!(
            r#","id":"{}","value":"{chosen}""#,
            id.trim_end_matches(chosen)
        );
        list.unwrap().4 = more.leak();
    });
    window
}

#[test]
fn the_entry_is_of_the_very_list_that_is_meant() {
    let o = run(
        basket(),
        "choose \"2\" in popupbutton \"Qty\" beside text \"Milk\"",
    );
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.done, ["pick milk2"]);
    // The other one has it, and that does not count.
    let line = "choose \"2\" in popupbutton \"Qty\" beside text \"Tea\" if exists";
    let o = run(basket(), &format!("{line}\nprint $LAST_ERROR"));
    assert_eq!((o.status, o.out.as_str()), (0, "not_found\n"), "{}", o.err);
    assert!(
        !o.done.iter().any(|line| line.starts_with("pick")),
        "{:?}",
        o.done
    );
}

/// The same names in two groups.
fn tasks() -> Window {
    let deep = |role, name: &str, y, depth, more: &str| {
        let more = format!(r#","depth":{depth}{more}"#).leak();
        (role, name.to_string(), 0, y, &*more)
    };
    Window::of(vec![
        item("Group", "Today", 0, 0),
        deep("List", "Tasks", 0, 1, ""),
        deep("ListItem", "Call", 20, 2, ""),
        item("Group", "Archive", 0, 40),
        deep("List", "Tasks", 40, 1, ""),
        deep("ListItem", "Pay", 60, 2, ""),
    ])
}

#[test]
fn lists_with_the_same_name() {
    let o = run(
        tasks(),
        "choose \"Pay\" in list \"Tasks\" in group \"Archive\"",
    );
    assert_eq!((o.status, o.clicks()), (0, vec!["10 65"]), "{}", o.err);
    let o = run(tasks(), "choose \"Pay\" in list \"Tasks\" #2");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 65"]), "{}", o.err);
    for list in ["list \"Tasks\" in group \"Today\"", "list \"Tasks\" #1"] {
        let o = run(tasks(), &format!("choose \"Pay\" in {list}"));
        assert_eq!((o.status, o.done.len()), (1, 0), "{list}");
        assert!(o.err.contains("it has \"Call\""), "{}", o.err);
    }
    // `#1` is the first that can be seen.
    let mut window = tasks();
    for (role, _, _, _, more) in &mut window.items[..3] {
        if *role != "Group" {
            *more = format!(r#"{more},"out":true"#).leak();
        }
    }
    let o = run(window, "choose \"Pay\" in list \"Tasks\" #1");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 65"]), "{}", o.err);
}

/// What the list does not have is not looked for in the rest of the page.
#[test]
fn what_was_out_of_view_is_no_entry() {
    let window = |on_click| {
        let mut window = Window::of(vec![
            ("PopUpButton", "Country".into(), 0, 0, ""),
            known("Link", "Japan", 0, 300, "far", r#","out":true"#),
            known("Cell", "Peru", 0, 320, "cell", r#","out":true"#),
        ]);
        window.on_click = Some(on_click);
        window.on_reveal = Some(|_, id| panic!("{id} was asked for"));
        window
    };
    let some: fn(&mut Vec<Item>, i64, i64) = |items, x, y| menu(items, x, y, &["Peru", "Chad"]);
    let o = run(
        window(some),
        "choose \"Japan\" in popupbutton \"Country\" if exists",
    );
    assert_eq!((o.status, o.clicks()), (0, vec!["10 5"]), "{}", o.err);
    assert_eq!(o.done.last().unwrap(), "k esc");
    let o = run(window(some), "choose \"Peru\" in popupbutton \"Country\"");
    assert_eq!(
        (o.status, o.clicks()),
        (0, vec!["10 5", "10 25"]),
        "{}",
        o.err
    );
}

/// Some fields open their list only there, and other lists in the window are no sign of it.
#[test]
fn a_field_opens_at_its_right_end() {
    let mut window = Window::of(vec![
        known("ComboBox", "From", 0, 0, "from", r#","value":"""#),
        known("Row", "order 10", 0, 300, "row", r#","out":true"#),
    ]);
    window.on_click = Some(|items, x, y| match (x, y) {
        (0, 0) => {}
        (5, 0) => items.push(item("ListItem", "Oslo", 0, 20)),
        _ => {
            items.truncate(2);
            items[0].4 = r#","id":"from","value":"Oslo""#;
        }
    });
    let o = run(window, "choose \"Oslo\" in combobox \"From\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.clicks(), ["10 5", "15 5", "10 25"]);
}

/// A click on what holds its entries openly would hit one of them.
#[test]
fn opens_only_what_can_be_opened() {
    for (list, entry) in [
        ("List", "ListItem"),
        ("Table", "Row"),
        ("Outline", "TreeItem"),
        ("Menu", "MenuItem"),
        ("TabGroup", "TabItem"),
        ("RadioGroup", "RadioButton"),
        ("Group", "ListItem"),
    ] {
        let window = || {
            Window::of(vec![
                item(list, "Files", 0, 0),
                (entry, "a.txt".into(), 0, 0, DEEPER),
                (entry, "b.txt".into(), 0, 20, DEEPER),
            ])
        };
        let o = run(window(), &format!("choose \"z.txt\" in {list} \"Files\""));
        assert_eq!((o.status, o.done.len()), (1, 0), "{list}");
        let has = "it has \"a.txt\", \"b.txt\"";
        assert!(o.err.contains(has), "{list}: {}", o.err);
        let o = run(window(), &format!("choose \"b.txt\" in {list} \"Files\""));
        assert_eq!(
            (o.status, o.clicks()),
            (0, vec!["10 25"]),
            "{list}: {}",
            o.err
        );
    }
}

/// A second click would close it again, or take what has come under it.
#[test]
fn a_list_can_be_late() {
    let window = || {
        let mut window = Window::of(vec![("PopUpButton", "Customer".into(), 0, 0, "")]);
        window.on_click = Some(|items, x, y| match items.len() {
            1 => items.push(("Text", "Loading".into(), 0, 60, r#","waits":true"#)),
            _ => menu(items, x, y, &[]),
        });
        window.on_look = Some(|items, n| {
            if n == 22 && items.len() == 2 {
                menu(items, 0, 0, &["Ada", "Cleo"]);
            }
        });
        window
    };
    let start = std::time::Instant::now();
    let o = run(
        window(),
        "choose \"Cleo\" in popupbutton \"Customer\" timeout 10s",
    );
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.clicks(), ["10 5", "10 45"], "after {:?}", start.elapsed());
}

/// The name of a list is no sign of what was chosen, and what somebody typed is not chosen.
#[test]
fn it_is_not_done_because_a_name_fits() {
    let save = || {
        let mut window = Window::of(vec![("MenuButton", "Save".into(), 0, 0, "")]);
        window.on_click = Some(|items, x, y| menu(items, x, y, &["Save", "Save as…"]));
        window
    };
    for (entry, at) in [("Save", "10 25"), ("Save as*", "10 45")] {
        let o = run(
            save(),
            &format!("choose \"{entry}\" in menubutton \"Save\""),
        );
        assert_eq!(
            (o.status, o.clicks()),
            (0, vec!["10 5", at]),
            "{entry}: {}",
            o.err
        );
    }
    let mut color = Window::of(vec![("PopUpButton", "Color".into(), 0, 0, "")]);
    color.on_click = Some(|items, x, y| {
        menu(items, x, y, &["Cyan"]);
        if items.len() == 1 {
            items[0].4 = value("Cyan");
        }
    });
    let o = run(color, "choose \"C*\" in popupbutton \"Color\"");
    assert_eq!(
        (o.status, o.clicks()),
        (0, vec!["10 5", "10 25"]),
        "{}",
        o.err
    );
}

#[test]
fn takes_what_typing_has_opened() {
    let mut window = form();
    window.takes = true;
    for field in &mut window.items {
        field.0 = "ComboBox";
    }
    window.on_key = Some(|items, line| {
        if line == "k \"Lis\"" {
            items.push(item("ListItem", "Lisbon, Portugal", 0, 100));
        }
    });
    window.on_click = Some(|items, _, y| match y {
        100 => {
            items.truncate(3);
            items[0].4 = value("Lisbon, Portugal");
        }
        _ => items[0].4 = r#","value":"","focused":true"#,
    });
    let script = "fill first combobox \"City\" with \"Lis\"\n\
                  choose \"Lis*\" in combobox \"City\" #1";
    let o = run(window, script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.clicks(), ["10 5", "10 105"]);
}

/// The list of the other field has an entry of that name, too.
#[test]
fn what_another_field_has_opened_is_not_taken() {
    let mut window = Window::of(vec![
        ("ComboBox", "From".into(), 0, 0, value("")),
        ("ComboBox", "To".into(), 100, 0, value("")),
    ]);
    window.on_click = Some(|items, x, y| match (x, y) {
        (_, 0) => {
            items.truncate(2);
            let at = usize::from(x == 100);
            items[at].4 = r#","value":"","focused":true"#;
            items.push(item("ListItem", "Oslo", x, 20));
        }
        _ => {
            items.truncate(2);
            items[usize::from(x == 100)].4 = value("Oslo");
        }
    });
    let script = "click combobox \"From\"\nchoose \"Oslo\" in combobox \"To\"";
    let o = run(window, script);
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
    assert_eq!(o.clicks(), ["10 5", "110 5", "110 25"]);
}

#[test]
fn an_entry_that_is_disabled() {
    let window = |looks| {
        let mut window = Window::of(vec![
            item("List", "Actions", 0, 0),
            (
                "ListItem",
                "Export".into(),
                0,
                0,
                r#","depth":1,"enabled":false"#,
            ),
        ]);
        window.on_look = Some(match looks {
            0 => |_, _| {},
            _ => |items, n| {
                if n == 6 {
                    items[1].4 = DEEPER;
                }
            },
        });
        window
    };
    let o = run(window(0), "choose \"Export\" in list \"Actions\" if exists");
    assert_eq!((o.status, o.done.len()), (1, 0));
    assert!(o.err.contains("is disabled"), "{}", o.err);
    let o = run(
        window(6),
        "choose \"Export\" in list \"Actions\" timeout 9s",
    );
    assert_eq!((o.status, o.clicks()), (0, vec!["10 5"]), "{}", o.err);
    // In one that opens. It is closed again.
    let mut window = Window::of(vec![("PopUpButton", "More".into(), 0, 0, "")]);
    window.on_click = Some(|items, _, _| {
        items.push(("MenuItem", "Export".into(), 0, 20, r#","enabled":false"#));
    });
    window.on_key = Some(|items, _| items.truncate(1));
    let o = run(window, "choose \"Export\" in popupbutton \"More\"");
    assert_eq!((o.status, o.clicks()), (1, vec!["10 5"]), "{}", o.err);
    assert_eq!(o.done.last().unwrap(), "k esc");
}

/// Somebody else opened something, and the menu is gone. What was under it would be clicked.
#[test]
fn a_menu_that_closes_too_early() {
    let mut window = Window::of(vec![
        ("MenuButton", "More".into(), 0, 0, ""),
        item("Button", "Delete account", 0, 20),
    ]);
    window.on_click = Some(|items, x, y| menu(items, x, y, &["Print"]));
    window.on_move = Some(|items, _, y| {
        if y == 20 {
            items.truncate(2);
        }
    });
    let o = run(window, "choose \"Print\" in menubutton \"More\"");
    assert_eq!((o.status, o.clicks()), (1, vec!["10 5"]), "{}", o.err);
    assert!(o.err.contains("went away"), "{}", o.err);
}

/// The entries of a closed box are known here, and the program says that it took one.
#[test]
fn looks_whether_it_was_chosen() {
    let mut window = basket();
    window.on_pick = None;
    let o = run(
        window,
        "choose \"2\" in popupbutton \"Qty\" beside text \"Milk\"",
    );
    assert_eq!(o.status, 1);
    assert!(o.err.contains("but it is still"), "{}", o.err);
}

/// A list beside it gets a new row meanwhile, as a chat does. Esc would close the window.
#[test]
fn one_esc_for_one_list() {
    let mut window = Window::of(vec![
        ("PopUpButton", "Country".into(), 0, 0, ""),
        item("List", "Chat", 100, 0),
    ]);
    window.on_click = Some(|items, x, y| menu(items, x, y, &["Peru"]));
    window.on_key = Some(|items, _| {
        items.retain(|i| !is_menu(i));
        items.push(("ListItem", "message 1".into(), 100, 0, DEEPER));
    });
    let o = run(
        window,
        "choose \"Japan\" in popupbutton \"Country\" if exists",
    );
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.done, ["m 10 5", "click", "k esc"]);
}

/// A table that changes is not the list that did not open.
#[test]
fn no_esc_without_a_list() {
    let mut window = Window::of(vec![
        ("ComboBox", "Filter".into(), 0, 0, ""),
        item("Table", "Orders", 0, 300),
    ]);
    window.on_click = Some(|items, _, _| items.push(("Row", "order 1".into(), 0, 320, DEEPER)));
    let o = run(window, "choose \"Tea\" in combobox \"Filter\" if exists");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert!(!o.done.contains(&"k esc".into()), "{:?}", o.done);
}

/// A button that is called as what was chosen last.
#[test]
fn a_name_can_change_late() {
    let window = |name: &'static str| {
        let mut window = Window::of(vec![known("MenuButton", "Oslo", 0, 0, "city", "")]);
        window.on_click = Some(|items, x, y| menu(items, x, y, &["Oslo", "Lima"]));
        window.on_look = Some(match name {
            "Lima" => |items, _| rename(items, "Lima"),
            "Rome" => |items, _| rename(items, "Rome"),
            _ => |_, _| {},
        });
        window
    };
    // How often it was looked at since the list was open. Each window has a thread of its own.
    thread_local!(static LOOKS: Cell<usize> = const { Cell::new(0) });
    fn rename(items: &mut [Item], name: &str) {
        match (items.len(), LOOKS.get()) {
            (1, 0) => {}
            (1, 4) => items[0].1 = name.into(),
            (1, n) => LOOKS.set(n + 1),
            _ => LOOKS.set(1),
        }
    }
    let line = "choose \"Lima\" in menubutton \"Oslo\"";
    for (name, status) in [("Lima", 0), ("Oslo", 0), ("Rome", 1)] {
        let o = run(window(name), &format!("{line}\nprint \"done\""));
        assert_eq!(o.status, status, "{name}: {}", o.err);
        assert_eq!(o.clicks(), ["10 5", "10 45"], "{name}");
    }
}

/// What is called the same elsewhere has no say in what stands in a row.
#[test]
fn a_name_that_stands_elsewhere_hides_no_row() {
    let window = || {
        let mut items = vec![
            // Over the table: what it is sorted out by, and who is logged in.
            ("Text", "Norway".into(), 300, 0, ""),
            ("Text", "Ann Lee".into(), 400, 0, ""),
            ("Button", "Archive".into(), 300, 200, ""),
        ];
        for (n, name) in ["Ann Berg", "Ann Dahl"].into_iter().enumerate() {
            let y = 40 + 20 * n as i64;
            items.push(("Cell", name.into(), 0, y, ""));
            items.push(("Cell", "Norway".into(), 100, y, ""));
            items.push(("Button", "Approve".into(), 200, y, ""));
            items.push(("MenuButton", "Archive".into(), 300, y, ""));
        }
        Window {
            on_click: Some(|items, _, y| items.retain(|i| i.3 != y)),
            ..Window::of(items)
        }
    };
    let script = "repeat 9 until not button \"Approve\" beside text \"Norway\"\n\
                  read first text \"Ann*\" beside button \"Approve\" into $who\n\
                  click button \"Approve\" beside text $who\n\
                  print $who\n\
                  end";
    let o = run(window(), script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.out, "Ann Berg\nAnn Dahl\n");
    // A button elsewhere is none in this row, and a menu button in this row is one.
    let o = run(window(), "find button \"Archive\" beside text \"Ann Berg\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert!(o.out.starts_with("MenuButton \"Archive\""), "{}", o.out);
    let o = run(
        window(),
        "assert not button \"Archive\" beside text \"Ann Berg\"",
    );
    assert_eq!(o.status, 1);
}
