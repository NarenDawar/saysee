//! Building the Whisper prompt from screen terms.

/// Most terms a prompt may carry.
pub const MAX_TERMS: usize = 40;
/// Most tokens a prompt may cost.
pub const MAX_TOKENS: usize = 200;

/// Builds `"Glossary: a, b, c."` from the terms, stopping before the first
/// term that would exceed `max_tokens` or `max_terms`, and before any term
/// containing a control character. Returns the prompt and how many leading
/// terms of `terms` it holds.
pub fn fit(
    terms: &[String],
    max_terms: usize,
    max_tokens: usize,
    count: impl Fn(&str) -> Option<usize>,
) -> (String, usize) {
    let mut picked: Vec<&str> = Vec::new();
    for term in terms.iter().take(max_terms) {
        if term.chars().any(char::is_control) {
            break;
        }
        picked.push(term.as_str());
        let candidate = format!("Glossary: {}.", picked.join(", "));
        match count(&candidate) {
            None => return (String::new(), 0),
            Some(tokens) if tokens > max_tokens => {
                picked.pop();
                break;
            }
            Some(_) => {}
        }
    }
    if picked.is_empty() {
        return (String::new(), 0);
    }
    (format!("Glossary: {}.", picked.join(", ")), picked.len())
}

/// Whether `text` is just the prompt (or the prompt's terms) echoed back.
pub fn is_echo(text: &str, terms: &[String]) -> bool {
    if terms.is_empty() {
        return false;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_lowercase();
    if lower.starts_with("glossary:") {
        return true;
    }
    let body = lower.strip_suffix('.').unwrap_or(&lower);
    let items: Vec<&str> = body.split(',').map(str::trim).collect();
    if items.len() < 3 {
        return false;
    }
    let lower_terms: Vec<String> = terms.iter().map(|t| t.to_lowercase()).collect();
    lower_terms
        .windows(items.len())
        .any(|run| run.iter().zip(&items).all(|(term, item)| term == item))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t<const N: usize>(terms: [&str; N]) -> Vec<String> {
        terms.iter().map(|s| s.to_string()).collect()
    }

    fn words(s: &str) -> Option<usize> {
        Some(s.split_whitespace().count())
    }

    #[test]
    fn fit_builds_glossary_line() {
        assert_eq!(
            fit(&t(["Priyanka", "getUserById"]), 40, 200, words),
            ("Glossary: Priyanka, getUserById.".into(), 2)
        );
        assert_eq!(fit(&[], 40, 200, words), (String::new(), 0));
    }

    #[test]
    fn fit_stops_at_token_limit() {
        assert_eq!(
            fit(&t(["Priyanka", "getUserById"]), 40, 2, words),
            ("Glossary: Priyanka.".into(), 1)
        );
        assert_eq!(
            fit(&t(["Priyanka", "getUserById"]), 40, 1, words),
            (String::new(), 0)
        );
    }

    #[test]
    fn fit_stops_at_term_limit() {
        assert_eq!(
            fit(&t(["a", "b", "c"]), 2, 200, words),
            ("Glossary: a, b.".into(), 2)
        );
        assert_eq!(
            fit(&t(["a", "b"]), 0, 200, words),
            (String::new(), 0)
        );
    }

    #[test]
    fn fit_stops_at_control_character() {
        assert_eq!(
            fit(&t(["Priyanka", "bad\0term", "Raman"]), 40, 200, words),
            ("Glossary: Priyanka.".into(), 1)
        );
        assert_eq!(
            fit(&t(["bad\0term", "Raman"]), 40, 200, words),
            (String::new(), 0)
        );
    }

    #[test]
    fn fit_gives_empty_when_count_fails() {
        assert_eq!(
            fit(&t(["Priyanka"]), 40, 200, |_| None),
            (String::new(), 0)
        );
    }

    #[test]
    fn echo_detection() {
        let terms = t(["Priyanka", "getUserById", "Raman"]);
        assert!(is_echo("Glossary: Priyanka, getUserById.", &terms));
        assert!(is_echo("Glossary: anything at all", &terms));
        assert!(is_echo("Priyanka, getUserById, Raman", &terms));
        assert!(is_echo("Priyanka, getUserById, Raman.", &terms));
        assert!(is_echo("  priyanka, getuserbyid, raman ", &terms));
        assert!(!is_echo("Priyanka", &terms));
        assert!(!is_echo("Priyanka, getUserById", &terms));
        assert!(!is_echo("Tell Priyanka it works", &terms));
        assert!(!is_echo("Raman, Priyanka, getUserById", &terms));
        assert!(!is_echo("", &terms));
        assert!(!is_echo("Glossary: x", &[]));
    }
}
