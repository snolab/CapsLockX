//! What a program is called, for `open app` on every system.

/// How many names an error suggests.
const MOST_ALIKE: usize = 6;

/// Capitals do not matter there.
pub fn is_called(name: &str, asked: &str) -> bool {
    name.trim().to_lowercase() == asked.trim().to_lowercase()
}

/// Why `open app` cannot do it, with those of `names` that are nearly what was asked for.
pub fn not_found(asked: &str, names: impl IntoIterator<Item = String>) -> String {
    let words = asked.to_lowercase();
    let words: Vec<&str> = words.split_whitespace().filter(|w| w.len() > 2).collect();
    let is_alike = |name: &String| words.iter().any(|word| name.to_lowercase().contains(word));
    let mut names: Vec<String> = names.into_iter().filter(is_alike).collect();
    names.sort();
    names.dedup();
    names.truncate(MOST_ALIKE);
    let alike = match names[..] {
        [] if asked.contains(['/', '\\']) => "; give its name, not where it lies".to_owned(),
        [] => String::new(),
        _ => format!("; there is {names:?}").replace(['[', ']'], ""),
    };
    format!("not_found: no program is called {asked:?} here{alike}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_tells_what_is_called_nearly_so() {
        let names = ["Microsoft Word", "Mail", "Keywords"].map(String::from);
        for (asked, alike) in [
            ("word", r#"; there is "Keywords", "Microsoft Word""#),
            ("MS Mail", r#"; there is "Mail""#),
            ("Notes", ""),
            ("/Applications/Mail", "; give its name, not where it lies"),
        ] {
            let why = format!("not_found: no program is called {asked:?} here{alike}");
            assert_eq!(not_found(asked, names.clone()), why);
        }
        assert!(is_called("Google Chrome", "google chrome "));
        assert!(!is_called("Google Chrome", "chrome"));
    }
}
