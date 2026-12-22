//! Pulling names, jargon and identifiers out of screen text.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::context::{Snippet, Source};

static COMMON_WORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    include_str!("common_words.txt")
        .lines()
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .collect()
});

const EXTRA_COMMON: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "online",
    "offline",
    "website",
    "websites",
    "internet",
    "username",
    "login",
    "logout",
    "app",
    "apps",
    "email",
    "emails",
    "ok",
    "okay",
    "url",
    "http",
    "https",
    "www",
    "com",
    "untitled",
    "notepad",
];

/// Extracts likely dictation terms, best first, keeping at most `limit`.
pub fn extract(snippets: &[Snippet], limit: usize) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }
    let mut collector = Collector::default();
    for snippet in snippets {
        collect_snippet(snippet, &mut collector);
    }
    collector.ranked(limit)
}

/// Whether a word is too common to be worth biasing the model towards.
pub fn is_common(word: &str) -> bool {
    let lower = word.to_lowercase();
    let normalized = if lower.contains('\u{2019}') || lower.contains('\u{2018}') {
        lower.replace(['\u{2019}', '\u{2018}'], "'")
    } else {
        lower
    };
    let without_possessive = normalized.strip_suffix("'s").unwrap_or(normalized.as_str());
    is_common_exact(&normalized) || is_common_exact(without_possessive)
}

fn is_common_exact(word: &str) -> bool {
    COMMON_WORDS.contains(word) || EXTRA_COMMON.contains(&word)
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{2018}')
}

fn is_trim_char(c: char) -> bool {
    c == '-' || is_apostrophe(c)
}

fn is_token_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || is_apostrophe(c)
}

fn is_email_local_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '.' | '_' | '%' | '+' | '-')
        || is_apostrophe(c)
}

fn is_bullet(c: char) -> bool {
    matches!(
        c,
        '•' | '●' | '○' | '◦' | '▪' | '▫' | '■' | '□' | '‣' | '⁃' | '∙' | '·'
            | '➤' | '➢' | '➣' | '✓' | '✔' | '*' | '-'
    )
}

fn is_sentence_boundary(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ':' | '\n') || is_bullet(c)
}

fn possessive_suffix_len(s: &str) -> Option<usize> {
    let mut chars = s.chars().rev();
    let last = chars.next()?;
    if last != 's' && last != 'S' {
        return None;
    }
    let apostrophe = chars.next()?;
    is_apostrophe(apostrophe).then_some(last.len_utf8() + apostrophe.len_utf8())
}

fn trim_end_token_chars(s: &str, start: usize, end: &mut usize) {
    while *end > start {
        let Some(c) = s[start..*end].chars().next_back() else {
            break;
        };
        if is_trim_char(c) {
            *end -= c.len_utf8();
        } else {
            break;
        }
    }
}

fn trim_token(raw: &str) -> (&str, usize) {
    let mut start = 0usize;
    for (idx, c) in raw.char_indices() {
        if is_trim_char(c) {
            start = idx + c.len_utf8();
        } else {
            break;
        }
    }
    let mut end = raw.len();
    trim_end_token_chars(raw, start, &mut end);
    if let Some(possessive_len) = possessive_suffix_len(&raw[start..end]) {
        end -= possessive_len;
        trim_end_token_chars(raw, start, &mut end);
    }
    (&raw[start..end], start)
}

fn scan_token_end(text: &str, start: usize) -> usize {
    let mut end = start;
    for (off, c) in text[start..].char_indices() {
        if is_token_char(c) {
            end = start + off + c.len_utf8();
        } else {
            break;
        }
    }
    end
}

fn handle_body_end(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let start = at + 1;
    let mut end = start;
    while end < bytes.len() {
        let byte = bytes[end];
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-') {
            end += 1;
        } else {
            break;
        }
    }
    let mut trimmed = end;
    while trimmed > start && matches!(bytes[trimmed - 1], b'.' | b'-') {
        trimmed -= 1;
    }
    trimmed
}

fn domain_end(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&b'@') {
        return None;
    }
    let start = at + 1;
    let mut end = start;
    while end < bytes.len() {
        let byte = bytes[end];
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') {
            end += 1;
        } else {
            break;
        }
    }
    let mut trimmed = end;
    while trimmed > start && matches!(bytes[trimmed - 1], b'.' | b'-') {
        trimmed -= 1;
    }
    if trimmed > start {
        Some(trimmed)
    } else {
        None
    }
}

enum EmailScan {
    Found(usize),
    NoAt(usize),
    Invalid,
}

fn scan_email(text: &str, start: usize) -> EmailScan {
    let mut chars = text[start..].char_indices().peekable();
    let Some(&(_, first)) = chars.peek() else {
        return EmailScan::NoAt(start);
    };
    if !(first.is_alphanumeric() || first == '_') {
        return EmailScan::Invalid;
    }
    let mut scanned_end = start;
    loop {
        let Some(&(off, c)) = chars.peek() else {
            return EmailScan::NoAt(scanned_end);
        };
        if c == '@' {
            return match domain_end(text, start + off) {
                Some(end) => EmailScan::Found(end),
                None => EmailScan::Invalid,
            };
        }
        if is_email_local_char(c) {
            scanned_end = start + off + c.len_utf8();
            chars.next();
        } else {
            return EmailScan::NoAt(start + off);
        }
    }
}

struct Scanner<'a> {
    text: &'a str,
    pos: usize,
    prev_non_ws: Option<char>,
    line_has_non_ws: bool,
    seen_token: bool,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            pos: 0,
            prev_non_ws: None,
            line_has_non_ws: false,
            seen_token: false,
        }
    }

    fn sentence_start(&self) -> bool {
        !self.seen_token
            || !self.line_has_non_ws
            || self.prev_non_ws.is_some_and(is_sentence_boundary)
    }

    fn consume_to(&mut self, end: usize) {
        let slice = &self.text[self.pos..end];
        for c in slice.chars() {
            if c == '\n' || c == '\r' {
                self.prev_non_ws = Some('\n');
                self.line_has_non_ws = false;
            } else if !c.is_whitespace() {
                self.prev_non_ws = Some(c);
                self.line_has_non_ws = true;
            }
        }
        self.pos = end;
    }
}

fn collect_snippet(snippet: &Snippet, out: &mut Collector) {
    let text = snippet.text.as_str();
    let source = snippet.source;
    let focused = matches!(source, Source::Focused { .. });
    let mut sc = Scanner::new(text);
    let mut no_email_before = 0usize;

    while sc.pos < text.len() {
        let Some(c) = text[sc.pos..].chars().next() else {
            break;
        };

        if c == '@' {
            let prev_alnum = text[..sc.pos]
                .chars()
                .next_back()
                .is_some_and(|p| p.is_alphanumeric());
            if !prev_alnum {
                let body_end = handle_body_end(text, sc.pos);
                let body = &text[sc.pos + 1..body_end];
                if !body.is_empty() {
                    sc.seen_token = true;
                    if (2..=30).contains(&body.chars().count()) {
                        let mut term = String::with_capacity(1 + body.len());
                        term.push('@');
                        term.push_str(body);
                        out.add(&term, 3.0, closeness(source, sc.pos));
                    }
                    sc.consume_to(body_end);
                    continue;
                }
            }
            sc.consume_to(sc.pos + 1);
            continue;
        }

        if is_token_char(c) {
            if sc.pos >= no_email_before {
                match scan_email(text, sc.pos) {
                    EmailScan::Found(end) => {
                        sc.consume_to(end);
                        continue;
                    }
                    EmailScan::NoAt(stop) => no_email_before = no_email_before.max(stop),
                    EmailScan::Invalid => {}
                }
            }

            let raw_end = scan_token_end(text, sc.pos);
            if text[raw_end..].starts_with("://") {
                let end = text[raw_end..]
                    .char_indices()
                    .find(|&(_, ch)| ch.is_whitespace())
                    .map_or(text.len(), |(off, _)| raw_end + off);
                sc.consume_to(end);
                continue;
            }
            let email_after = if text[raw_end..].starts_with('@') {
                domain_end(text, raw_end)
            } else {
                None
            };
            if let Some(end) = email_after {
                sc.consume_to(end);
                continue;
            }

            let sentence_start = sc.sentence_start();
            let raw = &text[sc.pos..raw_end];
            let (token, rel_start) = trim_token(raw);
            let token_start = sc.pos + rel_start;
            if !token.is_empty() {
                sc.seen_token = true;
                classify_token(token, token_start, source, sentence_start, focused, out);
            }
            sc.consume_to(raw_end);
            continue;
        }

        let next = sc.pos + c.len_utf8();
        sc.consume_to(next);
    }
}

fn closeness(source: Source, offset: usize) -> f64 {
    match source {
        Source::Focused { caret: Some(caret) } => {
            let distance = offset.abs_diff(caret).min(4_000) as f64;
            2.0 - 1.5 * (distance / 4_000.0)
        }
        Source::Focused { caret: None } => 1.0,
        Source::Title => 1.5,
        Source::Window => 0.0,
    }
}

fn is_camel_case(token: &str) -> bool {
    let mut prev = None;
    for c in token.chars() {
        if prev.is_some_and(char::is_lowercase) && c.is_uppercase() {
            return true;
        }
        prev = Some(c);
    }
    false
}

fn is_snake_case(token: &str) -> bool {
    let mut prev = None;
    let mut chars = token.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_'
            && prev.is_some_and(char::is_alphanumeric)
            && chars.peek().is_some_and(|&next| next.is_alphanumeric())
        {
            return true;
        }
        prev = Some(c);
    }
    false
}

fn is_kebab_identifier(token: &str) -> bool {
    if !token.contains('-') {
        return false;
    }
    let mut part_count = 0usize;
    let mut any_not_common = false;
    for part in token.split('-') {
        if part.is_empty() {
            return false;
        }
        if !part
            .chars()
            .all(|c| (c.is_alphabetic() && c.is_lowercase()) || c.is_numeric())
        {
            return false;
        }
        part_count += 1;
        if !is_common(part) {
            any_not_common = true;
        }
    }
    part_count >= 2 && any_not_common
}

fn is_identifier(token: &str) -> bool {
    is_camel_case(token) || is_snake_case(token) || is_kebab_identifier(token)
}

fn is_capitalised(token: &str) -> bool {
    token.chars().next().is_some_and(char::is_uppercase)
}

fn is_name(token: &str) -> bool {
    !is_common(token) && is_capitalised(token)
}

fn is_common_name(token: &str, focused: bool, sentence_start: bool) -> bool {
    focused && !sentence_start && is_capitalised(token) && is_common(token)
}

fn is_word(token: &str) -> bool {
    token.chars().count() >= 4
        && token
            .chars()
            .all(|c| c.is_alphabetic() && c.is_lowercase())
        && !is_common(token)
}

fn acceptable(term: &str) -> bool {
    let mut chars = 0usize;
    let mut digits = 0usize;
    for c in term.chars() {
        chars += 1;
        if c.is_control() {
            return false;
        }
        if c.is_ascii_digit() {
            digits += 1;
            if digits > 3 {
                return false;
            }
        }
    }
    (3..=40).contains(&chars)
}

fn classify_non_identifier(
    term: &str,
    start: usize,
    source: Source,
    sentence_start: bool,
    focused: bool,
    out: &mut Collector,
) {
    let base = if is_name(term) {
        3.0
    } else if is_common_name(term, focused, sentence_start) {
        1.0
    } else if is_word(term) {
        2.0
    } else {
        return;
    };
    out.add(term, base, closeness(source, start));
}

fn classify_single(
    term: &str,
    start: usize,
    source: Source,
    sentence_start: bool,
    focused: bool,
    out: &mut Collector,
) {
    if is_identifier(term) {
        out.add(term, 3.0, closeness(source, start));
    } else {
        classify_non_identifier(term, start, source, sentence_start, focused, out);
    }
}

fn classify_token(
    token: &str,
    start: usize,
    source: Source,
    sentence_start: bool,
    focused: bool,
    out: &mut Collector,
) {
    if is_identifier(token) {
        out.add(token, 3.0, closeness(source, start));
        return;
    }
    if token.contains('-') {
        let mut offset = 0usize;
        for part in token.split('-') {
            if !part.is_empty() {
                classify_single(
                    part,
                    start + offset,
                    source,
                    sentence_start,
                    focused,
                    out,
                );
            }
            offset += part.len() + 1;
        }
        return;
    }
    classify_non_identifier(token, start, source, sentence_start, focused, out);
}

struct Entry {
    count: usize,
    best_closeness: f64,
    winner_base: f64,
    winner_rank: f64,
    spelling: String,
}

#[derive(Default)]
struct Collector {
    entries: Vec<Entry>,
    index: HashMap<String, usize>,
}

impl Collector {
    fn add(&mut self, term: &str, base: f64, closeness: f64) {
        if !acceptable(term) {
            return;
        }
        let key = term.to_lowercase();
        let rank = base + closeness;
        if let Some(&index) = self.index.get(&key) {
            let entry = &mut self.entries[index];
            entry.count += 1;
            if closeness > entry.best_closeness {
                entry.best_closeness = closeness;
            }
            if rank > entry.winner_rank {
                entry.winner_rank = rank;
                entry.winner_base = base;
                entry.spelling.clear();
                entry.spelling.push_str(term);
            }
            return;
        }
        self.index.insert(key, self.entries.len());
        self.entries.push(Entry {
            count: 1,
            best_closeness: closeness,
            winner_base: base,
            winner_rank: rank,
            spelling: term.to_owned(),
        });
    }

    fn ranked(self, limit: usize) -> Vec<String> {
        let mut scored: Vec<(f64, String)> = self
            .entries
            .into_iter()
            .map(|entry| {
                let score = entry.winner_base
                    + (entry.count as f64).ln()
                    + entry.best_closeness;
                (score, entry.spelling)
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.truncate(limit);
        scored.into_iter().map(|(_, spelling)| spelling).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focused(s: &str) -> Snippet {
        Snippet {
            source: Source::Focused { caret: None },
            text: s.to_owned(),
        }
    }

    fn focused_at(s: &str, caret: usize) -> Snippet {
        Snippet {
            source: Source::Focused { caret: Some(caret) },
            text: s.to_owned(),
        }
    }

    fn title(s: &str) -> Snippet {
        Snippet {
            source: Source::Title,
            text: s.to_owned(),
        }
    }

    fn window(s: &str) -> Snippet {
        Snippet {
            source: Source::Window,
            text: s.to_owned(),
        }
    }

    fn many_terms(n: usize) -> Snippet {
        let mut text = String::new();
        for i in 0..n {
            let a = char::from(b'a' + (i / (26 * 26)) as u8);
            let b = char::from(b'a' + ((i / 26) % 26) as u8);
            let c = char::from(b'a' + (i % 26) as u8);
            if i > 0 {
                text.push(' ');
            }
            text.push_str("kuber");
            text.push(a);
            text.push(b);
            text.push(c);
        }
        focused(&text)
    }

    #[test]
    fn extracts_identifiers() {
        assert_eq!(extract(&[focused("getUserById")], 10), ["getUserById"]);
        assert_eq!(extract(&[focused("GetUserById")], 10), ["GetUserById"]);
        assert_eq!(extract(&[focused("snake_case")], 10), ["snake_case"]);
        assert_eq!(extract(&[focused("kubectl-pod")], 10), ["kubectl-pod"]);
        assert!(extract(&[focused("well-known")], 10).is_empty());
    }

    #[test]
    fn extracts_handles() {
        assert_eq!(extract(&[focused("@deploy_bot")], 10), ["@deploy_bot"]);
        assert_eq!(extract(&[focused("ask @deploy-bot.")], 10), ["@deploy-bot"]);
        assert!(extract(&[focused("@a")], 10).is_empty());
        assert!(extract(&[focused(&format!("@{}", "a".repeat(31)))], 10).is_empty());
    }

    #[test]
    fn handles_ignore_email_addresses() {
        assert!(
            extract(&[focused("mail bob@example.com")], 300)
                .iter()
                .all(|t| !t.starts_with('@'))
        );
        assert!(extract(&[focused("mail bob@example.com")], 300).is_empty());
        assert!(extract(&[focused("first.last@example.com")], 300).is_empty());
    }

    #[test]
    fn extracts_names() {
        assert_eq!(extract(&[focused("Priyanka")], 10), ["Priyanka"]);
        assert_eq!(extract(&[focused("UIPI")], 10), ["UIPI"]);
    }

    #[test]
    fn extracts_common_names_only_in_focused_text() {
        assert_eq!(extract(&[focused("ask Mark now")], 10), ["Mark"]);
        assert!(extract(&[title("Mark")], 10).is_empty());
        assert!(extract(&[window("Mark")], 10).is_empty());
    }

    #[test]
    fn rejects_common_names_at_sentence_start() {
        assert!(extract(&[focused("Mark now")], 10).is_empty());
        assert!(extract(&[focused("ask. Mark now")], 10).is_empty());
        assert!(extract(&[focused("ask\nMark now")], 10).is_empty());
        assert!(extract(&[focused("ask\n• Mark now")], 10).is_empty());
    }

    #[test]
    fn extracts_words() {
        assert_eq!(extract(&[focused("kubernetes")], 10), ["kubernetes"]);
    }

    #[test]
    fn splits_non_identifier_kebab_tokens() {
        assert_eq!(
            extract(&[focused("ask kubernetes-Kube")], 10),
            ["Kube", "kubernetes"]
        );
    }

    #[test]
    fn rejects_short_long_digit_heavy_and_control_terms() {
        assert!(extract(&[focused("Hi")], 10).is_empty());
        let forty = format!("kuber{}", "é".repeat(35));
        assert_eq!(forty.chars().count(), 40);
        let terms = extract(&[focused(&forty)], 10);
        assert_eq!(terms.len(), 1);
        assert_eq!(terms[0], forty);
        let forty_one = format!("kuber{}", "é".repeat(36));
        assert!(extract(&[focused(&forty_one)], 10).is_empty());
        assert!(extract(&[focused("getUser1234")], 10).is_empty());
        assert_eq!(extract(&[focused("getUser123")], 10), ["getUser123"]);
        assert!(extract(&[focused("@user1234")], 10).is_empty());
        assert!(!acceptable("abc\u{0007}def"));
    }

    #[test]
    fn focuses_terms_near_the_caret() {
        let text = "Priyanka and Sharma";
        let caret = text.find("Sharma").unwrap();
        assert_eq!(
            extract(&[focused_at(text, caret)], 10),
            ["Sharma", "Priyanka"]
        );
    }

    #[test]
    fn caret_inside_or_outside_text_does_not_panic() {
        let terms = extract(&[focused_at("éé Priyanka", 1)], 10);
        assert_eq!(terms, ["Priyanka"]);
        assert_eq!(extract(&[focused_at("Priyanka", 9_999)], 10), ["Priyanka"]);
    }

    #[test]
    fn merges_duplicates_and_keeps_best_spelling() {
        assert_eq!(
            extract(&[title("Priyanka"), focused("priyanka")], 10),
            ["Priyanka"]
        );
        assert_eq!(
            extract(&[focused_at("Priyanka", 0), focused_at("PRIYANKA", 0)], 10),
            ["Priyanka"]
        );
    }

    #[test]
    fn scores_count_and_source_closeness() {
        assert_eq!(
            extract(&[focused("Priyanka Sharma Priyanka")], 10),
            ["Priyanka", "Sharma"]
        );
        assert_eq!(
            extract(&[title("Priyanka"), window("Sharma")], 10),
            ["Priyanka", "Sharma"]
        );
    }

    #[test]
    fn spec_examples() {
        assert_eq!(
            extract(&[focused("ask Priyanka why getUserById fails")], 300),
            ["Priyanka", "getUserById"]
        );
        assert!(extract(&[window("File Edit View Save As")], 300).is_empty());
        assert!(
            extract(&[focused("mail bob@example.com")], 300)
                .iter()
                .all(|t| !t.starts_with('@'))
        );
        assert_eq!(extract(&[many_terms(500)], 300).len(), 300);
    }

    #[test]
    fn urls_are_skipped() {
        assert_eq!(
            extract(&[focused("see https://kubernetes.io/docs Priyanka")], 10),
            ["Priyanka"]
        );
    }

    #[test]
    fn common_word_lookup_normalises_and_strips_possessive() {
        assert!(is_common("Monday"));
        assert!(is_common("November"));
        assert!(is_common("notepad"));
        assert!(is_common("Mark’s"));
        assert!(is_common("app's"));
        assert!(!is_common("Priyanka"));
    }
}
