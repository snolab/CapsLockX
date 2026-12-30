//! A pointer path like that of a hand: a fast push along a slight bow, which gets
//! there or misses, then corrections until it does. No two are the same, and every
//! one ends exactly at its target.

use std::f64::consts::PI;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

/// Random numbers that need to look irregular, and nothing more.
pub struct Dice(u64);

impl Dice {
    pub fn new() -> Self {
        // Seeded by the system, for every new `RandomState`.
        Self::seeded(std::hash::RandomState::new().build_hasher().finish())
    }

    pub(crate) fn seeded(seed: u64) -> Self {
        Self(seed)
    }

    /// Between `low` and `high`. (SplitMix64)
    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        low + (high - low) * (z >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Mostly near 0, seldom beyond 2 or -2. (half a logistic distribution)
    pub(crate) fn luck(&mut self) -> f64 {
        let u = self.between(0.005, 0.995);
        (u / (1.0 - u)).ln() / 2.0
    }

    pub fn millis(&mut self, low: f64, high: f64) -> Duration {
        Duration::from_secs_f64(self.between(low, high) / 1000.0)
    }
}

/// One movement of the hand.
pub struct Path {
    start: (f64, f64),
    end: (i32, i32),
    pub time: Duration,
    /// Together they lead to the end. Each may begin before the last one is over.
    parts: Vec<Part>,
}

/// One push of the hand, in seconds and points.
struct Part {
    begin: f64,
    time: f64,
    way: (f64, f64),
    /// Below 1, the hand hurries off and takes its time to arrive.
    lead: f64,
    /// How far its middle is off the straight line, as a share of its length.
    bow: f64,
}

/// Learned from 257 movements of a real hand on a trackpad, all of which ended in
/// a click: of the way that is left, how much does the next push cover, and how
/// long does it take? Half the pushes arrive, most others fall short, and then
/// there is another one.
///
/// Three inputs, three neurons, two outputs: 20 weights. One input is a random
/// number, which makes the outputs as scattered as those of the hand.
struct Habit;

impl Habit {
    const HIDDEN: [[f64; 4]; 3] = [
        [-0.214, 0.023, 1.508, -0.957],
        [1.452, 0.664, -2.761, -2.397],
        [-0.444, -0.116, -0.246, -0.962],
    ];
    const OUTPUT: [[f64; 4]; 2] = [
        [-0.006, -1.482, -0.022, -1.490],
        [0.344, -0.121, -1.273, -0.898],
    ];

    fn ask(left: f64, again: bool, luck: f64) -> [f64; 2] {
        let sum = |weights: &[f64; 4], by: [f64; 3]| {
            weights[0] * by[0] + weights[1] * by[1] + weights[2] * by[2] + weights[3]
        };
        let far = (left.max(4.0) / 100.0).log2() / 2.0;
        let input = [far, f64::from(u8::from(again)), luck];
        let hidden = Self::HIDDEN.each_ref().map(|w| sum(w, input).tanh());
        Self::OUTPUT.each_ref().map(|w| sum(w, hidden))
    }

    /// The share of the way that is left, up to 1.
    fn share(left: f64, again: bool, dice: &mut Dice) -> f64 {
        let [share, _] = Self::ask(left, again, dice.luck());
        (1.0 + 0.1 * share.clamp(-4.0, 4.0).sinh()).clamp(0.05, 1.0)
    }

    fn seconds(left: f64, again: bool, dice: &mut Dice) -> f64 {
        let [_, time] = Self::ask(left, again, dice.luck());
        (0.25 * time.exp()).clamp(0.06, 0.8) * 1.06
    }
}

// The rest was measured on the same movements, or fitted to them.

/// Below this distance the hand gets there at once.
const NEARBY: f64 = 12.0;
/// So often a push goes beyond the target. Too rare for the network to learn.
const BEYOND: f64 = 0.09;
/// A push that leaves less than this share arrives.
const ARRIVES: f64 = 0.05;
/// No miss and no bow is wider than this, whatever the hand did: a dragged thing should not
/// pass over half the screen.
const WIDEST_MISS: f64 = 80.0;
const MOST_PUSHES: usize = 6;

impl Part {
    /// How much of it is done at `now`, from 0 to 1.
    fn done(&self, now: f64) -> f64 {
        let u = ((now - self.begin) / self.time)
            .clamp(0.0, 1.0)
            .powf(self.lead);
        // The movement with the least jerk, which is what hands do.
        u * u * u * (10.0 + u * (6.0 * u - 15.0))
    }
}

impl Path {
    pub fn new(start: (i32, i32), end: (i32, i32), dice: &mut Dice) -> Self {
        let from = (start.0 as f64, start.1 as f64);
        let mut left = (end.0 as f64 - from.0, end.1 as f64 - from.1);
        let mut parts = Vec::new();
        let mut over: f64 = 0.0;
        for nth in 1..=MOST_PUSHES {
            let far = left.0.hypot(left.1);
            if far == 0.0 {
                break;
            }
            let again = nth > 1;
            let miss = match dice.between(0.0, 1.0) < BEYOND {
                true => 0.03 * dice.between(0.0, 2.4).exp(),
                false => Habit::share(far, again, dice) - 1.0,
            };
            let last = nth == MOST_PUSHES || far < NEARBY || (-ARRIVES..0.025).contains(&miss);
            let push = if last {
                left
            } else {
                let share = 1.0 + miss.min(WIDEST_MISS / far);
                let beside = (0.15 * dice.luck())
                    .clamp(-0.3, 0.3)
                    .clamp(-WIDEST_MISS / far, WIDEST_MISS / far);
                (
                    left.0 * share - left.1 * beside,
                    left.1 * share + left.0 * beside,
                )
            };
            // Some look first, or lift the finger; others go on at once.
            if again {
                over += dice.between(-0.21, 0.35).max(0.0);
            }
            let time = Habit::seconds(far, again, dice);
            // The last bit often creeps in, slower than the push itself.
            let creep = match dice.between(0.0, 1.0) < 0.66 {
                true => 0.29 * dice.between(0.0, 1.0).powf(2.16),
                false => 0.0,
            };
            let part = |share: f64, begin, time, lead, bow| Part {
                begin,
                time,
                way: (push.0 * share, push.1 * share),
                lead,
                bow,
            };
            let lead = match again {
                true => dice.between(0.6, 1.1),
                false => dice.between(0.5, 1.0),
            };
            let widest = WIDEST_MISS / push.0.hypot(push.1);
            let bow = dice.between(-0.175, 0.14).clamp(-widest, widest);
            parts.push(part(1.0 - creep, over, time, lead, bow));
            let (begin, slow) = (over + 0.85 * time, dice.between(0.20, 0.24));
            over += time;
            if creep > 0.0 {
                parts.push(part(creep, begin, slow, 0.8, 0.0));
                // A next push does not wait for all of it.
                over = over.max(begin + slow * if last { 1.0 } else { 0.6 });
            }
            left = (left.0 - push.0, left.1 - push.1);
        }
        let time = parts.iter().map(|p| p.begin + p.time).fold(0.0, f64::max);
        Self {
            start: from,
            end,
            time: Duration::from_secs_f64(time),
            parts,
        }
    }

    /// Where the hand is after `elapsed`.
    pub fn at(&self, elapsed: Duration) -> (i32, i32) {
        if elapsed >= self.time {
            return self.end;
        }
        let (mut x, mut y) = self.start;
        for part in &self.parts {
            let done = part.done(elapsed.as_secs_f64());
            let aside = part.bow * (PI * done).sin();
            x += part.way.0 * done - part.way.1 * aside;
            y += part.way.1 * done + part.way.0 * aside;
        }
        (x.round() as i32, y.round() as i32)
    }
}

/// Strokes of two fingers on a trackpad: each starts fast and runs out, with a
/// short rest before the next.
pub struct Strokes {
    /// Length and duration of each, in pixels.
    pub each: Vec<(i32, Duration)>,
}

/// A long way takes longer strokes rather than more than this.
const MOST_STROKES: f64 = 12.0;

impl Strokes {
    /// `way` pixels in all, in the direction of its sign.
    pub fn new(way: i32, dice: &mut Dice) -> Self {
        let mut left = way;
        let mut each = Vec::new();
        while left != 0 {
            let reach = dice
                .between(220.0, 420.0)
                .max(way.unsigned_abs() as f64 / MOST_STROKES);
            let mut length = (left.unsigned_abs() as f64).min(reach) as i32;
            // No tiny stroke at the end.
            if left.unsigned_abs() as i64 - (length as i64) < 40 {
                length = left.saturating_abs();
            }
            let seconds =
                0.12 + 0.025 * (length as f64).min(400.0).sqrt() * dice.between(0.85, 1.15);
            each.push((length * left.signum(), Duration::from_secs_f64(seconds)));
            left -= length * left.signum();
        }
        Self { each }
    }

    /// How much of a stroke is done after `elapsed` of `time`.
    pub fn part(elapsed: Duration, time: Duration) -> f64 {
        let t = (elapsed.as_secs_f64() / time.as_secs_f64()).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(end: (i32, i32), seed: u64) -> Path {
        Path::new((100, 100), end, &mut Dice::seeded(seed))
    }

    fn points(path: &Path) -> Vec<(i32, i32)> {
        (0..=50).map(|i| path.at(path.time * i / 50)).collect()
    }

    #[test]
    fn every_path_starts_and_ends_exactly() {
        for seed in 0..500 {
            for end in [(700, 300), (100, 90), (-900, 2000), (101, 100), (100, 100)] {
                let p = path(end, seed);
                assert_eq!(p.at(Duration::ZERO), (100, 100));
                assert_eq!(p.at(p.time), end);
                assert_eq!(p.at(p.time * 2), end);
            }
        }
    }

    #[test]
    fn strokes_add_up_to_the_whole_way() {
        for seed in 0..500 {
            for way in [1, -1, 48, 500, -1300, 100_000, i32::MAX, -i32::MAX] {
                let strokes = Strokes::new(way, &mut Dice::seeded(seed)).each;
                let sum: i64 = strokes.iter().map(|(length, _)| *length as i64).sum();
                assert_eq!(sum, way as i64);
                assert!(strokes.len() <= MOST_STROKES as usize + 1, "{strokes:?}");
            }
        }
    }

    #[test]
    fn no_two_paths_are_the_same_and_none_is_straight() {
        let (a, b) = (points(&path((700, 100), 1)), points(&path((700, 100), 2)));
        assert_ne!(a, b);
        assert!(a.iter().any(|(_, y)| *y != 100));
        assert_ne!(Dice::new().between(0.0, 1.0), Dice::new().between(0.0, 1.0));
    }

    #[test]
    fn it_stays_near_the_straight_line() {
        // Misses and bows add up, but seldom.
        let far = WIDEST_MISS as i32 * 3;
        for seed in 0..2000 {
            for (x, y) in points(&path((700, 100), seed)) {
                assert!(
                    (100 - far..=700 + far).contains(&x) && (100 - far..=100 + far).contains(&y),
                    "{x} {y}"
                );
            }
        }
    }

    #[test]
    fn it_takes_as_long_as_a_hand() {
        // Of the real hand: half took under 0.48 s, 9 of 10 under 1.28 s.
        let mut times: Vec<f64> = (0..2000)
            .map(|seed| path((370, 100), seed).time.as_secs_f64())
            .collect();
        times.sort_by(f64::total_cmp);
        assert!((0.38..0.62).contains(&times[1000]), "{}", times[1000]);
        assert!((0.9..1.6).contains(&times[1800]), "{}", times[1800]);
        assert!(times[0] > 0.06 && times[1999] < 5.0, "{times:?}");
    }

    /// Of 1000 movements over `length`: how many first pushes fell short, and how
    /// many went beyond.
    fn misses(length: i32) -> (usize, usize) {
        let first: Vec<f64> = (0..1000)
            .map(|seed| {
                let p = path((100 + length, 100), seed);
                let creeps = p.parts.get(1).filter(|c| c.lead == 0.8 && c.bow == 0.0);
                (p.parts[0].way.0 + creeps.map_or(0.0, |c| c.way.0)) / length as f64
            })
            .collect();
        let count = |miss: &dyn Fn(&f64) -> bool| first.iter().filter(|s| miss(s)).count();
        (count(&|s| *s < 0.95), count(&|s| *s > 1.02))
    }

    #[test]
    fn it_misses_as_often_as_the_real_hand_and_more_often_far_away() {
        let (near, far) = (misses(120), misses(700));
        assert!((180..380).contains(&near.0), "{near:?}");
        assert!((500..700).contains(&far.0), "{far:?}");
        for beyond in [near.1, far.1] {
            assert!((55..130).contains(&beyond), "{beyond}");
        }
        assert_eq!(misses(10), (0, 0));
    }

    #[test]
    fn the_pushes_add_up_to_the_whole_way() {
        for seed in 0..500 {
            let p = path((900, 300), seed);
            let sum = |of: fn(&Part) -> f64| p.parts.iter().map(of).sum::<f64>();
            assert!((sum(|p| p.way.0) - 800.0).abs() < 1e-6);
            assert!((sum(|p| p.way.1) - 200.0).abs() < 1e-6);
            assert!(p.parts.len() <= 2 * MOST_PUSHES);
        }
    }

    /// For comparing with recorded movements: writes "distance seed x,y x,y ..." for
    /// every distance in the file `CLX_HAND_DISTANCES`, 8 ms apart.
    #[test]
    #[ignore = "a tool, not a test"]
    fn print_paths() {
        let distances = std::fs::read_to_string(std::env::var("CLX_HAND_DISTANCES").unwrap());
        for (seed, d) in distances.unwrap().lines().enumerate() {
            let d: f64 = d.parse().unwrap();
            let turn = seed as f64;
            let end = (
                (d * turn.cos()).round() as i32,
                (d * turn.sin()).round() as i32,
            );
            let p = Path::new((0, 0), end, &mut Dice::seeded(seed as u64));
            let steps = p.time.as_millis().div_ceil(8) as u32;
            let at = |i| p.at(Duration::from_millis(8) * i);
            let all: Vec<String> = (0..=steps)
                .map(at)
                .map(|(x, y)| format!("{x},{y}"))
                .collect();
            println!("PATH {}", all.join(" "));
        }
    }
}
