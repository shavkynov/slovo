use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::OnomasticonError;

/// Broad phonetic class of an individual Unicode character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PhonemeClass {
    Vowel,
    Consonant,
    Modifier,
}

/// Markov chain order used for word generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MarkovOrder {
    Order2,
    Order3,
    #[default]
    Auto,
}

/// Character classification configuration supporting Cyrillic, Latin, and custom scripts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AlphabetConfig {
    pub vowels: String,
    pub consonants: String,
    pub sonorants: String,
    pub voiced: String,
    pub voiceless: String,
    pub modifiers: String,
}

impl Default for AlphabetConfig {
    fn default() -> Self {
        Self {
            vowels: "аеёиоуыэюяіїєaeiouyáéíóúýäëïöüâêîôûæøåěůőűāēīōū".to_string(),
            consonants: "бвгджзйклмнпрстфхцчшщґbcdfghjklmnpqrstvwxzčšžþðłńřňďť".to_string(),
            sonorants: "йлмнрjlmnrwłńřň".to_string(),
            voiced: "бвгджзbdgvzžð".to_string(),
            voiceless: "пфктшсхцчщptkfsxhcqčšþ".to_string(),
            modifiers: "ьъ'ʼ".to_string(),
        }
    }
}

impl AlphabetConfig {
    /// Normalizes a character to its primary lowercase Unicode form.
    #[inline]
    pub fn normalize_char(c: char) -> char {
        c.to_lowercase().next().unwrap_or(c)
    }

    /// Normalizes a word to lowercase character-by-character.
    pub fn normalize_word(word: &str) -> String {
        word.chars().map(Self::normalize_char).collect()
    }

    /// Capitalizes the first character of a word while preserving the rest.
    pub fn capitalize_word(word: &str) -> String {
        let mut chars = word.chars();
        match chars.next() {
            Some(first) => {
                let upper: String = first.to_uppercase().collect();
                let rest: String = chars.collect();
                format!("{upper}{rest}")
            }
            None => String::new(),
        }
    }

    /// Classifies a character into Vowel, Consonant, or Modifier.
    pub fn classify_char(&self, c: char) -> PhonemeClass {
        let lc = Self::normalize_char(c);
        if self.vowels.chars().any(|v| v == lc) {
            PhonemeClass::Vowel
        } else if self.modifiers.chars().any(|m| m == lc) {
            PhonemeClass::Modifier
        } else if self.consonants.chars().any(|k| k == lc) {
            PhonemeClass::Consonant
        } else {
            PhonemeClass::Consonant
        }
    }

    pub fn is_vowel(&self, c: char) -> bool {
        self.classify_char(c) == PhonemeClass::Vowel
    }

    pub fn is_consonant(&self, c: char) -> bool {
        self.classify_char(c) == PhonemeClass::Consonant
    }

    pub fn is_modifier(&self, c: char) -> bool {
        self.classify_char(c) == PhonemeClass::Modifier
    }

    pub fn is_sonorant(&self, c: char) -> bool {
        let lc = Self::normalize_char(c);
        self.sonorants.chars().any(|s| s == lc)
    }

    pub fn is_voiced(&self, c: char) -> bool {
        let lc = Self::normalize_char(c);
        self.voiced.chars().any(|s| s == lc)
    }

    pub fn is_voiceless(&self, c: char) -> bool {
        let lc = Self::normalize_char(c);
        self.voiceless.chars().any(|s| s == lc)
    }

    /// Maps a voiced obstruent to its devoiced counterpart (Cyrillic + Latin).
    pub fn to_devoiced(&self, c: char) -> Option<char> {
        let lc = Self::normalize_char(c);
        const PAIRS: &[(char, char)] = &[
            ('б', 'п'),
            ('в', 'ф'),
            ('г', 'к'),
            ('д', 'т'),
            ('ж', 'ш'),
            ('з', 'с'),
            ('b', 'p'),
            ('v', 'f'),
            ('g', 'k'),
            ('d', 't'),
            ('z', 's'),
            ('ž', 'š'),
            ('ð', 'þ'),
        ];
        PAIRS
            .iter()
            .find(|(v, _)| *v == lc)
            .map(|(_, vl)| *vl)
    }

    /// Maps a voiceless obstruent to its voiced counterpart (Cyrillic + Latin).
    pub fn to_voiced(&self, c: char) -> Option<char> {
        let lc = Self::normalize_char(c);
        const PAIRS: &[(char, char)] = &[
            ('п', 'б'),
            ('ф', 'в'),
            ('к', 'г'),
            ('т', 'д'),
            ('ш', 'ж'),
            ('с', 'з'),
            ('p', 'b'),
            ('f', 'v'),
            ('k', 'g'),
            ('t', 'd'),
            ('s', 'z'),
            ('š', 'ž'),
            ('þ', 'ð'),
        ];
        PAIRS
            .iter()
            .find(|(vl, _)| *vl == lc)
            .map(|(_, v)| *v)
    }
}

/// Descriptive statistics of corpus word lengths in characters and syllables.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LengthStats {
    pub min_chars: usize,
    pub max_chars: usize,
    pub median_chars: f64,
    pub mean_chars: f64,
    pub min_syllables: usize,
    pub max_syllables: usize,
    pub median_syllables: f64,
}

/// Position-dependent transition table for a fixed n-gram order.
#[derive(Debug, Clone, Default)]
pub struct PositionalTable {
    pub order: usize,
    pub starters: BTreeMap<String, f64>,
    pub start_transitions: BTreeMap<String, BTreeMap<char, f64>>,
    pub middle_transitions: BTreeMap<String, BTreeMap<char, f64>>,
    pub end_transitions: BTreeMap<String, BTreeMap<char, f64>>,
    pub terminal_contexts: BTreeMap<String, f64>,
}

impl PositionalTable {
    pub fn new(order: usize) -> Self {
        Self {
            order,
            ..Default::default()
        }
    }
}

/// Complete phonetic and statistical profile extracted from a user's reference corpus.
#[derive(Debug, Clone)]
pub struct LanguageProfile {
    pub corpus_set: BTreeSet<String>,
    pub length_stats: LengthStats,
    pub cv_frequencies: BTreeMap<String, usize>,
    pub attested_consonant_clusters: BTreeSet<String>,
    pub attested_vowel_clusters: BTreeSet<String>,
    pub chain_order1: PositionalTable,
    pub chain_order2: PositionalTable,
    pub chain_order3: PositionalTable,
}

/// Splits raw user input (newline, comma, or semicolon separated) into clean lowercase words.
pub fn parse_corpus_input(raw: &str) -> Vec<String> {
    raw.split(['\n', '\r', ',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.chars()
                .filter(|c| c.is_alphabetic() || *c == '\'' || *c == 'ʼ' || *c == '-')
                .map(AlphabetConfig::normalize_char)
                .collect::<String>()
        })
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .collect()
}

/// Converts a word into its skeletal CV pattern (e.g. "эльдар" -> "VCCVC").
pub fn word_to_cv_pattern(word: &str, alphabet: &AlphabetConfig) -> String {
    let mut pattern = String::new();
    for ch in word.chars() {
        if !ch.is_alphabetic() && !alphabet.is_modifier(ch) {
            continue;
        }
        match alphabet.classify_char(ch) {
            PhonemeClass::Vowel => pattern.push('V'),
            PhonemeClass::Consonant => pattern.push('C'),
            PhonemeClass::Modifier => {}
        }
    }
    pattern
}

/// Counts syllables in a word by counting vowel graphemes (minimum 1 for non-empty words).
pub fn count_syllables(word: &str, alphabet: &AlphabetConfig) -> usize {
    let vowels = word
        .chars()
        .filter(|c| c.is_alphabetic() && alphabet.is_vowel(*c))
        .count();
    if word.is_empty() {
        0
    } else {
        vowels.max(1)
    }
}

/// Extracts contiguous consonant and vowel clusters from a word.
pub fn extract_clusters(word: &str, alphabet: &AlphabetConfig) -> (Vec<String>, Vec<String>) {
    let mut consonant_clusters = Vec::new();
    let mut vowel_clusters = Vec::new();

    let mut cur_cons = String::new();
    let mut cur_vow = String::new();

    for ch in word.chars().map(AlphabetConfig::normalize_char) {
        if !ch.is_alphabetic() && !alphabet.is_modifier(ch) {
            if !cur_cons.is_empty() {
                consonant_clusters.push(std::mem::take(&mut cur_cons));
            }
            if !cur_vow.is_empty() {
                vowel_clusters.push(std::mem::take(&mut cur_vow));
            }
            continue;
        }

        match alphabet.classify_char(ch) {
            PhonemeClass::Vowel => {
                if !cur_cons.is_empty() {
                    consonant_clusters.push(std::mem::take(&mut cur_cons));
                }
                cur_vow.push(ch);
            }
            PhonemeClass::Consonant => {
                if !cur_vow.is_empty() {
                    vowel_clusters.push(std::mem::take(&mut cur_vow));
                }
                cur_cons.push(ch);
            }
            PhonemeClass::Modifier => {
                // Modifiers like 'ь' or 'ъ' stay transparent inside consonant runs
                // and terminate vowel runs.
                if !cur_vow.is_empty() {
                    vowel_clusters.push(std::mem::take(&mut cur_vow));
                }
            }
        }
    }

    if !cur_cons.is_empty() {
        consonant_clusters.push(cur_cons);
    }
    if !cur_vow.is_empty() {
        vowel_clusters.push(cur_vow);
    }

    (consonant_clusters, vowel_clusters)
}

fn median_usize(values: &mut [usize]) -> f64 {
    values.sort_unstable();
    let len = values.len();
    if len == 0 {
        return 0.0;
    }
    if len % 2 == 1 {
        values[len / 2] as f64
    } else {
        (values[len / 2 - 1] + values[len / 2]) as f64 / 2.0
    }
}

fn build_positional_table(words: &[Vec<char>], order: usize) -> PositionalTable {
    let mut table = PositionalTable::new(order);

    for chars in words {
        let len = chars.len();
        if len < 2 {
            continue;
        }

        let starter_len = order.min(len);
        let starter: String = chars[..starter_len].iter().collect();
        *table.starters.entry(starter).or_insert(0.0) += 1.0;

        for pos in 1..len {
            let ctx_start = pos.saturating_sub(order);
            let ctx: String = chars[ctx_start..pos].iter().collect();
            let next_ch = chars[pos];

            let zone = if pos <= order {
                &mut table.start_transitions
            } else if pos + 2 >= len {
                &mut table.end_transitions
            } else {
                &mut table.middle_transitions
            };

            *zone
                .entry(ctx)
                .or_default()
                .entry(next_ch)
                .or_insert(0.0) += 1.0;
        }

        let term_start = len.saturating_sub(order);
        let term_ctx: String = chars[term_start..].iter().collect();
        *table.terminal_contexts.entry(term_ctx).or_insert(0.0) += 1.0;
    }

    table
}

/// Analyzes a word corpus into a phonetic and Markov statistical profile.
pub struct Analyzer;

impl Analyzer {
    pub fn analyze(
        corpus: &[String],
        alphabet: &AlphabetConfig,
    ) -> Result<LanguageProfile, OnomasticonError> {
        let cleaned: Vec<String> = corpus
            .iter()
            .flat_map(|entry| parse_corpus_input(entry))
            .collect();

        if cleaned.is_empty() {
            return Err(OnomasticonError::EmptyCorpus);
        }

        let mut corpus_set = BTreeSet::new();
        let mut char_lengths = Vec::with_capacity(cleaned.len());
        let mut syllable_counts = Vec::with_capacity(cleaned.len());
        let mut cv_frequencies: BTreeMap<String, usize> = BTreeMap::new();
        let mut attested_consonant_clusters = BTreeSet::new();
        let mut attested_vowel_clusters = BTreeSet::new();
        let mut word_chars = Vec::with_capacity(cleaned.len());

        for word in &cleaned {
            corpus_set.insert(word.clone());
            let chars: Vec<char> = word.chars().filter(|c| *c != '-').collect();
            if chars.len() < 2 {
                continue;
            }
            char_lengths.push(chars.len());
            syllable_counts.push(count_syllables(word, alphabet));

            let cv = word_to_cv_pattern(word, alphabet);
            if !cv.is_empty() {
                *cv_frequencies.entry(cv).or_insert(0) += 1;
            }

            let (c_clusters, v_clusters) = extract_clusters(word, alphabet);
            for cc in c_clusters {
                attested_consonant_clusters.insert(cc);
            }
            for vc in v_clusters {
                attested_vowel_clusters.insert(vc);
            }

            word_chars.push(chars);
        }

        if word_chars.is_empty() {
            return Err(OnomasticonError::EmptyCorpus);
        }

        let min_chars = *char_lengths.iter().min().unwrap_or(&0);
        let max_chars = *char_lengths.iter().max().unwrap_or(&0);
        let mean_chars = char_lengths.iter().sum::<usize>() as f64 / char_lengths.len() as f64;
        let median_chars = median_usize(&mut char_lengths);

        let min_syllables = *syllable_counts.iter().min().unwrap_or(&0);
        let max_syllables = *syllable_counts.iter().max().unwrap_or(&0);
        let median_syllables = median_usize(&mut syllable_counts);

        let length_stats = LengthStats {
            min_chars,
            max_chars,
            median_chars,
            mean_chars,
            min_syllables,
            max_syllables,
            median_syllables,
        };

        let chain_order1 = build_positional_table(&word_chars, 1);
        let chain_order2 = build_positional_table(&word_chars, 2);
        let chain_order3 = build_positional_table(&word_chars, 3);

        Ok(LanguageProfile {
            corpus_set,
            length_stats,
            cv_frequencies,
            attested_consonant_clusters,
            attested_vowel_clusters,
            chain_order1,
            chain_order2,
            chain_order3,
        })
    }
}
