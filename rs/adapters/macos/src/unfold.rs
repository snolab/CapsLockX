//! Where the things on a page are that are out of view.
//!
//! Chrome, and what is built on it, tells them as if they all lay in one line at the edge of what
//! hides them, so what is beside what would be lost. But how far to the right each one is stays
//! right, and a text tells where it really is when it is asked. The others are in one line with a
//! text, or between two of them. Which of that it is follows from what they are in, from their
//! order, and from what would lie on each other.

use std::collections::VecDeque;

/// From left to right, or from top to bottom: where it begins, and where it ends.
pub type Span = (f64, f64);

/// One element of a page, also if nobody gets to know of it.
#[derive(Debug, Clone, Default)]
pub struct Part {
    /// What it is directly in, by its place among all.
    pub outer: Option<usize>,
    /// From left to right, if it is not hidden to a side.
    pub across: Option<Span>,
    /// From top to bottom, if anybody tells that.
    pub down: Option<Span>,
    /// What can be seen of it, if the edge of the page cuts it off.
    pub rest: Option<Span>,
    /// The edge behind which it is on the left or on the right,
    pub side: Option<Edge>,
    /// and the one above or below, if it is only that.
    pub end: Option<Edge>,
    /// It is not told where it is from top to bottom, or only if one asks for that.
    pub is_flat: bool,
    /// It is where it says, whatever is in it: a cell of a table.
    pub is_sure: bool,
    /// Its text goes from the right to the left.
    pub is_rtl: bool,
    /// Whoever asks gets to know of it.
    pub is_listed: bool,
    /// A text that does not tell where it is. The page has given it no place yet, nor anything
    /// around it: all of that is told to be as wide as the block it is in.
    pub is_lost: bool,
}

/// An edge, and whether what it hides is in front of it: on the left, or above.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub at: f64,
    pub is_first: bool,
}

/// So far away is what nobody can tell a place for. Nothing else is there.
const FAR: f64 = 1_000_000.0;
/// From one line to the next, and how high each is.
const LINE: f64 = 20.0;
const HIGH: f64 = 16.0;
/// So many lines of text can stand in one row beside something that is alone there.
const LINES: f64 = 5.0;
/// The next line can end so far from the middle of a row that the edge of the page cuts off.
const NEAR: f64 = 24.0;

/// Where each of `parts` is, from left to right and from top to bottom. Those that are not hidden
/// stay where they are.
pub fn places(parts: &[Part]) -> Vec<(Span, Span)> {
    let mut layout = Layout::of(parts);
    for (at, part) in parts.iter().enumerate() {
        if part.outer.is_none() && layout.counts[at] {
            layout.place(at, (None, None), None);
        }
    }
    let down = layout.around(layout.places.clone(), |part| part.is_flat);
    let across = layout.around(across(parts), |part| part.side.is_some());
    across.into_iter().zip(down).collect()
}

/// What is hidden to a side lies there in its order.
fn across(parts: &[Part]) -> Vec<Option<Span>> {
    let all = parts.len();
    let place = |(at, part): (usize, &Part)| {
        let from = part.side.map(|edge| match edge.is_first {
            true => edge.at - LINE * (all - at) as f64,
            false => edge.at + LINE * (at + 1) as f64,
        });
        from.map(|from| (from, from + HIGH)).or(part.across)
    };
    parts.iter().enumerate().map(place).collect()
}

/// Whether the middle of one is within the other.
fn is_level(one: Span, other: Span) -> bool {
    let is_in = |span: Span, at: f64| span.0 <= at && at <= span.1;
    is_in(one, middle(other)) || is_in(other, middle(one))
}

fn middle((from, to): Span) -> f64 {
    (from + to) / 2.0
}

fn length((from, to): Span) -> f64 {
    to - from
}

fn both(one: Span, other: Span) -> Span {
    (one.0.min(other.0), one.1.max(other.1))
}

/// They would lie on each other, and not only touch. A text can end with a space, and its place is
/// told in whole points.
fn overlap(one: Span, other: Span) -> bool {
    one.1.min(other.1) - one.0.max(other.0) > 3.0
}

struct Layout<'a> {
    parts: &'a [Part],
    /// Those that somebody gets to know of, and what these are in.
    counts: Vec<bool>,
    /// What each has directly in it that counts.
    inner: Vec<Vec<usize>>,
    /// Where it is, as far as that is told of it or of what is in it.
    known: Vec<Option<Span>>,
    /// How high the highest one is that has nothing in it.
    high: Vec<f64>,
    is_rtl: Vec<bool>,
    is_lost: Vec<bool>,
    /// From top to bottom, once that is found out.
    places: Vec<Option<Span>>,
    /// So many have no place at all.
    lost: usize,
}

impl<'a> Layout<'a> {
    fn of(parts: &'a [Part]) -> Self {
        let all = parts.len();
        let mut it = Self {
            parts,
            counts: parts.iter().map(|part| part.is_listed).collect(),
            inner: vec![Vec::new(); all],
            known: vec![None; all],
            high: vec![0.0; all],
            is_rtl: parts.iter().map(|part| part.is_rtl).collect(),
            is_lost: parts.iter().map(|part| part.is_lost).collect(),
            places: parts.iter().map(|part| part.rest.or(part.down)).collect(),
            lost: 0,
        };
        // What is in something comes after it.
        for at in (0..all).rev() {
            if !it.counts[at] {
                continue;
            }
            it.inner[at].reverse();
            if it.inner[at].is_empty() {
                it.high[at] = parts[at].down.map_or(0.0, length);
            }
            it.known[at] = it.known[at].or(parts[at].down);
            if let Some(outer) = parts[at].outer {
                it.counts[outer] = true;
                it.inner[outer].push(at);
                it.is_rtl[outer] |= it.is_rtl[at];
                it.is_lost[outer] |= it.is_lost[at] && parts[outer].across == parts[at].across;
                it.high[outer] = it.high[outer].max(it.high[at]);
                let known = [it.known[outer], it.known[at]].into_iter().flatten();
                it.known[outer] = known.reduce(both);
            }
        }
        it
    }

    /// Finds a place for all that is in `at`. `free`: where the line before it ends, and where the
    /// next one begins. `given`: where it is itself, if nothing in it tells that.
    fn place(&mut self, at: usize, free: (Option<f64>, Option<f64>), given: Option<Span>) {
        let lines = self.lines(at);
        let own = self.parts[at].down.filter(|_| self.parts[at].is_sure);
        let own = own.or(given);
        let downs: Vec<Option<Span>> = lines.iter().map(|line| self.down_of(line)).collect();
        let first = own.map(|own| own.0).or(free.0);
        let last = own.map(|own| own.1).or(free.1);
        let before = |line: usize| match line.checked_sub(1) {
            Some(line) => downs[line].map(|down| down.1),
            None => first,
        };
        let after = |line: usize| match downs.get(line) {
            Some(down) => down.map(|down| down.0),
            None => last,
        };
        let mut next = 0;
        while next < lines.len() {
            let free = (before(next), after(next + 1));
            if downs[next].is_some() {
                self.fill(&lines[next], downs[next], free);
                next += 1;
                continue;
            }
            let end = (next..lines.len()).find(|line| downs[*line].is_some());
            let end = end.unwrap_or(lines.len());
            let count = (end - next) as f64;
            let is_all = next == 0 && end == lines.len();
            let edge = lines[next..end].iter().flatten();
            let edge = edge.copied().find_map(|it| self.parts[it].end);
            let mut room = (before(next), after(end));
            if room.0.zip(room.1).is_some_and(|(from, to)| from > to) {
                // Another column begins here, or the last one still goes on.
                let mut some = lines[next..end].iter().flatten();
                match some.any(|one| lines.get(end).is_some_and(|line| !self.fits(*one, line))) {
                    true => room.0 = None,
                    false => room.1 = None,
                }
            }
            let room = behind(edge, room);
            for (n, line) in lines[next..end].iter().enumerate() {
                let down = match own.filter(|_| is_all) {
                    Some(own) => Some(share(own, n as f64, count)),
                    None => between(room, n as f64, count),
                };
                self.fill(
                    line,
                    down,
                    down.map_or((None, None), |it| (Some(it.0), Some(it.1))),
                );
            }
            next = end;
        }
    }

    /// Finds a place for what is in one line, which is there: `down`.
    fn fill(&mut self, line: &[usize], down: Option<Span>, free: (Option<f64>, Option<f64>)) {
        let high = line.iter().map(|it| self.high[*it]).fold(HIGH, f64::max);
        // Something beside a whole column can be anywhere.
        let down = down.filter(|down| length(*down) <= LINES * high);
        let down = down.unwrap_or_else(|| {
            self.lost += 1;
            let from = FAR + LINE * self.lost as f64;
            (from, from + HIGH)
        });
        for &one in line {
            match (self.known[one], self.inner[one].is_empty()) {
                (None, true) => self.places[one] = self.parts[one].rest.or(Some(down)),
                (None, false) => self.place(one, free, Some(down)),
                (Some(_), true) => {}
                (Some(_), false) => self.place(one, free, None),
            }
        }
        // The rest of a row that the edge cuts off is beside what cannot be seen of it any more.
        let rest = line.iter().find_map(|one| self.parts[*one].rest);
        for &one in line {
            self.reach(one, rest.map(middle));
        }
    }

    /// Makes it so high that it gets to the middle of what is beside it, and that its own middle is
    /// behind the edge that hides it.
    fn reach(&mut self, at: usize, beside: Option<f64>) {
        for inner in self.inner[at].clone() {
            self.reach(inner, beside);
        }
        let Some(place) = self.places[at].filter(|_| self.parts[at].is_flat) else {
            return;
        };
        let (mut from, mut to) = place;
        if let Some(beside) = beside.filter(|it| (it - middle(place)).abs() <= NEAR) {
            let far = (beside - middle(place)).abs() + 1.0;
            (from, to) = (from.min(middle(place) - far), to.max(middle(place) + far));
        }
        match self.parts[at].end {
            Some(edge) if edge.is_first => from = from.min(2.0 * edge.at - to - 4.0),
            Some(edge) => to = to.max(2.0 * edge.at - from + 4.0),
            None => {}
        }
        self.places[at] = Some((from, to));
    }

    /// Where a line is, as far as that is told of what is in it.
    fn down_of(&self, line: &[usize]) -> Option<Span> {
        let known = line.iter().filter_map(|it| self.known[*it]);
        let rest = line.iter().filter_map(|it| self.parts[*it].rest);
        known.reduce(both).or_else(|| rest.reduce(both))
    }

    /// What is in `at`, line by line.
    fn lines(&self, at: usize) -> Vec<Vec<usize>> {
        let mut lines: Vec<Vec<usize>> = Vec::new();
        // Those since the last one that is known.
        let mut some = Vec::new();
        for &one in &self.inner[at] {
            let Some(down) = self.known[one] else {
                some.push(one);
                continue;
            };
            let before = lines.last().and_then(|line| self.down_of(line));
            let mut next = match before.is_some_and(|before| is_level(before, down)) {
                true => lines.pop().unwrap_or_default(),
                false => Vec::new(),
            };
            let is_same = !next.is_empty();
            next.push(one);
            let rest = std::mem::take(&mut some);
            // The next one is further up, so it begins another column.
            let goes_up = before.is_some_and(|before| down.1 <= before.0);
            let last = lines.last_mut().filter(|_| !is_same);
            let own = self.join(rest, last, Some(&mut next), goes_up);
            lines.extend(own);
            lines.push(next);
        }
        let own = self.join(some, lines.last_mut(), None, false);
        lines.extend(own);
        lines
    }

    /// Puts `some` into the line `before` them or into the one `after` them. Returns the lines of
    /// those that are in none of the two. `goes_up`: the one after them is in another column.
    fn join(
        &self,
        some: Vec<usize>,
        mut before: Option<&mut Vec<usize>>,
        mut after: Option<&mut Vec<usize>>,
        goes_up: bool,
    ) -> Vec<Vec<usize>> {
        // What touches is in one line, such as the pictures of a bar.
        let mut some: VecDeque<Vec<usize>> =
            some.into_iter().fold(VecDeque::new(), |mut all, one| {
                match all.back_mut().filter(|last| self.touch(last, one)) {
                    Some(last) => last.push(one),
                    None => all.push_back(vec![one]),
                }
                all
            });
        let fit = |some: &[usize], line: &[usize]| some.iter().all(|one| self.fits(*one, line));
        let is_between = after.is_some();
        // First what goes on there, then what leads to the next one, and then whatever has room.
        for in_order in [true, false] {
            while let (Some(line), Some(next)) = (before.as_deref_mut(), some.front()) {
                let is_out_of_order = in_order && is_between && !self.goes_on(line, next[0]);
                let is_over = goes_up && !after.as_deref().is_some_and(|after| fit(next, after));
                if !fit(next, line) || is_out_of_order || is_over {
                    break;
                }
                line.extend(some.pop_front().unwrap_or_default());
            }
            while let (Some(line), Some(last)) = (after.as_deref_mut(), some.back()) {
                if !fit(last, line) {
                    break;
                }
                line.splice(..0, some.pop_back().unwrap_or_default());
            }
        }
        let mut own: Vec<Vec<usize>> = Vec::new();
        for next in some {
            match own.last_mut().filter(|line| fit(&next, line)) {
                Some(line) => line.extend(next),
                None => own.push(next),
            }
        }
        own
    }

    /// There is no more than a gap between the last one of `line` and `one`.
    fn touch(&self, line: &[usize], one: usize) -> bool {
        const GAP: f64 = 16.0;
        let last = line.last().and_then(|last| self.parts[*last].across);
        let gap = last.zip(self.parts[one].across);
        gap.is_some_and(|(last, own)| (-3.0..=GAP).contains(&(own.0 - last.1)))
    }

    /// It is behind the last one of `line`, as one reads.
    fn goes_on(&self, line: &[usize], one: usize) -> bool {
        let last = line.last().and_then(|last| self.parts[*last].across);
        let Some((last, own)) = last.zip(self.parts[one].across) else {
            return true;
        };
        match line.iter().any(|it| self.is_rtl[*it]) {
            true => own.1 <= last.0 + 1.0,
            false => own.0 >= last.1 - 1.0,
        }
    }

    /// Nothing in `line` is in its place.
    fn fits(&self, one: usize, line: &[usize]) -> bool {
        !line.iter().any(|other| self.collide(one, *other))
    }

    fn collide(&self, one: usize, other: usize) -> bool {
        let across = |at: usize| self.parts[at].across;
        if self.parts[one]
            .outer
            .is_some_and(|outer| self.is_lost[outer])
        {
            // Of several blocks each is a row.
            return [one, other].iter().all(|at| !self.inner[*at].is_empty());
        }
        let Some((own, its)) = across(one).zip(across(other)) else {
            return false;
        };
        if !overlap(own, its) {
            return false;
        }
        // Blocks that take all of the width lie under each other. But on what is free in one of them
        // there can be something else, such as buttons that come with the pointer.
        let whole = self.parts[one].outer.and_then(across).map(length);
        let fills = |span: Span| whole.is_some_and(|whole| length(span) >= 0.9 * whole);
        let ends = self.ends(other);
        fills(own) && fills(its)
            || self
                .ends(one)
                .iter()
                .any(|one| ends.iter().any(|other| overlap(*one, *other)))
    }

    /// What is in it and has nothing in it, from left to right each.
    fn ends(&self, at: usize) -> Vec<Span> {
        match self.inner[at].is_empty() {
            true => self.parts[at].across.into_iter().collect(),
            false => self.inner[at]
                .iter()
                .flat_map(|at| self.ends(*at))
                .collect(),
        }
    }

    /// What is around others is where they are, if it `is_hidden`.
    fn around(&self, places: Vec<Option<Span>>, is_hidden: fn(&Part) -> bool) -> Vec<Span> {
        let mut places = places;
        for at in (0..self.parts.len()).rev() {
            let part = &self.parts[at];
            if is_hidden(part) && !part.is_sure && !self.inner[at].is_empty() {
                let inner = self.inner[at].iter().filter_map(|at| places[*at]);
                places[at] = inner.reduce(both).or(places[at]);
            }
        }
        places.into_iter().map(Option::unwrap_or_default).collect()
    }
}

/// The part with the number `n` of `count` that are equally large.
fn share((from, to): Span, n: f64, count: f64) -> Span {
    let each = (to - from) / count;
    (from + n * each, from + (n + 1.0) * each)
}

/// What of `room` is behind the edge.
fn behind(edge: Option<Edge>, room: (Option<f64>, Option<f64>)) -> (Option<f64>, Option<f64>) {
    let (from, to) = room;
    match edge {
        Some(Edge { at, is_first: true }) => (from, Some(to.map_or(at, |to| to.min(at)))),
        Some(Edge { at, .. }) => (Some(from.map_or(at, |from| from.max(at))), to),
        None => room,
    }
}

/// The place of a line with the number `n` of `count` that are between two others.
fn between(room: (Option<f64>, Option<f64>), n: f64, count: f64) -> Option<Span> {
    let from = match room {
        (Some(from), Some(to)) if to - from >= 4.0 * count => {
            let (from, to) = share((from, to), n, count);
            let high = (to - from - 2.0).min(HIGH);
            let from = middle((from, to)) - high / 2.0;
            return Some((from, from + high));
        }
        (Some(_), Some(_)) | (None, None) => return None,
        (Some(from), None) => from + 4.0 + LINE * n,
        (None, Some(to)) => to - LINE * (count - n),
    };
    Some((from, from + HIGH))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What can be seen of the page, from top to bottom.
    const PAGE: Span = (100.0, 600.0);

    /// A page as Chrome tells it.
    #[derive(Default)]
    struct Page {
        parts: Vec<Part>,
        names: Vec<&'static str>,
    }

    impl Page {
        fn new() -> Self {
            let mut page = Self::default();
            page.add(None, "page", (0.0, 900.0), Some((0.0, 3000.0)));
            page
        }

        fn add(
            &mut self,
            outer: Option<usize>,
            name: &'static str,
            across: Span,
            down: Option<Span>,
        ) -> usize {
            let is_seen = down.is_some_and(|down| overlap(down, PAGE));
            self.parts.push(Part {
                outer,
                across: Some(across),
                down,
                is_flat: !is_seen,
                end: (!is_seen).then_some(Edge {
                    at: PAGE.1,
                    is_first: false,
                }),
                is_listed: !name.is_empty(),
                ..Part::default()
            });
            self.names.push(name);
            self.parts.len() - 1
        }

        /// A block as wide as the page that nobody gets to know of.
        fn row(&mut self, outer: usize) -> usize {
            self.add(Some(outer), "", (0.0, 900.0), None)
        }

        /// A text that is out of view tells where it is.
        fn text(&mut self, outer: usize, name: &'static str, x: f64, y: f64) {
            self.add(Some(outer), name, (x, x + 40.0), Some((y, y + 16.0)));
        }

        /// Nothing else does.
        fn button(&mut self, outer: usize, name: &'static str, x: f64) -> usize {
            self.add(Some(outer), name, (x, x + 40.0), None)
        }

        fn down(&self, name: &str) -> Span {
            let at = self.names.iter().position(|it| *it == name).unwrap();
            places(&self.parts)[at].1
        }

        fn is_beside(&self, one: &str, other: &str) -> bool {
            is_level(self.down(one), self.down(other))
        }

        /// Each of these is in one line with its own, and not with another one.
        fn has_rows(&self, rows: &[&[&str]]) {
            for (at, row) in rows.iter().enumerate() {
                for one in *row {
                    assert!(
                        row.iter().all(|it| self.is_beside(one, it)),
                        "{one}: {row:?}"
                    );
                    let others = rows.iter().enumerate().filter(|(other, _)| *other != at);
                    let mut others = others.flat_map(|(_, row)| *row);
                    let wrong = others.find(|it| self.is_beside(one, it));
                    assert_eq!(wrong, None, "{one} at {:?}", self.down(one));
                }
            }
        }
    }

    const ROWS: [&[&str]; 3] = [
        &["tea", "buy tea"],
        &["milk", "buy milk"],
        &["rice", "buy rice"],
    ];
    const Y: [f64; 3] = [700.0, 730.0, 760.0];

    #[test]
    fn what_is_in_one_block_is_in_one_line() {
        for is_first in [false, true] {
            let mut page = Page::new();
            for (row, y) in ROWS.into_iter().zip(Y) {
                let block = page.row(0);
                // The page can have it first, also if it is on the right, or on the left of a
                // text in Arabic.
                if is_first {
                    page.button(block, row[1], 600.0);
                }
                page.text(block, row[0], 30.0, y);
                if !is_first {
                    page.button(block, row[1], 600.0);
                }
            }
            page.has_rows(&ROWS);
        }
    }

    #[test]
    fn lines_without_blocks_are_told_by_what_would_lie_on_each_other() {
        // `Tea <button> <br> Milk <button> …`
        let mut page = Page::new();
        for (row, y) in ROWS.into_iter().zip(Y) {
            page.text(0, row[0], 30.0, y);
            page.button(0, row[1], 600.0);
        }
        page.has_rows(&ROWS);
        // `<button style="float: right"> Tea <br> …`, and a checkbox in front of each text
        for x in [600.0, -20.0] {
            let mut page = Page::new();
            for (row, y) in ROWS.into_iter().zip(Y) {
                page.button(0, row[1], x);
                page.text(0, row[0], 30.0, y);
            }
            page.has_rows(&ROWS);
        }
        // From the right to the left
        let mut page = Page::new();
        for (row, y) in ROWS.into_iter().zip(Y) {
            page.text(0, row[0], 800.0, y);
            page.parts.last_mut().unwrap().is_rtl = true;
            page.button(0, row[1], 700.0);
        }
        page.has_rows(&ROWS);
        // The first one has no checkbox.
        let mut page = Page::new();
        page.text(0, "tea", 80.0, 700.0);
        page.button(0, "milk?", 30.0);
        page.text(0, "milk", 80.0, 730.0);
        page.has_rows(&[&["tea"], &["milk", "milk?"]]);
    }

    /// A name over a price and a button, and so on.
    #[test]
    fn a_card_has_lines() {
        let mut page = Page::new();
        let card = page.row(0);
        page.button(card, "picture", 30.0);
        page.text(card, "tea", 30.0, 720.0);
        page.text(card, "3 $", 30.0, 750.0);
        page.button(card, "buy", 80.0);
        page.button(card, "more", 30.0);
        page.text(0, "end", 30.0, 800.0);
        page.has_rows(&[&["picture"], &["tea"], &["3 $", "buy"], &["more"], &["end"]]);
        let y = ["picture", "tea", "buy", "more", "end"].map(|it| page.down(it).0);
        assert!(y.is_sorted(), "{y:?}");
    }

    /// What comes with the pointer lies on the free part of a name that is as wide as the row. But a
    /// block of its own is under it.
    #[test]
    fn buttons_can_lie_on_a_row() {
        for wide in [100.0, 900.0] {
            let mut page = Page::new();
            for (row, y) in ROWS.into_iter().zip(Y) {
                let block = page.row(0);
                let name = page.row(block);
                page.text(name, row[0], 30.0, y);
                let buttons = page.add(Some(block), "", (900.0 - wide, 900.0), None);
                page.button(buttons, row[1], 820.0);
            }
            match wide < 900.0 {
                true => page.has_rows(&ROWS),
                false => {
                    let names = ["tea", "buy tea", "milk", "buy milk", "rice"];
                    page.has_rows(&names.each_ref().map(std::slice::from_ref));
                }
            }
        }
    }

    /// Of a cell with a button, and one with two files that can be opened.
    #[test]
    fn a_cell_can_have_lines() {
        let mut page = Page::new();
        let table = page.row(0);
        let row = page.add(Some(table), "", (0.0, 400.0), Some((700.0, 750.0)));
        let cell = |page: &mut Page, x: f64| {
            let cell = page.add(Some(row), "", (x, x + 100.0), Some((700.0, 750.0)));
            (page.parts[row].is_sure, page.parts[cell].is_sure) = (true, true);
            cell
        };
        let (order, files, last) = (
            cell(&mut page, 0.0),
            cell(&mut page, 100.0),
            cell(&mut page, 200.0),
        );
        page.text(order, "order", 10.0, 717.0);
        for (name, open, y) in [
            ("tea.pdf", "open tea", 705.0),
            ("mint.pdf", "open mint", 727.0),
        ] {
            let line = page.add(Some(files), "", (100.0, 200.0), None);
            page.text(line, name, 110.0, y);
            page.button(line, open, 148.0);
        }
        page.button(last, "remove", 210.0);
        page.has_rows(&[&["tea.pdf", "open tea"], &["mint.pdf", "open mint"]]);
        assert!(page.is_beside("order", "remove") && page.is_beside("mint.pdf", "remove"));
        // If nothing in it tells where it is, each gets its share.
        let mut page = Page::new();
        let cell = page.add(Some(0), "", (0.0, 100.0), Some((700.0, 750.0)));
        page.parts[cell].is_sure = true;
        page.button(cell, "edit", 10.0);
        page.button(cell, "delete", 10.0);
        assert_eq!(page.down("edit"), (700.0, 725.0));
        assert_eq!(page.down("delete"), (725.0, 750.0));
    }

    /// Cards beside each other, each with a picture, a name and a button. The page has one after the
    /// other, and nobody gets to know what each of them is in.
    #[test]
    fn what_is_further_up_is_another_column() {
        let mut page = Page::new();
        for (card, x) in ROWS.into_iter().zip([0.0, 300.0, 600.0]) {
            page.add(Some(0), card[1], (x, x + 200.0), None);
            page.text(0, card[0], x + 60.0, 800.0);
            page.text(0, "", x + 60.0, 900.0);
            page.parts.last_mut().unwrap().is_listed = true;
        }
        for card in ROWS {
            assert!(
                middle(page.down(card[1])) < 800.0,
                "{:?}",
                page.down(card[1])
            );
        }
    }

    /// Pictures that touch, between a title and a text that begins under the first of them.
    #[test]
    fn what_touches_is_in_one_line() {
        let mut page = Page::new();
        page.text(0, "follow us", 500.0, 700.0);
        for (name, x) in [("a", 500.0), ("b", 545.0), ("c", 590.0)] {
            page.button(0, name, x);
        }
        page.text(0, "made by us", 480.0, 760.0);
        page.has_rows(&[&["follow us"], &["a", "b", "c"], &["made by us"]]);
    }

    #[test]
    fn a_whole_column_says_nothing_about_what_is_beside_it() {
        let mut page = Page::new();
        let whole = page.row(0);
        let bar = page.add(Some(whole), "", (0.0, 50.0), None);
        page.button(bar, "menu", 5.0);
        let main = page.add(Some(whole), "", (50.0, 900.0), None);
        for (n, name) in ["a", "b", "c", "d", "e", "f", "g"].into_iter().enumerate() {
            let row = page.add(Some(main), "", (50.0, 900.0), None);
            page.text(row, name, 60.0, 700.0 + 30.0 * n as f64);
        }
        assert!(page.down("menu").0 > FAR);
    }

    /// The edge of the page goes through a row: some of the button can be seen, and the text not.
    #[test]
    fn a_row_at_the_edge_is_one() {
        let mut page = Page::new();
        let row = page.row(0);
        page.text(row, "tea", 30.0, 602.0);
        let buy = page.button(row, "buy tea", 600.0);
        page.parts[buy].rest = Some((594.0, 600.0));
        page.parts[buy].is_flat = false;
        page.parts[buy].end = None;
        assert_eq!(page.down("buy tea"), (594.0, 600.0));
        assert!(page.is_beside("tea", "buy tea"));
        assert!(middle(page.down("tea")) > PAGE.1);
        // Something without a text beside one that can be seen is behind the edge, and still beside it.
        let mut page = Page::new();
        let row = page.row(0);
        page.text(row, "tea", 30.0, 585.0);
        page.button(row, "star", 600.0);
        assert!(page.is_beside("tea", "star"));
        assert!(middle(page.down("star")) > PAGE.1);
    }

    /// A box on the page that scrolls to the side.
    #[test]
    fn what_a_box_hides_is_beside_it_in_its_order() {
        let mut page = Page::new();
        let row = page.add(Some(0), "", (0.0, 500.0), Some((200.0, 230.0)));
        page.text(row, "tea", 30.0, 205.0);
        let edge = Edge {
            at: 500.0,
            is_first: false,
        };
        for name in ["edit", "delete"] {
            let at = page.add(Some(row), name, (499.0, 500.0), None);
            page.parts[at].side = Some(edge);
            page.parts[at].across = None;
            page.parts[at].end = None;
        }
        page.has_rows(&[&["tea", "edit", "delete"]]);
        let across = places(&page.parts);
        let [edit, delete] = [3, 4].map(|at| across[at].0);
        assert!(edit.0 > 500.0 && delete.0 >= edit.1, "{edit:?} {delete:?}");
        assert_eq!(across[2].0, (30.0, 70.0));
    }

    #[test]
    fn what_is_around_others_is_where_they_are() {
        let mut page = Page::new();
        let entry = page.add(Some(0), "tea 3 $ buy", (0.0, 900.0), None);
        page.text(entry, "tea", 30.0, 700.0);
        page.text(entry, "3 $", 30.0, 720.0);
        page.button(entry, "buy", 100.0);
        assert_eq!(page.down("tea 3 $ buy"), (700.0, 736.0));
        assert!(page.is_beside("3 $", "buy") && !page.is_beside("tea", "buy"));
    }

    /// The page has not yet worked out where things are, because they are far away.
    #[test]
    fn a_page_can_put_off_a_part_of_it() {
        let mut page = Page::new();
        let list = page.row(0);
        for row in ROWS {
            let block = page.row(list);
            let name = page.row(block);
            for (outer, one) in [(name, row[0]), (block, row[1])] {
                let at = page.add(Some(outer), one, (0.0, 900.0), None);
                page.parts[at].is_lost = one == row[0];
            }
        }
        page.has_rows(&ROWS);
    }

    /// Pictures or fields without any text.
    #[test]
    fn nothing_tells_where_it_is() {
        let mut page = Page::new();
        page.text(0, "seen", 30.0, 300.0);
        for row in ROWS {
            let block = page.row(0);
            page.button(block, row[0], 30.0);
            page.button(block, row[1], 100.0);
        }
        page.has_rows(&ROWS);
        let y = ["seen", "tea", "milk", "rice"].map(|it| page.down(it).0);
        assert!(y.is_sorted(), "{y:?}");
    }
}
