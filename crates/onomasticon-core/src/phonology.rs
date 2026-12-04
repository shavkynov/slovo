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

/// Sound classes referenced explicitly with `{...}` in rules and contexts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoundClass {
    Vowel,
    Consonant,
    Sonorant,
    Voiced,
    Voiceless,
}

impl SoundClass {
    fn parse_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "V" | "vowel" => Some(Self::Vowel),
            "C" | "consonant" => Some(Self::Consonant),
            "S" | "R" | "sonorant" => Some(Self::Sonorant),
            "Z" | "voiced" => Some(Self::Voiced),
            "P" | "voiceless" => Some(Self::Voiceless),
            _ => None,
        }
    }

    fn canonical_token(self) -> &'static str {
        match self {
            Self::Vowel => "{V}",
            Self::Consonant => "{C}",
            Self::Sonorant => "{S}",
            Self::Voiced => "{voiced}",
            Self::Voiceless => "{voiceless}",
        }
    }

    fn matches(self, ch: char, alphabet: &AlphabetConfig) -> bool {
        match self {
            Self::Vowel => alphabet.is_vowel(ch),
            Self::Consonant => alphabet.is_consonant(ch),
            Self::Sonorant => alphabet.is_sonorant(ch),
            Self::Voiced => alphabet.is_voiced(ch),
            Self::Voiceless => alphabet.is_voiceless(ch),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RuleSide {
    Class(SoundClass),
    Literal(Vec<char>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ContextToken {
    WordBoundary,
    Class(SoundClass),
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

    /// Validates rule sides and context syntax without mutating the rule.
    pub fn validate(&self) -> Result<(), OnomasticonError> {
        let _ = parse_rule_sides(&self.from, &self.to)?;
        let _ = parse_and_validate_contexts(
            self.left_context.as_deref(),
            self.right_context.as_deref(),
        )?;
        Ok(())
    }

    /// Parses standard linguistic sound-change notation:
    /// Examples:
    /// - `"т -> д / {V}_{V}"`
    /// - `"к -> г / #_"`
    /// - `"он -> ун / _#"`
    /// - `"{voiced} -> {voiceless} / _#"`
    /// - `"{voiced} -> х / _#"`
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

        let (from_canon, to_canon) = parse_rule_sides(from_raw, to_raw)?;

        let (left_context, right_context) = if let Some(ctx) = ctx_part {
            let (l, r) = ctx.split_once('_').ok_or_else(|| {
                OnomasticonError::InvalidSoundRule(format!(
                    "Контекст после '/' должен содержать '_' (например, {{V}}_{{V}} или _#): {trimmed}"
                ))
            })?;
            let l_clean = l.trim().to_string();
            let r_clean = r.trim().to_string();
            let l_opt = (!l_clean.is_empty()).then_some(l_clean);
            let r_opt = (!r_clean.is_empty()).then_some(r_clean);
            let _ = parse_and_validate_contexts(l_opt.as_deref(), r_opt.as_deref())?;
            (l_opt, r_opt)
        } else {
            (None, None)
        };

        let rule = Self {
            id: Uuid::new_v4().to_string(),
            name: trimmed.to_string(),
            enabled: true,
            from: from_canon,
            to: to_canon,
            left_context,
            right_context,
        };
        rule.validate()?;
        Ok(rule)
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

        let Ok((from_side, to_side)) = parse_sides_ast(&self.from, &self.to) else {
            return input.to_vec();
        };
        let Ok((left_tokens, right_tokens)) = parse_and_validate_contexts(
            self.left_context.as_deref(),
            self.right_context.as_deref(),
        ) else {
            return input.to_vec();
        };

        match (from_side, to_side) {
            (RuleSide::Class(SoundClass::Voiced), RuleSide::Class(SoundClass::Voiceless)) => {
                self.apply_paired_class(input, alphabet, &left_tokens, &right_tokens, true)
            }
            (RuleSide::Class(SoundClass::Voiceless), RuleSide::Class(SoundClass::Voiced)) => {
                self.apply_paired_class(input, alphabet, &left_tokens, &right_tokens, false)
            }
            (RuleSide::Class(cls), RuleSide::Literal(to_chars)) => self.apply_class_to_literal(
                input,
                alphabet,
                cls,
                &to_chars,
                &left_tokens,
                &right_tokens,
            ),
            (RuleSide::Literal(from_chars), RuleSide::Literal(to_chars)) => {
                if from_chars.is_empty() {
                    return input.to_vec();
                }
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
            _ => input.to_vec(),
        }
    }

    fn apply_class_to_literal(
        &self,
        input: &[char],
        alphabet: &AlphabetConfig,
        cls: SoundClass,
        to_chars: &[char],
        left_tokens: &[ContextToken],
        right_tokens: &[ContextToken],
    ) -> Vec<char> {
        let mut output = Vec::with_capacity(input.len());
        for (idx, &ch) in input.iter().enumerate() {
            if cls.matches(ch, alphabet)
                && matches_left_context(input, idx, left_tokens, alphabet)
                && matches_right_context(input, idx + 1, right_tokens, alphabet)
            {
                output.extend_from_slice(to_chars);
            } else {
                output.push(ch);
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
        for (idx, &ch) in input.iter().enumerate() {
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

fn parse_single_side(raw: &str, is_from: bool) -> Result<(RuleSide, String), OnomasticonError> {
    let t = raw.trim();
    if t.is_empty() || t == "0" || t == "∅" {
        if is_from {
            return Err(OnomasticonError::InvalidSoundRule(
                "Исходный звук (левая часть) не может быть пустым".to_string(),
            ));
        }
        return Ok((RuleSide::Literal(Vec::new()), String::new()));
    }

    if let Some(inner) = t.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        if !inner.contains('{') && !inner.contains('}') {
            let cls = SoundClass::parse_tag(inner).ok_or_else(|| {
                OnomasticonError::InvalidSoundRule(format!(
                    "Неизвестный класс звуков '{{{inner}}}' (ожидались {{V}}, {{C}}, {{S}}, {{Z}}/{{voiced}}, {{P}}/{{voiceless}})"
                ))
            })?;
            return Ok((RuleSide::Class(cls), cls.canonical_token().to_string()));
        }
    }

    if t.contains(['{', '}', '[', ']', '#']) {
        return Err(OnomasticonError::InvalidSoundRule(format!(
            "Некорректный спецсимвол в части правила '{t}'; классы пишутся целиком как {{V}}, {{C}}, {{S}}, {{voiced}}, {{voiceless}}"
        )));
    }

    let normalized = AlphabetConfig::normalize_word(t);
    let chars: Vec<char> = normalized.chars().collect();
    if is_from && chars.is_empty() {
        return Err(OnomasticonError::InvalidSoundRule(
            "Исходный звук (левая часть) не может быть пустым".to_string(),
        ));
    }
    Ok((RuleSide::Literal(chars), normalized))
}

fn parse_sides_ast(from_raw: &str, to_raw: &str) -> Result<(RuleSide, RuleSide), OnomasticonError> {
    let (from_side, _) = parse_single_side(from_raw, true)?;
    let (to_side, _) = parse_single_side(to_raw, false)?;
    match (&from_side, &to_side) {
        (RuleSide::Literal(_), RuleSide::Literal(_))
        | (RuleSide::Class(_), RuleSide::Literal(_))
        | (RuleSide::Class(SoundClass::Voiced), RuleSide::Class(SoundClass::Voiceless))
        | (RuleSide::Class(SoundClass::Voiceless), RuleSide::Class(SoundClass::Voiced)) => {
            Ok((from_side, to_side))
        }
        _ => Err(OnomasticonError::InvalidSoundRule(format!(
            "Недопустимое сочетание классов '{from_raw} -> {to_raw}': правый класс допустим только в парах {{voiced}} -> {{voiceless}} и {{voiceless}} -> {{voiced}}"
        ))),
    }
}

fn parse_rule_sides(from_raw: &str, to_raw: &str) -> Result<(String, String), OnomasticonError> {
    let (from_side, from_canon) = parse_single_side(from_raw, true)?;
    let (to_side, to_canon) = parse_single_side(to_raw, false)?;
    match (&from_side, &to_side) {
        (RuleSide::Literal(_), RuleSide::Literal(_))
        | (RuleSide::Class(_), RuleSide::Literal(_))
        | (RuleSide::Class(SoundClass::Voiced), RuleSide::Class(SoundClass::Voiceless))
        | (RuleSide::Class(SoundClass::Voiceless), RuleSide::Class(SoundClass::Voiced)) => {
            Ok((from_canon, to_canon))
        }
        _ => Err(OnomasticonError::InvalidSoundRule(format!(
            "Недопустимое сочетание классов '{} -> {}': правый класс допустим только в парах {{voiced}} -> {{voiceless}} и {{voiceless}} -> {{voiced}}",
            from_raw.trim(),
            to_raw.trim()
        ))),
    }
}

fn parse_and_validate_contexts(
    left: Option<&str>,
    right: Option<&str>,
) -> Result<(Vec<ContextToken>, Vec<ContextToken>), OnomasticonError> {
    let left_tokens = match left {
        Some(s) if !s.trim().is_empty() => tokenize_context(s.trim())?,
        _ => Vec::new(),
    };
    let right_tokens = match right {
        Some(s) if !s.trim().is_empty() => tokenize_context(s.trim())?,
        _ => Vec::new(),
    };

    if left_tokens
        .iter()
        .skip(1)
        .any(|t| *t == ContextToken::WordBoundary)
    {
        return Err(OnomasticonError::InvalidSoundRule(
            "Граница слова '#' в левом контексте допустима только в самом начале".to_string(),
        ));
    }

    if !right_tokens.is_empty()
        && right_tokens[..right_tokens.len() - 1].contains(&ContextToken::WordBoundary)
    {
        return Err(OnomasticonError::InvalidSoundRule(
            "Граница слова '#' в правом контексте допустима только в самом конце".to_string(),
        ));
    }

    Ok((left_tokens, right_tokens))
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
            '{' => {
                i += 1;
                let mut tag = String::new();
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == '}' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if chars[i] == '{' {
                        return Err(OnomasticonError::InvalidSoundRule(format!(
                            "Вложенная '{{' в контексте: {ctx}"
                        )));
                    }
                    tag.push(chars[i]);
                    i += 1;
                }
                if !closed || tag.trim().is_empty() {
                    return Err(OnomasticonError::InvalidSoundRule(format!(
                        "Некорректный или незакрытый класс звуков {{...}} в контексте: {ctx}"
                    )));
                }
                let cls = SoundClass::parse_tag(&tag).ok_or_else(|| {
                    OnomasticonError::InvalidSoundRule(format!(
                        "Неизвестный класс звуков '{{{}}}' в контексте: {ctx}",
                        tag.trim()
                    ))
                })?;
                tokens.push(ContextToken::Class(cls));
            }
            '}' | ']' => {
                return Err(OnomasticonError::InvalidSoundRule(format!(
                    "Лишняя закрывающая скобка '{ch}' в контексте: {ctx}"
                )));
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
                    if matches!(chars[i], '[' | '{' | '}') {
                        return Err(OnomasticonError::InvalidSoundRule(format!(
                            "Вложенная скобка '{}' внутри [...] в контексте: {ctx}",
                            chars[i]
                        )));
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
        ContextToken::Class(cls) => cls.matches(ch, alphabet),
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
        words.iter().map(|w| self.apply_word(w, alphabet)).collect()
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

/// Returns true for compound name/toponym segment separators (spaces, hyphens, apostrophes).
pub fn is_word_separator(ch: char) -> bool {
    matches!(ch, ' ' | '-' | '\'' | '’' | 'ʼ')
}

fn transform_preserving_separators<F>(word: &str, mut transform_seg: F) -> String
where
    F: FnMut(&str) -> String,
{
    let mut out = String::new();
    let mut seg = String::new();

    for ch in word.chars() {
        if is_word_separator(ch) {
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
