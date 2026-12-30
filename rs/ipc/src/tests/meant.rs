//! What a line is about, if several things could be meant. Told as a Mac tells it, and as Windows
//! does, which leaves out a text in an entry that is called the same.

use super::scripts::{run, Outcome, Window};

/// How deep, role, name, x, y, width and height, and more fields as JSON.
type Part = (i64, &'static str, &'static str, [i64; 4], &'static str);

fn window(parts: &[Part]) -> Window {
    let items = parts.iter().map(|(depth, role, name, frame, more)| {
        let [x, y, w, h] = frame;
        let more = format!(r#","w":{w},"h":{h},"depth":{depth}{more}"#);
        (*role, name.to_string(), *x, *y, &*more.leak())
    });
    Window::of(items.collect())
}

fn play(parts: &[Part], script: &str) -> Outcome {
    run(window(parts), script)
}

/// Each line clicks once, and there.
fn clicks(parts: &[Part], lines: &[(&str, &str)]) {
    for (line, place) in lines {
        let o = play(parts, line);
        assert_eq!(
            (o.status, o.clicks()),
            (0, vec![*place]),
            "{line}: {}",
            o.err
        );
    }
}

/// Each line does nothing, and says that.
fn refuses(parts: &[Part], lines: &[(&str, &str)]) {
    for (line, why) in lines {
        let o = play(parts, line);
        assert_eq!((o.status, o.clicks().len()), (1, 0), "{line}: {}", o.out);
        assert!(o.err.contains(why), "{line}: {}", o.err);
    }
}

fn holds(parts: &[Part], lines: &[&str]) {
    for line in lines {
        let o = play(parts, line);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{line}");
    }
}

/// Two lists side by side, with a checkbox in each entry.
#[test]
fn what_is_in_an_entry_is_beside_its_text() {
    let mac = [
        (0, "ListItem", "Milk", [0, 0, 280, 30], ""),
        (1, "CheckBox", "", [5, 7, 16, 16], ""),
        (1, "Text", "Milk", [30, 5, 30, 20], ""),
        (0, "ListItem", "Bread", [300, 0, 280, 30], ""),
        (1, "CheckBox", "", [305, 7, 16, 16], ""),
        (1, "Text", "Bread", [330, 5, 30, 20], ""),
    ];
    let windows: Vec<Part> = mac.into_iter().filter(|part| part.1 != "Text").collect();
    for parts in [&mac[..], &windows[..], &mac[..3], &windows[..2]] {
        clicks(
            parts,
            &[
                ("click checkbox beside \"Milk\"", "13 15"),
                ("click checkbox beside text \"Milk\"", "13 15"),
                ("click checkbox beside listitem \"Milk\"", "13 15"),
            ],
        );
        let o = play(
            parts,
            "read first text beside checkbox #1 into $a\nprint $a",
        );
        assert_eq!((o.status, o.out.as_str()), (0, "Milk\n"), "{}", o.err);
        holds(parts, &["assert checkbox beside \"Milk\""]);
    }
    // A cell of a table with a field in it.
    let cell = [
        (0, "Row", "Sugar", [0, 0, 300, 30], ""),
        (1, "Cell", "Sugar", [0, 0, 150, 30], ""),
        (2, "Text", "Sugar", [0, 5, 40, 20], ""),
        (2, "TextField", "", [50, 5, 80, 20], ""),
    ];
    clicks(&cell, &[("click inputbox beside \"Sugar\"", "90 15")]);
}

/// In a folder of a tree there are other entries, and what is beside those is not beside it.
#[test]
fn what_is_in_an_entry_of_an_entry_is_not_beside_it() {
    let tree = [
        (0, "TreeItem", "src", [0, 0, 200, 60], ""),
        (1, "Text", "src", [0, 0, 40, 20], ""),
        (1, "Button", "Add", [100, 0, 40, 20], ""),
        (1, "TreeItem", "src", [20, 20, 180, 20], ""),
        (2, "Text", "src", [20, 20, 40, 20], ""),
        (2, "Button", "Add", [100, 20, 40, 20], ""),
        (1, "TreeItem", "a.rs", [20, 40, 180, 20], ""),
        (2, "Text", "a.rs", [20, 40, 40, 20], ""),
        (2, "Button", "Open", [100, 40, 40, 20], ""),
    ];
    // Both are called so.
    refuses(&tree, &[("click treeitem \"src\"", "2 elements match")]);
    refuses(
        &tree,
        &[("click button \"Open\" beside treeitem \"src\"", "no button")],
    );
    clicks(
        &tree,
        &[("click button \"Open\" beside treeitem \"a.rs\"", "120 50")],
    );
}

/// Another part of the window can have something at the same height.
#[test]
fn the_same_row_comes_before_the_same_height() {
    let mail = |own: bool| {
        let own = own.then_some((2, "Button", "Delete", [330, 64, 50, 22], ""));
        let mut parts = vec![
            (0, "List", "Mails", [0, 0, 400, 600], ""),
            (1, "ListItem", "Ann hello", [0, 60, 400, 30], ""),
            (2, "Text", "Ann", [10, 65, 40, 20], ""),
        ];
        parts.extend(own);
        parts.push((0, "Group", "Draft", [420, 0, 380, 600], ""));
        parts.push((1, "Button", "Delete", [740, 64, 50, 22], ""));
        parts
    };
    let line = "click button \"Delete\" beside text \"Ann\"";
    clicks(&mail(true), &[(line, "355 75")]);
    clicks(&mail(false), &[(line, "765 75")]);
    // A name that stays where it is, beside a table that scrolls.
    let split = [
        (0, "Table", "", [0, 0, 100, 60], ""),
        (1, "Row", "tea", [0, 0, 100, 20], ""),
        (2, "Cell", "tea", [0, 0, 100, 20], ""),
        (0, "Table", "", [100, 0, 300, 60], ""),
        (1, "Row", "3 $ Buy", [100, 0, 300, 20], ""),
        (2, "Cell", "3 $", [100, 0, 50, 20], ""),
        (2, "Button", "Buy", [200, 0, 50, 20], ""),
    ];
    clicks(&split, &[("click button \"Buy\" beside \"tea\"", "225 10")]);
}

/// Buttons can come with the pointer and lie on the row. A bar that stays where it is lies on it
/// only by accident.
#[test]
fn what_lies_on_a_row_can_belong_to_it() {
    let row = [
        (0, "List", "Mails", [0, 0, 400, 600], ""),
        (1, "ListItem", "Ann hello", [0, 60, 400, 30], ""),
        (2, "Text", "Ann", [10, 65, 40, 20], ""),
    ];
    let line = "click button \"Delete\" beside text \"Ann\"";
    let own = [
        (0, "Toolbar", "Actions", [300, 60, 100, 30], ""),
        (1, "Button", "Delete", [330, 64, 50, 22], ""),
    ];
    clicks(&[&row[..], &own].concat(), &[(line, "355 75")]);
    // A layer for all that lies over the page.
    let mut layer = vec![(0, "Group", "", [0, 0, 1000, 800], "")];
    layer.extend(own.map(|(depth, role, name, frame, more)| (depth + 1, role, name, frame, more)));
    clicks(&[&row[..], &layer].concat(), &[(line, "355 75")]);
    let other = (0, "Button", "Delete", [740, 64, 50, 22], "");
    refuses(
        &[&row[..], &own, &[other]].concat(),
        &[(line, "2 elements match")],
    );
    for bar in [[0, 50, 400, 50], [200, 50, 180, 50], [0, 60, 400, 30]] {
        let bar = [
            (0, "Toolbar", "3 selected", bar, ""),
            (1, "Text", "3 selected", [220, 65, 60, 20], ""),
            (1, "Button", "Delete", [330, 64, 40, 22], ""),
        ];
        let all = [&row[..], &bar].concat();
        refuses(&all, &[(line, "no button \"Delete\"")]);
        holds(
            &all,
            &[
                "assert not button \"Delete\" beside text \"Ann\"",
                "assert not text \"3 selected\" beside text \"Ann\"",
            ],
        );
        clicks(
            &all,
            &[(
                "click button \"Delete\" beside text \"3 selected\"",
                "350 75",
            )],
        );
    }
}

/// A heading is as wide as its card, and a button floats over its end.
#[test]
fn what_lies_on_a_heading_is_beside_it() {
    let cards = |inner: bool| {
        let mut parts = Vec::new();
        for (x, name) in [(0, "Sencha"), (320, "Assam")] {
            parts.push((0, "Button", "Buy", [x + 250, 8, 40, 24], ""));
            parts.push((0, "Heading", name, [x, 0, 300, 40], ""));
            if inner {
                parts.push((1, "Text", name, [x, 4, 90, 32], ""));
            }
        }
        parts
    };
    for inner in [true, false] {
        let both = cards(inner);
        let first = &both[..both.len() / 2];
        for name in ["heading \"Sencha\"", "text \"Sencha\"", "\"Sencha\""] {
            let line = &*format!("click button \"Buy\" beside {name}");
            clicks(first, &[(line, "270 20")]);
            refuses(&both, &[(line, "2 elements match")]);
        }
        let line = "assert not button \"Buy\" beside heading \"Sencha\"";
        refuses(first, &[(line, "there is Button \"Buy\"")]);
        let picture = [&[(0, "Image", "", [0, 0, 900, 600], "")][..], first].concat();
        holds(&picture, &["assert not image beside \"Sencha\""]);
    }
}

/// The hidden part of a list is told with places that something else can have.
#[test]
fn what_is_out_of_view_names_nothing_that_can_be_seen() {
    const OUT: &str = r#","out":true,"view":[0,0,400,300]"#;
    let form = [
        (0, "ScrollArea", "", [0, 0, 400, 300], ""),
        (1, "Text", "Phone", [10, 312, 45, 16], OUT),
        (1, "TextField", "", [100, 308, 200, 24], OUT),
        (0, "Text", "City", [10, 310, 30, 16], ""),
        (
            0,
            "TextField",
            "",
            [100, 306, 200, 24],
            r#","value":"Oslo""#,
        ),
    ];
    let o = play(&form, "find all inputbox \"Phone\"");
    assert_eq!(o.out, "TextField \"\"  out of view\n", "{}", o.err);
    clicks(&form, &[("click inputbox \"City\"", "200 318")]);
    // The edge of the view goes through a row.
    const BELOW: &str = r#","out":true,"view":[0,0,600,590]"#;
    let text = (0, "Text", "tea.txt", [5, 574, 60, 20], "");
    let button = (0, "Button", "Remove", [500, 574, 80, 36], BELOW);
    let high = (0, "Text", "tea.txt", [5, 570, 160, 60], BELOW);
    let seen = (0, "Button", "Remove", [500, 570, 80, 30], "");
    for parts in [[text, button], [high, seen]] {
        holds(
            &parts,
            &["assert button \"Remove\" beside text \"tea.txt\""],
        );
        let line = "assert not button \"Remove\" beside text \"tea*\"";
        refuses(&parts, &[(line, "there is Button \"Remove\"")]);
    }
}

/// Entries that are not made yet are told without a place.
#[test]
fn two_that_are_called_the_same_are_two() {
    const OUT: &str = r#","out":true"#;
    let list = [
        (0, "ListItem", "Plan", [0, 0, 300, 20], ""),
        (
            0,
            "ListItem",
            "Untitled",
            [0, 0, 0, 0],
            r#","out":true,"id":"1""#,
        ),
        (
            0,
            "ListItem",
            "Untitled",
            [0, 0, 0, 0],
            r#","out":true,"id":"2""#,
        ),
        (
            0,
            "ListItem",
            "Untitled",
            [0, 0, 0, 0],
            r#","out":true,"id":"3""#,
        ),
    ];
    refuses(
        &list,
        &[("click listitem \"Untitled\"", "3 elements match")],
    );
    let o = play(&list, "find all listitem \"Untitled\"");
    assert_eq!(o.out.lines().count(), 3, "{}", o.out);
    // A picture that opens something, and on it a cross that takes it away.
    let picture = [
        (0, "Group", "Photo 1", [0, 0, 300, 200], ""),
        (1, "Button", "", [0, 0, 300, 200], ""),
        (2, "Button", "", [270, 170, 24, 24], ""),
    ];
    refuses(
        &picture,
        &[("click button in group \"Photo 1\"", "2 elements match")],
    );
    // But a text that is as large as its button, and a button that is told twice, are not two.
    let twice = [
        (0, "Button", "Save", [0, 0, 60, 20], ""),
        (1, "Text", "Save", [10, 3, 40, 14], ""),
        (0, "Button", "Close", [100, 0, 30, 30], ""),
        (0, "Button", "Close", [105, 5, 20, 20], ""),
        (0, "ListItem", "tea", [0, 40, 60, 20], OUT),
        (1, "Text", "tea", [0, 40, 60, 20], OUT),
    ];
    clicks(
        &twice,
        &[
            ("click \"Save\"", "30 10"),
            ("click button \"Close\"", "115 15"),
        ],
    );
    let o = play(&twice, "find all \"tea\"");
    assert_eq!(o.out.lines().count(), 1, "{}", o.out);
}

/// A text in front of a field names that one, and not the one below it as well.
#[test]
fn a_text_names_one_field() {
    let form = [
        (0, "Cell", "Assam", [0, 0, 100, 20], ""),
        (0, "TextField", "", [110, 0, 80, 20], ""),
        (0, "TextArea", "", [0, 22, 200, 60], r#","value":"by hand""#),
    ];
    clicks(
        &form,
        &[
            ("click inputbox \"Assam\"", "150 10"),
            ("click textarea \"Assam\"", "150 10"),
        ],
    );
    let mut named = form;
    named[1].2 = "Quantity";
    refuses(
        &named,
        &[("click inputbox \"Assam\"", "no inputbox \"Assam\"")],
    );
    clicks(&form[..1], &[("click \"Assam\"", "50 10")]);
    let below = [form[0], form[2]];
    clicks(&below, &[("click inputbox \"Assam\"", "100 52")]);
}

/// The text beside a checkbox says only what that one is called.
#[test]
fn a_checkbox_and_its_text_are_one() {
    let news = [
        (0, "CheckBox", "News", [0, 0, 16, 16], r#","value":"1""#),
        (0, "Text", "News", [20, 0, 40, 16], ""),
    ];
    holds(&news, &["turn on \"News\"", "assert \"News\" on"]);
    clicks(&news, &[("click text \"News\"", "40 8")]);
    // The same text elsewhere is another one.
    let mut title = news;
    title[1].3 = [20, 50, 40, 16];
    refuses(&title, &[("turn on \"News\"", "2 elements match")]);
}

/// `text` alone is what only stands there.
#[test]
fn text_alone_leaves_out_what_is_on_a_button() {
    let dialog = [
        (0, "Dialog", "Oh", [0, 0, 400, 200], ""),
        (1, "Text", "Could not save.", [10, 10, 100, 20], ""),
        (1, "Link", "Learn more", [10, 40, 80, 20], ""),
        (2, "Text", "Learn ", [10, 40, 40, 20], ""),
        (2, "Text", "more", [50, 40, 40, 20], ""),
        (1, "Button", "Try again", [100, 40, 80, 40], ""),
        (2, "Text", "Try", [110, 45, 30, 14], ""),
        (2, "Text", "again", [140, 45, 30, 14], ""),
    ];
    let row = [
        (0, "Row", "tea 3 $ Edit Delete", [0, 0, 400, 20], ""),
        (1, "Cell", "tea", [0, 0, 100, 20], ""),
        (1, "Cell", "3 $", [100, 0, 100, 20], ""),
        (1, "Cell", "Edit Delete", [200, 0, 200, 20], ""),
        (2, "Button", "Edit", [200, 0, 80, 20], ""),
        (2, "Button", "Delete", [300, 0, 80, 20], ""),
    ];
    // The program itself calls the entry like the first of its texts.
    let entry = [
        (0, "ListItem", "tea", [0, 0, 400, 20], ""),
        (1, "Text", "tea", [0, 0, 80, 20], ""),
        (1, "Text", "3 $", [100, 0, 80, 20], ""),
        (1, "Button", "Buy", [200, 0, 80, 20], ""),
    ];
    let card = [
        (0, "Link", "Green tea 3 $", [0, 0, 300, 120], ""),
        (1, "Heading", "Green tea", [10, 10, 100, 30], ""),
        (1, "Text", "3 $", [10, 60, 80, 20], ""),
    ];
    for (parts, line, text) in [
        (&dialog[..], "last text in dialog", "Could not save."),
        (&row[..], "last text beside text \"tea\"", "3 $"),
        (&entry[..], "first text beside button \"Buy\"", "tea"),
        (&card[..], "last text", "3 $"),
    ] {
        let o = play(parts, &format!("read {line} into $a\nprint $a"));
        assert_eq!((o.status, o.out.trim_end()), (0, text), "{line}: {}", o.err);
    }
}

/// Spaces around a name do not count, with a star or without, and one is like the other.
#[test]
fn spaces_around_a_name() {
    let page = [
        (0, "Text", "Loading 5 %", [0, 0, 80, 20], ""),
        (
            0,
            "Text",
            "Saved\u{2009}3\u{3000}files",
            [0, 40, 80, 20],
            "",
        ),
    ];
    holds(
        &page,
        &[
            "assert text \" Loading*\"",
            "assert text \"* files \"",
            "assert text \"\\n* 5 %\"",
            "assert text \"Saved 3 files\"",
            "let $n = \"Loading\"\nassert text \" \" $n \" *\"",
        ],
    );
    let line = "assert not text \" Loading*\"";
    refuses(&page, &[(line, "there is Text \"Loading 5 %\"")]);
}

/// A second question lies on the first, and the browser tells only that one.
#[test]
fn a_question_can_hide_another_one() {
    let page = |name: &'static str| {
        [
            (0, "WebArea", "Shop", [0, 0, 800, 600], ""),
            (1, "Dialog", name, [100, 100, 300, 200], ""),
            (2, "Text", "Please check.", [110, 110, 100, 20], ""),
            (2, "Button", "OK", [110, 150, 60, 20], ""),
        ]
    };
    let hides = "is open on the page, and the browser hides the rest of it";
    let other = page("Name is taken");
    refuses(
        &other,
        &[
            ("assert not dialog \"Edit tea\"", hides),
            ("assert not button \"Save\" in dialog \"Edit tea\"", hides),
            (
                "click button \"Save\" in dialog \"Edit tea\" if exists",
                hides,
            ),
        ],
    );
    // But all that is in this one is told.
    holds(
        &other,
        &[
            "assert not button \"Save\" in dialog",
            "assert not button \"Save\" in dialog \"Name*\"",
            "click button \"Save\" in dialog if exists",
        ],
    );
    let o = play(&other, "wait not dialog \"Edit tea\" 200ms");
    assert_eq!(o.status, 3, "{}", o.err);
}

/// Some pages have another one in them that is only a dialog.
#[test]
fn a_page_in_a_page_hides_nothing_of_it() {
    let page = [
        (0, "WebArea", "Shop", [0, 0, 800, 600], ""),
        (1, "Button", "Buy", [10, 10, 60, 20], ""),
        (1, "WebArea", "Consent", [0, 400, 800, 200], ""),
        (2, "Dialog", "Your privacy", [0, 400, 800, 200], ""),
        (3, "Button", "Accept", [10, 450, 60, 20], ""),
    ];
    holds(
        &page,
        &["assert not text \"Sold out\"", "assert button \"Buy\""],
    );
}

/// What `find` prints of a long name still means the same.
#[test]
fn a_long_name_with_a_quote_where_it_is_cut() {
    let name = "x".repeat(199) + "\\\" and so on";
    let long = [(0, "Text", &*name.leak(), [0, 0, 80, 20], "")];
    let o = play(&long, "find text");
    let printed = o.out.split("\" ").next().unwrap().to_owned() + "\"";
    assert!(printed.ends_with("x\\\"*\""), "{printed}");
    holds(&long, &[&format!("assert {printed}")]);
}
