use rand::seq::SliceRandom;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::analyzer::AlphabetConfig;

/// Semantic categories for generated names and toponyms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NameCategory {
    MaleName,
    FemaleName,
    Surname,
    Settlement,
    Hydrology,
    Region,
}

impl NameCategory {
    pub fn all() -> &'static [NameCategory] {
        &[
            NameCategory::MaleName,
            NameCategory::FemaleName,
            NameCategory::Surname,
            NameCategory::Settlement,
            NameCategory::Hydrology,
            NameCategory::Region,
        ]
    }

    pub fn label_ru(&self) -> &'static str {
        match self {
            NameCategory::MaleName => "Мужские имена",
            NameCategory::FemaleName => "Женские имена",
            NameCategory::Surname => "Фамилии / Кланы",
            NameCategory::Settlement => "Города / Поселения",
            NameCategory::Hydrology => "Реки / Водоёмы",
            NameCategory::Region => "Горы / Регионы",
        }
    }

    pub fn slug(&self) -> &'static str {
        match self {
            NameCategory::MaleName => "male_name",
            NameCategory::FemaleName => "female_name",
            NameCategory::Surname => "surname",
            NameCategory::Settlement => "settlement",
            NameCategory::Hydrology => "hydrology",
            NameCategory::Region => "region",
        }
    }
}

/// Affix template configuration for a specific name/toponym category.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CategoryMorphology {
    pub category: NameCategory,
    pub prefix_probability: f64,
    pub suffix_probability: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connecting_vowel: Option<String>,
    pub prefixes: Vec<String>,
    pub suffixes: Vec<String>,
}

impl CategoryMorphology {
    pub fn empty(category: NameCategory) -> Self {
        Self {
            category,
            prefix_probability: 0.0,
            suffix_probability: 0.0,
            connecting_vowel: None,
            prefixes: Vec::new(),
            suffixes: Vec::new(),
        }
    }
}

/// Morphological compounding and boundary junction rules.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MorphologyConfig {
    pub avoid_double_letters: bool,
    pub smooth_vowel_hiatus: bool,
    pub categories: Vec<CategoryMorphology>,
}

impl Default for MorphologyConfig {
    fn default() -> Self {
        Self {
            avoid_double_letters: true,
            smooth_vowel_hiatus: true,
            categories: NameCategory::all()
                .iter()
                .map(|&cat| CategoryMorphology::empty(cat))
                .collect(),
        }
    }
}

impl MorphologyConfig {
    pub fn get_category(&self, category: NameCategory) -> Option<&CategoryMorphology> {
        self.categories.iter().find(|c| c.category == category)
    }

    pub fn get_category_mut(&mut self, category: NameCategory) -> &mut CategoryMorphology {
        if let Some(pos) = self.categories.iter().position(|c| c.category == category) {
            return &mut self.categories[pos];
        }
        self.categories.push(CategoryMorphology::empty(category));
        let idx = self.categories.len() - 1;
        &mut self.categories[idx]
    }
}

/// Generated name or toponym paired with its underlying root stem and metadata.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedItem {
    pub name: String,
    pub root: String,
    pub category: NameCategory,
    pub language_id: String,
    #[serde(default)]
    pub meaning: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gender_tag: Option<String>,
}

/// Assembles compound names and toponyms with phonological junction rules.
pub struct MorphologyBuilder;

impl MorphologyBuilder {
    /// Joins a stem and suffix while avoiding boundary letter doubling and harsh hiatus/clusters.
    pub fn join_stem_and_suffix(
        stem: &str,
        raw_suffix: &str,
        alphabet: &AlphabetConfig,
        config: &MorphologyConfig,
        connecting_vowel: Option<char>,
    ) -> String {
        let trimmed = raw_suffix.trim();
        if trimmed.is_empty() {
            return AlphabetConfig::capitalize_word(stem);
        }

        // Explicit "--" denotes an obligatory hyphenated suffix (e.g. "--на-Дону").
        if let Some(hyphenated) = trimmed.strip_prefix("--") {
            return format!(
                "{}-{}",
                AlphabetConfig::capitalize_word(stem),
                hyphenated
            );
        }

        // Space-prefixed standalone postposition (e.g. " Фьорд").
        if raw_suffix.starts_with(' ') && !trimmed.starts_with('-') {
            return format!("{} {}", AlphabetConfig::capitalize_word(stem), trimmed);
        }

        // Standard bound suffix ("-град", "-дар", "-тау", "-хейм", "-а").
        let clean_suffix = trimmed.strip_prefix('-').unwrap_or(trimmed);
        if clean_suffix.is_empty() {
            return AlphabetConfig::capitalize_word(stem);
        }

        let mut stem_chars: Vec<char> = AlphabetConfig::normalize_word(stem).chars().collect();
        let suf_chars: Vec<char> = AlphabetConfig::normalize_word(clean_suffix)
            .chars()
            .collect();

        if stem_chars.is_empty() {
            return AlphabetConfig::capitalize_word(&suf_chars.into_iter().collect::<String>());
        }
        if suf_chars.is_empty() {
            return AlphabetConfig::capitalize_word(stem);
        }

        // Drop trailing soft/hard sign before a consonant-initial suffix (e.g. "камень" + "ск").
        if matches!(stem_chars.last(), Some('ь' | 'ъ'))
            && alphabet.is_consonant(suf_chars[0])
            && stem_chars.len() >= 3
        {
            stem_chars.pop();
        }

        // Haplology: avoid repeating a 2-character syllable across the boundary (e.g. "вар" + "ар").
        if stem_chars.len() >= 4
            && suf_chars.len() >= 3
            && stem_chars[stem_chars.len() - 2..] == suf_chars[..2]
        {
            stem_chars.truncate(stem_chars.len() - 2);
        }

        // Vowel hiatus smoothing when joining a vowel-final stem to a vowel-initial suffix.
        if config.smooth_vowel_hiatus
            && stem_chars.len() >= 3
            && alphabet.is_vowel(*stem_chars.last().unwrap())
            && alphabet.is_vowel(suf_chars[0])
        {
            stem_chars.pop();
        }

        // Avoid double letters at the morpheme boundary (e.g. "Тар" + "-ра" -> "Тара").
        if config.avoid_double_letters
            && !stem_chars.is_empty()
            && *stem_chars.last().unwrap() == suf_chars[0]
        {
            stem_chars.pop();
        }

        // Insert connecting vowel if boundary produces 3+ consonants and a bridge vowel is set.
        let mut bridge: Option<char> = None;
        if let Some(cv) = connecting_vowel {
            let tail_cons = trailing_consonant_count(&stem_chars, alphabet);
            let head_cons = leading_consonant_count(&suf_chars, alphabet);
            if (tail_cons >= 2 && head_cons >= 2) || (tail_cons + head_cons >= 4) {
                bridge = Some(AlphabetConfig::normalize_char(cv));
            }
        }

        let mut combined: String = stem_chars.into_iter().collect();
        if let Some(cv) = bridge {
            combined.push(cv);
        }
        for ch in suf_chars {
            combined.push(ch);
        }

        AlphabetConfig::capitalize_word(&combined)
    }

    /// Joins a prefix (unbound particle like `"ван "`, hyphenated `"аль-"`, or bound `"Бел"`) to a capitalized base.
    pub fn join_prefix_and_base(
        raw_prefix: &str,
        base_capitalized: &str,
        _alphabet: &AlphabetConfig,
        config: &MorphologyConfig,
    ) -> String {
        if raw_prefix.trim().is_empty() {
            return base_capitalized.to_string();
        }

        // Unbound particle with trailing space: e.g. "ван ", "фон ", "де "
        if raw_prefix.ends_with(' ') {
            return format!("{raw_prefix}{base_capitalized}");
        }

        // Hyphenated prefix: e.g. "аль-", "Усть-", "Ново-"
        if raw_prefix.ends_with('-') {
            return format!("{raw_prefix}{base_capitalized}");
        }

        // Bound prefix without separator: e.g. "Бел" + "лояр" -> "Белояр"
        let mut pref_chars: Vec<char> = AlphabetConfig::normalize_word(raw_prefix.trim())
            .chars()
            .collect();
        let base_chars: Vec<char> = AlphabetConfig::normalize_word(base_capitalized)
            .chars()
            .collect();

        if config.avoid_double_letters
            && !pref_chars.is_empty()
            && !base_chars.is_empty()
            && *pref_chars.last().unwrap() == base_chars[0]
        {
            pref_chars.pop();
        }

        let mut combined: String = pref_chars.into_iter().collect();
        for ch in base_chars {
            combined.push(ch);
        }
        AlphabetConfig::capitalize_word(&combined)
    }

    /// Applies category-specific prefixes and suffixes to a generated root stem.
    pub fn apply_to_root<R: Rng>(
        root: &str,
        category: NameCategory,
        alphabet: &AlphabetConfig,
        config: &MorphologyConfig,
        rng: &mut R,
    ) -> String {
        let Some(cat_cfg) = config.get_category(category) else {
            return AlphabetConfig::capitalize_word(root);
        };

        let connecting_vowel = cat_cfg
            .connecting_vowel
            .as_deref()
            .and_then(|s| s.chars().find(|c| c.is_alphabetic()));

        let mut base = AlphabetConfig::capitalize_word(root);

        let non_empty_suffixes: Vec<&String> = cat_cfg
            .suffixes
            .iter()
            .filter(|s| !s.trim().is_empty())
            .collect();
        if !non_empty_suffixes.is_empty()
            && rng.gen_bool(cat_cfg.suffix_probability.clamp(0.0, 1.0))
        {
            if let Some(suf) = non_empty_suffixes.choose(rng) {
                base = Self::join_stem_and_suffix(root, suf, alphabet, config, connecting_vowel);
            }
        }

        let non_empty_prefixes: Vec<&String> = cat_cfg
            .prefixes
            .iter()
            .filter(|p| !p.trim().is_empty())
            .collect();
        if !non_empty_prefixes.is_empty()
            && rng.gen_bool(cat_cfg.prefix_probability.clamp(0.0, 1.0))
        {
            if let Some(pref) = non_empty_prefixes.choose(rng) {
                base = Self::join_prefix_and_base(pref, &base, alphabet, config);
            }
        }

        base
    }
}

fn trailing_consonant_count(chars: &[char], alphabet: &AlphabetConfig) -> usize {
    chars
        .iter()
        .rev()
        .take_while(|c| alphabet.is_consonant(**c))
        .count()
}

fn leading_consonant_count(chars: &[char], alphabet: &AlphabetConfig) -> usize {
    chars
        .iter()
        .take_while(|c| alphabet.is_consonant(**c))
        .count()
}
