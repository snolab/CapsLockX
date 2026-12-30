//! `? tree`: the controls and texts of the front window and of the menu bar, as
//! accessibility reports them.

use crate::ax::{self, attribute, attributes, children, point_of, size_of, text_of};
use crate::screen_read::{
    front_program, is_desktop, on_screen, title_of, window_of, without_a_window, Shown, NOT_SHOWN,
};
use crate::unfold::{places, Edge, Part, Span};
use capslockx_core::hit::{instead, near, once_told, Hit, Thing};
use capslockx_core::pages;
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::url::CFURL;
use core_graphics::display::CGDisplay;
use objc2::{class, msg_send};
use objc2_core_foundation::CGPoint;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A long article has some 7000 elements that take one to three seconds, and the longest pages of
/// a manual 20,000. Without all of them nobody knows whether something is missing.
const BUDGET: Duration = Duration::from_secs(6);
const MAX_ELEMENTS: usize = 40_000;
const MAX_DEPTH: usize = 60;
/// How long a browser takes to tell about its page, once it knows that somebody asks.
const PAGE_BUDGET: Duration = Duration::from_millis(1500);
/// What a menu that is longer than the screen has at its ends to scroll it.
const ARROW: f64 = 24.0;
/// So near to the edge of a window a click changes its size.
const EDGE: f64 = 3.0;
const MENU_BAR: i32 = 24;
/// Menus are in a layer from here on.
const MENUS: i32 = 101;

/// `beyond`: also what is scrolled out of view.
pub fn tree(beyond: bool) -> Result<String, String> {
    let app = front_program()?;
    known().forget_old();
    let mut seen = Look::at(&app, beyond)?;
    let name = title_of(&app);
    let pid = ax::pid(&app).unwrap_or_default();
    let (shows_pages, start) = (seen.has_page || shows_pages(pid), Instant::now());
    let window = seen.window;
    if shows_pages && !seen.has_page && pages::known().may_come(pid as u32, window, start) {
        while !seen.has_page && start.elapsed() < PAGE_BUDGET {
            std::thread::sleep(Duration::from_millis(50));
            seen = Look::at(&app, beyond)?;
        }
    }
    let lacks_page =
        shows_pages && pages::known().is_missing(pid as u32, window, seen.has_page, Instant::now());
    let mut waking = seen.has_page && is_waking(&app, pid, seen.lacks_states);
    while waking && seen.lacks_places() && is_waking(&app, pid, true) {
        std::thread::sleep(Duration::from_millis(100));
        seen = Look::at(&app, beyond)?;
        waking = is_waking(&app, pid, seen.lacks_states);
    }
    pages::known().mark_new(&mut seen.items, seen.began, Instant::now());
    Ok(json!({
        "app": name,
        "also": crate::programs::other_names(pid, &name),
        "window": seen.title,
        "truncated": seen.truncated || lacks_page,
        "lacks_page": lacks_page,
        // The items say `value`, `sort`, `enabled`, `focused`, `label` where it matters.
        "states": true,
        "waking": waking,
        "items": seen.items,
    })
    .to_string())
}

/// Lets the program show what it told about before. `id` is from `? tree`.
pub fn reveal(id: &str) -> Result<(), String> {
    match ax::perform(&told_before(id)?, "AXScrollToVisible") {
        true => Ok(()),
        false => Err("not_supported: the application does not scroll to it by itself".into()),
    }
}

/// Lets the program take an entry of an open list.
pub fn pick(id: &str) -> Result<(), String> {
    let entry = told_before(id)?;
    match ax::press(&entry) || ax::perform(&entry, "AXPick") {
        true => Ok(()),
        false => Err("not_supported: the application does not take it that way".into()),
    }
}

/// What gets a click at this point of a page in place of the element `id`, if something does.
pub fn hit(id: &str, point: (f64, f64)) -> Result<Hit, String> {
    let meant = told_before(id)?;
    let app = front_program()?;
    let program = ax::pid(&app).and_then(crate::programs::path_with_pid);
    let is = |kind: fn(&Path) -> bool| program.as_deref().is_some_and(kind);
    let is_chromium = is(is_chromium);
    let at = |point| ax::at_point(&app, point);
    // It, or a part of it.
    let is_meant = |it: &CFType| line_of(it, Some(&meant)).last() == Some(&meant);
    let mut point = point;
    let there = match () {
        () if is_chromium => once_told(|| at(point), |a, b| a == b, is_meant),
        () if is(is_gecko) => {
            let frame = Told::of(&meant).ok().and_then(|told| told.frame());
            let (x, y, w, h) = frame.unwrap_or_default();
            let other = |point| Some((at(point).filter(|it| !is_meant(it))?, point));
            let other = near(point, [x, y, w, h]).into_iter().find_map(other);
            other.map(|(it, there)| {
                point = there;
                it
            })
        }
        () => at(point),
    };
    // It does not tell.
    let Some(there) = there.filter(|it| !is_meant(it)) else {
        return Ok(Hit::Meant);
    };
    let line = line_of(&there, None);
    let own = line_of(&meant, None);
    // It has gone since the look, and what is there now has come in its place.
    if own.len() < 2 || Told::of(&meant).is_err_and(|why| why == GONE) {
        return Err(NOT_THERE.into());
    }
    let pairs = line.iter().rev().zip(own.iter().rev());
    let shared = pairs.take_while(|(a, b)| a == b).count();
    let things = |line: &[CFType]| -> Vec<Thing> { line.iter().map(thing).collect() };
    let own = things(&own);
    let is_around = shared == line.len();
    if is_around && is_chromium && is_never_told(&own) {
        return Ok(Hit::Meant);
    }
    Ok(instead(&things(&line), &own, shared, point))
}

/// Whether Chrome never tells that a point is on the first one of `line`, see `once_told`.
fn is_never_told(line: &[Thing]) -> bool {
    match line {
        [it, ..] if ["MenuItem", "RadioButton", "TabItem"].contains(&&it.role[..]) => true,
        [it, list, ..] => it.role == "StaticText" && list.role == "List",
        _ => false,
    }
}

/// The element and what it is in, up to `end`, or to the window.
fn line_of(element: &CFType, end: Option<&CFType>) -> Vec<CFType> {
    let mut line = vec![element.clone()];
    while line.len() < MAX_DEPTH && line.last() != end {
        let above = line.last().and_then(|it| attribute(it, "AXParent"));
        match above {
            Some(above) => line.push(above),
            None => break,
        }
    }
    line
}

fn thing(element: &CFType) -> Thing {
    let Ok(told) = Told::of(element) else {
        // It is gone.
        return Thing::default();
    };
    let (role, subrole) = (told.text("AXRole"), told.text("AXSubrole"));
    let role = common_role(element, &told, (&role, &subrole), Within::default());
    let shown = ["AXTitle", "AXDescription", "AXValue"];
    let shown = &shown[..if is_secret(role, &subrole) { 2 } else { 3 }];
    let (x, y, w, h) = told.frame().unwrap_or_default();
    Thing {
        role: short(role).to_owned(),
        name: told.first(shown).unwrap_or_default(),
        frame: [x, y, w, h],
    }
}

fn told_before(id: &str) -> Result<CFType, String> {
    crate::permission::able(capslockx_core::access::Access::Read)?;
    let element = id.parse().ok().and_then(|number| known().find(number));
    element.ok_or_else(|| NOT_THERE.into())
}

const NOT_THERE: &str = "not_found: that is not there any more";

// ── Pages ────────────────────────────────────────────────────────────────────

/// One of Chrome, Firefox, or of what is built on them.
fn shows_pages(pid: i32) -> bool {
    crate::programs::path_with_pid(pid).is_some_and(|path| is_chromium(&path) || is_gecko(&path))
}

/// Firefox, and what is built on it.
fn is_gecko(program: &Path) -> bool {
    program.join("Contents/MacOS/XUL").exists()
}

/// Such as Chrome, with its "Google Chrome Framework.framework", and all of Electron.
fn is_chromium(program: &Path) -> bool {
    let frameworks = std::fs::read_dir(program.join("Contents/Frameworks"));
    let mut names = frameworks.into_iter().flatten().flatten();
    names.any(|it| {
        it.file_name()
            .to_string_lossy()
            .ends_with(" Framework.framework")
    })
}

/// A program that takes clx for a screen reader.
struct Audience {
    app: CFType,
    pid: i32,
    since: Instant,
    last: Instant,
}

// An accessibility element is an immutable name for something in another process.
unsafe impl Send for Audience {}

static AUDIENCE: Mutex<Option<Audience>> = Mutex::new(None);

/// Who sets this is a screen reader. It has side effects: such a program is slower, and moves
/// its windows slowly when another program places them.
const SCREEN_READER: &str = "AXEnhancedUserInterface";
/// For so long Chrome waits whether the screen reader stays.
const WAKES: Duration = Duration::from_millis(2500);
/// It does not tell more.
const TELLS_NOT: Duration = Duration::from_secs(5);
/// Nobody has looked for so long, so clx is none any more.
const LEAVES: Duration = Duration::from_secs(60);

/// Whether the program will soon tell more about its page. To others than a screen reader
/// Chrome does not say what is on, and how a list is sorted.
fn is_waking(app: &CFType, pid: i32, lacks_states: bool) -> bool {
    let mut audience = AUDIENCE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(it) = audience.as_mut().filter(|it| it.pid == pid) {
        it.last = Instant::now();
        let time = if lacks_states { TELLS_NOT } else { WAKES };
        return it.since.elapsed() < time;
    }
    let is_told = attribute(app, SCREEN_READER).and_then(|it| it.downcast::<CFBoolean>());
    let program = crate::programs::path_with_pid(pid);
    if is_told.is_some_and(bool::from) || !program.is_some_and(|path| is_chromium(&path)) {
        return false;
    }
    let now = Instant::now();
    let next = Audience {
        app: app.clone(),
        pid,
        since: now,
        last: now,
    };
    let before = audience.take();
    before.iter().for_each(Audience::leave);
    next.remember();
    ax::set(app, SCREEN_READER, &CFBoolean::true_value().as_CFType());
    *audience = Some(next);
    // Or else that one is still waiting.
    if before.is_none() {
        std::thread::spawn(|| {
            while !leave_when_idle() {
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
    true
}

/// Whether there is no audience any more.
fn leave_when_idle() -> bool {
    let mut audience = AUDIENCE.lock().unwrap_or_else(|e| e.into_inner());
    if audience
        .as_ref()
        .is_some_and(|it| it.last.elapsed() > LEAVES)
    {
        audience.take().iter().for_each(Audience::leave);
    }
    audience.is_none()
}

/// Before clx ends. Not for a signal handler, which must not wait for another program.
pub fn leave() {
    if let Ok(mut audience) = AUDIENCE.try_lock() {
        audience.take().iter().for_each(Audience::leave);
    }
}

impl Audience {
    /// The program must not be left as it is: it stays so until it ends. And the next clx would
    /// take it for one that somebody else listens to.
    fn remember(&self) {
        let of = json!({ "pid": self.pid, "since": crate::programs::start_of(self.pid) });
        let _ = std::fs::write(note(), of.to_string());
    }

    fn leave(&self) {
        // The user can have taken the permission back meanwhile, and then this could hang.
        if crate::permission::may_control() {
            let no = CFBoolean::false_value().as_CFType();
            ax::set(&self.app, SCREEN_READER, &no);
        }
        let _ = std::fs::remove_file(note());
    }
}

/// Which program takes clx for a screen reader now.
fn note() -> std::path::PathBuf {
    crate::config_store::config_path().with_file_name("listens-to.json")
}

/// Takes back what a clx has left behind that was killed. For the start, once clx may do that.
pub fn undo_leftover() {
    let Ok(text) = std::fs::read_to_string(note()) else {
        return;
    };
    let _ = std::fs::remove_file(note());
    let told: Value = serde_json::from_str(&text).unwrap_or_default();
    let pid = told["pid"].as_i64().unwrap_or_default() as i32;
    // The number can belong to another program by now.
    let since = crate::programs::start_of(pid);
    if since.is_some() && since == told["since"].as_u64() {
        // It can be busy, and the keys must not wait for it.
        std::thread::spawn(move || {
            let no = CFBoolean::false_value().as_CFType();
            ax::app(pid).map(|app| ax::set(&app, SCREEN_READER, &no));
        });
    }
}

// ── Numbers ──────────────────────────────────────────────────────────────────

/// Numbers for elements, so that the next look can tell which one is which. Only
/// comparing them says so for sure: a hash can be shared.
#[derive(Default)]
struct Known {
    by_hash: HashMap<usize, Vec<Numbered>>,
    last: u64,
    pages: HashMap<u64, Before>,
}

/// What was directly in a page while no question was in front of that.
#[derive(Default)]
struct Before {
    /// Of the page. What comes at another one is no question.
    address: String,
    parts: Vec<u64>,
    /// Where it was, if there was only one.
    only: Option<Frame>,
}

struct Numbered {
    element: CFType,
    number: u64,
    seen: Instant,
}

// Accessibility elements are immutable names for something in another process.
unsafe impl Send for Known {}

/// An element that no look has seen for so long gets a new number.
const FORGET: Duration = Duration::from_secs(60);
/// But what was in a page is needed as long as somebody can come back to it.
const FORGET_PAGE: Duration = Duration::from_secs(24 * 60 * 60);

fn known() -> MutexGuard<'static, Known> {
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

impl Known {
    fn number(&mut self, element: &CFType) -> u64 {
        let alike = self.by_hash.entry(ax::hash(element)).or_default();
        if let Some(it) = alike.iter_mut().find(|it| it.element == *element) {
            it.seen = Instant::now();
            return it.number;
        }
        self.last += 1;
        alike.push(Numbered {
            element: element.clone(),
            number: self.last,
            seen: Instant::now(),
        });
        self.last
    }

    /// Firefox does not say that a `<dialog>` is one, but while that waits for an answer, it tells
    /// nothing else of the page. So this is one if it is alone now and there was more before.
    fn has_question(&mut self, page: &CFType, frame: Option<Frame>, parts: &[CFType]) -> bool {
        let address = attribute(page, "AXURL").and_then(|it| it.downcast::<CFURL>());
        let address = address.map(|it| it.get_string().to_string());
        let page = self.number(page);
        let only = match parts {
            [only] => Told::of(only).ok(),
            _ => None,
        };
        let now = Before {
            address: address.unwrap_or_default(),
            parts: parts.iter().take(200).map(|it| self.number(it)).collect(),
            only: only.as_ref().and_then(Told::frame),
        };
        let is_group = only.is_some_and(|told| {
            told.text("AXRole") == "AXGroup" && told.text("AXSubrole") == "AXUnknown"
        });
        let before = self.pages.get(&page).filter(|_| is_group);
        let is_question = before
            .zip(frame)
            .is_some_and(|(before, page)| now.is_question(before, page));
        if !is_question {
            self.pages.insert(page, now);
        }
        is_question
    }

    fn find(&self, number: u64) -> Option<CFType> {
        let mut all = self.by_hash.values().flatten();
        let it = all.find(|it| it.number == number)?;
        Some(it.element.clone())
    }

    fn forget_old(&mut self) {
        let time = |number| match self.pages.contains_key(&number) {
            true => FORGET_PAGE,
            false => FORGET,
        };
        self.by_hash.retain(|_, alike| {
            alike.retain(|it| it.seen.elapsed() < time(it.number));
            !alike.is_empty()
        });
        let there = self.by_hash.values().flatten().map(|it| it.number);
        let there: HashSet<u64> = there.collect();
        self.pages.retain(|page, _| there.contains(page));
    }
}

/// A page that is not complete yet. Firefox says only how far it is, and that is 0 or 1.
fn is_loading(page: &CFType) -> bool {
    let told = |name| attribute(page, name).map(|it| state_of(&it));
    let part = told("AXLoadingProgress").and_then(|part| part.parse::<f64>().ok());
    told("AXLoaded").is_some_and(|it| it == "0") || part.is_some_and(|part| part < 1.0)
}

impl Before {
    /// The only one here is a `<dialog>` over what was there `before`: it is new, and in the middle
    /// of the `page`.
    fn is_question(&self, before: &Self, page: Frame) -> bool {
        let Some((only, own)) = self.parts.first().zip(self.only) else {
            return false;
        };
        if before.parts.contains(only) || before.address != self.address {
            return false;
        }
        let (across, down) = in_the_middle(own, page);
        match before.only {
            // All of the page was in one, such as a form. That can have been made anew, or this is
            // the next one, and both can be in the middle.
            Some(then) => {
                let is_as_large = (then.2 - own.2).abs() < 3.0 && (then.3 - own.3).abs() < 3.0;
                let was_there = in_the_middle(then, page) == (true, true);
                across && down && !is_as_large && !was_there
            }
            // What is as wide as the page is in its middle anyway.
            None => before.parts.len() > 1 && across && (down || own.0 - page.0 > BAR),
        }
    }
}

/// The bar that scrolls a page.
const BAR: f64 = 20.0;

/// Whether it is in the middle from left to right, and from top to bottom.
fn in_the_middle((x, y, w, h): Frame, (left, top, wide, high): Frame) -> (bool, bool) {
    let is_even = |before: f64, after: f64| (before - after).abs() <= BAR;
    let across = is_even(x - left, left + wide - x - w);
    (across, is_even(y - top, top + high - y - h))
}

// ── One look ─────────────────────────────────────────────────────────────────

/// x, y, width, height
type Frame = (f64, f64, f64, f64);

/// kAXErrorInvalidUIElement: it went away during the walk.
const GONE: i32 = -25202;

/// What an element says about itself, all in one question.
struct Told(CFArray<CFType>);

impl Told {
    const ASKED: [&'static str; 14] = [
        "AXRole",
        "AXSubrole",
        "AXTitle",
        "AXDescription",
        "AXValue",
        "AXPosition",
        "AXSize",
        "AXChildren",
        "AXEnabled",
        "AXSortDirection",
        "AXFocused",
        "AXPlaceholderValue",
        "AXSelected",
        "AXMenuItemMarkChar",
    ];

    /// `Err` with the code of the system.
    fn of(element: &CFType) -> Result<Self, i32> {
        attributes(element, &Self::ASKED).map(Self)
    }

    fn value(&self, name: &str) -> Option<CFType> {
        let at = Self::ASKED.iter().position(|asked| *asked == name);
        let value = self.0.get(at.expect("asked for") as isize)?;
        Some((*value).clone())
    }

    fn text(&self, name: &str) -> String {
        self.value(name).map(|v| text_of(&v)).unwrap_or_default()
    }

    /// The first of these that says something.
    fn first(&self, names: &[&str]) -> Option<String> {
        let mut texts = names.iter().map(|name| self.text(name));
        texts.find(|text| !text.trim().is_empty())
    }

    fn is(&self, name: &str) -> Option<bool> {
        let value = self.value(name)?;
        // Chrome answers with numbers.
        let number = || value.downcast::<CFNumber>()?.to_i64().map(|n| n != 0);
        value
            .downcast::<CFBoolean>()
            .map(bool::from)
            .or_else(number)
    }

    fn frame(&self) -> Option<Frame> {
        let (x, y) = point_of(&self.value("AXPosition")?)?;
        let (w, h) = size_of(&self.value("AXSize")?)?;
        Some((x, y, w, h))
    }

    fn children(&self) -> Vec<CFType> {
        self.value("AXChildren")
            .map_or_else(Vec::new, |it| ax::list(&it))
    }
}

/// What holds for an element because of what it is in.
#[derive(Clone, Copy, Default)]
struct Within {
    depth: usize,
    /// So many of those that are listed have it in them. The others cannot be counted by who
    /// reads the list.
    holders: usize,
    /// The part of the window that shows it. What is scrolled out of that cannot be
    /// clicked, something else is there.
    clip: Option<Frame>,
    /// What scrolls when the wheel is turned over it.
    view: Option<Frame>,
    /// The page that it is in, as the browser tells it. The edge of the window can hide some of that.
    page: Option<Frame>,
    /// Of what it is directly in.
    parent: Option<Frame>,
    /// What it is directly in, by its place in `parts`.
    part: Option<usize>,
    /// Something that it is in is out of view, as far as Chrome tells that.
    is_hidden: bool,
    /// Of what it is in, and of which more than a line can be seen.
    solid: Option<Frame>,
    /// A list or a table: what is in it is selected or not.
    selectable: bool,
    selected: Option<bool>,
    in_menu: bool,
    in_menu_bar: bool,
    in_page: bool,
    /// Directly in what has tabs.
    in_tabs: bool,
    /// Directly in a button that opens a list.
    in_box: bool,
    /// In a list. On a page its entries are groups that are directly in it. Elsewhere they can be
    /// texts that are in groups.
    in_list: bool,
    /// What it says belongs to the name of something that it is in.
    in_name: bool,
    /// All that Firefox tells of a page is a question over that.
    is_question: bool,
}

/// A part of a name.
#[derive(Clone)]
struct Said {
    text: String,
    frame: Frame,
    /// The text beside it says the same.
    is_switch: bool,
    /// It can be a part of a word: a text, or a link in it.
    is_text: bool,
    /// It goes on, but nobody is told how.
    is_cut: bool,
}

impl Said {
    fn new(text: &str, frame: Frame) -> Self {
        Self {
            text: text.to_owned(),
            frame,
            is_switch: false,
            is_text: true,
            is_cut: is_cut(text),
        }
    }
}

/// `text_of` may have left out the rest.
fn is_cut(text: &str) -> bool {
    text.chars().count() == ax::MAX_TEXT
}

struct Look<'a> {
    title: String,
    /// The number of the window, or 0 if it has none.
    window: u64,
    items: Vec<Value>,
    /// All of the pages, to find out where that is what is out of view.
    parts: Vec<Part>,
    truncated: bool,
    /// A page of a browser is in it.
    has_page: bool,
    /// Something can be on, but does not tell.
    lacks_states: bool,
    /// So many texts out of view were asked where they are, and so many have told it.
    asked: usize,
    told: usize,
    /// The heads of the columns and rows of tables on pages.
    heads: Vec<CFType>,
    /// For the names of the cells and entries that are being read.
    said: Vec<Said>,
    app: &'a CFType,
    beyond: bool,
    seen: usize,
    began: Instant,
    /// From front to back.
    windows: Vec<Shown>,
    /// The menus that are open now.
    menus: Vec<Frame>,
}

impl<'a> Look<'a> {
    fn at(app: &'a CFType, beyond: bool) -> Result<Self, String> {
        // This question wakes browsers, see `capslockx_core::pages`.
        let _ = attribute(app, "AXRole");
        let window = window_of(app);
        let mut look = Look {
            title: window.as_ref().map(title_of).unwrap_or_default(),
            window: window.as_ref().and_then(ax::window_id).map_or(0, u64::from),
            items: Vec::new(),
            parts: Vec::new(),
            truncated: false,
            has_page: false,
            lacks_states: false,
            asked: 0,
            told: 0,
            heads: Vec::new(),
            said: Vec::new(),
            app,
            beyond,
            seen: 0,
            began: Instant::now(),
            windows: on_screen(),
            menus: Vec::new(),
        };
        // First, because a window can have so much in it that not all is read.
        look.menu_bar();
        look.truncated = false;
        let mut menu_bar = std::mem::take(&mut look.items);
        match &window {
            // On another desktop, for example. A click would go to what is here.
            Some(window) if !look.shows(window) => return Err(NOT_SHOWN.into()),
            Some(window) => {
                look.visit(window, Within::default());
                look.unfold();
                look.find_focus(window);
            }
            None => {
                let why = without_a_window(app, &look.windows);
                if menu_bar.is_empty() || !why.starts_with("no_window") {
                    return Err(why);
                }
            }
        }
        look.items.append(&mut menu_bar);
        look.find_covers(window.as_ref());
        Ok(look)
    }

    /// The desktop is there as well, though it is not among the windows. And of a window without
    /// a number nobody knows.
    fn shows(&self, window: &CFType) -> bool {
        let is_shown = |id| self.windows.iter().any(|it| it.id == id);
        ax::window_id(window).is_none_or(is_shown) || is_desktop(window)
    }

    /// Of the program in front. Its closed menus are not listed.
    fn menu_bar(&mut self) {
        let Some(bar) = attribute(self.app, "AXMenuBar") else {
            return;
        };
        let within = Within {
            in_menu_bar: true,
            depth: 1,
            ..Within::default()
        };
        for item in children(&bar) {
            self.visit(&item, within);
        }
    }

    fn visit(&mut self, element: &CFType, at: Within) {
        let late = self.began.elapsed() > BUDGET;
        if self.seen >= MAX_ELEMENTS || at.depth > MAX_DEPTH || late {
            self.truncated = true;
            return;
        }
        self.seen += 1;
        let told = match Told::of(element) {
            Ok(told) => told,
            Err(why) => {
                // An app that is too busy to answer has not said that nothing is there.
                self.truncated |= why != GONE || at.depth == 0;
                return;
            }
        };
        let subrole = told.text("AXSubrole");
        let role = told.text("AXRole");
        let role = match common_role(element, &told, (&role, &subrole), at) {
            "AXCell" if self.heads.contains(element) => "AXHeaderItem",
            role => role,
        }
        .to_owned();
        // Its buttons have no names, and the lines have `scroll`. And the dot in front of an entry
        // says nothing.
        if role == "AXScrollBar" || role == "AXListMarker" {
            return;
        }
        let frame = told.frame();
        // Right after Firefox has begun to tell of it, it has no size yet, but what is in it has.
        self.has_page |= role == "AXWebArea" && frame.is_some_and(|it| it.2 > 0.0 && it.3 > 0.0);
        if at.in_page && is_table(&role) {
            for heads in ["AXColumnHeaderUIElements", "AXRowHeaderUIElements"] {
                let heads = attribute(element, heads);
                self.heads.extend(heads.iter().flat_map(ax::list));
            }
        }
        let mut children = told.children();
        if let ("AXPopUpButton", Some(frame)) = (&role[..], frame) {
            children.retain(|child| !is_shown_elsewhere(child, frame));
        }
        let Some(mut below) = self.below(&told, &role, &children, at) else {
            return;
        };
        let is_hidden = at.in_page && frame.is_some_and(|it| is_squeezed(it, &at));
        below.is_hidden |= is_hidden;
        // Whoever gets to know of it, or of what it is in, has to be told where it is.
        let is_asked = self.beyond || at.in_name && !at.is_hidden;
        let place = (role == "AXStaticText" && is_hidden && is_asked)
            .then(|| self.place_of_text(element, &told))
            .flatten();
        if let Some(frame) = frame.filter(|_| self.beyond && below.in_page) {
            below.part = Some(self.parts.len());
            let mut part = part_of(&role, frame, is_hidden, place, &at);
            part.is_rtl = place.is_some() && told.text("AXValue").chars().any(is_rtl);
            self.parts.push(part);
        }
        if role == "AXWebArea" {
            below.is_question = known().has_question(element, frame, &children);
        }
        let secret = is_secret(&role, &subrole);
        // A button in a marked row is not marked itself.
        let own = told.is("AXSelected") == Some(true) || !is_control(&role);
        let selected = below.selected.filter(|_| own);
        // Of a page, or of a text that is longer than the window, what can be seen.
        let is_cut = role == "AXWebArea" || frame.is_some_and(|it| is_larger(it, at.clip));
        let part = frame.map(|frame| overlap(frame, at.clip));
        let part = part.filter(|(_, _, w, h)| is_cut && *w > 0.0 && *h > 0.0);
        let frame = part.or(frame);
        // The other systems call it like all that is in it.
        let by_content =
            at.in_page && matches!(&role[..], "AXCell" | "AXHeaderItem" | "AXListItem");
        let (first, before) = (self.items.len(), self.said.len());
        if by_content {
            below.holders += 1;
            below.in_name = true;
        // The window itself is not listed, but a question that is one.
        } else if let Some(frame) = frame.filter(|_| at.depth > 0 || role == "AXDialog") {
            let is_listed = self.list(element, &told, &role, frame, at, selected, None);
            below.holders += usize::from(is_listed);
            self.note_part(is_listed, below.part);
        }
        if secret {
            return;
        }
        if at.in_name && !by_content && self.says(&told, &role, place) {
            below.in_name = false;
        }
        if is_table(&role) {
            leave_out(element, &mut children, self.beyond, at.in_page);
        }
        let header = header_of(element, &role, at);
        let rows = header.as_ref().map_or(below, |header| under(header, below));
        for child in children {
            let is_header = Some(&child) == header.as_ref();
            self.visit(&child, if is_header { below } else { rows });
            if self.truncated {
                break;
            }
        }
        if by_content {
            let (said, mut is_cut) = joined(self.said.split_off(before));
            let own = told.first(&["AXTitle", "AXDescription"]);
            is_cut &= own.is_none();
            let name = own.unwrap_or(said);
            let frame = frame.unwrap_or_default();
            if at.in_name {
                let mut said = Said::new(&name, frame);
                said.is_cut |= is_cut;
                self.said.push(said);
            }
            is_cut |= name.chars().count() > ax::MAX_TEXT;
            let name: String = name.chars().take(ax::MAX_TEXT).collect();
            // Of one that was not read to its end only the texts are told.
            let is_listed = !self.truncated
                && self.list(
                    element,
                    &told,
                    &role,
                    frame,
                    at,
                    selected,
                    Some((name, is_cut)),
                );
            self.note_part(is_listed, below.part);
            self.put_before(first, is_listed);
        }
    }

    /// Notes what a name has of it, if it is a part of one. Returns whether that is all of it.
    /// `place`: where a text is that is out of view.
    fn says(&mut self, told: &Told, role: &str, place: Option<Frame>) -> bool {
        // What is in a field changes, and so would the name.
        if is_input(role) {
            return true;
        }
        let shown = ["AXTitle", "AXDescription", "AXValue"];
        // Of anything else that is only a state, or in Safari the first text in it.
        let shown = &shown[..if role == "AXStaticText" { 3 } else { 2 }];
        let text = told.first(shown);
        if let Some(text) = &text {
            let frame = place.or(told.frame()).unwrap_or_default();
            let mut said = Said::new(text, frame);
            said.is_switch = matches!(role, "AXCheckBox" | "AXRadioButton");
            said.is_text = matches!(role, "AXStaticText" | "AXLink");
            self.said.push(said);
        }
        text.is_some()
    }

    /// Where a text is that is out of view, if the browser tells that.
    fn place_of_text(&mut self, element: &CFType, told: &Told) -> Option<Frame> {
        let text = told.first(&["AXValue"])?;
        let place = ax::place_of_text(element, text.encode_utf16().count());
        self.asked += 1;
        self.told += usize::from(place.is_some());
        place
    }

    /// Chrome tells where a text is only to a screen reader, and first says that it has no size.
    fn lacks_places(&self) -> bool {
        self.beyond && self.asked > 0 && self.told == 0
    }

    /// The last one of `items` is this one of `parts`.
    fn note_part(&mut self, is_listed: bool, part: Option<usize>) {
        if let Some((part, item)) = part.filter(|_| is_listed).zip(self.items.last_mut()) {
            self.parts[part].is_listed = true;
            item[PART] = part.into();
        }
    }

    /// Those from `first` on are in the last one, if that `is_listed`.
    fn put_before(&mut self, first: usize, is_listed: bool) {
        if !is_listed {
            for item in &mut self.items[first..] {
                item["depth"] = (item["depth"].as_i64().unwrap_or(1) - 1).into();
            }
            return;
        }
        self.items[first..].rotate_right(1);
    }

    /// Puts all that is out of view in its place, as far as anybody can tell that.
    fn unfold(&mut self) {
        let parts = std::mem::take(&mut self.parts);
        let is_any = parts.iter().any(|it| it.is_flat || it.side.is_some());
        let places = if is_any { places(&parts) } else { Vec::new() };
        for item in &mut self.items {
            let part = item.as_object_mut().and_then(|it| it.remove(PART));
            let part = part.and_then(|it| it.as_u64()).map(|it| it as usize);
            let Some((part, (across, down))) =
                part.and_then(|it| parts.get(it).zip(places.get(it)))
            else {
                continue;
            };
            if part.side.is_some() {
                put(item, ["x", "w", "cx"], *across);
            }
            if part.is_flat {
                put(item, ["y", "h", "cy"], *down);
            }
        }
    }

    /// What holds for all that is in it. `None`: nobody can see that.
    fn below(
        &mut self,
        told: &Told,
        role: &str,
        children: &[CFType],
        at: Within,
    ) -> Option<Within> {
        let frame = told.frame();
        let mut below = Within {
            depth: at.depth + 1,
            in_menu_bar: false,
            in_page: at.in_page || role == "AXWebArea",
            in_tabs: role == "AXTabGroup",
            in_box: role == "AXPopUpButton",
            in_list: match role {
                "AXList" => !at.in_page || told.text("AXSubrole") == "AXContentList",
                "AXGroup" | "AXScrollArea" => at.in_list && !at.in_page,
                _ => false,
            },
            is_question: false,
            ..at
        };
        match (role, frame) {
            ("AXMenu", Some(frame)) if frame.2 <= 0.0 || frame.3 <= 0.0 => return None,
            // Firefox tells of it before it can be seen, and after.
            ("AXMenu", Some(frame)) if at.in_box && !self.has_own_window(frame) => return None,
            ("AXMenu", Some(frame)) if self.has_own_window(frame) => {
                self.menus.push(frame);
                let open = Some(without_arrows(frame, children));
                below = Within {
                    depth: below.depth,
                    holders: below.holders,
                    clip: open,
                    view: open,
                    in_menu: true,
                    ..Within::default()
                };
            }
            // It hangs on something in the window, and lies over the edge of that.
            ("AXPopover", Some(_)) if !at.in_page => (below.clip, below.view) = (frame, frame),
            // Only the part that shows them.
            ("AXScrollArea" | "AXWebArea", Some(frame)) => {
                let part = overlap(frame, at.clip);
                below.clip = Some(part);
                // What is only a line is out of view itself.
                let least = if at.in_page { THIN } else { 0.0 };
                if part.2 > least && part.3 > least {
                    below.view = below.clip;
                }
            }
            (_, Some((x, y, w, h))) if at.depth == 0 => {
                let inside = Some((x + EDGE, y, w - 2.0 * EDGE, h - EDGE));
                (below.clip, below.view) = (inside, inside);
            }
            _ => {}
        }
        if role == "AXWebArea" {
            below.page = frame;
        }
        below.parent = frame.or(at.parent);
        below.solid = frame
            .filter(|(_, _, w, h)| *w > THIN && *h > THIN)
            .or(at.solid);
        below.selectable |= is_collection(role, &told.text("AXSubrole"));
        below.selected = match told.is("AXSelected") {
            Some(true) => Some(true),
            Some(false) if at.selectable && at.selected.is_none() => Some(false),
            _ => at.selected,
        };
        Some(below)
    }

    /// If it says something, and can be seen. Returns whether that is so. `name`: what is in it, and
    /// whether that goes on.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &mut self,
        element: &CFType,
        told: &Told,
        role: &str,
        frame: Frame,
        at: Within,
        selected: Option<bool>,
        name: Option<(String, bool)>,
    ) -> bool {
        let subrole = told.text("AXSubrole");
        let secret = is_secret(role, &subrole);
        let shown = ["AXTitle", "AXDescription", "AXValue"];
        let by_content = name.is_some();
        let (name, goes_on) = name.unzip();
        let mut label = name.or_else(|| told.first(&shown[..if secret { 2 } else { 3 }]));
        let mut role = role;
        // As on Windows, so that `click all button "Close"` leaves the window alone.
        if let Some(name) = window_button(&subrole).filter(|_| at.depth == 1) {
            role = "AXWindowButton";
            label = Some(name.into());
        }
        if at.in_menu_bar {
            role = "AXMenuItem";
        }
        let is_box = role == "AXPopUpButton";
        // What the text before it says, and not only what is chosen in it.
        let title = || {
            let title = attribute(element, "AXTitleUIElement").map(|it| label_of(&it));
            title.filter(|title| !title.trim().is_empty())
        };
        if is_box && told.first(&["AXTitle", "AXDescription"]).is_none() {
            label = title().or(label);
        }
        let label = label.unwrap_or_default();
        let mut goes_on = goes_on == Some(true) || is_cut(&label);
        let (_, _, w, h) = frame;
        let out =
            !reachable(clicked(role, frame), at.clip) || at.in_page && is_squeezed(frame, &at);
        let is_there = w > 0.0 && h > 0.0 && (!out || self.beyond && at.view.is_some());
        let is_hidden = || at.in_menu_bar && !self.shows_menu_bar(frame);
        if !worth_listing(role, &label) || !is_there || is_hidden() {
            return false;
        }
        let mut item = item(role, &label, frame, at.holders);
        // The same thing has the same one in the next look.
        item["id"] = known().number(element).to_string().into();
        if role == "AXWebArea" && is_loading(element) {
            item["loading"] = true.into();
        }
        if is_input(role) {
            // `text` can be what is in the field, so say what it is for.
            let label = told.first(&["AXTitle", "AXDescription"]).or_else(title);
            let label = label.unwrap_or_else(|| told.text("AXPlaceholderValue"));
            goes_on = is_cut(&label);
            item["label"] = label.into();
        }
        if goes_on {
            item["more"] = true.into();
        }
        if secret {
            item["secret"] = true.into();
        }
        // The one that stands out in a menu takes the keys. It is not chosen yet.
        let is_entry = role == "AXMenuItem";
        if told.is("AXFocused") == Some(true) || is_entry && selected == Some(true) {
            item["focused"] = true.into();
        }
        // A password must not get out here either.
        if !secret {
            let is_marked = !told.text("AXMenuItemMarkChar").is_empty();
            let state = match is_marked {
                true => "1".into(),
                false => told
                    .value("AXValue")
                    .map_or_else(String::new, |it| state_of(&it)),
            };
            self.lacks_states |= state.is_empty() && matches!(role, "AXCheckBox" | "AXRadioButton");
            // The number of a heading is only its size.
            let tells = !state.is_empty() && role != "AXHeading" && !by_content;
            if tells && (state != label || is_box || is_input(role)) {
                item["value"] = state.into();
                let length = told.value("AXValue").and_then(|it| ax::length_of(&it));
                if let Some(length) = length {
                    item["length"] = length.into();
                }
            }
        }
        if told.is("AXEnabled") == Some(false) {
            item["enabled"] = false.into();
        }
        if let Some(sort) = sort_of(&told.text("AXSortDirection")) {
            item["sort"] = sort.into();
        }
        if let Some(selected) = selected.filter(|_| !is_entry) {
            item["selected"] = selected.into();
        }
        if at.in_menu_bar {
            item["menu_bar"] = true.into();
        }
        if at.in_menu || at.in_menu_bar {
            item["on_top"] = true.into();
        }
        if out {
            item["out"] = true.into();
            let is_hidden = at.in_page && is_squeezed(frame, &at);
            let view = if is_hidden {
                shown_by(frame, &at)
            } else {
                at.view
            };
            item["view"] = view.map(whole).into();
        }
        self.items.push(item);
        true
    }

    /// The field that takes what is typed, also where nothing says so itself: such as the one
    /// for a new name in the Finder, which is in no window.
    fn find_focus(&mut self, window: &CFType) {
        let Some(focus) = attribute(self.app, "AXFocusedUIElement") else {
            return;
        };
        let role = attribute(&focus, "AXRole").map(|role| text_of(&role));
        if !role.is_some_and(|role| is_input(&role)) {
            return;
        }
        let id = Value::from(known().number(&focus).to_string());
        if !self.items.iter().any(|item| item["id"] == id) {
            let Some(within) = self.place_of(&focus, window) else {
                return;
            };
            let first = self.items.len();
            self.visit(&focus, within);
            // It belongs into the innermost one that is listed.
            let line = line_of(&focus, Some(window));
            let outer = line.iter().skip(1).find_map(|it| {
                let id = Value::from(known().number(it).to_string());
                self.items[..first].iter().position(|item| item["id"] == id)
            });
            if let Some(outer) = outer {
                let depth = |item: &Value| item["depth"].as_i64().unwrap_or_default();
                let below = depth(&self.items[outer]) + 1;
                for item in &mut self.items[first..] {
                    item["depth"] = (depth(item) + below).into();
                }
                let some = self.items.len() - first;
                self.items[outer + 1..].rotate_right(some);
            }
        }
        if let Some(item) = self.items.iter_mut().find(|item| item["id"] == id) {
            item["focused"] = true.into();
        }
    }

    /// What holds for `element` because of what it is in. `None` if that is gone.
    fn place_of(&mut self, element: &CFType, window: &CFType) -> Option<Within> {
        let line = line_of(element, Some(window));
        if line.last() != Some(window) {
            let frame = Told::of(window).ok().and_then(|told| told.frame());
            return Some(Within {
                depth: 1,
                clip: frame,
                view: frame,
                ..Within::default()
            });
        }
        // It can be scrolled away in one of them.
        let mut at = Within::default();
        for pair in line.windows(2).rev() {
            let (child, it) = (&pair[0], &pair[1]);
            let told = Told::of(it).ok()?;
            let (role, subrole) = (told.text("AXRole"), told.text("AXSubrole"));
            let role = common_role(it, &told, (&role, &subrole), at).to_owned();
            let header = header_of(it, &role, at).filter(|header| header != child);
            at = self.below(&told, &role, &told.children(), at)?;
            at = header.map_or(at, |header| under(&header, at));
        }
        Some(at)
    }

    /// Marks what lies under a menu, or under a window of another program.
    fn find_covers(&mut self, window: Option<&CFType>) {
        let own = ax::pid(self.app).unwrap_or_default();
        let mut windows = self.windows.iter();
        let at = match window.map(ax::window_id) {
            // All others lie over the desktop, which is not among them.
            Some(Some(id)) => windows.position(|it| it.id == id).unwrap_or(windows.len()),
            // It has no number, so it is taken for the first one of its program. Another
            // program can have drawn it, and then nobody knows.
            Some(None) => windows
                .position(|it| it.pid == own && it.layer == 0)
                .unwrap_or_default(),
            None => 0,
        };
        let above = &self.windows[..at];
        for item in &mut self.items {
            let on_top = item.as_object_mut().and_then(|it| it.remove("on_top"));
            if on_top.is_some() || item.get("out").is_some() {
                continue;
            }
            let number = |key| item[key].as_f64().unwrap_or_default();
            let point = (number("cx"), number("cy"));
            let (by, is_own) = match self.menus.is_empty() {
                // A click beside it only closes it, wherever that is.
                false => ("an open menu", true),
                true => match covered_by(above, item, own, point) {
                    Some(cover) => (&cover.owner[..], cover.pid == own),
                    None => continue,
                },
            };
            item["covered"] = true.into();
            item["by"] = by.into();
            if is_own {
                item["own"] = true.into();
            }
        }
    }

    /// A menu of the system, not a part of a page that is called so.
    fn has_own_window(&self, frame: Frame) -> bool {
        let own = ax::pid(self.app).unwrap_or_default();
        let (x, y, w, h) = frame;
        let is_it = |it: &Shown| match it.pid == own {
            true => contains(as_frame(it), (x + w / 2.0, y + h / 2.0)),
            // A page of System Settings is another program, and so is what lies over the
            // whole screen.
            false => is_near(as_frame(it), frame),
        };
        self.windows.iter().any(|it| it.layer >= MENUS && is_it(it))
    }

    /// It can slide away, and is not there over a full screen.
    fn shows_menu_bar(&self, (x, y, w, h): Frame) -> bool {
        let middle = (x + w / 2.0, y + h / 2.0);
        let is_bar = |it: &&Shown| it.layer == MENU_BAR && it.visible;
        let mut bars = self.windows.iter().filter(is_bar);
        bars.any(|it| contains(as_frame(it), middle))
    }
}

fn as_frame(window: &Shown) -> Frame {
    let (x, y, w, h) = window.area;
    (x.into(), y.into(), w.into(), h.into())
}

/// It has a border of a few points.
fn is_near(a: Frame, b: Frame) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 12.0;
    near(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2) && near(a.3, b.3)
}

fn contains((x, y, w, h): Frame, (px, py): (f64, f64)) -> bool {
    (x..x + w).contains(&px) && (y..y + h).contains(&py)
}

/// The window over the middle of `item`, so that a click would go there. `above`: the windows
/// in front of the one that is meant.
fn covered_by<'a>(
    above: &'a [Shown],
    item: &Value,
    own: i32,
    point: (f64, f64),
) -> Option<&'a Shown> {
    let is_there = |it: &&Shown| it.visible && contains(as_frame(it), point);
    above.iter().find(is_there)?;
    // Some let clicks through, or have holes. Only the system knows.
    let id = window_at(point)?;
    let cover = above.iter().find(|it| it.id == id)?;
    if cover.pid == own {
        // A part of the window, such as a dialog, can be on one of its own.
        let number = item["id"].as_str()?.parse().ok()?;
        let element = known().find(number)?;
        // What is in a page of Safari knows its window only as an element.
        let window =
            ax::window_id(&element).or_else(|| ax::window_id(&attribute(&element, "AXWindow")?));
        window.filter(|window| *window != cover.id)?;
    }
    Some(cover)
}

/// The window that gets a click there.
fn window_at((x, y): (f64, f64)) -> Option<u32> {
    // AppKit counts from the bottom of the main screen.
    let point = CGPoint::new(x, CGDisplay::main().bounds().size.height - y);
    // SAFETY: it only asks the window server, which every thread may do.
    let number: isize = unsafe {
        msg_send![class!(NSWindow), windowNumberAtPoint: point, belowWindowWithWindowNumber: 0isize]
    };
    u32::try_from(number).ok().filter(|number| *number > 0)
}

/// The part of an open menu that shows entries. One that is longer than the screen has an
/// arrow over the first or the last of them.
fn without_arrows(menu: Frame, entries: &[CFType]) -> Frame {
    let (x, mut y, w, mut h) = menu;
    let frame = |it: Option<&CFType>| Told::of(it?).ok()?.frame();
    if frame(entries.first()).is_some_and(|(_, top, ..)| top < y - 1.0) {
        (y, h) = (y + ARROW, h - ARROW);
    }
    let end = menu.1 + menu.3;
    if frame(entries.last()).is_some_and(|(_, top, _, high)| top + high > end + 1.0) {
        h -= ARROW;
    }
    (x, y, w, h)
}

fn is_table(role: &str) -> bool {
    matches!(role, "AXTable" | "AXOutline")
}

/// Of a table. In a page it scrolls away with the rows.
fn header_of(element: &CFType, role: &str, at: Within) -> Option<CFType> {
    (is_table(role) && !at.in_page)
        .then(|| attribute(element, "AXHeader"))
        .flatten()
}

/// What holds for the rows of a table, which scroll away under its `header`.
fn under(header: &CFType, at: Within) -> Within {
    match Told::of(header).ok().and_then(|told| told.frame()) {
        Some(frame) if frame.3 > 0.0 => Within {
            clip: without_header(at.clip, frame),
            view: without_header(at.view, frame),
            ..at
        },
        _ => at,
    }
}

/// What is left of the part that shows a table under its `header`.
fn without_header(part: Option<Frame>, header: Frame) -> Option<Frame> {
    let (x, y, w, h) = part?;
    let end = header.1 + header.3;
    // It can be out of view itself.
    Some(match (y..y + h).contains(&end) {
        true => (x, end, w, y + h - end),
        false => (x, y, w, h),
    })
}

/// In Chrome the button of a list has the chosen entry in it, and all of them while the list is
/// open, each in the place of the button, or where that was before the page has moved. The list
/// that one can see is another one.
fn is_shown_elsewhere(child: &CFType, button: Frame) -> bool {
    let Ok(told) = Told::of(child) else {
        return false;
    };
    let (x, y, w, h) = button;
    let is_in_button = |(cx, cy, cw, ch): Frame| {
        cx >= x - 1.0 && cy >= y - 1.0 && cx + cw <= x + w + 1.0 && cy + ch <= y + h + 1.0
    };
    let frame = told.frame();
    let first = || {
        told.children()
            .first()
            .and_then(|it| Told::of(it).ok()?.frame())
    };
    match &told.text("AXRole")[..] {
        "AXMenuItem" => true,
        "AXMenu" => frame.is_some_and(is_in_button) || frame.is_some() && first() == frame,
        _ => false,
    }
}

/// The parts of a name in one line, and whether that goes on.
fn joined(mut said: Vec<Said>) -> (String, bool) {
    let mut at = 0;
    while at < said.len() {
        let beside = [at.checked_sub(1), Some(at + 1)];
        let mut beside = beside.iter().flatten().filter_map(|at| said.get(*at));
        let is_twice = |it: &Said| it.text.trim() == said[at].text.trim();
        match said[at].is_switch && beside.any(is_twice) {
            true => drop(said.remove(at)),
            false => at += 1,
        }
    }
    let mut name = String::new();
    let is_cut = said.iter().any(|it| it.is_cut);
    let mut last: Option<Said> = None;
    for it in said {
        // Some of a word can be bold.
        if !last.is_some_and(|last| goes_on(&last, &it)) {
            name.push(' ');
        }
        name += &it.text;
        last = Some(it);
    }
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (name, is_cut)
}

/// `next` begins right where `last` ends, so there is no space between them.
fn goes_on(last: &Said, next: &Said) -> bool {
    let ((lx, ly, lw, lh), (x, y, w, h)) = (last.frame, next.frame);
    // Of what is out of view nobody knows that.
    let is_told = lw > THIN && w > THIN;
    is_told
        && last.is_text
        && next.is_text
        && (lx + lw - x).abs() < 1.5
        && ly < y + h
        && y < ly + lh
}

/// What only takes time. Browsers tell each cell in its row and once more in its column, and the
/// heads a third time. And a long list has thousands of rows out of view, which are only needed
/// for a look `beyond`.
fn leave_out(table: &CFType, children: &mut Vec<CFType>, beyond: bool, in_page: bool) {
    let list = |name| attribute(table, name).map_or_else(Vec::new, |it| ax::list(&it));
    let by_hash = |some: Vec<CFType>| {
        let mut all: HashMap<usize, Vec<CFType>> = HashMap::new();
        for one in some {
            all.entry(ax::hash(&one)).or_default().push(one);
        }
        all
    };
    let is_in = |some: &HashMap<usize, Vec<CFType>>, it: &CFType| {
        some.get(&ax::hash(it))
            .is_some_and(|some| some.contains(it))
    };
    let rows = by_hash(list("AXRows"));
    if rows.is_empty() {
        return;
    }
    let columns = by_hash(list("AXColumns"));
    children.retain(|it| !is_in(&columns, it));
    if in_page {
        let heads = attribute(table, "AXHeader");
        children.retain(|it| Some(it) != heads.as_ref());
    }
    if beyond {
        return;
    }
    let visible = list("AXVisibleRows");
    if visible.is_empty() || visible.len() >= children.len() {
        return;
    }
    let visible = by_hash(visible);
    children.retain(|it| !is_in(&rows, it) || is_in(&visible, it));
}

/// The language has one word for the same thing on all systems, and in all browsers.
fn common_role<'a>(
    element: &CFType,
    told: &Told,
    (role, subrole): (&'a str, &str),
    at: Within,
) -> &'a str {
    let takes_text = || {
        ax::can_set(element, "AXValue")
            // Browsers say that of everything.
            && (!at.in_page
                || attribute(element, "AXSelectedText").is_some()
                || attribute(element, "AXEditableAncestor").as_ref() == Some(element))
    };
    let has_number = || attribute(element, "AXARIAPosInSet").is_some();
    match (role, subrole) {
        ("AXGroup", "") if at.in_list && at.in_page => "AXListItem",
        // So Firefox calls the entries that it shows under a field, from the second time on.
        ("AXUnknown", _) if at.in_menu => "AXMenuItem",
        // As in what Chrome shows under a field.
        ("AXStaticText", _) if at.in_list && !at.in_page && has_number() => "AXListItem",
        ("AXGroup", "AXUnknown") if at.is_question => "AXDialog",
        ("AXRadioButton", "AXTabButton") => "AXTabItem",
        ("AXRadioButton", _) if at.in_page && at.in_tabs => "AXTabItem",
        ("AXButton", "AXSwitch" | "AXToggle") => "AXCheckBox",
        ("AXSheet", _) | ("AXWindow", "AXDialog" | "AXSystemDialog") => "AXDialog",
        ("AXGroup", "AXApplicationDialog" | "AXApplicationAlertDialog") => "AXDialog",
        // It is only for choosing.
        ("AXComboBox", _) if !takes_text() => "AXPopUpButton",
        // A field for a number.
        ("AXIncrementor", _) if at.in_page && takes_text() => "AXTextField",
        // Over a column. It says how the rows are sorted.
        ("AXButton", "AXSortButton") => "AXHeaderItem",
        // A file in the Finder: one can write into its name only once that has the focus.
        ("AXImage" | "AXTextField", _)
            if at.selectable
                && !at.in_page
                && told.is("AXSelected").is_some()
                && told.is("AXFocused") != Some(true) =>
        {
            "AXListItem"
        }
        _ => role,
    }
}

/// What the button does with the window. The system has no name for it.
fn window_button(subrole: &str) -> Option<&'static str> {
    match subrole {
        "AXCloseButton" => Some("Close"),
        "AXMinimizeButton" => Some("Minimize"),
        "AXZoomButton" | "AXFullScreenButton" => Some("Maximize"),
        _ => None,
    }
}

/// One can mark something in it. Many lists on pages are only texts.
fn is_collection(role: &str, subrole: &str) -> bool {
    match role {
        "AXTable" | "AXOutline" | "AXBrowser" | "AXGrid" | "AXRow" | "AXCell" => true,
        "AXList" => !matches!(
            subrole,
            "AXContentList" | "AXDefinitionList" | "AXDescriptionList"
        ),
        _ => false,
    }
}

/// Something to click for itself, also within a row.
fn is_control(role: &str) -> bool {
    let controls = [
        "AXButton",
        "AXCheckBox",
        "AXLink",
        "AXMenuButton",
        "AXPopUpButton",
        "AXRadioButton",
        "AXSlider",
        "AXTabItem",
    ];
    controls.contains(&role)
}

fn is_input(role: &str) -> bool {
    matches!(
        role,
        "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSecureTextField"
    )
}

/// What a text next to a field says.
fn label_of(element: &CFType) -> String {
    ["AXValue", "AXTitle"]
        .iter()
        .filter_map(|name| attribute(element, name))
        .map(|text| text_of(&text))
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default()
}

/// A text, or the number behind a switch or a slider: 0 is off, 1 is on.
fn state_of(value: &CFType) -> String {
    if let Some(number) = value.downcast::<CFNumber>() {
        // Some have half of the digits, and would say 0.4000000059604645.
        let rounded = |n: f64| ((n * 1e6).round() / 1e6).to_string();
        // Firefox says that a day is none.
        let number = number.to_f64().filter(|n| n.is_finite());
        return number.map(rounded).unwrap_or_default();
    }
    match value.downcast::<CFBoolean>() {
        Some(yes) => u8::from(bool::from(yes)).to_string(),
        None => text_of(value),
    }
}

fn sort_of(direction: &str) -> Option<&'static str> {
    match direction {
        "AXAscendingSortDirection" => Some("ascending"),
        "AXDescendingSortDirection" => Some("descending"),
        _ => None,
    }
}

/// Password fields are listed, never what is in them.
fn is_secret(role: &str, subrole: &str) -> bool {
    role == "AXSecureTextField" || subrole == "AXSecureTextField"
}

/// Everything that says something, and controls even when they do not.
fn worth_listing(role: &str, label: &str) -> bool {
    !label.is_empty()
        || matches!(
            role,
            "AXButton"
                | "AXCheckBox"
                | "AXComboBox"
                | "AXDialog"
                | "AXLink"
                | "AXMenuButton"
                | "AXPopUpButton"
                | "AXRadioButton"
                | "AXSlider"
                | "AXTextArea"
                | "AXTextField"
                | "AXWebArea"
        )
}

/// What of `frame` can be seen within `visible`.
fn overlap((x, y, w, h): Frame, visible: Option<Frame>) -> Frame {
    let Some((vx, vy, vw, vh)) = visible else {
        return (x, y, w, h);
    };
    let (left, top) = (x.max(vx), y.max(vy));
    let (right, bottom) = ((x + w).min(vx + vw), (y + h).min(vy + vh));
    (left, top, right - left, bottom - top)
}

/// All of it can never be seen at once.
fn is_larger((_, _, w, h): Frame, visible: Option<Frame>) -> bool {
    visible.is_some_and(|(_, _, vw, vh)| w > vw || h > vh)
}

fn reachable((x, y, w, h): Frame, window: Option<Frame>) -> bool {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    w > 0.0
        && h > 0.0
        && window.is_none_or(|(wx, wy, ww, wh)| {
            (wx..=wx + ww).contains(&cx) && (wy..=wy + wh).contains(&cy)
        })
}

/// One point, but where the edge lies between two of them it takes both.
const THIN: f64 = 2.0;

/// Chrome, and what is built on it, tells of a thing out of view as if it lay there, [`THIN`], at
/// the edge of what hides it. That is also the edge of what it is directly in, or of the page.
fn is_squeezed((x, y, w, h): Frame, at: &Within) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let (narrow, flat) = (w <= THIN, h <= THIN);
    let is_at_edge = |(px, py, pw, ph): Frame| {
        let side = narrow && (near(x, px) || near(x + w, px + pw));
        let bottom = flat && near(y + h, py + ph);
        // The edge of the box around a row that ends higher.
        let below = flat && y > py + ph;
        (side, bottom || below, side || bottom || flat && near(y, py))
    };
    let parent = at.parent.map(is_at_edge);
    let mut pages = [at.clip, at.page].into_iter().flatten();
    pages.any(|page| is_at_edge(page).2)
        || parent.is_some_and(|(side, bottom, any)| match narrow && flat {
            // A page makes a checkbox so small when it draws its own over it. It is where that is.
            true => side && bottom,
            false => any,
        })
}

/// Where in an item its place in `parts` is noted, until all are read.
const PART: &str = "part";

/// What one can see of the page, or the box on it that scrolls, at whose edge this is squeezed.
fn shown_by((x, y, w, h): Frame, at: &Within) -> Option<Frame> {
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let is_at_its_edge = |(px, py, pw, ph): Frame| {
        w <= THIN && (near(x, px) || near(x + w, px + pw))
            || h <= THIN && (near(y, py) || near(y + h, py + ph))
    };
    let mut pages = [at.view, at.page].into_iter().flatten();
    match pages.any(is_at_its_edge) {
        true => at.view,
        false => at.solid.or(at.view),
    }
}

fn part_of(role: &str, frame: Frame, is_hidden: bool, place: Option<Frame>, at: &Within) -> Part {
    let (x, y, w, h) = frame;
    let mut part = Part {
        outer: at.part,
        across: Some((x, x + w)),
        down: (h > 0.0).then_some((y, y + h)),
        ..Part::default()
    };
    if is_hidden {
        part.is_lost = role == "AXStaticText" && place.is_none();
        let (narrow, flat) = (w <= THIN, h <= THIN);
        let edge = |(from, to): Span, own: Span| {
            let is_first = (own.0 - from).abs() < (own.1 - to).abs();
            let at = if is_first { from } else { to };
            Edge { at, is_first }
        };
        let (left, top, wide, high) = shown_by(frame, at).unwrap_or(frame);
        part.side = narrow.then(|| edge((left, left + wide), (x, x + w)));
        // In a corner it can be hidden only by the side.
        part.end = (flat && !narrow).then(|| edge((top, top + high), (y, y + h)));
        part.is_flat = flat;
        let place = place.map(|(x, y, w, h)| ((x, x + w), (y, y + h)));
        let (across, down) = place.unzip();
        part.across = across.or(part.across.filter(|_| !narrow));
        part.down = down.or(part.down.filter(|_| !flat));
        return part;
    }
    let is_cut = at.clip.is_some_and(|(_, top, _, high)| {
        let is_near = |a: f64, b: f64| (a - b).abs() <= 1.0;
        is_near(y, top) || is_near(y + h, top + high)
    });
    if is_cut {
        part.rest = part.down.take();
    }
    // Chrome tells right where they are, also if that is out of view.
    part.is_sure = !is_cut && matches!(role, "AXRow" | "AXCell" | "AXHeaderItem");
    part
}

/// Of Hebrew or Arabic, and what is written like them.
fn is_rtl(letter: char) -> bool {
    matches!(letter, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

/// `keys`: where it begins, how long it is, and where a click goes.
fn put(item: &mut Value, keys: [&str; 3], (from, to): Span) {
    let (from, size) = (from.round() as i64, (to - from).round() as i64);
    for (key, value) in keys.into_iter().zip([from, size, from + size / 2]) {
        item[key] = value.into();
    }
}

/// The part of it that a click has to hit.
fn clicked(role: &str, frame: Frame) -> Frame {
    clx_ipc::clicked_part(short(role), frame.into()).into()
}

/// The name of a role as scripts know it.
fn short(role: &str) -> &str {
    role.strip_prefix("AX").unwrap_or(role)
}

fn whole((x, y, w, h): Frame) -> [i64; 4] {
    [x, y, w, h].map(|n| n.round() as i64)
}

/// `cx` and `cy` are where a click on it goes.
fn item(role: &str, text: &str, frame: Frame, depth: usize) -> Value {
    let [x, y, w, h] = whole(frame);
    let (left, top, wide, high) = clicked(role, frame);
    let [cx, cy, ..] = whole((left + wide / 2.0, top + high / 2.0, 0.0, 0.0));
    json!({
        "role": short(role), "text": text, "depth": depth,
        "x": x, "y": y, "w": w, "h": h, "cx": cx, "cy": cy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;

    #[test]
    fn password_fields_are_secret() {
        assert!(is_secret("AXTextField", "AXSecureTextField"));
        assert!(!is_secret("AXTextField", "AXSearchField"));
    }

    #[test]
    fn lists_what_can_be_read_or_clicked() {
        assert!(worth_listing("AXStaticText", "water bottle"));
        assert!(worth_listing("AXButton", ""));
        assert!(!worth_listing("AXGroup", ""));
        let window = Some((100.0, 100.0, 400.0, 300.0));
        assert!(reachable((110.0, 110.0, 50.0, 20.0), window));
        assert!(!reachable((110.0, 900.0, 50.0, 20.0), window));
        assert!(!reachable((110.0, 110.0, 0.0, 20.0), window));
        // A list in it that is scrolled: its third row lies under what follows it.
        let list = overlap((100.0, 120.0, 400.0, 60.0), window);
        assert!(reachable((100.0, 150.0, 400.0, 20.0), Some(list)));
        assert!(!reachable((100.0, 190.0, 400.0, 20.0), Some(list)));
        let below = overlap((100.0, 500.0, 400.0, 60.0), window);
        assert!(!reachable((100.0, 510.0, 400.0, 20.0), Some(below)));
    }

    #[test]
    fn a_question_is_in_the_middle_of_its_page() {
        let page = (0.0, 98.0, 1024.0, 613.0);
        let with = |parts: &[u64], only| Before {
            address: "a".into(),
            parts: parts.to_vec(),
            only,
        };
        let dialog = (382.0, 354.0, 245.0, 102.0);
        let form = (8.0, 106.0, 1008.0, 300.0);
        let asks = |own: Frame, before: &Before| with(&[9], Some(own)).is_question(before, page);
        let several = with(&[1, 2], None);
        assert!(asks(dialog, &several));
        // It leaves little at its sides, or is not in the middle from top to bottom.
        assert!(asks((10.0, 200.0, 1004.0, 409.0), &several));
        assert!(asks((382.0, 120.0, 245.0, 102.0), &several));
        assert!(!asks(form, &several) && !asks((40.0, 106.0, 300.0, 300.0), &several));
        // It was there before, the page is another one, or was empty.
        assert!(!with(&[2], Some(dialog)).is_question(&several, page));
        let mut other = with(&[1, 2], None);
        other.address = "b".into();
        assert!(!asks(dialog, &other) && !asks(dialog, &with(&[], None)));
        // Over a page that is one form
        assert!(asks(dialog, &with(&[1], Some(form))));
        // The same form, made anew after a question, and the next one in its place
        let middle = (312.0, 254.0, 400.0, 300.0);
        assert!(!asks(middle, &with(&[1], Some(middle))));
        assert!(!asks(dialog, &with(&[1], Some(middle))));
    }

    #[test]
    fn a_name_is_what_stands_in_a_line() {
        let part = |text: &str, x: f64, y: f64, w: f64| Said::new(text, (x, y, w, 20.0));
        // `Tea<b>pot</b>, new`, and a button in the next line.
        let said = vec![
            part("Tea", 0.0, 0.0, 30.0),
            part("pot", 30.0, 0.0, 30.0),
            part(", new", 60.0, 0.0, 40.0),
            part("Buy", 100.0, 30.0, 40.0),
        ];
        assert_eq!(joined(said).0, "Teapot, new Buy");
        let mut switch = part("Remember", 0.0, 0.0, 14.0);
        switch.is_switch = true;
        let said = |more: &str| vec![switch.clone(), part(more, 20.0, 0.0, 60.0)];
        assert_eq!(joined(said(" Remember")).0, "Remember");
        assert_eq!(joined(said("me")).0, "Remember me");
        assert_eq!(joined(Vec::new()), (String::new(), false));
        // `tea.txt<button>Edit</button><button>Delete</button>`
        let button = |name, x| Said {
            is_text: false,
            ..part(name, x, 0.0, 40.0)
        };
        let said = vec![
            part("tea.txt", 0.0, 0.0, 50.0),
            button("Edit", 50.0),
            button("Delete", 90.0),
        ];
        assert_eq!(joined(said).0, "tea.txt Edit Delete");
        // Two that are out of view on the right, where Chrome tells nothing else of them.
        let said = vec![part("Ann", 500.0, 0.0, 1.0), part("Smith", 500.0, 0.0, 1.0)];
        assert_eq!(joined(said).0, "Ann Smith");
        let long = "x".repeat(ax::MAX_TEXT);
        assert!(joined(vec![part(&long, 0.0, 0.0, 50.0)]).1);
    }

    #[test]
    fn what_is_squeezed_to_an_edge_is_out_of_view() {
        let page = (26.0, 127.0, 972.0, 560.0);
        let list = (184.0, 300.0, 641.0, 120.0);
        let within = |parent| Within {
            // The edge of the window hides the last three points.
            clip: Some((26.0, 127.0, 972.0, 557.0)),
            view: Some((26.0, 127.0, 972.0, 557.0)),
            page: Some(page),
            parent: Some(parent),
            solid: Some(parent),
            ..Within::default()
        };
        let is_out = |frame, parent| is_squeezed(frame, &within(parent));
        // Below the page, and below or above what a list shows
        assert!(is_out((270.0, 686.0, 120.0, 1.0), page));
        assert!(is_out((191.0, 419.0, 60.0, 1.0), list));
        assert!(is_out((191.0, 300.0, 60.0, 1.0), list));
        assert!(is_out((191.0, 419.5, 60.0, 0.5), list));
        assert!(is_out((191.0, 418.0, 60.0, 2.0), list));
        // On the right of a table, and there below what can be seen of it
        assert!(is_out((824.0, 320.0, 1.0, 20.0), list));
        assert!(is_out((824.0, 419.0, 1.0, 1.0), list));
        // Beside a row, at the lower edge of the box that the row is in
        let row = (184.0, 330.0, 641.0, 29.0);
        assert!(is_out((824.0, 419.0, 1.0, 1.0), row));

        assert!(!is_out((191.0, 350.0, 60.0, 19.0), list));
        assert!(!is_out((191.0, 415.0, 60.0, 5.0), list));
        // A thin line, and a checkbox behind a drawn one
        assert!(!is_out((184.0, 350.0, 641.0, 1.0), list));
        assert!(!is_out((183.0, 299.0, 1.0, 1.0), list));

        let shown = |frame, parent| shown_by(frame, &within(parent)).map(whole);
        assert_eq!(shown((191.0, 419.0, 60.0, 1.0), list), Some(whole(list)));
        assert_eq!(
            shown((191.0, 686.0, 60.0, 1.0), list),
            within(list).view.map(whole)
        );
    }

    /// How something is noted that Chrome tells only as a line at an edge.
    #[test]
    fn what_is_out_of_view_is_noted() {
        let at = Within {
            clip: Some((0.0, 100.0, 900.0, 500.0)),
            view: Some((0.0, 100.0, 900.0, 500.0)),
            ..Within::default()
        };
        let below = part_of("AXButton", (30.0, 599.0, 60.0, 1.0), true, None, &at);
        assert_eq!((below.across, below.down), (Some((30.0, 90.0)), None));
        let end = below.end.unwrap();
        assert_eq!((end.at, end.is_first, below.side), (600.0, false, None));
        let place = Some((30.0, 700.0, 40.0, 16.0));
        let text = part_of("AXStaticText", (30.0, 599.0, 40.0, 1.0), true, place, &at);
        assert_eq!((text.down, text.is_flat), (Some((700.0, 716.0)), true));
        // In the corner only its side is known.
        let corner = part_of("AXButton", (899.0, 599.0, 1.0, 1.0), true, None, &at);
        assert_eq!((corner.across, corner.down, corner.end), (None, None, None));
        assert!(corner.is_flat && corner.side.is_some_and(|it| it.at == 900.0 && !it.is_first));
        // One that the edge cuts off
        let rest = part_of("AXButton", (30.0, 590.0, 60.0, 10.0), false, None, &at);
        assert_eq!((rest.down, rest.rest), (None, Some((590.0, 600.0))));
        let cell = part_of("AXCell", (30.0, 900.0, 60.0, 20.0), false, None, &at);
        assert!(cell.is_sure && cell.down == Some((900.0, 920.0)));
        assert!(is_rtl('\u{5e9}') && !is_rtl('a') && !is_rtl('\u{8336}'));
    }

    /// The rows of a table scroll away under it.
    #[test]
    fn a_header_lies_on_the_rows() {
        let part = Some((100.0, 200.0, 300.0, 400.0));
        let rows = without_header(part, (100.0, 200.0, 300.0, 28.0));
        assert_eq!(rows, Some((100.0, 228.0, 300.0, 372.0)));
        let row = |y| (100.0, y, 300.0, 24.0);
        assert!(reachable(row(210.0), part) && !reachable(row(210.0), rows));
        assert!(reachable(row(230.0), rows));
        // It is not in view itself.
        let above = (100.0, 100.0, 300.0, 28.0);
        assert_eq!(without_header(part, above), part);
        assert_eq!(without_header(None, above), None);
    }

    #[test]
    fn only_windows_of_others_in_front_can_cover() {
        let shown = |pid, area| Shown {
            id: 1,
            pid,
            owner: "Other".into(),
            layer: 0,
            visible: true,
            area,
        };
        let windows = [shown(5, (0, 0, 100, 100)), shown(6, (200, 0, 100, 100))];
        // No need to ask the system.
        assert_eq!(covered_by(&windows, &json!({}), 5, (150.0, 50.0)), None);
        assert_eq!(
            covered_by(&windows[..1], &json!({}), 5, (250.0, 50.0)),
            None
        );
        assert!(contains((0.0, 0.0, 10.0, 10.0), (0.0, 9.0)));
        assert!(!contains((0.0, 0.0, 10.0, 10.0), (10.0, 9.0)));
    }

    #[test]
    fn a_list_of_texts_is_nothing_to_choose_from() {
        assert!(is_collection("AXList", ""));
        assert!(is_collection("AXOutline", ""));
        assert!(!is_collection("AXList", "AXContentList"));
        assert!(!is_collection("AXGroup", ""));
    }

    #[test]
    fn the_same_thing_keeps_its_number() {
        let text = |t: &str| CFString::new(t).as_CFType();
        let mut known = Known::default();
        let tea = known.number(&text("tea"));
        assert_ne!(known.number(&text("water")), tea);
        known.forget_old();
        assert_eq!(known.number(&text("tea")), tea);
        assert_eq!(known.find(tea), Some(text("tea")));
        assert_eq!(known.find(99), None);
    }

    #[test]
    fn states_become_texts() {
        assert_eq!(state_of(&CFNumber::from(1).as_CFType()), "1");
        assert_eq!(state_of(&CFNumber::from(0.5).as_CFType()), "0.5");
        assert_eq!(state_of(&CFNumber::from(0.4f32).as_CFType()), "0.4");
        assert_eq!(state_of(&CFBoolean::from(false).as_CFType()), "0");
        assert_eq!(state_of(&CFString::new("water").as_CFType()), "water");
        assert_eq!(sort_of("AXAscendingSortDirection"), Some("ascending"));
        assert_eq!(sort_of("AXUnknownSortDirection"), None);
    }

    #[test]
    fn items_carry_a_centre_to_click() {
        let v = item("AXButton", "OK", (10.0, 20.0, 31.0, 10.0), 3);
        assert_eq!(v["role"], "Button");
        assert_eq!((&v["cx"], &v["cy"]), (&json!(26), &json!(25)));
    }
}
