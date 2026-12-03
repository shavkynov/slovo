use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::analyzer::AlphabetConfig;
use crate::OnomasticonError;

/// Single context-sensitive phonological sound change rule.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SoundChangeRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ContextToken {
    WordBoundary,
    Vowel,
    Consonant,
    Sonorant,
    Voiced,
    Voiceless,
    CharClass(Vec<char>),
    Literal(char),
}

impl SoundChangeRule {
    /// Creates a new enabled sound change rule with an automatic UUID.
    pub fn new(
        name: impl Into<String>,
        from: impl Into<String>,
        to: impl Into<String>,
        left_context: Option<String>,
        right_context: Option<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            enabled: true,
            from: from.into(),
            to: to.into(),
            left_context: left_context.filter(|s| !s.trim().is_empty()),
            right_context: right_context.filter(|s| !s.trim().is_empty()),
        }
    }

    /// Parses standard linguistic sound-change notation:
    /// Examples:
    /// - `"т -> д / V_V"`
    /// - `"к -> г / #_"`
    /// - `"он -> ун / _#"`
    /// - `"{voiced} -> {voiceless} / _#"`
    /// - `"т -> ть / _[еиёя]"`
    /// - `"ф -> п"`
    pub fn parse(notation: &str) -> Result<Self, OnomasticonError> {
        let trimmed = notation.trim();
        if trimmed.is_empty() {
            return Err(OnomasticonError::InvalidSoundRule(
                "Пустое правило звукового сдвига".to_string(),
            ));
        }

        let (rule_part, ctx_part) = match trimmed.split_once('/') {
            Some((left, right)) => (left.trim(), Some(right.trim())),
            None => (trimmed, None),
        };

        let arrow = if rule_part.contains("->") {
            "->"
        } else if rule_part.contains("=>") {
            "=>"
        } else if rule_part.contains('→') {
            "→"
        } else {
            return Err(OnomasticonError::InvalidSoundRule(format!(
                "Ожидался оператор '->', '=>' или '→' в правиле: {trimmed}"
            )));
        };

        let (from_raw, to_raw) = rule_part
            .split_once(arrow)
            .ok_or_else(|| OnomasticonError::InvalidSoundRule(trimmed.to_string()))?;

        let from = normalize_rule_side(from_raw);
        let to = normalize_rule_side(to_raw);

        if from.is_empty() {
            return Err(OnomasticonError::InvalidSoundRule(format!(
                "Исходный звук (левая часть) не может быть пустым: {trimmed}"
            )));
        }

        let (left_context, right_context) = if let Some(ctx) = ctx_part {
            let (l, r) = ctx.split_once('_').ok_or_else(|| {
                OnomasticonError::InvalidSoundRule(format!(
                    "Контекст после '/' должен содержать '_' (например, V_V или _#): {trimmed}"
                ))
            })?;
            let l_clean = l.trim().to_string();
            let r_clean = r.trim().to_string();
            // Validate context tokens eagerly.
            tokenize_context(&l_clean)?;
            tokenize_context(&r_clean)?;
            (
                (!l_clean.is_empty()).then_some(l_clean),
                (!r_clean.is_empty()).then_some(r_clean),
            )
        } else {
            (None, None)
        };

        Ok(Self {
            id: Uuid::new_v4().to_string(),
            name: trimmed.to_string(),
            enabled: true,
            from,
            to,
            left_context,
            right_context,
        })
    }

    /// Formats the rule back to human-readable linguistic notation.
    pub fn to_notation(&self) -> String {
        let to_disp = if self.to.is_empty() { "∅" } else { &self.to };
        match (&self.left_context, &self.right_context) {
            (None, None) => format!("{} -> {}", self.from, to_disp),
            (l, r) => format!(
                "{} -> {} / {}_{}",
                self.from,
                to_disp,
                l.as_deref().unwrap_or(""),
                r.as_deref().unwrap_or("")
            ),
        }
    }

    /// Applies this single rule to a lowercase character slice.
    pub fn apply_chars(&self, input: &[char], alphabet: &AlphabetConfig) -> Vec<char> {
        if !self.enabled || input.is_empty() {
            return input.to_vec();
        }

        let left_tokens = self
            .left_context
            .as_deref()
            .and_then(|s| tokenize_context(s).ok())
            .unwrap_or_default();
        let right_tokens = self
            .right_context
            .as_deref()
            .and_then(|s| tokenize_context(s).ok())
            .unwrap_or_default();

        // Special class-level phonological transformations.
        if self.from == "{voiced}" && self.to == "{voiceless}" {
            return self.apply_paired_class(input, alphabet, &left_tokens, &right_tokens, true);
        }
        if self.from == "{voiceless}" && self.to == "{voiced}" {
            return self.apply_paired_class(input, alphabet, &left_tokens, &right_tokens, false);
        }

        let from_chars: Vec<char> = AlphabetConfig::normalize_word(&self.from).chars().collect();
        if from_chars.is_empty() {
            return input.to_vec();
        }
        let to_chars: Vec<char> = if self.to == "∅" {
            Vec::new()
        } else {
            AlphabetConfig::normalize_word(&self.to).chars().collect()
        };

        let mut output = Vec::with_capacity(input.len());
        let mut idx = 0;

        while idx < input.len() {
            let end = idx + from_chars.len();
            if end <= input.len()
                && input[idx..end] == from_chars[..]
                && matches_left_context(input, idx, &left_tokens, alphabet)
                && matches_right_context(input, end, &right_tokens, alphabet)
            {
                output.extend_from_slice(&to_chars);
                idx = end;
            } else {
                output.push(input[idx]);
                idx += 1;
            }
        }

        output
    }

    fn apply_paired_class(
        &self,
        input: &[char],
        alphabet: &AlphabetConfig,
        left_tokens: &[ContextToken],
        right_tokens: &[ContextToken],
        devoice: bool,
    ) -> Vec<char> {
        let mut output = Vec::with_capacity(input.len());
        for idx in 0..input.len() {
            let ch = input[idx];
            let mapped = if devoice {
                alphabet.to_devoiced(ch)
            } else {
                alphabet.to_voiced(ch)
            };

            if let Some(replacement) = mapped {
                if matches_left_context(input, idx, left_tokens, alphabet)
                    && matches_right_context(input, idx + 1, right_tokens, alphabet)
                {
                    output.push(replacement);
                    continue;
                }
            }
            output.push(ch);
        }
        output
    }
}

fn normalize_rule_side(raw: &str) -> String {
    let t = raw.trim();
    if t == "{voiced}" || t == "{voiceless}" {
        t.to_string()
    } else if t == "0" || t == "∅" {
        String::new()
    } else {
        AlphabetConfig::normalize_word(t)
    }
}

fn tokenize_context(ctx: &str) -> Result<Vec<ContextToken>, OnomasticonError> {
    let chars: Vec<char> = ctx.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '#' => {
                tokens.push(ContextToken::WordBoundary);
                i += 1;
            }
            'V' => {
                tokens.push(ContextToken::Vowel);
                i += 1;
            }
            'C' => {
                tokens.push(ContextToken::Consonant);
                i += 1;
            }
            'S' | 'R' => {
                tokens.push(ContextToken::Sonorant);
                i += 1;
            }
            'Z' => {
                tokens.push(ContextToken::Voiced);
                i += 1;
            }
            'P' => {
                tokens.push(ContextToken::Voiceless);
                i += 1;
            }
            '[' => {
                i += 1;
                let mut group = Vec::new();
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == ']' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    group.push(AlphabetConfig::normalize_char(chars[i]));
                    i += 1;
                }
                if !closed || group.is_empty() {
                    return Err(OnomasticonError::InvalidSoundRule(format!(
                        "Некорректный символьный класс [...] в контексте: {ctx}"
                    )));
                }
                tokens.push(ContextToken::CharClass(group));
            }
            _ if !ch.is_whitespace() => {
                tokens.push(ContextToken::Literal(AlphabetConfig::normalize_char(ch)));
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    Ok(tokens)
}

fn token_matches_char(token: &ContextToken, ch: char, alphabet: &AlphabetConfig) -> bool {
    match token {
        ContextToken::WordBoundary => false,
        ContextToken::Vowel => alphabet.is_vowel(ch),
        ContextToken::Consonant => alphabet.is_consonant(ch),
        ContextToken::Sonorant => alphabet.is_sonorant(ch),
        ContextToken::Voiced => alphabet.is_voiced(ch),
        ContextToken::Voiceless => alphabet.is_voiceless(ch),
        ContextToken::CharClass(group) => group.contains(&AlphabetConfig::normalize_char(ch)),
        ContextToken::Literal(lit) => AlphabetConfig::normalize_char(ch) == *lit,
    }
}

fn matches_left_context(
    word: &[char],
    match_start: usize,
    tokens: &[ContextToken],
    alphabet: &AlphabetConfig,
) -> bool {
    if tokens.is_empty() {
        return true;
    }

    let mut pos = match_start;
    for token in tokens.iter().rev() {
        match token {
            ContextToken::WordBoundary => {
                if pos != 0 {
                    return false;
                }
            }
            other => {
                if pos == 0 {
                    return false;
                }
                pos -= 1;
                if !token_matches_char(other, word[pos], alphabet) {
                    return false;
                }
            }
        }
    }
    true
}

fn matches_right_context(
    word: &[char],
    match_end: usize,
    tokens: &[ContextToken],
    alphabet: &AlphabetConfig,
) -> bool {
    if tokens.is_empty() {
        return true;
    }

    let mut pos = match_end;
    for token in tokens {
        match token {
            ContextToken::WordBoundary => {
                if pos != word.len() {
                    return false;
                }
            }
            other => {
                if pos >= word.len() {
                    return false;
                }
                if !token_matches_char(other, word[pos], alphabet) {
                    return false;
                }
                pos += 1;
            }
        }
    }
    true
}

/// Ordered sequence of sound-change rules transforming a proto-language into a dialect.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SoundChangeChain {
    pub rules: Vec<SoundChangeRule>,
}

impl SoundChangeChain {
    pub fn new(rules: Vec<SoundChangeRule>) -> Self {
        Self { rules }
    }

    /// Applies all enabled rules in sequence to a word, preserving capitalization and separators.
    pub fn apply_word(&self, word: &str, alphabet: &AlphabetConfig) -> String {
        if self.rules.iter().all(|r| !r.enabled) {
            return word.to_string();
        }
        transform_preserving_separators(word, |seg| {
            let mut chars: Vec<char> = AlphabetConfig::normalize_word(seg).chars().collect();
            for rule in &self.rules {
                if rule.enabled {
                    chars = rule.apply_chars(&chars, alphabet);
                }
            }
            chars.into_iter().collect()
        })
    }

    /// Applies the sound-change chain to every word in a corpus.
    pub fn apply_corpus(&self, words: &[String], alphabet: &AlphabetConfig) -> Vec<String> {
        words
            .iter()
            .map(|w| self.apply_word(w, alphabet))
            .collect()
    }

    /// Returns a step-by-step trace `(rule_label, resulting_word)` for rules that changed the word.
    pub fn trace_word(&self, word: &str, alphabet: &AlphabetConfig) -> Vec<(String, String)> {
        let mut steps = Vec::new();
        let mut current = word.to_string();

        for rule in &self.rules {
            if !rule.enabled {
                continue;
            }
            let single = SoundChangeChain::new(vec![rule.clone()]);
            let next = single.apply_word(&current, alphabet);
            if next != current {
                let label = if rule.name.trim().is_empty() {
                    rule.to_notation()
                } else {
                    rule.name.clone()
                };
                steps.push((label, next.clone()));
                current = next;
            }
        }

        steps
    }
}

fn transform_preserving_separators<F>(word: &str, mut transform_seg: F) -> String
where
    F: FnMut(&str) -> String,
{
    let mut out = String::new();
    let mut seg = String::new();

    for ch in word.chars() {
        if ch == ' ' || ch == '-' {
            if !seg.is_empty() {
                out.push_str(&apply_segment(&seg, &mut transform_seg));
                seg.clear();
            }
            out.push(ch);
        } else {
            seg.push(ch);
        }
    }

    if !seg.is_empty() {
        out.push_str(&apply_segment(&seg, &mut transform_seg));
    }

    out
}

fn apply_segment<F>(seg: &str, transform_seg: &mut F) -> String
where
    F: FnMut(&str) -> String,
{
    let starts_upper = seg
        .chars()
        .next()
        .map(|c| c.is_uppercase())
        .unwrap_or(false);
    let transformed = transform_seg(seg);
    if starts_upper {
        AlphabetConfig::capitalize_word(&transformed)
    } else {
        transformed
    }
}
