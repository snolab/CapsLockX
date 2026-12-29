//! When fingers go down and up, for keys that are already decided.
//!
//! This never sees a character. It gets the kind of each key ([`Stroke`]) and
//! answers with times ([`Event`]), so it cannot predict, add, change or leave out
//! anything that is typed.
//!
//! Three inputs, three neurons, two outputs, so 20 weights, say how long a key is held
//! and how long after the one before it goes down. When the second is shorter than the
//! first, two keys overlap, as they do under real fingers. Seven more numbers say how
//! much both scatter, together or not, and how a modifier and its key follow each
//! other. A network with 34 weights was no better on typing it had not seen.
//!
//! A plan is what fingers would do. What the system gets is less, see [`perform`].
//!
//! The built-in numbers are learned from made-up typing ([`synthetic`]), not from a
//! person. `clx-rhythm train` fits them to somebody's own typing, on this computer.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::human::Dice;
use crate::key_code::KeyCode;
use crate::platform::Platform;

/// What a key is, as far as fingers care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A letter for the left hand on a QWERTY keyboard.
    Left,
    Right,
    Space,
    /// Digits and punctuation.
    Mark,
    Enter,
    /// Backspace, arrows, Tab and the like.
    Edit,
    /// Not on the keyboard as it is, such as a Chinese character.
    Other,
}

impl Kind {
    const NAMES: [(Kind, &'static str); 7] = [
        (Kind::Left, "left"),
        (Kind::Right, "right"),
        (Kind::Space, "space"),
        (Kind::Mark, "mark"),
        (Kind::Enter, "enter"),
        (Kind::Edit, "edit"),
        (Kind::Other, "other"),
    ];

    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(kind, _)| *kind == self)
            .unwrap()
            .1
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let known = Self::NAMES.iter().find(|(_, known)| *known == name);
        known.map(|(kind, _)| *kind)
    }

    fn of(one: &str) -> Self {
        let mut chars = one.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return Kind::Other;
        };
        match c.to_ascii_lowercase() {
            c if "qwertasdfgzxcvb".contains(c) => Kind::Left,
            'a'..='z' => Kind::Right,
            ' ' => Kind::Space,
            '\n' => Kind::Enter,
            '\t' => Kind::Edit,
            '!'..='~' => Kind::Mark,
            _ => Kind::Other,
        }
    }
}

/// A key that is going to be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub kind: Kind,
    /// The same key as the one before.
    pub same: bool,
    /// So many modifiers are held for it.
    pub modifiers: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Modifier(usize),
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// Since the start.
    pub at: Duration,
    /// Which of the strokes.
    pub stroke: usize,
    pub part: Part,
    pub down: bool,
}

const INPUTS: usize = 3;
const NEURONS: usize = 3;
/// All numbers of a [`Rhythm`].
pub const NUMBERS: usize = NEURONS * (INPUTS + 1) + 2 * (NEURONS + 1) + SPREADS;
const SPREADS: usize = 7;
const WEIGHTS: usize = NUMBERS - SPREADS;

/// Seconds. The network says how much more or less it is, as half its logarithm.
const USUAL: [f64; 2] = [0.095, 0.140];
const HOLD: std::ops::RangeInclusive<f64> = 0.025..=0.300;
const GAP: std::ops::RangeInclusive<f64> = 0.035..=0.600;
const LEAD: std::ops::RangeInclusive<f64> = 0.015..=0.250;
const TAIL: std::ops::RangeInclusive<f64> = 0.008..=0.150;
/// Between two events that must not change places.
const APART: f64 = 0.012;
/// Standard deviation of [`Dice::luck`].
const LUCK: f64 = 0.9069;

/// The weights, then how much hold and gap scatter, and how far they do so together
/// (a correlation), then middle and scatter of the
/// time from modifier to key and from key to modifier.
#[derive(Clone, Debug, PartialEq)]
pub struct Rhythm([f64; NUMBERS]);

impl Default for Rhythm {
    fn default() -> Self {
        Self(BUILT_IN)
    }
}

const BUILT_IN: [f64; NUMBERS] = [
    0.575, 1.082, 0.089, 0.349, -0.434, 0.240, -0.182, 0.339, -0.022, -0.294, 0.061, -0.247,
    -0.193, -0.200, -0.511, -0.001, 0.760, -0.693, -0.196, -0.260, 0.207, 0.278, 0.267, -2.620,
    0.385, -3.355, 0.448,
];

fn features(before: Option<&Stroke>, this: &Stroke, tempo: f64) -> [f64; INPUTS] {
    let letter = |s: &Stroke| matches!(s.kind, Kind::Left | Kind::Right);
    let yes = |b: bool| f64::from(u8::from(b));
    // How hard it is to get from one key to the other.
    let hard = match before {
        _ if this.same => 0.6,
        Some(b) if letter(b) && letter(this) && b.kind != this.kind => 0.0,
        _ if letter(this) => 0.5,
        _ if this.kind == Kind::Space => 0.0,
        // The finger has to reach for it.
        _ => 1.0,
    };
    [
        hard,
        // A new word or a combo begins.
        yes(this.modifiers > 0 || before.is_none_or(|b| !letter(b))),
        // Whether the last one came early or late.
        tempo,
    ]
}

impl Rhythm {
    pub fn from_numbers(numbers: &[f64]) -> Option<Self> {
        let numbers: [f64; NUMBERS] = numbers.try_into().ok()?;
        let sane = numbers.iter().all(|n| n.is_finite() && n.abs() < 100.0);
        sane.then_some(Self(numbers))
    }

    pub fn numbers(&self) -> &[f64] {
        &self.0
    }

    /// Where `clx-rhythm train` puts the numbers of the person at this computer.
    pub fn own_file() -> Option<PathBuf> {
        Some(dirs::home_dir()?.join(".capslockx").join("rhythm.json"))
    }

    /// The person's own, if there are any.
    pub fn load() -> Self {
        Self::own_file()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|text| {
                let numbers = serde_json::from_str::<Vec<f64>>(&text).ok();
                let own = numbers.and_then(|n| Self::from_numbers(&n));
                if own.is_none() {
                    eprintln!("[CLX] rhythm.json is damaged, using the built-in rhythm");
                }
                own
            })
            .unwrap_or_default()
    }

    /// The outputs of the network, and of its neurons.
    fn ask(&self, input: [f64; INPUTS]) -> ([f64; 2], [f64; NEURONS]) {
        let sum = |weights: &[f64], by: &[f64]| {
            let (last, weights) = weights.split_last().unwrap();
            weights.iter().zip(by).map(|(w, x)| w * x).sum::<f64>() + last
        };
        let (hidden, output) = self.0[..WEIGHTS].split_at(NEURONS * (INPUTS + 1));
        let mut neurons = [0.0; NEURONS];
        for (neuron, weights) in neurons.iter_mut().zip(hidden.chunks(INPUTS + 1)) {
            *neuron = sum(weights, &input).tanh();
        }
        let mut outputs = [0.0; 2];
        for (out, weights) in outputs.iter_mut().zip(output.chunks(NEURONS + 1)) {
            *out = sum(weights, &neurons);
        }
        (outputs, neurons)
    }

    /// When each key goes down and up. In the order of time; every key and modifier
    /// goes down once and up once, keys go down in the given order, nothing overlaps
    /// a combo, and a modifier is down before its key and up after it.
    pub fn plan(&self, strokes: &[Stroke], dice: &mut Dice) -> Vec<Event> {
        let within =
            |x: f64, range: std::ops::RangeInclusive<f64>| x.clamp(*range.start(), *range.end());
        let [spread_hold, spread_gap, together, lead, lead_spread, tail, tail_spread] =
            self.0[WEIGHTS..].try_into().unwrap();
        let mut events = Vec::with_capacity(strokes.len() * 2);
        let (mut last_down, mut tempo) = (0.0, 0.0);
        // When the last key goes up, the one before it, and everything so far.
        let (mut last_up, mut earlier_up, mut all_up) = (0.0f64, 0.0f64, 0.0f64);
        for (nth, stroke) in strokes.iter().enumerate() {
            let before = nth.checked_sub(1).map(|n| &strokes[n]);
            let ([hold, gap], _) = self.ask(features(before, stroke, tempo));
            // A damaged file must not make this no number.
            let together = together.clamp(-0.95, 0.95);
            let late = dice.luck();
            let luck = together * late + (1.0 - together * together).sqrt() * dice.luck();
            tempo = late.clamp(-2.0, 2.0) * LUCK;
            let hold = within(USUAL[0] * (hold / 2.0 + luck * spread_hold).exp(), HOLD);
            let gap = within(USUAL[1] * (gap / 2.0 + late * spread_gap).exp(), GAP);

            let mut down = last_down + gap;
            // Never more than two keys at once: the third could be the first again.
            down = down.max(earlier_up + APART);
            if stroke.same {
                down = down.max(last_up + APART);
            }
            let alone = stroke.modifiers > 0 || before.is_some_and(|b| b.modifiers > 0);
            if alone {
                down = down.max(all_up + APART);
            }
            let mut push = |at: f64, part, down| {
                events.push(Event {
                    at: Duration::from_secs_f64(at),
                    stroke: nth,
                    part,
                    down,
                });
            };
            let begin = down;
            for m in 0..stroke.modifiers {
                push(begin + m as f64 * APART, Part::Modifier(m), true);
            }
            if stroke.modifiers > 0 {
                let lead = within((lead + dice.luck() * lead_spread).exp(), LEAD);
                down = begin + (stroke.modifiers - 1) as f64 * APART + lead;
            }
            let up = down + hold;
            push(down, Part::Key, true);
            push(up, Part::Key, false);
            let mut over = up;
            if stroke.modifiers > 0 {
                let tail = within((tail + dice.luck() * tail_spread).exp(), TAIL);
                for m in 0..stroke.modifiers {
                    over = up + tail + m as f64 * APART;
                    push(over, Part::Modifier(m), false);
                }
            }
            (earlier_up, last_up, last_down) = (last_up, up, down);
            all_up = all_up.max(over);
        }
        events.sort_by_key(|e| e.at);
        events
    }
}

// ── Learning ─────────────────────────────────────────────────────────────────

/// A key that was pressed, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub stroke: Stroke,
    pub down: f64,
    pub up: f64,
    /// Down and up of each modifier.
    pub modifiers: Vec<(f64, f64)>,
    /// Where the finger had to go, if that is known. No rhythm uses it yet: it is
    /// recorded so that one that does can be compared on a person's own typing.
    pub path: Option<FingerPath>,
}

/// In widths of a key, on a QWERTY keyboard. Together these can tell which key it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FingerPath {
    /// From where the finger rests.
    pub reach: f64,
    /// From the key before, if the same finger pressed it.
    pub travel: f64,
    pub same_finger: bool,
    /// On one hand: 1 towards the index finger, -1 away from it. Otherwise 0.
    pub turn: i8,
}

/// After so long somebody was thinking, not typing.
const PAUSE: f64 = 1.5;
/// Combos, for their own times to count.
const ENOUGH_COMBOS: usize = 10;

struct Row {
    input: [f64; INPUTS],
    wanted: [f64; 2],
}

impl Rhythm {
    /// What the network should have said. `tempo` depends on what it does say.
    fn rows(&self, runs: &[Vec<Sample>]) -> Vec<Row> {
        let mut rows = Vec::new();
        for run in runs {
            let mut tempo = 0.0;
            for pair in run.windows(2) {
                let (before, this) = (&pair[0], &pair[1]);
                let (hold, gap) = (this.up - this.down, this.down - before.down);
                if !(0.01..PAUSE).contains(&hold) || !(0.005..PAUSE).contains(&gap) {
                    tempo = 0.0;
                    continue;
                }
                let input = features(Some(&before.stroke), &this.stroke, tempo);
                let wanted = [2.0 * (hold / USUAL[0]).ln(), 2.0 * (gap / USUAL[1]).ln()];
                let ([_, said], _) = self.ask(input);
                let spread = self.0[WEIGHTS + 1].max(0.05);
                tempo = ((wanted[1] - said) / 2.0 / spread).clamp(-2.0, 2.0);
                rows.push(Row { input, wanted });
            }
        }
        rows
    }

    /// Fits a copy to `runs`. The fewer there are, the closer it stays to `self`.
    pub fn trained(&self, runs: &[Vec<Sample>]) -> Self {
        let mut now = self.clone();
        for _ in 0..4 {
            let rows = now.rows(runs);
            if rows.is_empty() {
                return now;
            }
            now.descend(&rows, &self.0);
            let [hold, gap, both] = now.misses(&rows);
            now.0[WEIGHTS] = (hold / 2.0 / LUCK).clamp(0.02, 1.0);
            now.0[WEIGHTS + 1] = (gap / 2.0 / LUCK).clamp(0.02, 1.0);
            now.0[WEIGHTS + 2] = (both / (hold * gap).max(1e-9)).clamp(-0.95, 0.95);
        }
        let combos = || runs.iter().flatten().filter(|s| !s.modifiers.is_empty());
        let leads: Vec<f64> = combos()
            .map(|s| s.down - s.modifiers.iter().map(|m| m.0).fold(f64::MIN, f64::max))
            .collect();
        let tails: Vec<f64> = combos()
            .map(|s| s.modifiers.iter().map(|m| m.1).fold(f64::MAX, f64::min) - s.up)
            .collect();
        for (at, times) in [(3, leads), (5, tails)] {
            // A modifier that went up first has no logarithm. It counts as at once.
            let logs: Vec<f64> = times
                .iter()
                .filter(|t| **t < PAUSE)
                .map(|t| t.max(*TAIL.start()).ln())
                .collect();
            if logs.len() >= ENOUGH_COMBOS {
                let mean = logs.iter().sum::<f64>() / logs.len() as f64;
                let off = logs.iter().map(|l| (l - mean).powi(2)).sum::<f64>();
                now.0[WEIGHTS + at] = mean;
                now.0[WEIGHTS + at + 1] = (off / logs.len() as f64).sqrt() / LUCK;
            }
        }
        now
    }

    /// Gradient descent (Adam) on the squared error.
    fn descend(&mut self, rows: &[Row], home: &[f64; NUMBERS]) {
        const STEPS: i32 = 400;
        let pull = 2.0 / rows.len() as f64;
        let (mut mean, mut size) = ([0.0; WEIGHTS], [0.0; WEIGHTS]);
        for step in 1..=STEPS {
            let mut slope = [0.0; WEIGHTS];
            for row in rows {
                let (said, neurons) = self.ask(row.input);
                let output = NEURONS * (INPUTS + 1);
                for (o, (said, wanted)) in said.iter().zip(row.wanted).enumerate() {
                    // One hesitation must not bend everything.
                    let off = (said - wanted).clamp(-2.0, 2.0) / rows.len() as f64;
                    let at = output + o * (NEURONS + 1);
                    slope[at + NEURONS] += off;
                    for (n, neuron) in neurons.iter().enumerate() {
                        slope[at + n] += off * neuron;
                        let back = off * self.0[at + n] * (1.0 - neuron * neuron);
                        let first = n * (INPUTS + 1);
                        slope[first + INPUTS] += back;
                        for (i, x) in row.input.iter().enumerate() {
                            slope[first + i] += back * x;
                        }
                    }
                }
            }
            for w in 0..WEIGHTS {
                let slope = slope[w] + pull * (self.0[w] - home[w]);
                mean[w] = 0.9 * mean[w] + 0.1 * slope;
                size[w] = 0.999 * size[w] + 0.001 * slope * slope;
                let (m, s) = (
                    mean[w] / (1.0 - 0.9f64.powi(step)),
                    size[w] / (1.0 - 0.999f64.powi(step)),
                );
                self.0[w] -= 0.02 * m / (s.sqrt() + 1e-9);
            }
        }
    }

    /// Root of the mean squared error for hold and gap, and the mean of their product.
    fn misses(&self, rows: &[Row]) -> [f64; 3] {
        let mut sum = [0.0; 3];
        for row in rows {
            let (said, _) = self.ask(row.input);
            let off = |n: usize| (said[n] - row.wanted[n]).clamp(-3.0, 3.0);
            sum[0] += off(0) * off(0);
            sum[1] += off(1) * off(1);
            sum[2] += off(0) * off(1);
        }
        let [hold, gap, both] = sum.map(|s| s / rows.len().max(1) as f64);
        [hold.sqrt(), gap.sqrt(), both]
    }

    /// How surprising `runs` are for this rhythm, per key. Less is better.
    pub fn surprise(&self, runs: &[Vec<Sample>]) -> f64 {
        let rows = self.rows(runs);
        let spread = [self.0[WEIGHTS], self.0[WEIGHTS + 1]].map(|s| 2.0 * LUCK * s.max(0.02));
        let together = self.0[WEIGHTS + 2].clamp(-0.95, 0.95);
        let rest = 1.0 - together * together;
        // Two numbers that are normally distributed together.
        let one = |row: &Row| {
            let (said, _) = self.ask(row.input);
            let [h, g] = [0, 1].map(|n| (row.wanted[n] - said[n]) / spread[n]);
            (h * h - 2.0 * together * h * g + g * g) / rest / 2.0
                + (spread[0] * spread[1] * rest.sqrt()).ln()
        };
        rows.iter().map(one).sum::<f64>() / rows.len().max(1) as f64
    }

    /// The times this rhythm gives to the keys of `run`.
    pub fn imitate(&self, run: &[Sample], dice: &mut Dice) -> Vec<Sample> {
        let strokes: Vec<Stroke> = run.iter().map(|s| s.stroke).collect();
        let empty = |stroke: &Stroke| Sample {
            stroke: *stroke,
            down: 0.0,
            up: 0.0,
            modifiers: vec![(0.0, 0.0); stroke.modifiers],
            path: None,
        };
        let mut samples: Vec<Sample> = strokes.iter().map(empty).collect();
        for event in self.plan(&strokes, dice) {
            let (sample, at) = (&mut samples[event.stroke], event.at.as_secs_f64());
            match (event.part, event.down) {
                (Part::Key, true) => sample.down = at,
                (Part::Key, false) => sample.up = at,
                (Part::Modifier(m), true) => sample.modifiers[m].0 = at,
                (Part::Modifier(m), false) => sample.modifiers[m].1 = at,
            }
        }
        samples
    }
}

/// Holds, gaps, and the share of keys that go down before the last one is up.
pub fn measures(runs: &[Vec<Sample>]) -> (Vec<f64>, Vec<f64>, f64) {
    let pairs = || runs.iter().flat_map(|r| r.windows(2));
    let gap = |p: &[Sample]| p[1].down - p[0].down;
    let gaps: Vec<f64> = pairs().map(gap).filter(|g| *g < PAUSE).collect();
    let holds = runs.iter().flatten().map(|s| s.up - s.down).collect();
    let overlaps = pairs().filter(|p| p[1].down < p[0].up).count();
    (holds, gaps, overlaps as f64 / pairs().count().max(1) as f64)
}

/// The value below which this share of `values` lies.
pub fn percentile(values: &[f64], share: f64) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    let at = (values.len().saturating_sub(1) as f64 * share).round() as usize;
    values.get(at).copied().unwrap_or_default()
}

/// How far a slow gap is followed by another slow one: a correlation of the logarithms.
pub fn steadiness(runs: &[Vec<Sample>]) -> f64 {
    let mut pairs = Vec::new();
    for run in runs {
        let gap = |p: &[Sample]| (p[1].down - p[0].down).max(0.001);
        let gaps: Vec<f64> = run.windows(2).map(gap).collect();
        let near = gaps.windows(2).filter(|p| p.iter().all(|g| *g < PAUSE));
        pairs.extend(near.map(|p| (p[0].ln(), p[1].ln())));
    }
    let n = pairs.len().max(1) as f64;
    let mean = pairs
        .iter()
        .fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
    let sum = |f: &dyn Fn(&(f64, f64)) -> f64| pairs.iter().map(f).sum::<f64>();
    let both = sum(&|p| (p.0 - mean.0) * (p.1 - mean.1));
    let each = sum(&|p| (p.0 - mean.0).powi(2)) * sum(&|p| (p.1 - mean.1).powi(2));
    both / each.sqrt().max(1e-9)
}

/// The share of combos in which a modifier went up before the key.
pub fn early_releases(runs: &[Vec<Sample>]) -> f64 {
    let combos = || runs.iter().flatten().filter(|s| !s.modifiers.is_empty());
    let early = combos().filter(|s| s.modifiers.iter().any(|m| m.1 < s.up));
    early.count() as f64 / combos().count().max(1) as f64
}

/// The greatest distance between two distributions, from 0 to 1. (Kolmogorov–Smirnov)
pub fn distance(a: &[f64], b: &[f64]) -> f64 {
    let sorted = |x: &[f64]| {
        let mut x = x.to_vec();
        x.sort_by(f64::total_cmp);
        x
    };
    let (a, b) = (sorted(a), sorted(b));
    let below = |x: &[f64], at: f64| x.partition_point(|v| *v <= at) as f64 / x.len().max(1) as f64;
    let all = a.iter().chain(&b);
    all.map(|at| (below(&a, *at) - below(&b, *at)).abs())
        .fold(0.0, f64::max)
}

/// Typing that nobody did, to start with: a plausible person who types about 80 words
/// a minute. `pace` 1.0 is that one, 1.4 a slower one.
pub fn synthetic(keys: usize, pace: f64, dice: &mut Dice) -> Vec<Vec<Sample>> {
    let mut runs = Vec::new();
    let mut left = keys;
    while left > 0 {
        let length = left.min(60);
        left -= length;
        let mut run: Vec<Sample> = Vec::new();
        let (mut now, mut tempo) = (0.0, 0.0);
        for _ in 0..length {
            let before = run.last().map(|s: &Sample| s.stroke);
            let kind = match dice.between(0.0, 1.0) {
                x if x < 0.42 => Kind::Left,
                x if x < 0.76 => Kind::Right,
                x if x < 0.92 => Kind::Space,
                x if x < 0.96 => Kind::Mark,
                x if x < 0.97 => Kind::Enter,
                x if x < 0.99 => Kind::Edit,
                _ => Kind::Other,
            };
            let stroke = Stroke {
                kind,
                same: before.is_some_and(|b| b.kind == kind) && dice.between(0.0, 1.0) < 0.06,
                modifiers: usize::from(dice.between(0.0, 1.0) < 0.03),
            };
            let letter = |s: &Stroke| matches!(s.kind, Kind::Left | Kind::Right);
            let yes = |b: bool| f64::from(u8::from(b));
            let boundary = yes(before.is_none_or(|b| !letter(&b)));
            let same_hand = yes(letter(&stroke) && before.is_some_and(|b| b.kind == kind));
            let same = yes(stroke.same);
            let reach = yes(!letter(&stroke) && kind != Kind::Space);
            let late = dice.luck();
            tempo = 0.3 * tempo + 0.28 * late;
            let slower = 0.18 * boundary + 0.16 * same_hand + 0.12 * same + 0.28 * reach;
            now += (0.128 * pace * (slower + tempo).exp()).clamp(0.03, 1.2);
            let hold = 0.095
                * pace.sqrt()
                * (0.05 * reach - 0.08 * same + 0.06 * late + 0.21 * dice.luck()).exp();
            let mut modifiers = vec![];
            if stroke.modifiers > 0 {
                let lead = 0.075 * (0.4 * dice.luck()).exp();
                let tail = 0.035 * (0.5 * dice.luck()).exp();
                modifiers.push((now, now + lead + hold + tail));
                now += lead;
            }
            run.push(Sample {
                stroke,
                down: now,
                up: now + hold,
                modifiers,
                path: None,
            });
        }
        runs.push(run);
    }
    runs
}

// ── Performing ───────────────────────────────────────────────────────────────

/// What goes down.
pub enum Press<'a> {
    /// What a person sees as one character.
    Text(&'a str),
    Combo(KeyCode, &'a [KeyCode]),
}

impl Press<'_> {
    pub fn strokes(presses: &[Press]) -> Vec<Stroke> {
        let mut last = None;
        let mut strokes = Vec::with_capacity(presses.len());
        for press in presses {
            strokes.push(match press {
                Press::Text(one) => Stroke {
                    kind: Kind::of(one),
                    same: last == Some(*one),
                    modifiers: 0,
                },
                Press::Combo(_, modifiers) => Stroke {
                    kind: Kind::Edit,
                    same: false,
                    modifiers: modifiers.len(),
                },
            });
            last = match press {
                Press::Text(one) => Some(*one),
                Press::Combo(..) => None,
            };
        }
        strokes
    }
}

/// How often it is asked whether to go on.
const LOOK: Duration = Duration::from_millis(40);

/// Presses all of it, as far as the system can take it:
///
/// - Every key gets its own down and up, at the planned times. On Windows and Linux
///   both still come together, at the time of the down.
/// - Modifiers get no events of their own. macOS wants them inside those of the key, so
///   their planned times only make the key wait.
/// - A text character carries itself, not a key position, whatever the layout or input
///   method. A program that looks at key codes sees that it is no keyboard.
///
/// `Err` with how many went down when it was cut short; whatever
/// is down then goes up at once.
pub fn perform(
    platform: &dyn Platform,
    presses: &[Press],
    events: &[Event],
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<(), (String, usize)> {
    let start = Instant::now();
    let mut down: Vec<usize> = Vec::new();
    let mut count = 0;
    let act = |stroke: usize, is_down: bool| match (&presses[stroke], is_down) {
        (Press::Text(one), true) => platform.text_down(one),
        (Press::Text(one), false) => platform.text_up(one),
        (Press::Combo(key, modifiers), true) => platform.combo_down(*key, modifiers),
        (Press::Combo(key, modifiers), false) => platform.combo_up(*key, modifiers),
    };
    // A modifier travels with its key, because macOS wants both in one event. Its
    // own time only makes the key wait.
    for event in events.iter().filter(|e| e.part == Part::Key || e.down) {
        loop {
            // What is down has to go up, wanted or not.
            if let Err(why) = go_on() {
                down.iter().for_each(|stroke| act(*stroke, false));
                return Err((why, count));
            }
            match event.at.checked_sub(start.elapsed()) {
                Some(left) if !left.is_zero() => std::thread::sleep(left.min(LOOK)),
                _ => break,
            }
        }
        if event.part != Part::Key {
            continue;
        }
        act(event.stroke, event.down);
        match event.down {
            true => {
                down.push(event.stroke);
                count += 1;
            }
            false => down.retain(|stroke| *stroke != event.stroke),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn some_strokes(dice: &mut Dice) -> Vec<Stroke> {
        let runs = synthetic(60, 1.0, dice);
        let mut strokes: Vec<Stroke> = runs[0].iter().map(|s| s.stroke).collect();
        strokes[7].modifiers = 3;
        strokes[8].modifiers = 1;
        strokes
    }

    #[test]
    fn a_plan_presses_exactly_what_was_asked_in_that_order() {
        // Also with numbers that no training would give.
        let wild = Rhythm(std::array::from_fn(|n| if n % 2 == 0 { 9.0 } else { -7.0 }));
        for rhythm in [Rhythm::default(), wild] {
            for seed in 0..200 {
                let mut dice = Dice::seeded(seed);
                let strokes = some_strokes(&mut dice);
                let events = rhythm.plan(&strokes, &mut dice);
                let downs: Vec<_> = events
                    .iter()
                    .filter(|e| e.down && e.part == Part::Key)
                    .map(|e| e.stroke)
                    .collect();
                assert_eq!(downs, (0..strokes.len()).collect::<Vec<_>>());
                let all: usize = strokes.iter().map(|s| 2 + 2 * s.modifiers).sum();
                assert_eq!(events.len(), all);

                let mut held: HashSet<(usize, bool, String)> = HashSet::new();
                for e in &events {
                    let key = (e.stroke, e.part == Part::Key, format!("{:?}", e.part));
                    let combo = strokes[e.stroke].modifiers;
                    if !e.down {
                        assert!(held.remove(&key), "up without down");
                        continue;
                    }
                    if e.part == Part::Key {
                        assert_eq!(
                            held.len(),
                            if combo > 0 { combo } else { held.len().min(1) }
                        );
                        assert!(held.iter().all(|h| combo == 0 || h.0 == e.stroke));
                    }
                    // Nothing else is typed while a modifier is down.
                    assert!(held.iter().all(|h| h.1 || h.0 == e.stroke));
                    assert!(!strokes[e.stroke].same || held.iter().all(|h| h.0 == e.stroke));
                    assert!(held.insert(key), "down twice");
                }
                assert!(held.is_empty());
            }
        }
    }

    #[test]
    fn some_keys_overlap_as_with_fingers() {
        let mut dice = Dice::seeded(3);
        let runs = synthetic(3000, 1.0, &mut dice);
        let rhythm = Rhythm::default();
        let copy: Vec<_> = runs.iter().map(|r| rhythm.imitate(r, &mut dice)).collect();
        let (holds, gaps, overlap) = measures(&copy);
        let (real_holds, real_gaps, real_overlap) = measures(&runs);
        assert!((0.05..0.5).contains(&overlap), "{overlap}");
        assert!(
            (overlap - real_overlap).abs() < 0.08,
            "{overlap} {real_overlap}"
        );
        assert!(distance(&holds, &real_holds) < 0.1);
        assert!(distance(&gaps, &real_gaps) < 0.1);
    }

    #[test]
    fn training_finds_another_persons_rhythm() {
        let mut dice = Dice::seeded(11);
        let all = synthetic(1500, 1.5, &mut dice);
        let (learn, check) = all.split_at(all.len() * 4 / 5);
        let before = Rhythm::default();
        let after = before.trained(learn);
        assert!(after.surprise(check) < before.surprise(check) - 0.2);
        let gaps = |r: &Rhythm, dice: &mut Dice| {
            let copy: Vec<_> = check.iter().map(|c| r.imitate(c, dice)).collect();
            distance(&measures(&copy).1, &measures(check).1)
        };
        let (far, near) = (gaps(&before, &mut dice), gaps(&after, &mut dice));
        assert!(near < 0.15 && near < far / 2.0, "{near} {far}");
        // A little of it changes little.
        let few = before.trained(&all[..0]);
        assert_eq!(few, before);
    }

    #[test]
    fn numbers_that_make_no_sense_are_refused() {
        assert_eq!(
            Rhythm::from_numbers(Rhythm::default().numbers()),
            Some(Rhythm::default())
        );
        assert_eq!(Rhythm::from_numbers(&[0.0; 3]), None);
        assert_eq!(Rhythm::from_numbers(&[f64::NAN; NUMBERS]), None);
    }

    /// `cargo test … learn_the_built_in_numbers -- --ignored --nocapture`
    #[test]
    #[ignore = "prints BUILT_IN"]
    fn learn_the_built_in_numbers() {
        let mut dice = Dice::seeded(1);
        let runs = synthetic(6000, 1.0, &mut dice);
        let mut start = [0.0; NUMBERS];
        start[..WEIGHTS].fill_with(|| dice.between(-0.4, 0.4));
        start[WEIGHTS..].fill(0.3);
        let learned = Rhythm(start).trained(&runs);
        for line in learned.0.chunks(6) {
            let line: Vec<_> = line.iter().map(|n| format!("{n:.3}")).collect();
            println!("    {},", line.join(", "));
        }
    }
}
