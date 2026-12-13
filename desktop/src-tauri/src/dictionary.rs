//! Local replacement table in `dictionary.json`, next to `settings.json`.
//! A broken file becomes an empty table so it cannot reset the hotkey.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const MAX_RULES: usize = 200;
const MAX_CHARS: usize = 80;

/// Longest endings first so «ами» wins over «а».
const SUFFIXES: &[&str] = &[
    "ами", "ями", "ом", "ем", "ой", "ей", "ах", "ях", "ам", "ям", "ов", "ев", "ёв", "а", "я", "у",
    "ю", "е", "о", "ы", "и",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rule {
    pub heard: String,
    pub write: String,
    #[serde(default)]
    pub cases: bool,
}

struct Prepared {
    words: Vec<String>,
    write: String,
    cases: bool,
}

pub fn dictionary_path() -> PathBuf {
    crate::settings::settings_path().with_file_name("dictionary.json")
}

pub fn load() -> Vec<Rule> {
    let path = dictionary_path();
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(err) => {
            eprintln!(
                "dictator: dictionary.json could not be read ({err}), using an empty dictionary"
            );
            return Vec::new();
        }
    };
    match decode(&raw) {
        Ok(rules) => rules,
        Err(()) => {
            eprintln!("dictator: dictionary.json is invalid, using an empty dictionary");
            Vec::new()
        }
    }
}

pub fn save(rules: &[Rule]) -> Result<(), String> {
    let rules = sanitize(rules.to_vec());
    let path = dictionary_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let body = serde_json::to_string_pretty(&rules).map_err(|err| err.to_string())?;
    fs::write(&path, body + "\n").map_err(|err| err.to_string())?;
    Ok(())
}

/// Drop blanks and anything longer than 80 characters. Keep at most 200.
pub fn sanitize(rules: Vec<Rule>) -> Vec<Rule> {
    let mut out = Vec::new();
    for rule in rules {
        let heard = rule.heard.trim();
        let write = rule.write.trim();
        if heard.is_empty() || write.is_empty() {
            continue;
        }
        if heard.chars().count() > MAX_CHARS || write.chars().count() > MAX_CHARS {
            continue;
        }
        if out.len() == MAX_RULES {
            break;
        }
        out.push(Rule {
            heard: heard.to_string(),
            write: write.to_string(),
            cases: rule.cases,
        });
    }
    out
}

pub fn apply_dictionary(text: &str, rules: &[Rule]) -> String {
    let prepared = prepare(rules);
    if prepared.is_empty() {
        return text.to_string();
    }
    let mut lines = Vec::new();
    for line in text.split('\n') {
        lines.push(apply_line(line, &prepared));
    }
    lines.join("\n")
}

fn decode(raw: &str) -> Result<Vec<Rule>, ()> {
    serde_json::from_str::<Vec<Rule>>(raw)
        .map(sanitize)
        .map_err(|_| ())
}

fn prepare(rules: &[Rule]) -> Vec<Prepared> {
    let mut prepared: Vec<Prepared> = rules
        .iter()
        .filter_map(|rule| {
            let norm = normalize_heard(&rule.heard);
            let write = rule.write.trim();
            if norm.is_empty() || write.is_empty() {
                return None;
            }
            Some(Prepared {
                words: norm.split(' ').map(|word| word.to_string()).collect(),
                write: write.to_string(),
                cases: rule.cases,
            })
        })
        .collect();
    prepared.sort_by_key(|rule| std::cmp::Reverse(rule.words.join(" ").chars().count()));
    prepared
}

fn apply_line(line: &str, rules: &[Prepared]) -> String {
    let (prefix, body) = split_speaker(line);
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let at_boundary = i == 0 || !is_word_char(chars[i - 1]);
        if at_boundary {
            if let Some((end, write)) = first_match(&chars, i, rules) {
                if end > i {
                    out.push_str(write);
                    i = end;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    format!("{prefix}{out}")
}

/// `Спикер N:` stays intact, including the colon. Same shape as `textfix`.
fn split_speaker(line: &str) -> (&str, &str) {
    let Some(rest) = line.strip_prefix("Спикер ") else {
        return ("", line);
    };
    let Some((number, body)) = rest.split_once(':') else {
        return ("", line);
    };
    if number.is_empty() || !number.chars().all(|ch| ch.is_ascii_digit()) {
        return ("", line);
    }
    let prefix_len = line.len() - body.len();
    (&line[..prefix_len], body)
}

fn first_match<'a>(chars: &[char], i: usize, rules: &'a [Prepared]) -> Option<(usize, &'a str)> {
    for rule in rules {
        if let Some(end) = match_rule(chars, i, rule) {
            return Some((end, rule.write.as_str()));
        }
    }
    None
}

fn match_rule(chars: &[char], i: usize, rule: &Prepared) -> Option<usize> {
    if rule.words.len() == 1 {
        return match_single(chars, i, &rule.words[0], rule.cases);
    }
    let mut pos = i;
    for (n, word) in rule.words.iter().enumerate() {
        if n > 0 {
            pos = skip_separators(chars, pos)?;
        }
        pos = consume_word(chars, pos, word)?;
    }
    if pos < chars.len() && is_word_char(chars[pos]) {
        return None;
    }
    Some(pos)
}

fn match_single(chars: &[char], i: usize, word: &str, cases: bool) -> Option<usize> {
    let stem_end = consume_word(chars, i, word)?;
    if cases {
        if let Some(end) = match_suffix(chars, stem_end) {
            return Some(end);
        }
    }
    if stem_end < chars.len() && is_word_char(chars[stem_end]) {
        return None;
    }
    Some(stem_end)
}

fn match_suffix(chars: &[char], i: usize) -> Option<usize> {
    for suffix in SUFFIXES {
        if let Some(end) = consume_letters(chars, i, suffix) {
            if end == chars.len() || !is_word_char(chars[end]) {
                return Some(end);
            }
        }
    }
    None
}

/// Letters of `word`, skipping hyphens that sit between them.
fn consume_word(chars: &[char], mut i: usize, word: &str) -> Option<usize> {
    let letters: Vec<char> = word.chars().collect();
    if letters.is_empty() {
        return None;
    }
    let mut n = 0;
    while n < letters.len() {
        if i >= chars.len() {
            return None;
        }
        if is_hyphen(chars[i]) {
            if n == 0 {
                return None;
            }
            i += 1;
            continue;
        }
        if fold(chars[i]) != letters[n] {
            return None;
        }
        i += 1;
        n += 1;
    }
    Some(i)
}

fn consume_letters(chars: &[char], mut i: usize, letters: &str) -> Option<usize> {
    for ch in letters.chars() {
        if i >= chars.len() || fold(chars[i]) != fold(ch) {
            return None;
        }
        i += 1;
    }
    Some(i)
}

fn skip_separators(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    while j < chars.len() && is_separator(chars[j]) {
        j += 1;
    }
    if j == i {
        None
    } else {
        Some(j)
    }
}

/// Lower case, `ё` → `е`, hyphens removed, spaces collapsed.
fn normalize_heard(heard: &str) -> String {
    let mut out = String::new();
    let mut spaced = false;
    for ch in heard.trim().chars() {
        if is_hyphen(ch) {
            continue;
        }
        if ch.is_whitespace() {
            spaced = true;
            continue;
        }
        if spaced && !out.is_empty() {
            out.push(' ');
        }
        spaced = false;
        out.push(fold(ch));
    }
    out
}

fn fold(ch: char) -> char {
    match ch.to_lowercase().next() {
        Some('ё') => 'е',
        Some(lower) => lower,
        None => ch,
    }
}

fn is_hyphen(ch: char) -> bool {
    matches!(ch, '-' | '\u{2010}' | '\u{2011}')
}

fn is_separator(ch: char) -> bool {
    ch.is_whitespace() || is_hyphen(ch)
}

/// A hyphen is not a word boundary: «хаб» does not match inside «гит-хаб».
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || is_hyphen(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(heard: &str, write: &str, cases: bool) -> Rule {
        Rule {
            heard: heard.into(),
            write: write.into(),
            cases,
        }
    }

    #[test]
    fn github_phrase_replaces_spaced_and_hyphenated_forms() {
        let rules = [rule("гит хаб", "GitHub", false)];
        assert_eq!(
            apply_dictionary("залей на гит хаб", &rules),
            "залей на GitHub"
        );
        assert_eq!(
            apply_dictionary("залей на гит-хаб", &rules),
            "залей на GitHub"
        );
        assert_eq!(
            apply_dictionary("залей на Гит Хаб", &rules),
            "залей на GitHub"
        );
        assert_eq!(
            apply_dictionary("залей на гитхаб", &rules),
            "залей на гитхаб"
        );
    }

    #[test]
    fn glued_rule_does_not_match_a_spaced_phrase() {
        let rules = [rule("гитхаб", "GitHub", false)];
        assert_eq!(apply_dictionary("гитхаб", &rules), "GitHub");
        assert_eq!(apply_dictionary("гит-хаб", &rules), "GitHub");
        assert_eq!(apply_dictionary("гит хаб", &rules), "гит хаб");
    }

    #[test]
    fn case_suffix_replaces_the_whole_word_with_write() {
        let rules = [rule("гит", "GitHub", true)];
        assert_eq!(apply_dictionary("гита", &rules), "GitHub");
        assert_eq!(apply_dictionary("гиту", &rules), "GitHub");
        assert_eq!(apply_dictionary("гитом", &rules), "GitHub");
        assert_eq!(apply_dictionary("гит", &rules), "GitHub");
        assert_eq!(apply_dictionary("гитара", &rules), "гитара");
    }

    #[test]
    fn cases_do_nothing_for_a_phrase() {
        let rules = [rule("гит хаб", "GitHub", true)];
        assert_eq!(apply_dictionary("гита хаба", &rules), "гита хаба");
        assert_eq!(apply_dictionary("гит хаб", &rules), "GitHub");
    }

    #[test]
    fn longer_heard_wins_and_a_replaced_span_is_not_touched_again() {
        let rules = [rule("гит", "GitHub", true), rule("гит хаб", "гит", false)];
        assert_eq!(apply_dictionary("залей на гит хаб", &rules), "залей на гит");
    }

    #[test]
    fn speaker_prefix_is_kept() {
        let rules = [rule("гит хаб", "GitHub", false), rule("спикер", "X", false)];
        assert_eq!(
            apply_dictionary("Спикер 1: гит хаб", &rules),
            "Спикер 1: GitHub"
        );
        assert_eq!(
            apply_dictionary("Спикер 1: гит хаб\n\nСпикер 2: да", &rules),
            "Спикер 1: GitHub\n\nСпикер 2: да"
        );
        assert_eq!(apply_dictionary("Спикер 1: да", &rules), "Спикер 1: да");
    }

    #[test]
    fn yo_and_ye_match() {
        let rules = [rule("ёжик", "Ёж", false)];
        assert_eq!(apply_dictionary("ежик пришёл", &rules), "Ёж пришёл");
        assert_eq!(apply_dictionary("Ёжик", &rules), "Ёж");
    }

    #[test]
    fn rule_longer_than_80_characters_is_not_saved() {
        let long: String = std::iter::repeat('а').take(81).collect();
        let eighty: String = std::iter::repeat('я').take(80).collect();
        let rules = sanitize(vec![
            rule(&long, "X", false),
            rule("гит", &long, false),
            rule(&eighty, "ок", false),
            rule("  ", "GitHub", false),
            rule("гит", "   ", false),
            rule("  гит хаб  ", " GitHub ", true),
        ]);
        assert_eq!(
            rules,
            vec![rule(&eighty, "ок", false), rule("гит хаб", "GitHub", true),]
        );
    }

    #[test]
    fn at_most_200_rules_are_saved() {
        let rules = (0..201)
            .map(|i| rule(&format!("слово{i}"), "X", false))
            .collect();
        assert_eq!(sanitize(rules).len(), 200);
    }

    #[test]
    fn missing_cases_field_stays_off_and_broken_json_is_rejected() {
        let rules = decode(r#"[{"heard":"гит","write":"GitHub"}]"#).expect("rules");
        assert_eq!(rules, vec![rule("гит", "GitHub", false)]);
        assert!(decode("{").is_err());
        assert!(decode("[]").unwrap().is_empty());
    }
}
