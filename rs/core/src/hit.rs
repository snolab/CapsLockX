//! Whether a click in a page gets to the element that is meant. Something of the page itself can
//! lie on it, such as a question about cookies, and what is scrolled out of a box is told by some
//! browsers as if it were still there.

use std::time::{Duration, Instant};

/// What a program tells about one thing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Thing {
    /// As `? tree` has it.
    pub role: String,
    pub name: String,
    /// x, y, width, height
    pub frame: [f64; 4],
}

/// Where a click goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// To the element that is meant, as far as anybody can tell.
    Meant,
    /// Only to something that this is in. The text of a button can let clicks through to it. But
    /// between the lines of a link there is only the paragraph.
    Around,
    /// To this, as an error calls it.
    Other(String),
}

/// The page itself, or one within it.
const PAGE: &str = "WebArea";
/// How long a browser takes to ask its page, if that has nothing else to do.
const GUESSES: Duration = Duration::from_millis(40);
const TELLS: Duration = Duration::from_millis(200);
/// Too small to be hit for sure. A page makes a real checkbox so small when it draws its own.
const TINY: f64 = 4.0;

impl Thing {
    fn has(&self, (x, y): (f64, f64)) -> bool {
        let [left, top, w, h] = self.frame;
        (left..=left + w).contains(&x) && (top..=top + h).contains(&y)
    }

    /// `other` does not stick out of it.
    fn holds(&self, other: &Self) -> bool {
        let ([x, y, w, h], [ox, oy, ow, oh]) = (self.frame, other.frame);
        x <= ox && y <= oy && x + w >= ox + ow && y + h >= oy + oh
    }

    /// About as large as the page.
    fn fills(&self, page: &Self) -> bool {
        let ([_, _, w, h], [_, _, pw, ph]) = (self.frame, page.frame);
        w >= pw * 0.9 && h >= ph * 0.9
    }

    fn has_size(&self) -> bool {
        self.frame[2] > 0.0 && self.frame[3] > 0.0
    }

    fn is_dialog(&self) -> bool {
        self.role == "Dialog"
    }

    /// It takes clicks for itself.
    fn is_control(&self) -> bool {
        let controls = [
            "Button",
            "CheckBox",
            "ComboBox",
            "Link",
            "MenuButton",
            "MenuItem",
            "PopUpButton",
            "RadioButton",
            "Slider",
            "TabItem",
            "TextArea",
            "TextField",
        ];
        controls.contains(&self.role.as_str())
    }
}

/// What gets a click at `point`, when the element is meant.
///
/// `hit` is what is there, `meant` the element, each followed by what it is in, up to the window.
/// So many at the end of both are the same: `shared`.
pub fn instead(hit: &[Thing], meant: &[Thing], shared: usize, point: (f64, f64)) -> Hit {
    let (own, both) = meant.split_at(meant.len() - shared);
    let others = &hit[..hit.len() - shared];
    let Some(element) = own.first() else {
        // Or a part of it.
        return Hit::Meant;
    };
    let called = || {
        let named = others.iter().find(|it| !it.name.trim().is_empty());
        match named {
            Some(it) => format!("{} {}", it.role, short(&it.name)),
            None => "something without a name".to_owned(),
        }
    };
    // What it is in ends before that place. It could stick out, but then it would have been hit.
    let is_cut_off = own[1..].iter().any(|it| it.has_size() && !it.has(point));
    if is_cut_off {
        return Hit::Other(called());
    }
    // What the page draws for it lies in the same box, and takes no clicks for itself.
    let around = own.get(1).or(both.first());
    let is_drawn = |top: &Thing| {
        let takes_it = |it: &Thing| it.is_dialog() || it.is_control();
        around.is_none_or(|around| around.holds(top)) && !others.iter().any(takes_it)
    };
    let [_, _, w, h] = element.frame;
    if w < TINY && h < TINY && others.first().is_none_or(is_drawn) {
        return Hit::Meant;
    }
    let Some(top) = others.first() else {
        // A page gets only what nothing else gets.
        let page = both.iter().find(|it| it.role == PAGE);
        return match both[0].role == PAGE || page.is_some_and(|page| both[0].fills(page)) {
            true => Hit::Other(called()),
            false => Hit::Around,
        };
    };
    // The label over a field, for example.
    let is_it = |it: &Thing| !it.name.trim().is_empty() && it.name.trim() == element.name.trim();
    let draws_it = top.name.trim().is_empty() && element.holds(top);
    // A link can be made to get the clicks for all of a card. Its own place is smaller. That a
    // dialog gets them everywhere means that nothing else does.
    let is_elsewhere = top.has_size() && !top.has(point);
    let is_for_all = is_elsewhere && !others.iter().any(Thing::is_dialog);
    match others.iter().any(is_it) || draws_it || is_for_all {
        true => Hit::Meant,
        false => Hit::Other(called()),
    }
}

/// What Edge or Chrome says about a point, once it knows.
///
/// At first they only guess, and ask the page meanwhile. That guess goes by the frames, from the
/// page inwards, so it does not find a menu that hangs out of its bar, or see what lies on what.
/// If they say something else the next time, the page has told it.
///
/// Of entries of menus and lists, tabs and radio buttons they never tell that. Then it is still the
/// guess after `TELLS`, and what it is can be known only from what was meant. That time can pass
/// between two questions when the computer is busy, and then the browser is, too: it is asked at
/// least three times.
pub fn once_told<T>(
    ask: impl Fn() -> Option<T>,
    is_same: impl Fn(&T, &T) -> bool,
    is_meant: impl Fn(&T) -> bool,
) -> Option<T> {
    let mut guess = ask();
    let start = Instant::now();
    for asked in 2.. {
        std::thread::sleep(GUESSES);
        let now = ask();
        let is_told = match (&guess, &now) {
            (Some(guess), Some(now)) => !is_same(guess, now) || is_meant(now),
            // It was too busy to answer.
            _ => false,
        };
        if is_told || asked >= 3 && start.elapsed() > TELLS {
            return now;
        }
        guess = guess.or(now);
    }
    guess
}

/// Where Firefox has to be asked about a click at `point` on something with this `frame`. It
/// counts the line around a box that scrolls to what is in the box, but a click on that line
/// does nothing. So the same has to be there a little beside it.
pub fn near((x, y): (f64, f64), [_, _, w, h]: [f64; 4]) -> [(f64, f64); 5] {
    let aside = |size: f64| (size / 4.0).min(3.0);
    let (across, down) = (aside(w), aside(h));
    [
        (x, y),
        (x, y - down),
        (x, y + down),
        (x - across, y),
        (x + across, y),
    ]
}

/// In quotes. A name can be a whole page of text.
fn short(name: &str) -> String {
    const SHOWN: usize = 100;
    match name.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{:?}…", &name[..end]),
        None => format!("{name:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn thing(role: &str, name: &str, frame: [i32; 4]) -> Thing {
        Thing {
            role: role.into(),
            name: name.into(),
            frame: frame.map(f64::from),
        }
    }

    fn page() -> Thing {
        thing("WebArea", "Tea", [0, 100, 1000, 800])
    }

    /// `hit` and `meant` in the same page.
    fn click(hit: &[Thing], meant: &[Thing], point: (i32, i32)) -> Hit {
        let with_page = |it: &[Thing]| [it, &[page()]].concat();
        let point = (point.0.into(), point.1.into());
        instead(&with_page(hit), &with_page(meant), 1, point)
    }

    const AT: (i32, i32) = (140, 312);

    fn save() -> Thing {
        thing("Button", "Save", [100, 300, 80, 24])
    }

    #[test]
    fn a_part_of_it_is_it() {
        let text = thing("Text", "Save", [120, 304, 40, 16]);
        let line = [text, save(), page()];
        assert_eq!(instead(&line, &line[1..], 2, (140.0, 312.0)), Hit::Meant);
        assert_eq!(
            instead(&line[1..], &line[1..], 2, (140.0, 312.0)),
            Hit::Meant
        );
    }

    #[test]
    fn what_lies_on_it_gets_the_click() {
        let ask = [
            thing("Text", "", [90, 290, 200, 60]),
            thing("Group", "Cookies", [0, 280, 1000, 200]),
        ];
        let by = Hit::Other("Group \"Cookies\"".to_owned());
        assert_eq!(click(&ask, &[save()], AT), by);
        let nameless = [thing("Group", "", [0, 280, 1000, 200])];
        let by = Hit::Other("something without a name".to_owned());
        assert_eq!(click(&nameless, &[save()], AT), by);
        // Nothing but the page is there.
        assert_eq!(click(&[], &[save()], AT), by);
    }

    #[test]
    fn what_is_scrolled_out_of_a_box_gets_no_click() {
        // Another one that is called so is in its place.
        let below = [thing("Button", "Save", [90, 300, 100, 24])];
        let list = thing("List", "", [90, 200, 300, 60]);
        let by = Hit::Other("Button \"Save\"".to_owned());
        assert_eq!(click(&below, &[save(), list.clone()], AT), by);
        // Or what the box is in.
        let card = thing("Group", "Card", [80, 190, 320, 300]);
        let meant = [save(), list, card.clone(), page()];
        let hit = [card, page()];
        let by = Hit::Other("something without a name".to_owned());
        assert_eq!(instead(&hit, &meant, 2, (140.0, 312.0)), by);
        // Some are told without a size.
        let odd = thing("List", "", [0, 0, 0, 0]);
        let same = [thing("Text", "Save", [100, 300, 80, 24])];
        assert_eq!(click(&same, &[save(), odd], AT), Hit::Meant);
    }

    #[test]
    fn a_guess_is_not_the_answer() {
        let after = |answers: &[Option<i32>], meant| {
            let asked = Cell::new(0);
            let ask = || {
                let at = asked.replace(asked.get() + 1);
                answers[at.min(answers.len() - 1)]
            };
            let told = once_told(ask, |a, b| a == b, |it| *it == meant);
            (told, asked.get())
        };
        // The guess was right.
        assert_eq!(after(&[Some(1)], 1), (Some(1), 2));
        assert_eq!(after(&[Some(1), Some(2)], 2), (Some(2), 2));
        // A slow page.
        assert_eq!(after(&[Some(1), Some(1), Some(2)], 3), (Some(2), 3));
        // A busy one.
        assert_eq!(after(&[None, Some(1), Some(2)], 2), (Some(2), 3));
        let (told, asked) = after(&[None], 3);
        assert_eq!(told, None);
        assert!((3..9).contains(&asked), "{asked}");
        let (told, asked) = after(&[Some(1)], 3);
        assert_eq!(told, Some(1));
        assert!((3..9).contains(&asked), "{asked}");
    }

    #[test]
    fn a_text_can_let_clicks_through() {
        let card = thing("Group", "", [80, 190, 320, 300]);
        let meant = [thing("Text", "Title", [100, 300, 80, 24]), card.clone()];
        let line = |it: &[Thing]| [it, &[page()]].concat();
        let point = (140.0, 312.0);
        assert_eq!(
            instead(&line(&[card]), &line(&meant), 2, point),
            Hit::Around
        );
        // But what holds the whole page gets only what is meant for nothing.
        let all = thing("Group", "", [0, 100, 1000, 790]);
        let meant = [thing("Text", "Title", [100, 300, 80, 24]), all.clone()];
        let hit = instead(&line(&[all]), &line(&meant), 2, point);
        assert!(matches!(hit, Hit::Other(_)), "{hit:?}");
    }

    #[test]
    fn a_page_can_draw_something_on_what_it_means() {
        let label = [thing("Text", " Save", [100, 300, 60, 24])];
        assert_eq!(click(&label, &[save()], AT), Hit::Meant);
        let picture = [thing("Image", "", [130, 302, 20, 20])];
        assert_eq!(click(&picture, &[save()], AT), Hit::Meant);
        let tiny = thing("CheckBox", "Stars", [140, 312, 1, 1]);
        let drawn = [thing("Group", "Settings", [100, 300, 80, 24])];
        assert_eq!(click(&drawn, std::slice::from_ref(&tiny), AT), Hit::Meant);
        let label = thing("Group", "", [90, 290, 120, 40]);
        let text = [thing("Text", " Stars", [100, 300, 80, 24])];
        assert_eq!(click(&text, &[tiny.clone(), label.clone()], AT), Hit::Meant);
        // What lies on both of them gets the click.
        for over in [
            thing("Button", "Accept all", [100, 300, 80, 24]),
            thing("Dialog", "Cookies", [100, 300, 80, 24]),
            thing("Group", "Menu", [0, 280, 900, 100]),
        ] {
            let hit = click(
                std::slice::from_ref(&over),
                &[tiny.clone(), label.clone()],
                AT,
            );
            assert!(matches!(hit, Hit::Other(_)), "{over:?}: {hit:?}");
        }
        // But this one is only cut off by the edge of the window.
        let rest = thing("Button", "Save", [100, 311, 80, 3]);
        let by = Hit::Other("Group \"Settings\"".to_owned());
        assert_eq!(click(&drawn, &[rest], AT), by);
    }

    #[test]
    fn a_link_can_be_for_a_whole_card() {
        let link = thing("Link", "Read more", [100, 500, 80, 24]);
        assert_eq!(
            click(std::slice::from_ref(&link), &[save()], AT),
            Hit::Meant
        );
        let dialog = thing("Dialog", "Sure?", [300, 400, 200, 100]);
        let by = Hit::Other("Dialog \"Sure?\"".to_owned());
        assert_eq!(click(std::slice::from_ref(&dialog), &[save()], AT), by);
        let by = Hit::Other("Link \"Read more\"".to_owned());
        assert_eq!(click(&[link, dialog], &[save()], AT), by);
        // Nobody knows where that is.
        let nowhere = [thing("Group", "Cookies", [0; 4])];
        let by = Hit::Other("Group \"Cookies\"".to_owned());
        assert_eq!(click(&nowhere, &[save()], AT), by);
    }
}
