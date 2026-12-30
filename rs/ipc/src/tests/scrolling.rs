//! Lines that scroll to what they need, so that a script need not know what fits in the window.

use super::scripts::{item, run, Item, Window};
use std::cell::Cell;
use std::time::{Duration, Instant};

pub const VIEW: &str = r#","view":[0,0,200,100]"#;

/// `more` for clx: known as `id`, and out of view if it is not between 0 and 100.
pub fn at(id: &str, y: i64, more: &str) -> &'static str {
    let out = if (0..100).contains(&y) {
        ""
    } else {
        r#","out":true"#
    };
    format!(r#","id":"{id}"{out}{VIEW}{more}"#).leak()
}

fn known(role: &'static str, id: &str, y: i64, more: &str) -> Item {
    let name = format!("{}{}", id[..1].to_uppercase(), &id[1..]);
    (role, name, 0, y, at(id, y, more))
}

/// The value of `key` in what `item` tells.
fn told<'a>(item: &'a Item, key: &str) -> Option<&'a str> {
    let (_, rest) = item.4.split_once(&format!(r#""{key}":""#))?;
    rest.split('"').next()
}

/// All of it goes up by `up`.
pub fn turn(items: &mut [Item], up: i64) {
    for item in items.iter_mut() {
        item.3 -= up;
        let id = told(item, "id").expect("it is known").to_owned();
        let more = item.4.split_once(VIEW).expect("it has one").1.to_owned();
        item.4 = at(&id, item.3, &more);
    }
}

/// The program brings it to the middle.
pub fn reveals(items: &mut Vec<Item>, id: &str) -> Result<(), String> {
    let is_it = |item: &&Item| told(item, "id") == Some(id);
    let y = items.iter().find(is_it).ok_or("not_found: gone")?.3;
    turn(items, y - 50);
    Ok(())
}

pub fn window(items: Vec<Item>) -> Window {
    let mut window = Window::of(items);
    window.on_reveal = Some(reveals);
    window
}

#[test]
fn fills_a_field_further_down() {
    for line in [
        "fill inputbox \"City\" with \"Oslo\"",
        "type \"Oslo\" into \"City\"",
    ] {
        let mut window = window(vec![
            known("Button", "save", 0, ""),
            known("TextField", "city", 340, r#","value":"""#),
        ]);
        window.takes = true;
        window.on_click = Some(|items, _, y| {
            assert_eq!(items[1].3, y, "not on the field");
            items[1].4 = r#","value":"","focused":true"#;
        });
        let o = run(window, line);
        assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
        assert_eq!(o.done[..3], ["reveal city", "m 10 55", "click"]);
        assert_eq!(o.done.last().unwrap(), "k \"Oslo\"");
    }
}

#[test]
fn turns_on_what_is_further_down_only_if_it_has_to() {
    for (line, done) in [("turn on \"News\"", 0), ("turn off \"News\"", 3)] {
        let mut window = window(vec![known("CheckBox", "news", 340, r#","value":"1""#)]);
        window.on_click = Some(|items, _, y| items[0].4 = at("news", y, r#","value":"0""#));
        let o = run(window, line);
        assert_eq!(
            (o.status, o.done.len()),
            (0, done),
            "{line}: {}: {:?}",
            o.err,
            o.done
        );
    }
}

#[test]
fn chooses_from_a_list_further_down() {
    let mut window = window(vec![known(
        "PopUpButton",
        "country",
        340,
        r#","value":"Japan""#,
    )]);
    window.on_click = Some(|items, _, y| match items.len() {
        1 => {
            assert_eq!(items[0].3, y, "not on the list");
            items.push(known("MenuItem", "fiji", y + 20, ""));
        }
        _ => {
            items.pop();
            items[0].4 = at("country", items[0].3, r#","value":"Fiji""#);
        }
    });
    let line = "choose \"Fiji\" in popupbutton \"Country\"";
    let o = run(window, &format!("{line}\n{line}"));
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
    assert_eq!((&o.done[0][..], o.clicks().len()), ("reveal country", 2));
}

/// A menu that slides in is out of view for a moment. Nothing has to be scrolled for that.
#[test]
fn what_comes_by_itself_is_not_scrolled_to() {
    thread_local! { static OPENED: Cell<Option<Instant>> = const { Cell::new(None) } }
    let mut window = window(vec![known("Button", "menu", 0, "")]);
    window.on_click = Some(|items, _, _| {
        if items.len() == 1 {
            OPENED.set(Some(Instant::now()));
            items.push(known("MenuItem", "export", -20, ""));
        }
    });
    window.on_look = Some(|items, _| {
        let is_late = |at: Instant| at.elapsed() > Duration::from_millis(150);
        if OPENED.get().is_some_and(is_late) {
            items[1] = known("MenuItem", "export", 20, "");
        }
    });
    let o = run(window, "click \"Menu\"\nclick \"Export\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!(o.done, ["m 10 5", "click", "m 10 25", "click"]);
}

/// A large page takes long to tell all of it, and is not asked for that at every look.
#[test]
fn scrolls_also_where_a_look_takes_long() {
    let mut window = window(vec![known("Button", "send", 340, "")]);
    window.on_look = Some(|_, _| std::thread::sleep(Duration::from_millis(120)));
    let o = run(window, "k a\nclick \"Send\" 5s");
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
    assert_eq!(o.done, ["k a", "reveal send", "m 10 55", "click"]);
}

/// A bar at the bottom of a page stays where it is, and gets the click.
#[test]
fn scrolls_out_from_under_a_bar_by_itself() {
    let page = |more: &str| {
        let page = r#","id":"page","view":[0,0,200,100],"w":200,"h":100"#;
        let mut buy = known("Button", "buy", 80, more);
        buy.4 = format!(r#"{},"depth":1"#, buy.4).leak();
        let mut window = Window::of(vec![("WebArea", "Shop".into(), 0, 0, page), buy]);
        window.on_hit = Some(|items, _, _, _| (items[1].3 > 60).then_some("Group \"Cookies\""));
        window
    };
    // The browser thinks that it is in view, so only the wheel helps.
    let mut free = page("");
    free.on_scroll = Some(|items, far| items[1].3 -= far.min(60));
    let o = run(free, "click \"Buy\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
    assert_eq!(o.clicks(), ["10 50"]);
    // A question over the whole page is not one that a turn helps with.
    let mut asks = page("");
    asks.on_hit = Some(|_, _, _, _| Some("Dialog \"Cookies\""));
    asks.on_scroll = Some(|items, far| items[1].3 -= far);
    let o = run(asks, "click \"Buy\" if exists");
    assert_eq!((o.status, o.clicks().len()), (1, 0));
    assert!(o.err.contains("would go to Dialog"), "{}", o.err);
    let turns = o.done.iter().filter(|line| line.starts_with("scroll"));
    assert!(turns.count() < 3, "{:?}", o.done);
}

/// Many pages make a list anew when it is scrolled.
#[test]
fn looks_again_for_what_was_made_anew_meanwhile() {
    let mut window = window(vec![known("Row", "ann", 340, "")]);
    window.on_reveal = Some(|items, _| {
        items[0].3 = 50;
        items[0].4 = at("ann again", 50, "");
        Ok(())
    });
    let o = run(window, "click \"Ann\" 3s");
    assert_eq!((o.status, o.clicks()), (0, vec!["10 55"]), "{}", o.err);
}

#[test]
fn says_that_it_is_disabled_without_scrolling() {
    let far = known("Button", "save", 340, r#","enabled":false"#);
    let o = run(window(vec![far]), "click \"Save\"");
    assert_eq!((o.status, o.done.len()), (1, 0));
    assert!(o.err.contains("is disabled"), "{}", o.err);
}

/// Over a number with the focus, the wheel changes the number.
#[test]
fn keeps_the_wheel_off_fields() {
    let mut number = known("Incrementor", "number", 45, r#","value":"5""#);
    number.4 = format!(r#"{},"w":200"#, number.4).leak();
    let mut window = Window::of(vec![number, known("Button", "send", 340, "")]);
    window.on_scroll = Some(turn);
    let o = run(window, "click \"Send\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
    // The number is in the middle at first, and goes up with everything else.
    assert_eq!(o.done[0], "m to 100 12", "{:?}", o.done);
}

/// What the next click is for can be a row that was not there to be seen before.
#[test]
fn goes_through_a_list_without_a_word_about_scrolling() {
    let rows = (0..12).map(|n| {
        let y = 30 * n;
        ("Button", "Remove".into(), 0, y, at(&format!("r{n}"), y, ""))
    });
    let mut window = window(rows.chain([item("Text", "Tasks", 100, 0)]).collect());
    window.items[12].4 = at("tasks", 0, "");
    window.on_click = Some(|items, x, y| {
        let clicked = items.iter().position(|i| (i.2, i.3) == (x, y));
        items.remove(clicked.expect("something is there"));
    });
    let script = "repeat 20 until not button \"Remove\"\n  click first button \"Remove\"\nend\n\
                  find";
    let o = run(window, script);
    assert_eq!((o.status, o.clicks().len()), (0, 12), "{}", o.err);
}

/// What is asked about can be further down as well. Then it is not known which one is meant.
#[test]
fn asks_about_all_that_is_there() {
    let window = || {
        let done = |id, y, value: &str| ("CheckBox", "Done".into(), 0, y, at(id, y, value));
        window(vec![
            done("a", 0, r#","value":"1""#),
            done("b", 340, r#","value":"0""#),
            done("c", 380, r#","value":"0""#),
        ])
    };
    for line in [
        "assert checkbox \"Done\" on",
        "assert not checkbox \"Done\" off",
        "if checkbox \"Done\" off\nend",
        "wait checkbox \"Done\" on 200ms",
        "read checkbox \"Done\" into $it",
    ] {
        let o = run(window(), line);
        assert_ne!(o.status, 0, "{line}");
        assert!(o.err.contains("3 elements match"), "{line}: {}", o.err);
    }
    // The number is one of those that can be seen.
    let script = "assert checkbox \"Done\" #1 on\n\
                  read first checkbox \"Done\" into $first\n\
                  read last checkbox \"Done\" into $last\n\
                  print $first \" \" $last";
    let o = run(window(), script);
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert_eq!((o.out.as_str(), o.done.len()), ("on off\n", 0));
    // More than one look can take: then what can be seen decides.
    let mut vast = window();
    vast.more = r#","states":true,"truncated":true"#;
    let o = run(vast, "assert checkbox \"Done\" #1 on");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
}

/// Something that is only like it is not taken because one sees it, if the right one is there.
#[test]
fn takes_the_right_one_further_down() {
    let mut archive = window(vec![
        (
            "CheckBox",
            "Archive".into(),
            0,
            0,
            at("box", 0, r#","value":"0""#),
        ),
        ("Button", "Archive".into(), 0, 340, at("button", 340, "")),
    ]);
    archive.on_click = Some(|items, _, y| {
        let clicked = items.iter_mut().find(|i| i.3 == y).expect("on something");
        clicked.1 = "Clicked".into();
    });
    let o = run(archive, "click button \"Archive\"\nfind all \"Clicked\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""));
    assert!(o.out.starts_with("Button \"Clicked\""), "{}", o.out);
    // The field that has only a text in front of it, and the one that is called so.
    let mut fields = window(vec![
        ("Text", "City".into(), 0, 0, at("label", 0, "")),
        (
            "TextField",
            "".into(),
            40,
            0,
            at("one", 0, r#","value":"""#),
        ),
        (
            "TextField",
            "City".into(),
            0,
            340,
            at("other", 340, r#","value":"""#),
        ),
    ]);
    fields.takes = true;
    fields.on_click = Some(|items, _, y| {
        let field = items.iter_mut().find(|i| i.0 == "TextField" && i.3 == y);
        field.expect("on a field").4 = r#","value":"","focused":true"#;
    });
    let o = run(fields, "fill inputbox \"City\" with \"Oslo\"");
    assert_eq!((o.status, o.err.as_str()), (0, ""), "{:?}", o.done);
    assert_eq!(o.done[0], "reveal other");
}

/// Every one, and that is not only what fits in the window.
#[test]
fn all_are_all() {
    let boxes = || {
        let boxes = (0..6).map(|n| {
            let y = 40 * n;
            let is_on = if n == 4 {
                r#","value":"0""#
            } else {
                r#","value":"1""#
            };
            (
                "CheckBox",
                "Mail me".into(),
                0,
                y,
                at(&format!("m{n}"), y, is_on),
            )
        });
        let mut window = window(boxes.collect());
        window.on_click = Some(|items, _, y| {
            let clicked = items.iter_mut().find(|i| i.3 == y).expect("on something");
            let id = told(clicked, "id").expect("known").to_owned();
            clicked.4 = at(&id, y, r#","value":"0""#);
        });
        window
    };
    let o = run(
        boxes(),
        "turn off all checkbox \"Mail me\"\nfind all checkbox",
    );
    assert_eq!((o.status, o.clicks().len()), (0, 5), "{}", o.err);
    assert_eq!(o.out.matches("\"Mail me\"").count(), 6);
    assert_eq!(o.out.matches(" off").count(), 6, "{}", o.out);
    // One cannot be scrolled to. The others are done, and it is said.
    let mut stuck = boxes();
    stuck.on_reveal = Some(|items, id| match id {
        "m5" => Err("not_supported: no".into()),
        _ => reveals(items, id),
    });
    let o = run(stuck, "turn off all checkbox \"Mail me\"");
    assert_eq!((o.status, o.clicks().len()), (1, 4));
    assert!(o.err.contains("did 5 of 6"), "{}", o.err);
}
