//! What is in the window, as clx has told it in one look, and which of it a script means.

use crate::clock::Instant;
use crate::code::Code;
use crate::compose::plain;
use crate::json::{four, Json, Object};
use crate::place::clicked_part;
use crate::run::Refusal;
use crate::script::{
    is_alike, is_input, quoted, quoted_whole, Condition, Fact, Near, Pattern, State, Target, Which,
    INPUTBOX,
};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::hash::Hash;

/// `find` prints so much of a long name or value, and a star for the rest.
const SHOWN: usize = 200;
/// How many elements an error names.
const NAMED: usize = 6;
/// So many entries an error names.
const ENTRIES: usize = 20;
/// Two things that touch can overlap by so much,
const TOUCH: i64 = 3;
/// and the text over a field can begin so far before it.
const INDENT: i64 = 20;
/// Holds its entries openly: a click opens nothing, and would hit one of them.
pub const HOLDS: [&str; 13] = [
    "Browser",
    "Dialog",
    "Grid",
    "List",
    "Menu",
    "MenuBar",
    "Outline",
    "RadioGroup",
    "Sheet",
    "TabGroup",
    "Table",
    "Toolbar",
    "WebArea",
];
/// The text on one of these is a part of it. On a link as well, but a link can be a whole card.
const CONTROLS: [&str; 9] = [
    "Button",
    "CheckBox",
    "Link",
    "MenuButton",
    "MenuItem",
    "PopUpButton",
    "RadioButton",
    "Switch",
    "TabItem",
];
/// What these have in them belongs together, whatever else lies at the same height.
const ROWS: [&str; 3] = ["ListItem", "Row", "TreeItem"];
const OLD: &str = "the clx that runs does not tell states such as on, ascending or focused; \
                   update CapsLockX";

/// How a condition turned out.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Yes,
    /// And what there is instead.
    No(Refusal),
    /// Cannot be told. If its code [`may_pass`](Code::may_pass), maybe later.
    Unclear(Refusal),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub role: String,
    pub name: String,
    /// The name goes on, but clx tells only so much of it.
    pub more: bool,
    /// x, y, width, height
    pub frame: [i64; 4],
    pub value: Option<String>,
    /// How many characters the value has, if clx tells only the first of them.
    pub length: Option<usize>,
    pub sort: Option<String>,
    pub disabled: bool,
    pub focused: bool,
    pub secret: bool,
    /// Another window lies on its middle,
    pub covered: bool,
    /// and this is what it is called.
    pub by: Option<String>,
    /// It belongs to the same program.
    pub by_its_own: bool,
    /// Marked, as a row or a file can be, or not. `None`: it cannot be.
    pub selected: Option<bool>,
    /// Scrolled out of view.
    pub out: bool,
    /// The part of the window where it would be seen.
    pub view: Option<[i64; 4]>,
    /// What can be seen of the page that it is in, if it is in one.
    pub page: Option<[i64; 4]>,
    /// The id of that page, if it is not complete yet, or has only just come.
    pub loads: Option<String>,
    /// In the menu bar at the top of a Mac.
    pub in_menu_bar: bool,
    /// The same in every look, for the same thing.
    pub id: Option<String>,
    /// Where a click gets to it, if its middle is something else.
    pub at: Option<(i64, i64)>,
    /// Among those with the same role and name that can be seen, from 1. 0 if it is alone.
    pub nth: usize,
    /// Its place in what clx tells, and that of the first one after it that is not in it.
    place: (usize, usize),
    pub seen: Seen,
}

/// How it was seen. Something is the same whatever that was.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    /// When the look began that has told it.
    pub since: Instant,
    /// Something else is told to be in the same place.
    pub is_crowded: bool,
}

impl PartialEq for Seen {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// As a script can name it, and what it is like.
impl std::fmt::Display for Element {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}{}", self.call(), Like(self))
    }
}

/// How something in a row lies to what the line names.
struct Beside {
    /// Which one it is among those that are asked about.
    at: usize,
    /// The innermost row or list entry that both are in, by its place in `tree`.
    row: Option<usize>,
    /// The innermost thing that both are in.
    whole: Option<usize>,
    /// One lies on what the other is in, and is no part of that.
    is_on_it: bool,
}

/// What an element is like, as an [`Element`] is written after its name.
struct Like<'a>(&'a Element);

impl std::fmt::Display for Like<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Like(it) = self;
        if let Some(sort) = &it.sort {
            write!(f, " {sort}")?;
        }
        if let Some(value) = &it.value {
            match it.switch() {
                Some(state) => write!(f, " {state}")?,
                None => write!(f, " value {}", shortened(value, quoted_whole))?,
            }
        }
        if it.is_marked() {
            write!(f, " selected")?;
        }
        if it.disabled {
            write!(f, " disabled")?;
        }
        if it.focused {
            write!(f, " focused")?;
        }
        Ok(())
    }
}

/// How many characters of it `shortened` leaves out.
fn cut_off(text: &str) -> usize {
    text.chars().count().saturating_sub(SHOWN)
}

/// A text as a line can have it. A long one gets a star for its end, and still means the same.
pub fn shortened(text: &str, quoted: fn(&str) -> String) -> String {
    match text.char_indices().nth(SHOWN) {
        Some((end, _)) => {
            let start = quoted(&text[..end]);
            format!("{}*\"", start.strip_suffix('"').unwrap_or(&start))
        }
        None => quoted(text),
    }
}

impl Element {
    /// `x` and `y` are where a click on it goes, as `m` and `find` have it.
    pub fn json(&self) -> String {
        let mut json = Object::new()
            .text("role", &self.role)
            .text("name", &self.name);
        // Out there nobody can click it, and not every program tells where it is.
        if !self.out {
            let (x, y) = self.point();
            json = json.raw("x", x).raw("y", y);
            json = json.raw("frame", four(&self.frame));
        }
        if self.nth > 0 {
            json = json.raw("nth", self.nth);
        }
        match (self.switch(), &self.value) {
            (Some(State::Mixed), _) => json = json.raw("mixed", true),
            (Some(state), _) => json = json.raw("on", state == State::On),
            (None, Some(value)) => json = json.text("value", value),
            (None, None) => {}
        }
        if let Some(sort) = &self.sort {
            json = json.text("sort", sort);
        }
        json = json
            .flag("selected", self.is_marked())
            .flag("disabled", self.disabled)
            .flag("focused", self.focused)
            .flag("secret", self.secret)
            .flag("covered", self.covered)
            .flag("out_of_view", self.out);
        match &self.by {
            Some(name) => json.text("by", name).end(),
            None => json.end(),
        }
    }

    fn read(item: &Json, seen: Seen) -> Option<Self> {
        let text = |key| item.get(key).and_then(Json::text).map(str::to_owned);
        let whole = |key| item.get(key).and_then(Json::number).map(|n| n as i64);
        let is = |key| item.get(key) == Some(&Json::Bool(true));
        let view: Option<Vec<i64>> = match item.get("view") {
            Some(Json::List(view)) => {
                let numbers = view.iter().map(|n| Json::number(n).map(|n| n as i64));
                numbers.collect()
            }
            _ => None,
        };
        Some(Self {
            role: match text("role")?.as_str() {
                "StaticText" => "Text".into(),
                role => role.into(),
            },
            // `text` of a field can be what is in it.
            name: text("label").or(text("text"))?,
            more: is("more"),
            frame: [whole("x")?, whole("y")?, whole("w")?, whole("h")?],
            value: text("value"),
            length: whole("length").map(|n| n as usize),
            sort: text("sort"),
            disabled: item.get("enabled") == Some(&Json::Bool(false)),
            focused: is("focused"),
            secret: is("secret"),
            covered: is("covered"),
            by: text("by"),
            by_its_own: is("own"),
            selected: match item.get("selected") {
                Some(Json::Bool(yes)) => Some(*yes),
                _ => None,
            },
            out: is("out"),
            view: view.and_then(|view| view.try_into().ok()),
            page: None,
            loads: text("id").filter(|_| is("loading") || is("new")),
            in_menu_bar: is("menu_bar"),
            id: text("id"),
            at: None,
            nth: 0,
            place: (0, 0),
            seen,
        })
    }

    /// How a script can name it.
    pub fn call(&self) -> String {
        let mut name = format!("{} {}", self.role, shortened(&self.name, quoted));
        if self.nth > 0 {
            let _ = write!(name, " #{}", self.nth);
        }
        name
    }

    /// What it holds, whether it is on, or else what it is called.
    pub fn content(&self) -> Result<String, String> {
        // Only some have a mark, and that is no word for those that have none.
        if self.role == "MenuItem" {
            return Ok(self.name.clone());
        }
        // A tab can tell that it is the open one only by being marked. A row is just a row.
        let is_choice = || ["RadioButton", "TabItem", "Switch"].contains(&self.role.as_str());
        if let Some(state) = self
            .switch()
            .or_else(|| self.is_on().filter(|_| is_choice()))
        {
            return Ok(state.to_string());
        }
        let (text, is_cut) = match &self.value {
            Some(value) => (value, self.length.is_some()),
            // An empty field has no value, and its name is only its label.
            None if is_input(&self.role) => return Ok(String::new()),
            None => (&self.name, self.more),
        };
        match is_cut {
            false => Ok(text.to_owned()),
            true => Err(format!(
                "holds more than the {} characters that clx tells of a text, so it was not read",
                text.chars().count()
            )),
        }
    }

    /// What a field holds.
    pub fn text(&self) -> &str {
        self.value.as_deref().unwrap_or_default()
    }

    /// The middle of one is within the height of the other.
    fn in_row_of(&self, other: &Self) -> bool {
        let covers = |a: &Self, b: &Self| {
            let [_, y, _, h] = a.frame;
            (y..=y + h).contains(&b.centre().1)
        };
        covers(self, other) || covers(other, self)
    }

    pub fn centre(&self) -> (i64, i64) {
        let [x, y, w, h] = self.frame;
        (x + w / 2, y + h / 2)
    }

    /// Where a click on it goes.
    pub fn point(&self) -> (i64, i64) {
        let [x, y, w, h] = clicked_part(&self.role, self.frame);
        self.at.unwrap_or((x + w / 2, y + h / 2))
    }

    /// Where a link is that goes on in the next line. It begins somewhere in the first and
    /// ends somewhere in the last, so what is in the middle of its frame can be other words.
    pub fn corners(&self) -> [(i64, i64); 4] {
        let [x, y, w, h] = self.frame;
        let (across, down) = ((w / 4).min(8), (h / 4).min(10));
        let (left, right) = (x + across, x + w - across);
        let (top, bottom) = (y + down, y + h - down);
        [(right, top), (left, bottom), (left, top), (right, bottom)]
    }

    /// `other` lies within it, or in the same place.
    fn holds(&self, other: &Self) -> bool {
        let ([x, y, w, h], [ox, oy, ow, oh]) = (self.frame, other.frame);
        x <= ox && y <= oy && x + w >= ox + ow && y + h >= oy + oh
    }

    fn has(&self, (x, y): (i64, i64)) -> bool {
        is_in(self.frame, (x, y))
    }

    /// Something that lies all around `other`, such as a picture behind it, is in no row with it. But
    /// a heading or a cell is as wide as it can be, and that says nothing.
    fn surrounds(&self, other: &Self) -> bool {
        self.holds(other) && (self.frame == other.frame || !is_alike("Text", &self.role))
    }

    fn is_part_of(&self, whole: &Self) -> bool {
        (whole.place.0 + 1..whole.place.1).contains(&self.place.0)
    }

    /// Of a cell with a link in it, and so on, the name says only what is in it. A button can be
    /// larger than its cell.
    fn is_called_by(&self, part: &Self) -> bool {
        let ((x, y), [left, top, w, h]) = (part.centre(), self.frame);
        part.is_part_of(self)
            && is_alike("Text", &self.role)
            && (left..=left + w).contains(&x)
            && (top..=top + h).contains(&y)
    }

    /// If both have the same name, they are the same, and `other` is the inner one.
    fn is_around(&self, other: &Self) -> bool {
        // Entries that are out of view can all be told without a place.
        let has_size = self.frame[2] > 0 && self.frame[3] > 0;
        self.is_called_by(other) || has_size && !other.is_called_by(self) && self.holds(other)
    }

    /// Both are called the same, and are one thing that is told twice, such as a button and the text
    /// on it. But an entry in another one is one more, as a folder in a folder is. So is a button
    /// without a name on another one.
    fn is_twice(&self, inner: &Self) -> bool {
        let is_free = || self.called().is_empty() && !HOLDS.contains(&self.role.as_str());
        let can_be_two = self.role != "Group" && (self.is_entry() || is_free());
        if self.role != inner.role || !can_be_two {
            return self.is_around(inner);
        }
        let mut ends = self.frame.iter().zip(inner.frame);
        !self.out && self.is_around(inner) && ends.all(|(a, b)| (a - b).abs() < 3)
    }

    /// The text beside a checkbox says no more than that one is called.
    fn is_label_of(&self, switch: &Self) -> bool {
        self.role == "Text"
            && switch.is_switch()
            && self.called() == switch.called()
            && self.in_row_of(switch)
    }

    /// The places of both can be compared. Of what is out of view a place is told all the same, and
    /// there something else can be seen. But the edge of the view can go through a row, and a row
    /// can go on beside it.
    fn is_on_one_plane(&self, other: &Self) -> bool {
        let hidden = |e: &Self| e.view.filter(|_| e.out);
        // If not, a box within the window has scrolled it away, and nobody knows where that is.
        let is_beyond = |e: &Self, view| !is_in(view, e.centre());
        match (hidden(self), hidden(other)) {
            (None, None) => true,
            (Some(view), None) => is_beyond(self, view) && is_in(view, other.centre()),
            (None, Some(view)) => is_beyond(other, view) && is_in(view, self.centre()),
            (Some(mine), Some(its)) => {
                (mine[1], mine[3]) == (its[1], its[3])
                    && is_beyond(self, mine) == is_beyond(other, its)
            }
        }
    }

    /// On a page the spaces around a text only keep it apart from others.
    fn called(&self) -> &str {
        self.name.trim()
    }

    fn kind(&self) -> (&str, &str) {
        (&self.role, self.called())
    }

    fn only_name(&self) -> Option<(&str, &str)> {
        let name = self.called();
        (!name.is_empty()).then_some(("", name))
    }

    pub fn same_name(&self, other: &Self) -> bool {
        self.kind() == other.kind()
    }

    /// In the same place, or as good as that.
    pub fn is_at(&self, other: &Self) -> bool {
        let ((x, y), (other_x, other_y)) = (self.centre(), other.centre());
        (x - other_x).abs() < 3 && (y - other_y).abs() < 3
    }

    /// clx itself says that it is the same, or one lies on the other: a list into which one can
    /// also type often has a field in it.
    pub fn is_one(&self, other: &Self) -> bool {
        self.id.is_some() && self.id == other.id || crosses(self.frame, other.frame)
    }

    /// The very same, in this look or in another one.
    fn is_same(&self, other: &Self) -> bool {
        match &self.id {
            Some(id) => Some(id) == other.id.as_ref(),
            None => self.same_name(other) && self.frame == other.frame,
        }
    }

    fn has_role(&self, role: &str) -> bool {
        match role {
            _ if role.eq_ignore_ascii_case("StaticText") => self.role == "Text",
            _ if role.eq_ignore_ascii_case(INPUTBOX) => is_input(&self.role),
            _ => role.eq_ignore_ascii_case(&self.role),
        }
    }

    /// Has the role and the name.
    fn is_meant_by(&self, target: &Target) -> bool {
        let role = match &target.role {
            Some(role) => self.has_role(role),
            // Nobody means the window itself, or a menu, with only a name.
            None => target.name.is_none() || self.role != "WindowButton" && !self.in_menu_bar,
        };
        role && target.name.as_ref().is_none_or(|n| n.matches(&self.name))
    }

    /// Has the name, and a role that others give to the same thing.
    fn is_like(&self, target: &Target) -> bool {
        let (Some(role), Some(name)) = (&target.role, &target.name) else {
            return false;
        };
        !self.in_menu_bar && is_alike(role, &self.role) && name.matches(&self.name)
    }

    /// The program gives it no name, or only what is chosen in it, and people expect one in
    /// front of it or over it. The text of a checkbox is behind it, where the next one begins.
    fn needs_label(&self) -> bool {
        let others = ["PopUpButton", "Slider", "Incrementor"];
        let is_nameless = self.name.is_empty() || self.value.as_ref() == Some(&self.name);
        is_nameless && (is_input(&self.role) || others.contains(&self.role.as_str()))
    }

    /// Of a list, a menu or a tree.
    fn is_entry(&self) -> bool {
        let entries = ["MenuItem", "ListItem", "TreeItem", "Row", "Cell", "Option"];
        entries.contains(&self.role.as_str())
    }

    fn is_switch(&self) -> bool {
        ["CheckBox", "RadioButton", "Switch"].contains(&self.role.as_str())
    }

    fn is_control(&self) -> bool {
        CONTROLS.contains(&self.role.as_str())
    }

    /// The same, or one of several of which one is on.
    fn is_choice(&self) -> bool {
        self.is_entry() || ["RadioButton", "TabItem"].contains(&self.role.as_str())
    }

    /// A group that is called as something in it, a cell with only a button in it, a text or a
    /// cell on something that is called so, or a control without a name in the place of one that
    /// has a name.
    fn says_nothing_new(&self, all: &[Self], alike: &[&Self]) -> bool {
        let others = || all.iter().filter(|other| !std::ptr::eq(*other, self));
        let mut alike = alike.iter().filter(|other| !std::ptr::eq(**other, self));
        let says_more = |e: &Self| {
            self.disabled && !e.disabled
                || self.focused && !e.focused
                || self.is_marked() && !e.is_marked()
                || self.sort.is_some() && e.sort.is_none()
        };
        let is_of_control = |e: &&&Self| {
            let is_control = e.role == "Link" || !is_alike("Text", &e.role) && e.role != "Group";
            is_control && self.is_called_by(e) && !says_more(e)
        };
        match self.role.as_str() {
            "Group" => alike.any(|e| self.holds(e)),
            _ if !self.name.is_empty() && alike.clone().any(|e| is_of_control(&e)) => true,
            "Text" | "Cell" if !self.name.is_empty() => alike.any(|e| {
                let is_plain = matches!(e.role.as_str(), "Text" | "Group");
                self.is_label_of(e) || !is_plain && !says_more(e) && e.is_around(self)
            }),
            _ if self.name.is_empty() && self.value.is_none() && !self.focused => {
                let here = self.centre();
                others().any(|e| {
                    let there = e.centre();
                    e.role == self.role
                        && !e.name.is_empty()
                        && (here.0 - there.0).abs() < 3
                        && (here.1 - there.1).abs() < 3
                })
            }
            _ => false,
        }
    }

    /// On, off, or mixed: a checkbox for several things that are not all the same.
    fn switch(&self) -> Option<State> {
        // On Windows a button can stay pressed, and a tab can be the open one.
        let can = [
            "DisclosureTriangle",
            "CheckBox",
            "RadioButton",
            "Switch",
            "MenuItem",
            "Button",
            "TabItem",
        ];
        let can = can.contains(&self.role.as_str());
        match self.value.as_deref() {
            Some("1") if can => Some(State::On),
            Some("0") if can => Some(State::Off),
            Some("2") if self.role == "CheckBox" => Some(State::Mixed),
            _ => None,
        }
    }

    /// The same, and for what can be marked, whether it is. That is how some switches look.
    pub fn is_on(&self) -> Option<State> {
        // Only those with a mark tell about it.
        let unmarked = || (self.role == "MenuItem").then_some(State::Off);
        let marked = self.selected.map(State::switched);
        self.switch().or(marked).or_else(unmarked)
    }

    /// Why there is neither on nor off.
    pub fn no_switch(&self) -> &'static str {
        match self.role.as_str() {
            "CheckBox" | "RadioButton" | "Switch" | "TabItem" => {
                "does not tell whether it is on. `click` can still work"
            }
            _ => "is nothing that can be on or off",
        }
    }

    /// Marked, and not told by on or off already.
    fn is_marked(&self) -> bool {
        self.selected == Some(true) && self.switch().is_none()
    }

    /// It stands at this entry.
    pub fn shows(&self, entry: &Pattern) -> bool {
        entry.matches(self.value.as_ref().unwrap_or(&self.name))
    }

    /// `Err` if it has nothing of that kind.
    fn is(&self, state: &State) -> Result<bool, Refusal> {
        let sort = self.sort.as_deref();
        Ok(match state {
            State::On | State::Off | State::Mixed => match self.is_on() {
                Some(now) => now == *state,
                None => {
                    let why = format!("{self} {}", self.no_switch());
                    return Err(Refusal::new(Code::NotSupported, why));
                }
            },
            State::Selected => match self.selected.map(State::switched).or(self.switch()) {
                Some(now) => now == State::On,
                None => {
                    let why = format!("{self} does not tell whether it is selected");
                    return Err(Refusal::new(Code::NotSupported, why));
                }
            },
            State::Ascending => sort == Some("ascending"),
            State::Descending => sort == Some("descending"),
            State::Enabled => !self.disabled,
            State::Disabled => self.disabled,
            State::Focused => self.focused,
            State::Value(pattern) => match &self.value {
                Some(value) if pattern.matches(value) && self.length.is_none() => true,
                Some(value) if self.length.is_some() && pattern.could_match(value) => {
                    let why = format!(
                        "{} holds more than the {} characters that clx tells of a text",
                        self.call(),
                        value.chars().count()
                    );
                    return Err(Refusal::new(Code::Unclear, why));
                }
                Some(_) => false,
                None if self.secret => {
                    let why = format!("{self} is a password field");
                    return Err(Refusal::new(Code::Refused, why));
                }
                // Its name is only its label.
                None if is_input(&self.role) => pattern.matches(""),
                // Without a title, its value is what it is called by.
                None => pattern.matches(&self.name),
            },
        })
    }
}

/// Said of a page that is not complete yet.
const LOADING: &str = "the page is still loading, so there can be more in a moment";

/// Where something has to be.
struct Spot<'a> {
    /// In the row of one of these, and of one of those.
    beside: Vec<Vec<Element>>,
    /// It is one of these.
    within: Option<Vec<&'a Element>>,
}

#[derive(Debug, Clone)]
pub struct View {
    pub app: String,
    /// Other names of it: in the Finder and in its menu bar a program can be called differently.
    pub also: Vec<String>,
    pub window: String,
    /// Not all of it was read.
    pub truncated: bool,
    /// It has what is out of view as well.
    pub beyond: bool,
    /// clx is new enough to tell what is on, sorted, disabled.
    pub states: bool,
    /// The program will tell more about what is on in a moment.
    pub waking: bool,
    /// A browser has not told about its page yet.
    pub lacks_page: bool,
    /// The page in the window is not complete yet.
    pub loading: bool,
    /// A page has only just come. What is clicked or typed there now can be lost.
    pub is_new: bool,
    pub elements: Vec<Element>,
    /// All as clx tells it, each with how deep it lies: what follows and lies deeper is part
    /// of it.
    pub tree: Vec<(i64, Element)>,
    /// Where each of them is in there, by its id.
    pub places: HashMap<String, usize>,
    /// What each of them is directly in.
    up: Vec<Option<usize>>,
}

impl View {
    /// `start`: when clx was asked for it.
    pub fn read(tree: &str, start: Instant) -> Option<Self> {
        let tree = Json::parse(tree)?;
        let yes = |key| tree.get(key) == Some(&Json::Bool(true));
        let Json::List(items) = tree.get("items")? else {
            return None;
        };
        let depth = |item: &Json| item.get("depth").and_then(Json::number).unwrap_or(0.0);
        let seen = Seen {
            since: start,
            is_crowded: false,
        };
        let all = items
            .iter()
            .filter_map(|item| Some((depth(item) as i64, Element::read(item, seen)?)));
        let mut all: Vec<(i64, Element)> = all.collect();
        // Those that the walk is in, with how deep they lie.
        let mut pages: Vec<(i64, [i64; 4], Option<String>)> = Vec::new();
        // Those that have what follows in them.
        let mut open: Vec<usize> = Vec::new();
        let mut up = Vec::with_capacity(all.len());
        for at in 0..all.len() {
            while let Some(whole) = open.pop_if(|whole| all[*whole].0 >= all[at].0) {
                all[whole].1.place.1 = at;
            }
            all[at].1.place = (at, all.len());
            up.push(open.last().copied());
            open.push(at);
        }
        for (depth, element) in &mut all {
            pages.retain(|(above, ..)| above < depth);
            let page = pages.last();
            element.page = page.map(|(_, frame, _)| *frame);
            if element.role == "WebArea" {
                pages.push((*depth, element.frame, element.loads.clone()));
            } else {
                element.loads = page.and_then(|(.., loads)| loads.clone());
            }
        }
        let is = |item: &Json, key| item.get(key) == Some(&Json::Bool(true));
        let is_page = |item: &&Json| item.get("role").and_then(Json::text) == Some("WebArea");
        let loading = items
            .iter()
            .find(is_page)
            .is_some_and(|page| is(page, "loading"));
        let mut elements: Vec<Element> = all.iter().map(|(_, element)| element.clone()).collect();
        merge(&mut elements, |e| Some(e.kind()));
        in_reading_order(&mut elements);
        number(&mut elements);
        let also = match tree.get("also") {
            Some(Json::List(names)) => &names[..],
            _ => &[],
        };
        let place = |(at, (_, element)): (usize, &(i64, Element))| Some((element.id.clone()?, at));
        Some(Self {
            app: tree.get("app")?.text()?.to_owned(),
            also: also
                .iter()
                .flat_map(Json::text)
                .map(str::to_owned)
                .collect(),
            window: tree.get("window")?.text()?.to_owned(),
            truncated: yes("truncated"),
            beyond: false,
            states: yes("states"),
            waking: yes("waking"),
            lacks_page: yes("lacks_page"),
            loading,
            is_new: items.iter().any(|item| is(item, "new")),
            elements,
            places: all.iter().enumerate().filter_map(place).collect(),
            tree: all,
            up,
        })
    }

    pub fn place(&self) -> String {
        format!("app {}, window {}", quoted(&self.app), quoted(&self.window))
    }

    /// All that match, without a look at `#n`, from top to bottom. Each knows its number among
    /// those that are called so in the same line.
    pub fn all(&self, target: &Target) -> Result<Vec<Element>, Refusal> {
        if target.beside.is_empty() && target.within.is_none() {
            return Ok(self.matching(target, |_| {}));
        }
        let spot = self.spot(target)?;
        let as_text = target.is_text();
        let mut found = self.matching(target, |found| self.keep_only(found, &spot, as_text));
        let mut alike: HashMap<(String, String), Vec<Element>> = HashMap::new();
        for element in found.iter_mut().filter(|element| !element.out) {
            let (role, name) = element.kind();
            let same = alike.entry((role.to_owned(), name.to_owned()));
            let same = same.or_insert_with(|| {
                let same = |e: &&Element| !e.out && e.same_name(element);
                let mut same: Vec<_> = self.elements.iter().filter(same).cloned().collect();
                in_reading_order(&mut same);
                self.keep_only(&mut same, &spot, as_text);
                same
            });
            let place = same.iter().position(|e| e.is_same(element));
            element.nth = place
                .filter(|_| same.len() > 1)
                .map_or(0, |place| place + 1);
        }
        Ok(found)
    }

    /// Where `target` says that it is.
    fn spot(&self, target: &Target) -> Result<Spot<'_>, Refusal> {
        let anchors = |anchor: &Target| {
            let anchors = match anchor.nth {
                Some(_) => vec![self.only(anchor)?],
                None => self.all(anchor)?,
            };
            match anchors.is_empty() {
                true => Err(self.missing(anchor)),
                false => Ok(anchors),
            }
        };
        let within = |whole: &Target| self.parts_of(whole);
        Ok(Spot {
            beside: target
                .beside
                .iter()
                .map(anchors)
                .collect::<Result<_, _>>()?,
            within: target.within.as_deref().map(within).transpose()?,
        })
    }

    /// Leaves those of `found` that are in the row and in the thing that `spot` tells. `as_text`: a
    /// text is asked for.
    fn keep_only(&self, found: &mut Vec<Element>, spot: &Spot, as_text: bool) {
        for anchors in &spot.beside {
            // Of several that are called so, it need not be told which one: there can be only
            // one that has this beside it.
            let mut in_row = HashSet::new();
            for anchor in anchors {
                let all = found.iter().enumerate();
                let beside = all.filter_map(|(at, e)| self.beside(at, e, anchor, as_text));
                let mut beside: Vec<Beside> = beside.collect();
                // What is in the same entry of a list or row of a table is meant, and not what
                // another part of the window has at the same height.
                let row = beside.iter().filter_map(|it| it.row).max();
                beside.retain(|it| it.row == row);
                // Something that lies on the row, such as a line that stays where it is, is not in
                // it if there is something that belongs to it more closely.
                let rest = beside.iter().filter(|it| !it.is_on_it);
                let closest = rest.map(|it| it.whole).max().flatten();
                beside.retain(|it| !it.is_on_it || it.whole >= closest);
                in_row.extend(beside.iter().map(|it| it.at));
            }
            let mut at = 0..;
            found.retain(|_| at.next().is_some_and(|at| in_row.contains(&at)));
        }
        if let Some(parts) = &spot.within {
            let known: HashSet<&str> = parts.iter().filter_map(|e| e.id.as_deref()).collect();
            found.retain(|e| match &e.id {
                Some(id) => known.contains(id.as_str()),
                None => parts.iter().any(|part| part.is_same(e)),
            });
        }
    }

    /// Where all that `element` is part of is in `tree`, from the inside out, and first itself.
    fn line_of(&self, element: &Element) -> Vec<usize> {
        let above = |at: &usize| self.up.get(*at).copied().flatten();
        std::iter::successors(Some(element.place.0), above).collect()
    }

    fn is_row(&self, at: usize) -> bool {
        ROWS.contains(&self.tree[at].1.role.as_str())
    }

    /// How `e` is beside `anchor`, if it is: at the same height, and not what `anchor` is in, such as
    /// the whole list. A tab of the browser is not beside something on the page.
    fn beside(&self, at: usize, e: &Element, anchor: &Element, as_text: bool) -> Option<Beside> {
        if !e.in_row_of(anchor) || e.page.is_some() != anchor.page.is_some() || e.is_same(anchor) {
            return None;
        }
        let (mine, its) = (self.line_of(e), self.line_of(anchor));
        let both: Vec<usize> = mine.iter().filter(|at| its.contains(at)).copied().collect();
        let row = both.iter().find(|at| self.is_row(**at)).copied();
        let mut beside = Beside {
            at,
            row,
            whole: both.first().copied(),
            is_on_it: false,
        };
        if e.is_part_of(anchor) {
            // Nobody has to know whether an entry is called so or a text in it. But what is in an
            // entry of that one is in another row.
            let nearest = mine.iter().find(|at| self.is_row(**at));
            let is_its = nearest.is_none_or(|row| *row <= anchor.place.0);
            return (anchor.is_entry() && is_its).then_some(beside);
        }
        if anchor.is_part_of(e) {
            // Windows tells no text in an entry that is called the same.
            return (as_text && e.is_entry() && !self.has_other_texts(e)).then_some(beside);
        }
        if e.surrounds(anchor) || anchor.surrounds(e) {
            return None;
        }
        if row.is_none() && !e.is_on_one_plane(anchor) {
            return None;
        }
        beside.is_on_it = match (
            self.lies_on(e, &mine, &its),
            self.lies_on(anchor, &its, &mine),
        ) {
            (None, None) => false,
            (Some(true), _) | (_, Some(true)) => true,
            _ => return None,
        };
        Some(beside)
    }

    /// Whether `e` lies on something that it is no part of, but the other one is. `Some(true)`: it can
    /// belong to that, as buttons do that come with the pointer. They are not larger than the row.
    /// `Some(false)`: it is in a bar or a box of its own, and what is under that has nothing to do
    /// with it.
    fn lies_on(&self, e: &Element, mine: &[usize], its: &[usize]) -> Option<bool> {
        let frame = |at: &usize| self.tree[*at].1.frame;
        let (first, others) = its.split_first()?;
        let mut apart = others.iter().filter(|at| !mine.contains(at));
        let under = apart.clone().find(|at| is_in(frame(at), e.centre()))?;
        let [_, _, wide, high] = frame(under);
        let high = match self.is_row(*under) {
            true => high,
            false => high.min(2 * frame(first)[3]),
        };
        // A layer over the whole window has only the place for what is in it.
        let most = apart.next_back().map_or(frame(under), frame);
        let is_layer = |at: &&usize| {
            let [x, y, w, h] = frame(at);
            let [left, top, width, height] = most;
            x <= left && y <= top && x + w >= left + width && y + h >= top + height && h > 3 * high
        };
        let mut bars = mine.iter().filter(|at| !its.contains(at));
        let bar = bars.rfind(|at| !is_layer(at)).map_or(e.frame, frame);
        let [x, y, w, h] = bar;
        let is_small = w < wide && h <= high + TOUCH;
        Some(is_small && is_in(frame(under), (x + w / 2, y + h / 2)))
    }

    /// Each text in `element` is told by itself.
    fn has_other_texts(&self, element: &Element) -> bool {
        let is_other = |e: &&Element| !["", element.called()].contains(&e.called());
        let mut parts = self.parts_of_it(element).into_iter();
        parts.any(|e| is_alike("Text", &e.role) && is_other(&e))
    }

    /// From now on only the very role counts for what is there with it. If a dialog is to go
    /// away, a group that is called the same must not stand for it.
    pub fn pin(&self, target: &mut Target) {
        for part in target.others_mut() {
            self.pin(part);
        }
        if target.near == Near::IfNone && self.has_exactly(target) {
            target.near = Near::Never;
        }
    }

    pub fn has_exactly(&self, target: &Target) -> bool {
        let is_meant = |e: &&Element| e.is_meant_by(target);
        let mut found: Vec<_> = self.elements.iter().filter(is_meant).cloned().collect();
        match self.spot(target) {
            Ok(spot) => self.keep_only(&mut found, &spot, target.is_text()),
            Err(_) => found.clear(),
        }
        !found.is_empty()
    }

    /// The same thing, as it was told in this look.
    pub fn find(&self, element: &Element) -> Option<&Element> {
        let by_id = |id: &String| self.places.get(id).map(|at| &self.tree[*at].1);
        match &element.id {
            Some(id) => by_id(id),
            None => self.elements.iter().find(|e| e.is_same(element)),
        }
    }

    /// `element` was there already. What was out of view and is not any more counts as new:
    /// some lists wait out there until they open.
    pub fn knew(&self, element: &Element) -> bool {
        match self.find(element) {
            Some(then) => !then.out || element.out,
            None => element.out && !self.beyond,
        }
    }

    /// Everything within `element`.
    fn parts_of_it(&self, element: &Element) -> Vec<&Element> {
        let at = match &element.id {
            Some(id) => self.places.get(id).copied(),
            None => self.tree.iter().position(|(_, e)| e.is_same(element)),
        };
        let Some(at) = at else {
            return Vec::new();
        };
        let deep = self.tree[at].0;
        let parts = self.tree[at + 1..].iter();
        let parts = parts.take_while(|(depth, _)| *depth > deep);
        parts.map(|(_, e)| e).collect()
    }

    /// A click on `list` opens it. What has its entries in it does not open, and the click
    /// would hit one of them.
    pub fn opens(&self, list: &Element) -> bool {
        let role = list.role.as_str();
        let opens = [
            "Button",
            "ComboBox",
            "MenuButton",
            "MenuItem",
            "PopUpButton",
        ];
        opens.contains(&role)
            || is_input(role)
            || !HOLDS.contains(&role) && !self.parts_of_it(list).iter().any(|e| e.is_choice())
    }

    /// What can be chosen in `list`: what is part of it, and if it had to open, what has come
    /// since `before`.
    pub fn choices(&self, list: &Element, before: Option<&View>) -> Vec<Element> {
        let parts = self.parts_of_it(list);
        let ids: HashSet<&str> = parts.iter().filter_map(|e| e.id.as_deref()).collect();
        let is_part = |e: &Element| match &e.id {
            Some(id) => ids.contains(id.as_str()),
            None => parts.iter().any(|part| part.is_same(e)),
        };
        // The text on a button is not in its list.
        let opens = self.opens(list);
        let is_choice = |e: &&Element| {
            let is_in = is_part(e) && (e.is_choice() || !opens);
            let has_come = || before.is_some_and(|before| !before.knew(e));
            !e.is_same(list) && (is_in || has_come())
        };
        self.elements.iter().filter(is_choice).cloned().collect()
    }

    /// The entries that have come since `before` and can be those of `list`: of a menu, or of
    /// what lies on `list` or right beside it. Esc closes them, but if they were something
    /// else, it would close the dialog that they are in.
    pub fn opened_for(&self, list: &Element, before: &View) -> Vec<Element> {
        let new = |e: &&Element| e.is_entry() && !before.knew(e);
        let mut new: Vec<Element> = self.elements.iter().filter(new).cloned().collect();
        if new.iter().any(|e| e.role == "MenuItem") {
            new.retain(|e| e.role == "MenuItem");
            return new;
        }
        if !are_beside(&new, list) {
            new.clear();
        }
        new
    }

    /// Browsers show what somebody wrote there before under the field that has the focus, or over it,
    /// and not as a part of the page. Whether such a list lies on `covered`.
    pub fn has_list_over(&self, covered: &Element) -> bool {
        let is_field = |e: &&Element| e.focused && e.page.is_some() && is_input(&e.role);
        let Some(field) = self.elements.iter().find(is_field) else {
            return false;
        };
        let is_there = |e: &&Element| e.is_entry() && e.page.is_none() && !e.in_menu_bar && !e.out;
        let entries = || self.elements.iter().filter(is_there);
        // On a Mac Firefox shows a menu, and that takes all clicks, wherever they are.
        let lies_on_it = field.covered || entries().any(|e| crosses(e.frame, covered.frame));
        let is_at_field = entries().any(|e| are_beside(std::slice::from_ref(e), field));
        // As the menu does that a right click opens.
        let is_on_field = entries().any(|e| crosses(e.frame, field.frame));
        lies_on_it && is_at_field && !is_on_field
    }

    /// The entries of `list` were there before, and are gone.
    pub fn has_closed_since(&self, list: &Element, before: &View) -> bool {
        let gone = |e: &&Element| e.is_entry() && !e.out && !self.knew(e);
        let gone: Vec<Element> = before.elements.iter().filter(gone).cloned().collect();
        are_beside(&gone, list)
    }

    /// Everything that is part of what `whole` names, or of one of them if there are several.
    fn parts_of(&self, whole: &Target) -> Result<Vec<&Element>, Refusal> {
        let one = whole.nth.map(|_| self.only(whole)).transpose()?;
        let exactly = self.tree.iter().any(|(_, e)| e.is_meant_by(whole));
        let is_meant = |element: &Element| match &one {
            Some(one) => element.is_same(one),
            None if exactly || whole.near == Near::Never => element.is_meant_by(whole),
            None => element.is_like(whole),
        };
        let (mut parts, mut is_there) = (Vec::new(), false);
        // How deep the one lies that the walk is in.
        let mut whole_at = None;
        for (depth, element) in &self.tree {
            if whole_at.is_some_and(|at| *depth > at) {
                parts.push(element);
                continue;
            }
            whole_at = is_meant(element).then_some(*depth);
            is_there |= whole_at.is_some();
        }
        match is_there {
            true => Ok(parts),
            false => Err(self.missing(whole)),
        }
    }

    /// What stands there, whatever a program calls it: a text, a heading, a cell or an entry. Not
    /// what is on a button or a link, and not the row or the entry that has others of these in it.
    fn texts(&self) -> Vec<Element> {
        let mut controls: HashMap<&str, Vec<&Element>> = HashMap::new();
        for control in self.elements.iter().filter(|e| e.is_control()) {
            controls.entry(control.called()).or_default().push(control);
        }
        let is_of_control = |e: &Element| {
            let same = controls.get(e.called()).into_iter().flatten();
            let is_that = |it: &&Element| it.is_around(e) || e.is_around(it) || e.is_label_of(it);
            same.into_iter().any(is_that)
                || self.line_of(e)[1..].iter().any(|at| {
                    let whole = &self.tree[*at].1;
                    // A link around several lines is a card, and what is in it stands there.
                    let is_card = whole.role == "Link" && 2 * whole.frame[3] > 5 * e.frame[3];
                    whole.is_control() && !is_card
                })
        };
        let is_one = |e: &&Element| {
            is_alike("Text", &e.role)
                && e.role != "Link"
                && !e.called().is_empty()
                && !e.in_menu_bar
                && !is_of_control(e)
                && !self.has_only_controls(e)
        };
        let mut found: Vec<_> = self.elements.iter().filter(is_one).cloned().collect();
        // Each of several texts is told by itself.
        let known: HashMap<usize, &str> = found.iter().map(|e| (e.place.0, e.called())).collect();
        let is_split = |e: &Element| {
            let mut parts = e.place.0 + 1..e.place.1;
            parts.any(|at| known.get(&at).is_some_and(|name| *name != e.called()))
        };
        let split: HashSet<usize> = found
            .iter()
            .filter(|e| is_split(e))
            .map(|e| e.place.0)
            .collect();
        found.retain(|e| !split.contains(&e.place.0));
        merge(&mut found, Element::only_name);
        in_reading_order(&mut found);
        found
    }

    /// Such as a cell with two buttons in it: its name is only what is on them.
    fn has_only_controls(&self, element: &Element) -> bool {
        let mut rest = plain(element.called()).into_owned();
        let mut any = false;
        for control in self.parts_of_it(element).iter().filter(|e| e.is_control()) {
            let name = plain(control.called());
            if let Some(at) = rest.find(&*name).filter(|_| !name.is_empty()) {
                rest.replace_range(at..at + name.len(), "");
                any = true;
            }
        }
        any && rest.trim().is_empty()
    }

    /// What has the role and the name, of what `keep` leaves. A near role counts only if there is
    /// nothing better among that: what stands elsewhere has no say in it.
    fn matching(&self, target: &Target, keep: impl Fn(&mut Vec<Element>)) -> Vec<Element> {
        let is_exact = |e: &Element| e.is_meant_by(target);
        let is_near = |e: &Element| target.near != Near::Never && e.is_like(target);
        let is_one = |e: &Element| is_exact(e) || target.near == Near::Always && is_near(e);
        let those = |fits: &dyn Fn(&Element) -> bool| -> Vec<Element> {
            let all = self.elements.iter();
            all.filter(|e| fits(e)).cloned().collect()
        };
        let mut matching = Vec::new();
        for turn in 0..3 {
            matching = match turn {
                0 if target.is_any_text() => self.texts(),
                0 => those(&is_one),
                1 => those(&is_near),
                _ => self.labelled(target),
            };
            // A button and the text on it are one thing to click.
            merge(&mut matching, Element::only_name);
            // So are a checkbox and the text beside it.
            if target.role.is_none() {
                let switches = matching.iter().filter(|e| e.is_switch());
                let switches: Vec<_> = switches.cloned().collect();
                matching.retain(|e| !switches.iter().any(|it| e.is_label_of(it)));
            }
            in_reading_order(&mut matching);
            keep(&mut matching);
            if !matching.is_empty() {
                break;
            }
        }
        matching
    }

    /// Fields and lists without a name that have a text beside them which is called so.
    fn labelled(&self, target: &Target) -> Vec<Element> {
        let (Some(role), Some(name)) = (&target.role, &target.name) else {
            return Vec::new();
        };
        let fits = |label: &&Element| name.matches(&label.name);
        let (mut found, mut in_front) = (Vec::new(), HashSet::new());
        for field in &self.elements {
            if !field.needs_label() && !is_input(&field.role) {
                continue;
            }
            let [before, over] = self.labels_of(field).map(|label| label.filter(fits));
            in_front.extend(before.map(|label| label.place));
            let label = before.or(over).filter(|_| field.needs_label());
            let is_near = || target.near != Near::Never && is_alike(role, &field.role);
            if let Some(label) = label.filter(|_| field.has_role(role) || is_near()) {
                found.push((field, label.place, before.is_some()));
            }
        }
        // A text in front of a field names that one, and not the one below as well.
        found.retain(|(_, label, is_before)| *is_before || !in_front.contains(label));
        found.into_iter().map(|(e, ..)| e.clone()).collect()
    }

    /// The text in front of `field`, if nothing is between them, and the one over it.
    fn labels_of(&self, field: &Element) -> [Option<&Element>; 2] {
        let [x, y, w, _] = field.frame;
        let right = |e: &&Element| e.frame[0] + e.frame[2];
        let bottom = |e: &&Element| e.frame[1] + e.frame[3];
        let in_front = |e: &&Element| e.in_row_of(field) && right(e) <= x + TOUCH;
        let over = |e: &&Element| {
            let gap = y + TOUCH - bottom(e);
            (0..=e.frame[3] + TOUCH).contains(&gap) && (x - INDENT..x + w).contains(&e.frame[0])
        };
        let is_text = |e: &&Element| {
            ["Text", "Cell", "Heading"].contains(&e.role.as_str()) && !e.name.is_empty()
        };
        let all = self.elements.iter().filter(|e| e.is_on_one_plane(field));
        [
            all.clone().filter(in_front).max_by_key(right),
            all.filter(over).max_by_key(bottom),
        ]
        .map(|label| label.filter(is_text))
    }

    /// `element` as it is now, if it is still in its place.
    pub fn same(&self, target: &Target, element: &Element) -> Option<Element> {
        let mut now = self.all(target).ok()?.into_iter();
        now.find(|now| now.same_name(element) && now.centre() == element.centre())
    }

    /// `element` as it is now, wherever that is, if it is still what `target` says. A page can use a
    /// row again for something else, with the same button in it.
    pub fn still(&self, target: &Target, element: &Element) -> Option<Element> {
        let now = self.all(target).ok()?;
        let now: Vec<_> = now.into_iter().filter(|e| e.same_name(element)).collect();
        let by_id = now.iter().find(|e| e.id.is_some() && e.id == element.id);
        let mut now = by_id.or(now.iter().find(|e| e.is_at(element)))?.clone();
        now.seen.is_crowded = self.crowds(&now);
        Some(now)
    }

    /// Whether something is told to be where a click on `element` goes, and neither is a part of the
    /// other. A text beside it in the same box is only what the page calls it.
    pub fn crowds(&self, element: &Element) -> bool {
        let (point, place) = (element.point(), element.place.0);
        let above = |at: usize| self.up.get(at).copied().flatten();
        let is_label = |at, e: &Element| is_alike("Text", &e.role) && above(at) == above(place);
        self.tree.iter().enumerate().any(|(at, (_, e))| {
            let is_other = at != place && !e.is_part_of(element) && !element.is_part_of(e);
            is_other && !e.out && e.page.is_some() && e.has(point) && !is_label(at, e)
        })
    }

    /// A question has come up since `before`.
    pub fn asks_since(&self, before: &View) -> bool {
        let asks = |e: &Element| ["Dialog", "Sheet"].contains(&e.role.as_str()) && !before.knew(e);
        self.elements.iter().any(asks)
    }

    /// Something there takes a turn of the wheel for itself, and some of that has another value
    /// then, such as a number with the focus.
    pub fn takes_the_wheel(&self, (x, y): (i64, i64)) -> bool {
        self.elements.iter().any(|e| {
            let [left, top, w, h] = e.frame;
            let role = e.role.as_str();
            let takes = is_input(role) || ["PopUpButton", "Slider", "Incrementor"].contains(&role);
            let is_there = (left..left + w).contains(&x) && (top..top + h).contains(&y);
            takes && is_there && !e.out && !e.covered
        })
    }

    /// `element` as it is now, wherever it is now.
    pub fn again(&self, target: &Target, element: &Element) -> Option<Element> {
        let by_id = |now: &Element| now.id.is_some() && now.id == element.id;
        let now = self.all(target).unwrap_or_default().into_iter().find(by_id);
        // It can be named after what is in it, and that has changed.
        let now = now.or_else(|| self.elements.iter().find(|now| by_id(now)).cloned());
        now.or_else(|| self.same(target, element))
    }

    /// The names of what can be chosen.
    pub fn entries(&self, list: &Element, before: Option<&View>) -> Vec<String> {
        let all = self.choices(list, before);
        let entries = all.iter().filter(|e| e.is_choice());
        entries.map(|e| shortened(&e.name, quoted)).collect()
    }

    /// The entry of `list` that is called as `named` says. `before`: how the window was before
    /// the list opened, if it had to.
    pub fn entry(
        &self,
        named: &Target,
        list: &Element,
        before: Option<&View>,
    ) -> Result<Element, Refusal> {
        let choices = self.choices(list, before);
        let is_choice = |e: &Element| choices.iter().any(|choice| choice.is_same(e));
        let mut found = self.matching(named, |found| found.retain(is_choice));
        // Such as the text of a button that has nothing to do with the list.
        if found.iter().any(Element::is_choice) {
            found.retain(Element::is_choice);
        }
        match &found[..] {
            [entry] => Ok(entry.clone()),
            [] => {
                let names = self.entries(list, before);
                let what = match names.len() {
                    0 if before.is_none() => "it has no entries".into(),
                    0 => "no list opened".into(),
                    n if n > ENTRIES => {
                        format!("it has {}, … {n} in all", names[..ENTRIES].join(", "))
                    }
                    _ => format!("it has {}", names.join(", ")),
                };
                let why = format!("no {named} to choose in {list}: {what}");
                Err(Refusal::new(Code::NotFound, why))
            }
            _ => {
                let why = format!(
                    "{} entries match {named}: {}. Name one of them exactly",
                    found.len(),
                    listed(&found)
                );
                Err(Refusal::new(Code::Ambiguous, why))
            }
        }
    }

    /// The question that a page asks, if the browser tells nothing else of that page until it is
    /// answered. What is behind it is still there. A page within the page can have been made for
    /// nothing but its dialog.
    fn question(&self) -> Option<&Element> {
        let is_page =
            |(_, (_, e)): &(usize, &(i64, Element))| e.role == "WebArea" && e.page.is_none();
        let mut pages = self.tree.iter().enumerate().filter(is_page);
        pages.find_map(|(at, (page, _))| {
            let rest = self.tree[at + 1..].iter();
            let parts: Vec<_> = rest.take_while(|(depth, _)| depth > page).collect();
            let first = parts.iter().position(|(_, e)| e.role == "Dialog")?;
            let (depth, question) = parts[first];
            // It is in all that comes before it, and nothing comes after it.
            let is_around = parts[..=first].windows(2).all(|two| two[0].0 < two[1].0);
            let is_last = parts[first + 1..].iter().all(|(below, _)| below > depth);
            (is_around && is_last).then_some(question)
        })
    }

    /// Why something can be missing that is on the page.
    fn behind(&self) -> Option<String> {
        let question = self.question()?;
        let what = match question.name.is_empty() {
            true => "a dialog".into(),
            false => question.call(),
        };
        Some(format!(
            "{what} is open on the page, and the browser hides the rest of it until that is closed"
        ))
    }

    /// The same, and what the dialog says, for those who do not see it. `None` as well if `target` is
    /// about something in just that dialog: of that everything is told.
    fn hides(&self, target: &Target) -> Option<String> {
        let (question, mut why) = (self.question()?, self.behind()?);
        let is_it = |whole: &Target| question.is_meant_by(whole) || question.is_like(whole);
        if target.within.as_deref().is_some_and(is_it) {
            return None;
        }
        let is_said = |e: &&Element| e.is_part_of(question) && !e.called().is_empty();
        let said: Vec<_> = self.elements.iter().filter(is_said).cloned().collect();
        if !said.is_empty() {
            let _ = write!(why, "; it says {}", listed(each_once(&said)));
        }
        Some(why)
    }

    pub fn partly(&self) -> &'static str {
        match self.truncated {
            _ if self.lacks_page => "; the browser has not told about its page yet",
            true => "; only a part of the window was read (too much in it, or the app was busy)",
            false => "",
        }
    }

    /// The same, and how to ask only about what can be seen. That is never too much.
    fn only_seen(&self, target: &Target) -> String {
        let partly = self.partly();
        let is_large = self.truncated && !self.lacks_page;
        match is_large && !target.counts() && target.stands_alone() {
            true => format!("{partly}. `{target} #1` is only about what can be seen"),
            false => partly.into(),
        }
    }

    /// Not there, or not in what was read of the window.
    fn missing(&self, target: &Target) -> Refusal {
        let no = if target.is_nameless() {
            "nothing"
        } else {
            "no"
        };
        let mut why = format!("{no} {target} in the front window ({})", self.place());
        let behind = self.hides(target);
        let hides = behind.is_some();
        if let Some(behind) = behind {
            let _ = write!(why, "; {behind}");
        }
        if self.loading {
            let _ = write!(why, "; {LOADING}");
        }
        let gist = target.name.as_ref().map(Pattern::gist).unwrap_or_default();
        let gist = gist.trim().to_lowercase();
        let is_similar = |e: &&Element| !gist.is_empty() && e.name.to_lowercase().contains(&gist);
        let similar: Vec<_> = self.elements.iter().filter(is_similar).cloned().collect();
        match similar.is_empty() {
            true => why += "; `clx-do find` lists what is there",
            false => {
                let _ = write!(why, "; similar: {}", listed(each_once(&similar)));
            }
        }
        // Its name can go on with what is looked for.
        let is_cut = |e: &&Element| {
            let could_match = |name: &Pattern| name.could_match(&e.name);
            let role = target.role.as_ref();
            e.more
                && role.is_none_or(|role| e.has_role(role) || is_alike(role, &e.role))
                && target.name.as_ref().is_some_and(could_match)
        };
        if let Some(long) = self.elements.iter().find(is_cut) {
            let much = long.name.chars().count();
            let why = format!("{why}; clx tells only {much} characters of {}", long.call());
            return Refusal::new(Code::Unclear, why);
        }
        match self.truncated {
            true => Refusal::new(Code::Unclear, why + &self.only_seen(target)),
            false if hides => Refusal {
                hidden: true,
                ..Refusal::new(Code::Unclear, why)
            },
            false => Refusal::new(Code::NotFound, why),
        }
    }

    /// Whether these are what `target` says, and not only like it.
    pub fn is_exactly(&self, target: &Target, found: &[Element]) -> bool {
        let is_one = |e: &Element| e.is_meant_by(target) || target.near == Near::Always;
        !found.is_empty() && (target.is_any_text() || found.iter().all(is_one))
    }

    /// The one that is meant.
    pub fn only(&self, target: &Target) -> Result<Element, Refusal> {
        self.only_of(&self.all(target)?, target)
    }

    fn only_of(&self, found: &[Element], target: &Target) -> Result<Element, Refusal> {
        if let Some(nth) = target.nth {
            return match found.get(nth - 1) {
                // Those before it may be among what was not read.
                Some(_) if self.truncated && nth > 1 => Err(Refusal::new(
                    Code::Unclear,
                    format!("cannot tell which one is #{nth}{}", self.partly()),
                )),
                Some(element) => Ok(element.clone()),
                None => Err(self.missing(target)),
            };
        }
        match found {
            [] => Err(self.missing(target)),
            [_] if self.truncated => Err(Refusal::new(
                Code::Unclear,
                format!(
                    "found {target}, but there may be more{}",
                    self.only_seen(target)
                ),
            )),
            [element] => Ok(element.clone()),
            _ => {
                let rest = target.rest();
                let each = match rest.is_empty() {
                    true => String::new(),
                    false => format!(", each{rest}"),
                };
                // With a star, or without a role, the line counts other things as well.
                let counts = found.iter().zip(1..).all(|(e, place)| e.nth == place);
                let number = if counts { ", add `#1`, `#2`, …" } else { "" };
                Err(Refusal::new(
                    Code::Ambiguous,
                    format!(
                        "{} elements match {target}: {}{each}. Name one of them exactly{number}",
                        found.len(),
                        listed(found)
                    ),
                ))
            }
        }
    }

    /// What to click.
    pub fn pick(&self, which: Which, target: &Target) -> Result<Vec<Element>, Refusal> {
        self.pick_of(self.all(target)?, which, target)
    }

    /// The same of everything that is there. What can be seen comes first, unless `any` will do. If
    /// nothing of it can be seen, the line has to be one that `scrolls`.
    pub fn pick_from_all(
        &self,
        which: Which,
        target: &Target,
        any: bool,
        scrolls: bool,
    ) -> Result<Vec<Element>, Refusal> {
        let mut found = self.all(target)?;
        if !any && found.iter().any(|e| !e.out) {
            found.retain(|e| !e.out);
        } else if !any && !scrolls && !found.is_empty() {
            return Err(out_of_view(target, found.len()));
        }
        self.pick_of(found, which, target)
    }

    pub fn pick_of(
        &self,
        mut found: Vec<Element>,
        which: Which,
        target: &Target,
    ) -> Result<Vec<Element>, Refusal> {
        if which == Which::Uniq {
            return self.only_of(&found, target).map(|element| vec![element]);
        }
        if found.is_empty() {
            return Err(self.missing(target));
        }
        if self.truncated {
            let why = format!(
                "cannot tell all that match {target}{}",
                self.only_seen(target)
            );
            return Err(Refusal::new(Code::Unclear, why));
        }
        match which {
            Which::First => found.truncate(1),
            Which::Last => drop(found.drain(..found.len() - 1)),
            Which::Uniq | Which::All => {}
        }
        Ok(found)
    }

    /// What `find` finds: everything if `target` names nothing.
    pub fn found(&self, target: &Target) -> Result<Vec<Element>, Refusal> {
        if target == &Target::default() {
            return Ok(self.elements.clone());
        }
        let mut found = self.all(target)?;
        if let Some(nth) = target.nth {
            found = found.into_iter().skip(nth - 1).take(1).collect();
        }
        match found.is_empty() {
            true => Err(self.missing(target)),
            false => Ok(found),
        }
    }

    /// Whether nothing is here of what `condition` is about. `#2` counts what can be seen.
    pub fn lacks(&self, condition: &Condition) -> bool {
        match &condition.fact {
            Fact::Element(target, _) if !target.counts() => match self.all(target) {
                Ok(found) => found.is_empty(),
                Err(refusal) => refusal.is_missing(),
            },
            _ => false,
        }
    }

    /// The same, and only what can be seen.
    pub fn seen(&self, target: &Target) -> Result<Vec<Element>, Refusal> {
        let mut found = self.found(target)?;
        let all = found.len();
        found.retain(|e| !e.out);
        match found.is_empty() && target != &Target::default() {
            true => Err(out_of_view(target, all)),
            false => Ok(found),
        }
    }

    /// How many `find all` lists that one has to scroll to.
    pub fn count_out_of_view(&self, target: &Target) -> usize {
        let found = self.found(target).unwrap_or_default();
        let listed = listed_once(target, &found);
        listed.iter().filter(|e| e.out).count()
    }

    /// One line for each that was `found`.
    pub fn list(&self, target: &Target, found: &[Element]) -> String {
        let mut out = String::new();
        let everything = target == &Target::default();
        if everything {
            let _ = writeln!(out, "app {}", quoted(&self.app));
            let _ = writeln!(out, "window {}", quoted(&self.window));
        }
        let shown = listed_once(target, found);
        let rest = target.rest();
        let mut long = None;
        for element in shown {
            let place = match (element.out, element.point()) {
                (true, _) => "out of view".into(),
                (false, (x, y)) => format!("at {x} {y}"),
            };
            let more = cut_off(&element.name) + element.value.as_deref().map_or(0, cut_off);
            let more = match more {
                0 => String::new(),
                1 => " (1 more character)".into(),
                more => format!(" ({more} more characters)"),
            };
            // The number counts only what is there, so it belongs to it.
            let name = element.call() + &rest;
            let _ = writeln!(out, "{name}{}{more}  {place}", Like(element));
            if !more.is_empty() {
                long = long.or(Some(name));
            }
        }
        if let Some(name) = long {
            let how = format!("`read {name} into $text`, then `print $text`");
            let _ = writeln!(out, "# to see all of a long text: {how}");
        }
        if let Some(behind) = self.behind().filter(|_| everything) {
            let _ = writeln!(out, "# {behind}");
        }
        if self.loading && everything {
            let _ = writeln!(out, "# {LOADING}");
        }
        if self.truncated {
            let _ = writeln!(out, "# {}", self.partly().trim_start_matches("; "));
        }
        out
    }

    pub fn judge(&self, condition: &Condition) -> Verdict {
        match self.verdict(condition) {
            // Nobody goes on because something is perhaps not there.
            Verdict::Unclear(why) if condition.not => Verdict::Unclear(Refusal {
                hidden: false,
                ..why
            }),
            verdict => verdict,
        }
    }

    fn verdict(&self, condition: &Condition) -> Verdict {
        let is = |why: String| Refusal::new(Code::NotTrue, why);
        let is_in_front = |yes: bool| {
            let place = self.place();
            let why = match yes {
                true => is(format!("it is {place}")),
                false => {
                    let why = format!("in front is {place}; {}", condition.fact.how());
                    Refusal::new(Code::NotFound, why)
                }
            };
            (yes, why)
        };
        let (yes, why) = match &condition.fact {
            Fact::App(name) => is_in_front(
                name.matches(&self.app) || self.also.iter().any(|also| name.matches(also)),
            ),
            Fact::Window(name) => is_in_front(name.matches(&self.window)),
            Fact::Element(target, None) => {
                let found = match self.all(target) {
                    Ok(found) => found,
                    // Without the row there is nothing in it.
                    Err(refusal) if refusal.is_missing() => Vec::new(),
                    Err(refusal) => return Verdict::Unclear(refusal),
                };
                let there = match target.nth {
                    Some(nth) => found.len() >= nth,
                    None => !found.is_empty(),
                };
                let far = match found.iter().all(|element| element.out) {
                    true => ", out of view",
                    false => "",
                };
                // What is only hidden is not gone.
                let hidden = match condition.not && !there {
                    true => self.hides(target),
                    false => None,
                };
                if let Some(why) = hidden {
                    return Verdict::Unclear(Refusal::new(Code::Unclear, why));
                }
                let is_other = |role: &String| !found.iter().any(|e| e.has_role(role));
                let other = match &target.role {
                    Some(role) if is_other(role) => format!(
                        ", which counts as {role} too; `in` or `beside` can say which one is meant"
                    ),
                    _ => String::new(),
                };
                match there {
                    true => (true, is(format!("there is {}{far}{other}", listed(&found)))),
                    false => match self.missing(target) {
                        missing if missing.code == Code::NotFound => (false, missing),
                        unclear => return Verdict::Unclear(unclear),
                    },
                }
            }
            Fact::Variable(..) => unreachable!("judged without a window"),
            Fact::Element(..) if !self.states => return Verdict::Unclear(too_old()),
            Fact::Element(target, Some(state)) => match self.only(target) {
                Ok(element) => match element.is(state) {
                    Ok(yes) => (yes, is(format!("it is {element}"))),
                    Err(refusal) => return Verdict::Unclear(refusal),
                },
                Err(refusal) => return Verdict::Unclear(refusal),
            },
        };
        match yes != condition.not {
            true => Verdict::Yes,
            false => Verdict::No(why),
        }
    }
}

fn crosses(a: [i64; 4], b: [i64; 4]) -> bool {
    let share = |at: usize| a[at] < b[at] + b[at + 2] && b[at] < a[at] + a[at + 2];
    share(0) && share(1)
}

fn is_in([left, top, w, h]: [i64; 4], (x, y): (i64, i64)) -> bool {
    (left..left + w).contains(&x) && (top..top + h).contains(&y)
}

/// They lie on `list`, or right over or under it, as what it opens does.
fn are_beside(entries: &[Element], list: &Element) -> bool {
    const GAP: i64 = 40;
    let ends = |[x, y, w, h]: [i64; 4]| [x, y, x + w, y + h];
    let all = entries.iter().map(|e| ends(e.frame));
    let all = all.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    });
    let own = ends(list.frame);
    all.is_some_and(|all| {
        (all[0] < own[2] && own[0] < all[2]) && (all[1] <= own[3] + GAP && own[1] <= all[3] + GAP)
    })
}

/// Those of `elements` that are alike, by where they are. A page can have thousands, so nothing may
/// go through all of them for each of them.
fn alike<K: Eq + Hash>(keys: impl Iterator<Item = (usize, K)>) -> Vec<Vec<usize>> {
    let mut alike: HashMap<K, Vec<usize>> = HashMap::new();
    for (at, key) in keys {
        alike.entry(key).or_default().push(at);
    }
    alike.into_values().filter(|same| same.len() > 1).collect()
}

/// Gives a number to each of those that are called the same and can be seen.
fn number(elements: &mut [Element]) {
    let seen = elements.iter().enumerate().filter(|(_, e)| !e.out);
    let mut numbers = Vec::new();
    for same in alike(seen.map(|(at, e)| (at, e.kind()))) {
        let mut order: Vec<_> = same.iter().map(|at| elements[*at].clone()).collect();
        in_reading_order(&mut order);
        let order: HashMap<usize, usize> = order.iter().map(|e| e.place.0).zip(1..).collect();
        numbers.extend(same.iter().map(|at| (*at, order[&elements[*at].place.0])));
    }
    for (at, nth) in numbers {
        elements[at].nth = nth;
    }
}

/// Leaves one of those that are the same thing: called the same, one in the other.
/// The inner one stays, because its centre is in both.
fn merge(elements: &mut Vec<Element>, key: fn(&Element) -> Option<(&str, &str)>) {
    let mut gone = vec![false; elements.len()];
    let all = elements.iter().enumerate();
    for same in alike(all.filter_map(|(at, e)| Some((at, key(e)?)))) {
        merge_alike(elements, &same, &mut gone);
    }
    let mut gone = gone.into_iter();
    elements.retain(|_| gone.next() == Some(false));
}

fn merge_alike(elements: &mut [Element], same: &[usize], gone: &mut [bool]) {
    let height = |at: &usize| elements[*at].centre().1;
    let mut heights: Vec<_> = same.iter().map(|at| (height(at), *at)).collect();
    heights.sort_unstable();
    for &i in same {
        // The middle of what is in it is within its height.
        let [_, y, _, h] = elements[i].frame;
        let from = heights.partition_point(|(middle, _)| *middle < y);
        let to = heights.partition_point(|(middle, _)| *middle <= y + h);
        let near = heights.get(from..to).unwrap_or_default().iter();
        let is_inner = |j: &usize| *j != i && !gone[*j] && elements[i].is_twice(&elements[*j]);
        let inner: Vec<usize> = near.map(|(_, j)| *j).filter(is_inner).collect();
        if gone[i] || inner.is_empty() {
            continue;
        }
        gone[i] = true;
        let outer = elements[i].clone();
        let alone = inner.len() == 1;
        for j in inner {
            let inner = &mut elements[j];
            // What is around several says nothing about each of them.
            if !alone && inner.frame != outer.frame {
                continue;
            }
            inner.disabled |= outer.disabled;
            // A page can be called like its heading, and still have the focus and the address
            // for itself.
            if HOLDS.contains(&outer.role.as_str()) {
                continue;
            }
            inner.focused |= outer.focused;
            inner.secret |= outer.secret;
            if inner.value.is_none() {
                (inner.value, inner.length) = (outer.value.clone(), outer.length);
            }
            inner.sort = inner.sort.take().or(outer.sort.clone());
            // Only a group for that text tells nothing more.
            let is_wrapped = outer.role == "Group" && outer.place.1 == outer.place.0 + 2;
            if inner.role == "Text" && !is_wrapped {
                inner.role.clone_from(&outer.role);
                (inner.id, inner.nth) = (outer.id.clone(), outer.nth);
                inner.place = outer.place;
            }
        }
    }
}

/// From top to bottom, and from left to right within a row. What has several rows in it, such as a
/// table, comes before them.
fn in_reading_order(elements: &mut Vec<Element>) {
    elements.sort_by_key(|e| e.centre().1);
    let has_rows = |e: &Element| {
        let [_, y, _, h] = e.frame;
        let from = elements.partition_point(|other| other.centre().1 < y);
        let to = elements.partition_point(|other| other.centre().1 <= y + h);
        let is_in = |other: &&Element| other.frame != e.frame && e.holds(other);
        let mut parts = elements[from..to].iter().filter(is_in);
        let ends = parts.next().zip(parts.next_back());
        ends.is_some_and(|(first, last)| !first.in_row_of(last))
    };
    let has_rows: Vec<bool> = elements.iter().map(has_rows).collect();
    let all = std::mem::take(elements).into_iter().zip(has_rows);
    let place = |(e, has_rows): (Element, bool)| {
        let y = if has_rows { e.frame[1] } else { e.centre().1 };
        (y, !has_rows, e)
    };
    let mut rest: Vec<_> = all.map(place).collect();
    rest.sort_by_key(|(y, is_plain, e)| (*y, *is_plain, e.centre().0));
    let mut rest = rest.into_iter().peekable();
    while let Some((y, is_plain, first)) = rest.next() {
        // The first one makes the row: all whose middle is not below its edge.
        let bottom = first.frame[1] + first.frame[3];
        let mut row = vec![(y, is_plain, first)];
        while let Some(next) = rest.next_if(|(y, ..)| is_plain && *y < bottom) {
            row.push(next);
        }
        row.sort_by_key(|(_, is_plain, e)| (*is_plain, e.centre().0));
        elements.extend(row.into_iter().map(|(_, _, e)| e));
    }
}

fn listed<'a>(elements: impl IntoIterator<Item = &'a Element>) -> String {
    let mut elements = elements.into_iter();
    let mut names: Vec<_> = elements
        .by_ref()
        .take(NAMED)
        .map(Element::to_string)
        .collect();
    match elements.count() {
        0 => {}
        more => names.push(format!("and {more} more")),
    }
    names.join(", ")
}

/// Of everything, only what says something new. But what a line asks for is listed as it is.
fn listed_once<'a>(target: &Target, found: &'a [Element]) -> Vec<&'a Element> {
    match target == &Target::default() {
        true => each_once(found),
        false => found.iter().collect(),
    }
}

/// Why nothing was done to `many` that match `target`, if one has to scroll to all of them.
fn out_of_view(target: &Target, many: usize) -> Refusal {
    let why = match many {
        _ if target.is_nameless() => {
            format!("all that is {target} is out of view; `find all {target}` lists it")
        }
        1 => format!("{target} is out of view; `scroll to {target}` brings it up"),
        n => format!(
            "{n} that match {target} are out of view; `scroll to first {target}` brings one up"
        ),
    };
    Refusal::new(Code::OutOfView, why)
}

/// Without those that only say what another one says.
fn each_once(found: &[Element]) -> Vec<&Element> {
    let mut alike: HashMap<&str, Vec<&Element>> = HashMap::new();
    for element in found {
        alike.entry(element.called()).or_default().push(element);
    }
    let is_new = |e: &&Element| !e.says_nothing_new(found, &alike[e.called()]);
    found.iter().filter(is_new).collect()
}

pub fn too_old() -> Refusal {
    Refusal::new(Code::NotSupported, OLD)
}
