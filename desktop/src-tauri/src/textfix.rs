//! Standalone hesitation sounds («э-э», «мм») cut by a rule, before paste.
//! A filler is a whole token. Letters inside a normal word stay.

/// Drop fillers when `enabled` is set. Otherwise return the text unchanged.
pub fn apply_strip_fillers(text: &str, enabled: bool) -> String {
    if enabled {
        strip_fillers(text)
    } else {
        text.to_string()
    }
}

pub fn strip_fillers(text: &str) -> String {
    let mut changed = false;
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let next = strip_line(line);
        if next != line {
            changed = true;
        }
        lines.push(next);
    }
    if changed {
        lines.join("\n")
    } else {
        text.to_string()
    }
}

fn strip_line(line: &str) -> String {
    if let Some((prefix, body)) = speaker_parts(line) {
        let pass = strip_body(body);
        if !pass.removed {
            return line.to_string();
        }
        return join_speaker(prefix, &pass.text);
    }
    let pass = strip_body(line);
    if pass.removed {
        pass.text
    } else {
        line.to_string()
    }
}

/// `Спикер N:` stays intact. Only the text after the colon is cleaned.
fn speaker_parts(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("Спикер ")?;
    let (number, body) = rest.split_once(':')?;
    if number.is_empty() || !number.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let prefix_len = line.len() - body.len();
    Some((&line[..prefix_len], body))
}

fn join_speaker(prefix: &str, body: &str) -> String {
    let prefix = prefix.trim_end();
    if body.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix} {body}")
    }
}

struct Pass {
    text: String,
    removed: bool,
}

fn strip_body(text: &str) -> Pass {
    let mut removed = false;
    let mut parts = Vec::new();
    for token in text.split_whitespace() {
        let kept = retain_token(token);
        if kept != token {
            removed = true;
        }
        if !kept.is_empty() {
            parts.push(kept);
        }
    }
    if !removed {
        return Pass {
            text: text.to_string(),
            removed: false,
        };
    }
    Pass {
        text: tidy(&parts.join(" ")),
        removed: true,
    }
}

/// Keep the token. A filler leaves only the punctuation that was glued to it,
/// so «мм, да» can drop the comma instead of leaving it at the start.
fn retain_token(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    let mut start = 0;
    let mut end = chars.len();
    while start < end && is_closer(chars[start]) {
        start += 1;
    }
    while end > start && is_closer(chars[end - 1]) {
        end -= 1;
    }
    if start == end {
        return token.to_string();
    }
    let core: String = chars[start..end].iter().collect();
    if !is_filler(&core) {
        return token.to_string();
    }
    let mut kept = String::new();
    kept.extend(&chars[..start]);
    kept.extend(&chars[end..]);
    kept
}

fn is_filler(core: &str) -> bool {
    let Some(letters) = filler_letters(core) else {
        return false;
    };
    let chars: Vec<char> = letters.chars().collect();
    if chars.is_empty() {
        return false;
    }
    if chars.iter().all(|ch| *ch == 'э' || *ch == 'е') {
        return true;
    }
    if chars.len() >= 2 && chars.iter().all(|ch| *ch == 'а') {
        return true;
    }
    if chars.len() >= 2 && chars.iter().all(|ch| *ch == 'м') {
        return true;
    }
    chars.len() >= 2 && matches!(chars[0], 'э' | 'е') && chars[1..].iter().all(|ch| *ch == 'м')
}

/// Hyphens may sit between letters. Anything else (a real word, a digit) is not a filler.
fn filler_letters(core: &str) -> Option<String> {
    let chars: Vec<char> = core.chars().collect();
    let mut letters = String::new();
    for (index, ch) in chars.iter().enumerate() {
        if *ch == '-' {
            let between = index > 0
                && index + 1 < chars.len()
                && chars[index - 1].is_alphabetic()
                && chars[index + 1].is_alphabetic();
            if !between {
                return None;
            }
            continue;
        }
        if !ch.is_alphabetic() {
            return None;
        }
        for lower in ch.to_lowercase() {
            letters.push(lower);
        }
    }
    if letters.is_empty() {
        None
    } else {
        Some(letters)
    }
}

fn is_closer(ch: char) -> bool {
    matches!(ch, ',' | '.' | '?' | '!' | ':' | ';')
}

fn tidy(text: &str) -> String {
    let mut collapsed = String::new();
    let mut prev_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_space && !collapsed.is_empty() {
                collapsed.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        collapsed.push(ch);
    }
    let chars: Vec<char> = collapsed.chars().collect();
    let mut glued = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ' ' && index + 1 < chars.len() && is_closer(chars[index + 1]) {
            index += 1;
            continue;
        }
        glued.push(chars[index]);
        index += 1;
    }
    let mut deduped = String::new();
    let mut prev: Option<char> = None;
    for ch in glued.chars() {
        if is_closer(ch) && prev == Some(ch) {
            continue;
        }
        deduped.push(ch);
        prev = Some(ch);
    }
    strip_leading_hanging(deduped.trim())
}

fn strip_leading_hanging(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() && is_closer(chars[index]) {
        index += 1;
    }
    if index == 0 {
        return text.to_string();
    }
    if index < chars.len() && chars[index] != ' ' {
        return text.to_string();
    }
    while index < chars.len() && chars[index] == ' ' {
        index += 1;
    }
    chars[index..].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_filler_between_words() {
        assert_eq!(strip_fillers("привет э-э мир"), "привет мир");
        assert_eq!(strip_fillers("по э-э воду"), "по воду");
    }

    #[test]
    fn drops_leading_filler_without_a_hanging_comma() {
        assert_eq!(strip_fillers("мм, да"), "да");
    }

    #[test]
    fn keeps_the_comma_that_belongs_to_the_phrase() {
        assert_eq!(strip_fillers("привет мм, мир"), "привет, мир");
        assert_eq!(strip_fillers("ну, э-э, погоди"), "ну, погоди");
    }

    #[test]
    fn keeps_real_words() {
        assert_eq!(strip_fillers("ну погоди"), "ну погоди");
        assert_eq!(strip_fillers("а вот как бы"), "а вот как бы");
        assert_eq!(strip_fillers("раз а два"), "раз а два");
        assert_eq!(strip_fillers("раз м два"), "раз м два");
        assert_eq!(strip_fillers("координата"), "координата");
        assert_eq!(strip_fillers("это эмоция эмма"), "это эмоция эмма");
    }

    #[test]
    fn keeps_speaker_prefix() {
        assert_eq!(strip_fillers("Спикер 1: э-э да"), "Спикер 1: да");
        assert_eq!(strip_fillers("Спикер 1: э-э"), "Спикер 1:");
        assert_eq!(strip_fillers("э-э"), "");
        assert_eq!(
            strip_fillers("Спикер 1: э-э да\n\nСпикер 2: мм, хорошо"),
            "Спикер 1: да\n\nСпикер 2: хорошо"
        );
    }

    #[test]
    fn listed_tokens_and_ye_variants() {
        for token in [
            "э", "э-э", "ээ", "э-ээ", "эээ", "е", "е-е", "ее", "м-м", "мм", "ммм", "эм", "эм-м",
            "эмм", "а-а", "аа", "ааа", "Э-Э", "ММ",
        ] {
            let input = format!("раз {token} два");
            assert_eq!(strip_fillers(&input), "раз два", "{token}");
        }
    }

    #[test]
    fn turned_off_leaves_text() {
        let raw = "привет э-э мир";
        assert_eq!(apply_strip_fillers(raw, false), raw);
        assert_eq!(apply_strip_fillers(raw, true), "привет мир");
    }
}
