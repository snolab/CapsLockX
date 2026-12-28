//! The first or last part of a text, never cut inside a character.
//!
//! A slice such as `&text[..80]` counts bytes and panics when byte 80 is inside
//! a character, which is the normal case for Japanese, Chinese and emoji.

/// At most the first `max_bytes` bytes of `text`.
pub fn head(text: &str, max_bytes: usize) -> &str {
    let mut end = max_bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// At most the last `max_bytes` bytes of `text`.
pub fn tail(text: &str, max_bytes: usize) -> &str {
    let mut start = text.len().saturating_sub(max_bytes);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_is_cut_at_the_limit() {
        assert_eq!(head("water bottle", 5), "water");
        assert_eq!(tail("water bottle", 6), "bottle");
    }

    #[test]
    fn a_text_within_the_limit_is_unchanged() {
        for text in ["", "a", "water", "下雨了", "🚲"] {
            assert_eq!(head(text, text.len()), text);
            assert_eq!(tail(text, text.len()), text);
            assert_eq!(head(text, 1000), text);
            assert_eq!(tail(text, 1000), text);
        }
    }

    #[test]
    fn a_limit_of_zero_gives_nothing() {
        for text in ["", "water", "下雨了"] {
            assert_eq!(head(text, 0), "");
            assert_eq!(tail(text, 0), "");
        }
    }

    #[test]
    fn a_character_across_the_cut_is_left_out() {
        // Three bytes each.
        assert_eq!(head("こんにちは", 7), "こん");
        assert_eq!(tail("こんにちは", 7), "ちは");
        assert_eq!(head("下雨了", 2), "");
        assert_eq!(tail("下雨了", 5), "了");
        // Four bytes.
        assert_eq!(head("a🚲", 4), "a");
        assert_eq!(tail("🚲a", 4), "a");
    }

    /// Every limit is safe and close: less than one character is lost.
    #[test]
    fn no_limit_panics() {
        for text in ["漢".repeat(100), "a漢🚲é".repeat(30)] {
            for limit in 0..=text.len() {
                for part in [head(&text, limit), tail(&text, limit)] {
                    assert!(part.len() <= limit && limit - part.len() < 4);
                }
                assert!(text.starts_with(head(&text, limit)));
                assert!(text.ends_with(tail(&text, limit)));
            }
        }
    }
}
