//! Times as a line has them, in one word: `500ms`, `1.5s`, `1m30s`.

use std::time::Duration;

/// In milliseconds, from the largest. The units of `pretty-ms`.
const UNITS: [(&str, u64); 6] = [
    ("y", 365 * 24 * 60 * 60 * 1000),
    ("d", 24 * 60 * 60 * 1000),
    ("h", 60 * 60 * 1000),
    ("m", 60 * 1000),
    ("s", 1000),
    ("ms", 1),
];

/// Each unit at most once, the larger ones first.
pub fn duration(word: &str) -> Option<Duration> {
    let mut units = UNITS.iter();
    let mut rest = word;
    let mut total = None;
    while !rest.is_empty() || total.is_none() {
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let (number, after) = rest.split_at(end);
        let end = after.find(|c: char| !c.is_ascii_alphabetic());
        let (unit, after) = after.split_at(end.unwrap_or(after.len()));
        // Goes on behind the one that it finds.
        let (_, ms) = units.find(|(name, _)| *name == unit)?;
        let seconds = number.parse::<f64>().ok()? * *ms as f64 / 1000.0;
        let part = Duration::try_from_secs_f64(seconds).ok()?;
        total = Some(total.unwrap_or(Duration::ZERO).checked_add(part)?);
        rest = after;
    }
    total
}

/// As [`duration`] reads it.
pub fn pretty(time: Duration) -> String {
    let mut left = time.as_millis();
    let mut word = String::new();
    for (unit, ms) in UNITS {
        let ms = u128::from(ms);
        // `1.5s`, not `1s500ms`.
        if unit == "s" && left >= ms {
            word += &format!("{}s", left as f64 / ms as f64);
            break;
        }
        if left >= ms {
            word += &format!("{}{unit}", left / ms);
            left %= ms;
        }
    }
    match word.is_empty() {
        true => "0ms".to_owned(),
        false => word,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read() {
        for (word, ms) in [
            ("500ms", 500),
            ("0ms", 0),
            ("2s", 2000),
            ("2.5s", 2500),
            ("0.1s", 100),
            ("35m", 35 * 60_000),
            ("1.5h", 90 * 60_000),
            ("1m30s", 90_000),
            ("1h2m3.5s", 3_723_500),
            ("1s337ms", 1337),
            ("15d11h23m20s", 1_337_000_000),
            ("1y35d", 400 * 86_400_000),
        ] {
            assert_eq!(duration(word), Some(Duration::from_millis(ms)), "{word}");
        }
        for word in [
            "",
            " ",
            "5",
            "s",
            "ms",
            "1m 30s",
            "200 ms",
            " 5s",
            "5s ",
            "1.2.3s",
            "-5s",
            "+5s",
            "5sec",
            "5S",
            "30s1m",
            "1s2s",
            "1m30",
            "x2",
            "infs",
            "nans",
            "1e3s",
            ".s",
            "5s!",
            "99999999999999999999y",
        ] {
            assert_eq!(duration(word), None, "{word}");
        }
    }

    #[test]
    fn times_are_written_as_they_are_read() {
        for word in [
            "0ms",
            "1ms",
            "999ms",
            "1s",
            "1.337s",
            "59.9s",
            "1m",
            "1m30s",
            "1h500ms",
            "2h5m1.5s",
            "1y15d11h23m20s",
        ] {
            assert_eq!(pretty(duration(word).unwrap()), word);
        }
        assert_eq!(pretty(Duration::from_secs(90 * 60)), "1h30m");
    }
}
