use std::collections::{BTreeMap, BTreeSet};

use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::analyzer::{parse_corpus_input, AlphabetConfig};
use crate::morphology::{GeneratedItem, MorphologyBuilder, MorphologyConfig, NameCategory};
use crate::OnomasticonError;

/// Cultural / phonetic flavor guiding syllable synthesis and morphology.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default,
)]
pub enum StyleFlavor {
    Slavic,
    Eastern,
    Western,
    Nordic,
    Steppe,
    Mediterranean,
    HighFantasy,
    Dwarven,
    Grimdark,
    Arcane,
    #[default]
    Auto,
}

impl StyleFlavor {
    pub fn label_ru(&self) -> &'static str {
        match self {
            StyleFlavor::Slavic => "Славянский",
            StyleFlavor::Eastern => "Восточный",
            StyleFlavor::Western => "Западный",
            StyleFlavor::Nordic => "Северный",
            StyleFlavor::Steppe => "Степной",
            StyleFlavor::Mediterranean => "Античный",
            StyleFlavor::HighFantasy => "Эльфийский",
            StyleFlavor::Dwarven => "Подгорный",
            StyleFlavor::Grimdark => "Тёмное фэнтези",
            StyleFlavor::Arcane => "Магический",
            StyleFlavor::Auto => "Авто",
        }
    }

    pub fn slug(&self) -> &'static str {
        match self {
            StyleFlavor::Slavic => "slavic",
            StyleFlavor::Eastern => "eastern",
            StyleFlavor::Western => "western",
            StyleFlavor::Nordic => "nordic",
            StyleFlavor::Steppe => "steppe",
            StyleFlavor::Mediterranean => "mediterranean",
            StyleFlavor::HighFantasy => "high_fantasy",
            StyleFlavor::Dwarven => "dwarven",
            StyleFlavor::Grimdark => "grimdark",
            StyleFlavor::Arcane => "arcane",
            StyleFlavor::Auto => "auto",
        }
    }
}

/// Writing system used for phonological synthesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ScriptKind {
    #[default]
    Cyrillic,
    Latin,
}

/// Optional filter for the "Названия и Места" column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum PlaceSubkind {
    #[default]
    All,
    Settlement,
    Hydrology,
    Region,
}

/// Phonological dimorphism bias for personal names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StemGenderBias {
    Masculine,
    Feminine,
    Unisex,
    Neutral,
}

/// Input parameters for Quick Mode linguistic synthesis.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlavorRequest {
    pub examples: Vec<String>,
    pub flavor: StyleFlavor,
    pub creativity: f64,
    pub count: usize,
    pub place_subkind: PlaceSubkind,
    #[serde(default)]
    pub exotic_boost: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_override: Option<ScriptKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
}

impl Default for FlavorRequest {
    fn default() -> Self {
        Self {
            examples: Vec::new(),
            flavor: StyleFlavor::Auto,
            creativity: 0.40,
            count: 12,
            place_subkind: PlaceSubkind::All,
            exotic_boost: false,
            script_override: None,
            seed: None,
        }
    }
}

/// Four simultaneous categorized output columns produced by `FlavorEngine`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlavorSuite {
    pub detected_script: ScriptKind,
    pub resolved_flavor: StyleFlavor,
    pub seed_used: u64,
    pub male_names: Vec<GeneratedItem>,
    pub female_names: Vec<GeneratedItem>,
    pub surnames: Vec<GeneratedItem>,
    pub places: Vec<GeneratedItem>,
}

/// Detects whether input examples are predominantly Cyrillic or Latin.
pub fn detect_script(examples: &[String]) -> ScriptKind {
    let mut cyr = 0usize;
    let mut lat = 0usize;
    for word in examples {
        for ch in word.chars() {
            if is_cyrillic_char(ch) {
                cyr += 1;
            } else if ch.is_ascii_alphabetic() || is_extended_latin(ch) {
                lat += 1;
            }
        }
    }
    if lat > cyr {
        ScriptKind::Latin
    } else {
        ScriptKind::Cyrillic
    }
}

#[inline]
fn is_cyrillic_char(ch: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&ch)
}

#[inline]
fn is_extended_latin(ch: char) -> bool {
    ('\u{00C0}'..='\u{024F}').contains(&ch)
}

#[inline]
fn is_vowel_for_script(ch: char, script: ScriptKind) -> bool {
    let lc = AlphabetConfig::normalize_char(ch);
    match script {
        ScriptKind::Cyrillic => "аеёиоуыэюяіїє".contains(lc),
        ScriptKind::Latin => "aeiouyáéíóúýäëïöüâêîôûæøåěůőűāēīōū".contains(lc),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VowelHarmony {
    None,
    TurkicFrontBack,
    MelodicOpen,
}

#[derive(Debug, Clone)]
struct FlavorModel {
    onsets: BTreeMap<String, f64>,
    nuclei_back: BTreeMap<String, f64>,
    nuclei_front: BTreeMap<String, f64>,
    medials: BTreeMap<String, f64>,
    codas: BTreeMap<String, f64>,
    harmony: VowelHarmony,
    vowel_start_prob: f64,
    coda_prob: f64,
}

#[derive(Debug, Clone, Default)]
struct UserPhoneticSignature {
    stem_count: usize,
    syllable_motifs: BTreeMap<String, f64>,
    onsets: BTreeMap<String, f64>,
    nuclei: BTreeMap<String, f64>,
    medials: BTreeMap<String, f64>,
    codas: BTreeMap<String, f64>,
    vowel_start_rate: f64,
    coda_rate: f64,
    avg_syllables: f64,
}

/// Bespoke naming grammar inferred from user examples for `StyleFlavor::Auto`.
#[derive(Debug, Clone)]
struct AutoConlangProfile {
    has_exotic_markers: bool,
    male_endings: Vec<String>,
    female_endings: Vec<String>,
    unisex_endings: Vec<String>,
    clan_prefixes: Vec<String>,
    clan_suffixes: Vec<String>,
    place_prefixes: Vec<String>,
    place_suffixes: Vec<String>,
}

struct ExtractedCorpus {
    clean_stems: Vec<String>,
    forbidden_exact: BTreeSet<String>,
    forbidden_4grams: BTreeSet<String>,
    forbidden_5grams: BTreeSet<String>,
}

/// High-level phonological and morphological synthesis engine.
pub struct FlavorEngine;

impl FlavorEngine {
    /// Generates all 4 categories (Male, Female, Surnames, Places) in one coherent pass.
    pub fn generate_suite(req: &FlavorRequest) -> Result<FlavorSuite, OnomasticonError> {
        let parsed_examples: Vec<String> = req
            .examples
            .iter()
            .flat_map(|s| parse_corpus_input(s))
            .collect();

        let script = req
            .script_override
            .unwrap_or_else(|| detect_script(&parsed_examples));

        let extracted = extract_clean_stems(&parsed_examples, script);
        let signature = extract_user_signature(&extracted.clean_stems, script);
        let auto_profile = (req.flavor == StyleFlavor::Auto).then(|| {
            build_auto_conlang_profile(&parsed_examples, &extracted.clean_stems, &signature, script)
        });
        let model = build_flavor_model(req.flavor, script, &signature);

        let seed_used = req.seed.unwrap_or_else(|| rand::thread_rng().gen());
        let mut rng = ChaCha8Rng::seed_from_u64(seed_used);

        let count = req.count.clamp(1, 50);
        let creativity = req.creativity.clamp(0.0, 1.0);
        let alphabet = AlphabetConfig::default();

        let mut global_used_names = BTreeSet::new();

        let male_names = generate_column_items(
            &mut rng,
            count,
            NameCategory::MaleName,
            PlaceSubkind::All,
            req.flavor,
            script,
            creativity,
            req.exotic_boost,
            &model,
            &signature,
            auto_profile.as_ref(),
            &extracted,
            &alphabet,
            &mut global_used_names,
        )?;

        let female_names = generate_column_items(
            &mut rng,
            count,
            NameCategory::FemaleName,
            PlaceSubkind::All,
            req.flavor,
            script,
            creativity,
            req.exotic_boost,
            &model,
            &signature,
            auto_profile.as_ref(),
            &extracted,
            &alphabet,
            &mut global_used_names,
        )?;

        let surnames = generate_column_items(
            &mut rng,
            count,
            NameCategory::Surname,
            PlaceSubkind::All,
            req.flavor,
            script,
            creativity,
            req.exotic_boost,
            &model,
            &signature,
            auto_profile.as_ref(),
            &extracted,
            &alphabet,
            &mut global_used_names,
        )?;

        let places = generate_column_items(
            &mut rng,
            count,
            NameCategory::Settlement,
            req.place_subkind,
            req.flavor,
            script,
            creativity,
            req.exotic_boost,
            &model,
            &signature,
            auto_profile.as_ref(),
            &extracted,
            &alphabet,
            &mut global_used_names,
        )?;

        Ok(FlavorSuite {
            detected_script: script,
            resolved_flavor: req.flavor,
            seed_used,
            male_names,
            female_names,
            surnames,
            places,
        })
    }

    /// Regenerates a single column or single replacement item without repeating `exclude`.
    pub fn regenerate_column(
        req: &FlavorRequest,
        category: NameCategory,
        exclude: &[String],
    ) -> Result<Vec<GeneratedItem>, OnomasticonError> {
        let parsed_examples: Vec<String> = req
            .examples
            .iter()
            .flat_map(|s| parse_corpus_input(s))
            .collect();

        let script = req
            .script_override
            .unwrap_or_else(|| detect_script(&parsed_examples));
        let extracted = extract_clean_stems(&parsed_examples, script);
        let signature = extract_user_signature(&extracted.clean_stems, script);
        let auto_profile = (req.flavor == StyleFlavor::Auto).then(|| {
            build_auto_conlang_profile(&parsed_examples, &extracted.clean_stems, &signature, script)
        });
        let model = build_flavor_model(req.flavor, script, &signature);

        let seed_used = req.seed.unwrap_or_else(|| rand::thread_rng().gen());
        let mut rng = ChaCha8Rng::seed_from_u64(seed_used);

        let count = req.count.clamp(1, 50);
        let creativity = req.creativity.clamp(0.0, 1.0);
        let alphabet = AlphabetConfig::default();

        let mut used: BTreeSet<String> = exclude
            .iter()
            .map(|s| AlphabetConfig::normalize_word(s))
            .collect();

        generate_column_items(
            &mut rng,
            count,
            category,
            req.place_subkind,
            req.flavor,
            script,
            creativity,
            req.exotic_boost,
            &model,
            &signature,
            auto_profile.as_ref(),
            &extracted,
            &alphabet,
            &mut used,
        )
    }
}

// ---------------------------------------------------------------------------
// 1. Mixed-Input De-Affixation & Anti-Splice Window Extraction
// ---------------------------------------------------------------------------

fn extract_clean_stems(examples: &[String], script: ScriptKind) -> ExtractedCorpus {
    const PREFIXES: &[&str] = &[
        "аль-",
        "ибн-",
        "ван-",
        "фон-",
        "ново-",
        "усть-",
        "верхне-",
        "старо-",
        "бело-",
        "кхазад-",
        "мор-",
        "арк-",
        "зул-",
        "al-",
        "ibn-",
        "van-",
        "von-",
        "de-",
        "new-",
        "saint-",
        "khazad-",
        "mor-",
        "arc-",
    ];
    const SUFFIXES: &[&str] = &[
        "слава",
        "славль",
        "город",
        "сарай",
        "речье",
        "водье",
        "доттир",
        "ович",
        "евич",
        "ский",
        "цкий",
        "санктум",
        "орион",
        "горот",
        "град",
        "бург",
        "хейм",
        "абад",
        "кент",
        "заде",
        "енко",
        "ссон",
        "улы",
        "ова",
        "ева",
        "ина",
        "мир",
        "яр",
        "бор",
        "ов",
        "ев",
        "ин",
        "ск",
        "ия",
        "ея",
        "shire",
        "haven",
        "stadt",
        "heim",
        "burg",
        "ford",
        "gard",
        "abad",
        "kent",
        "sson",
        "dottir",
        "berg",
        "feld",
        "sanctum",
        "goroth",
        "ski",
        "ova",
        "son",
        "ton",
        "ius",
        "ia",
    ];

    let mut clean_stems = Vec::new();
    let mut forbidden_exact = BTreeSet::new();
    let mut forbidden_4grams = BTreeSet::new();
    let mut forbidden_5grams = BTreeSet::new();

    for raw in examples {
        let norm = AlphabetConfig::normalize_word(raw);
        if norm.chars().count() < 2 {
            continue;
        }
        forbidden_exact.insert(norm.clone());

        let mut chars: Vec<char> = norm
            .chars()
            .filter(|c| c.is_alphabetic() || matches!(*c, '-' | '\'' | '’' | 'ʼ'))
            .collect();
        record_ngram_windows(&chars, &mut forbidden_4grams, &mut forbidden_5grams);

        let mut as_str: String = chars.iter().collect();
        for pref in PREFIXES {
            if let Some(rest) = as_str.strip_prefix(pref) {
                let rest_chars: Vec<char> = rest.chars().filter(|c| c.is_alphabetic()).collect();
                if rest_chars.len() >= 3
                    && rest_chars.iter().any(|c| is_vowel_for_script(*c, script))
                {
                    as_str = rest.to_string();
                    break;
                }
            }
        }

        // Split hyphenated/apostrophe compounds into component stems too
        let segments: Vec<&str> = as_str
            .split(['-', '\'', '’', 'ʼ'])
            .filter(|s| s.chars().filter(|c| c.is_alphabetic()).count() >= 2)
            .collect();

        let segs_to_process: Vec<String> = if segments.is_empty() {
            vec![as_str]
        } else {
            segments.into_iter().map(String::from).collect()
        };

        for seg in segs_to_process {
            chars = seg.chars().filter(|c| c.is_alphabetic()).collect();
            let mut stem: String = chars.iter().collect();

            for suf in SUFFIXES {
                if let Some(base) = stem.strip_suffix(suf) {
                    let base_chars: Vec<char> = base.chars().collect();
                    if base_chars.len() >= 3
                        && base_chars.iter().any(|c| is_vowel_for_script(*c, script))
                    {
                        stem = base.to_string();
                        break;
                    }
                }
            }

            let stem_chars: Vec<char> = stem.chars().collect();
            if stem_chars.len() >= 2 {
                forbidden_exact.insert(stem.clone());
                record_ngram_windows(&stem_chars, &mut forbidden_4grams, &mut forbidden_5grams);
                clean_stems.push(stem);
            }
        }
    }

    ExtractedCorpus {
        clean_stems,
        forbidden_exact,
        forbidden_4grams,
        forbidden_5grams,
    }
}

fn record_ngram_windows(
    chars: &[char],
    ngrams4: &mut BTreeSet<String>,
    ngrams5: &mut BTreeSet<String>,
) {
    let alpha_only: Vec<char> = chars
        .iter()
        .copied()
        .filter(|c| c.is_alphabetic())
        .collect();
    for w in alpha_only.windows(4) {
        ngrams4.insert(w.iter().collect());
    }
    for w in alpha_only.windows(5) {
        ngrams5.insert(w.iter().collect());
    }
}

// ---------------------------------------------------------------------------
// 2. Phonetic Signature Extraction + Articulatory Feature Expansion
// ---------------------------------------------------------------------------

fn extract_user_signature(stems: &[String], script: ScriptKind) -> UserPhoneticSignature {
    let mut sig = UserPhoneticSignature::default();
    if stems.is_empty() {
        return sig;
    }

    let mut vowel_starts = 0usize;
    let mut coda_hits = 0usize;
    let mut total_syllables = 0usize;

    for stem in stems {
        let chars: Vec<char> = stem.chars().collect();
        if chars.is_empty() {
            continue;
        }
        sig.stem_count += 1;

        let mut runs: Vec<(bool, String)> = Vec::new();
        for &ch in &chars {
            let is_v = is_vowel_for_script(ch, script);
            if let Some((prev_v, ref mut buf)) = runs.last_mut() {
                if *prev_v == is_v {
                    buf.push(ch);
                    continue;
                }
            }
            runs.push((is_v, ch.to_string()));
        }

        let vowel_runs: Vec<usize> = runs
            .iter()
            .enumerate()
            .filter_map(|(i, (is_v, _))| is_v.then_some(i))
            .collect();
        total_syllables += vowel_runs.len().max(1);

        if runs.first().map(|(is_v, _)| *is_v).unwrap_or(false) {
            vowel_starts += 1;
        } else if let Some((false, onset)) = runs.first() {
            let trimmed: String = onset.chars().take(2).collect();
            *sig.onsets.entry(trimmed.clone()).or_insert(0.0) += 1.0;
            expand_consonant_family(&trimmed, &mut sig.onsets, script, 0.12);
        }

        for win in runs.windows(2) {
            match (&win[0], &win[1]) {
                ((false, c), (true, v)) => {
                    let c_part: String = c.chars().take(2).collect();
                    let v_part: String = v.chars().take(1).collect();
                    let motif = format!("{c_part}{v_part}");
                    if (2..=3).contains(&motif.chars().count()) {
                        *sig.syllable_motifs.entry(motif).or_insert(0.0) += 1.5;
                    }
                }
                ((true, v), (false, c)) => {
                    let v_part: String = v.chars().take(1).collect();
                    let c_part: String = c.chars().take(1).collect();
                    let motif = format!("{v_part}{c_part}");
                    if motif.chars().count() == 2 {
                        *sig.syllable_motifs.entry(motif).or_insert(0.0) += 1.1;
                    }
                }
                _ => {}
            }
        }
        for win in runs.windows(3) {
            if let ((false, c1), (true, v), (false, c2)) = (&win[0], &win[1], &win[2]) {
                let c1_ch: String = c1.chars().take(1).collect();
                let v_ch: String = v.chars().take(1).collect();
                let c2_ch: String = c2.chars().take(1).collect();
                let cvc = format!("{c1_ch}{v_ch}{c2_ch}");
                if cvc.chars().count() == 3 {
                    *sig.syllable_motifs.entry(cvc).or_insert(0.0) += 1.25;
                }
            }
        }

        let last_idx = runs.len().saturating_sub(1);
        for (idx, (is_v, chunk)) in runs.iter().enumerate() {
            if *is_v {
                let first_v: String = chunk.chars().take(1).collect();
                *sig.nuclei.entry(first_v.clone()).or_insert(0.0) += 1.0;
                expand_vowel_family(&first_v, &mut sig.nuclei, script, 0.12);
            } else if idx > 0 && idx < last_idx {
                let med: String = chunk.chars().take(2).collect();
                *sig.medials.entry(med.clone()).or_insert(0.0) += 1.0;
                expand_consonant_family(&med, &mut sig.medials, script, 0.12);
            } else if idx == last_idx && idx > 0 {
                coda_hits += 1;
                let coda: String = chunk.chars().take(2).collect();
                *sig.codas.entry(coda.clone()).or_insert(0.0) += 1.0;
                expand_consonant_family(&coda, &mut sig.codas, script, 0.12);
            }
        }
    }

    let n = sig.stem_count.max(1) as f64;
    sig.vowel_start_rate = vowel_starts as f64 / n;
    sig.coda_rate = coda_hits as f64 / n;
    sig.avg_syllables = total_syllables as f64 / n;
    sig
}

fn expand_consonant_family(
    unit: &str,
    map: &mut BTreeMap<String, f64>,
    script: ScriptKind,
    weight: f64,
) {
    let first = match unit.chars().next() {
        Some(c) => c.to_string(),
        None => return,
    };

    let families: &[&[&str]] = match script {
        ScriptKind::Cyrillic => &[
            &["р", "л", "н", "м"],
            &["б", "д", "г"],
            &["п", "т", "к"],
            &["с", "з", "ш", "ж", "ч"],
            &["х", "ф", "в"],
        ],
        ScriptKind::Latin => &[
            &["r", "l", "n", "m"],
            &["b", "d", "g", "v"],
            &["p", "t", "k", "c"],
            &["s", "z", "sh", "ch", "f", "h"],
        ],
    };

    for fam in families {
        if fam.contains(&first.as_str()) {
            for &sibling in *fam {
                *map.entry(sibling.to_string()).or_insert(0.0) += weight;
            }
        }
    }
}

fn expand_vowel_family(
    vowel: &str,
    map: &mut BTreeMap<String, f64>,
    script: ScriptKind,
    weight: f64,
) {
    let families: &[&[&str]] = match script {
        ScriptKind::Cyrillic => &[&["а", "о", "у"], &["е", "и", "я"]],
        ScriptKind::Latin => &[&["a", "o", "u"], &["e", "i"]],
    };
    for fam in families {
        if fam.contains(&vowel) {
            for &sibling in *fam {
                *map.entry(sibling.to_string()).or_insert(0.0) += weight;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 3. True Auto Conlang System & Built-in Cultural / Fantasy Models
// ---------------------------------------------------------------------------

fn build_auto_conlang_profile(
    raw_examples: &[String],
    clean_stems: &[String],
    sig: &UserPhoneticSignature,
    script: ScriptKind,
) -> AutoConlangProfile {
    let has_exotic_markers = raw_examples
        .iter()
        .any(|w| w.contains(['-', '\'', '’', 'ʼ']));

    // Extract top user vowels, sonorants, and codas
    let mut top_vowels: Vec<String> = sorted_keys_by_weight(&sig.nuclei);
    let mut top_codas: Vec<String> = sorted_keys_by_weight(&sig.codas);
    let mut top_onsets: Vec<String> = sorted_keys_by_weight(&sig.onsets);

    if top_vowels.is_empty() {
        top_vowels = if script == ScriptKind::Latin {
            vec!["a", "e", "i", "o"]
                .into_iter()
                .map(String::from)
                .collect()
        } else {
            vec!["а", "э", "и", "о"]
                .into_iter()
                .map(String::from)
                .collect()
        };
    }
    if top_codas.is_empty() {
        top_codas = if script == ScriptKind::Latin {
            vec!["r", "n", "l", "s", "k"]
                .into_iter()
                .map(String::from)
                .collect()
        } else {
            vec!["р", "н", "л", "с", "к"]
                .into_iter()
                .map(String::from)
                .collect()
        };
    }
    if top_onsets.is_empty() {
        top_onsets = if script == ScriptKind::Latin {
            vec!["v", "t", "k", "l", "sh"]
                .into_iter()
                .map(String::from)
                .collect()
        } else {
            vec!["в", "т", "к", "л", "ш"]
                .into_iter()
                .map(String::from)
                .collect()
        };
    }

    let mut male_endings = Vec::new();
    let mut female_endings = Vec::new();
    let mut exotic_particles = Vec::new();

    for word in raw_examples {
        let norm = AlphabetConfig::normalize_word(word);
        // Extract explicit prefix particles if the user provided hyphen/apostrophe names
        if let Some((left, _)) = norm.split_once('-') {
            if (2..=4).contains(&left.chars().count()) {
                let p = format!("{}-", AlphabetConfig::capitalize_word(left));
                if !exotic_particles.contains(&p) {
                    exotic_particles.push(p);
                }
            }
        }
        if let Some((left, _)) = norm.split_once(['\'', '’', 'ʼ']) {
            if (2..=4).contains(&left.chars().count()) {
                let p = format!("{}'", AlphabetConfig::capitalize_word(left));
                if !exotic_particles.contains(&p) {
                    exotic_particles.push(p);
                }
            }
        }

        let alpha: Vec<char> = norm.chars().filter(|c| c.is_alphabetic()).collect();
        if alpha.len() < 4 {
            continue;
        }
        let last = *alpha.last().unwrap();
        let tail2: String = alpha[alpha.len() - 2..].iter().collect();
        let tail3: String = alpha[alpha.len() - 3..].iter().collect();

        if is_vowel_for_script(last, script) {
            // Open vowel-final example -> informs feminine paradigm
            let suf2 = format!("-{tail2}");
            if !female_endings.contains(&suf2) && is_vowel_for_script(last, script) {
                female_endings.push(suf2);
            }
            if !is_vowel_for_script(alpha[alpha.len() - 3], script) {
                let suf3 = format!("-{tail3}");
                if !female_endings.contains(&suf3) {
                    female_endings.push(suf3);
                }
            }
        } else {
            // Consonant-final example -> informs masculine / stem paradigm
            let suf2 = format!("-{tail2}");
            if !male_endings.contains(&suf2) && is_vowel_for_script(alpha[alpha.len() - 2], script)
            {
                male_endings.push(suf2);
            }
        }
    }

    // Coin bespoke endings strictly from user's phonological inventory (no terrestrial -град/-ов!)
    let v0 = top_vowels[0].as_str();
    let v1 = top_vowels.get(1).map(|s| s.as_str()).unwrap_or(v0);
    let v2 = top_vowels.get(2).map(|s| s.as_str()).unwrap_or(v1);
    let c0 = top_codas[0]
        .chars()
        .next()
        .unwrap_or(if script == ScriptKind::Latin {
            'r'
        } else {
            'р'
        });
    let c1 =
        top_codas
            .get(1)
            .and_then(|s| s.chars().next())
            .unwrap_or(if script == ScriptKind::Latin {
                'n'
            } else {
                'н'
            });
    let c2 =
        top_codas
            .get(2)
            .and_then(|s| s.chars().next())
            .unwrap_or(if script == ScriptKind::Latin {
                'l'
            } else {
                'л'
            });

    for coined in [
        format!("-{v0}{c0}"),
        format!("-{v1}{c1}"),
        format!("-{v0}{c2}"),
        format!("-{v2}{c0}"),
    ] {
        if !male_endings.contains(&coined) {
            male_endings.push(coined);
        }
    }

    let fem_tail = if script == ScriptKind::Latin {
        "a"
    } else {
        "а"
    };
    let fem_alt = if script == ScriptKind::Latin {
        "ia"
    } else {
        "иа"
    };
    for coined in [
        format!("-{fem_tail}"),
        format!("-{v0}{c1}{fem_tail}"),
        format!("-{v1}{c2}{fem_tail}"),
        format!("-{fem_alt}"),
    ] {
        if !female_endings.contains(&coined) {
            female_endings.push(coined);
        }
    }

    let unisex_endings = if script == ScriptKind::Latin {
        vec![
            format!("-{v1}l"),
            format!("-{v1}n"),
            format!("-{c2}e"),
            "-ris".to_string(),
            "-lin".to_string(),
        ]
    } else {
        vec![
            format!("-{v1}ль"),
            format!("-{v1}н"),
            "-рис".to_string(),
            "-лин".to_string(),
            "-эль".to_string(),
        ]
    };

    if exotic_particles.is_empty() {
        // Coin 2 short euphonic particles from user's onsets + vowels
        for ons in top_onsets.iter().take(2) {
            let p_raw = format!("{ons}{v0}{c2}");
            let cap = AlphabetConfig::capitalize_word(&p_raw);
            exotic_particles.push(format!("{cap}-"));
        }
    }

    let clan_prefixes = exotic_particles.clone();
    let clan_suffixes = vec![
        format!("-{v0}{c1}"),
        format!("-{v1}{c0}"),
        format!("-{v0}{c2}{v1}"),
        format!("-{c0}{v0}"),
    ];

    let place_prefixes = exotic_particles.clone();
    let mut place_suffixes = vec![
        format!("-{c0}{v0}{c1}"),
        format!("-{c1}{v1}{c0}"),
        format!("-{c2}{v0}{fem_tail}"),
        format!("-{v0}{c0}{v1}"),
    ];

    // If user gave multi-syllable stems, also derive a 3-char final formant from their stems
    for stem in clean_stems.iter().take(3) {
        let ch: Vec<char> = stem.chars().collect();
        if ch.len() >= 5 {
            let tail: String = ch[ch.len() - 3..].iter().collect();
            if !is_vowel_for_script(ch[ch.len() - 3], script) {
                let s = format!("-{tail}");
                if !place_suffixes.contains(&s) {
                    place_suffixes.push(s);
                }
            }
        }
    }

    AutoConlangProfile {
        has_exotic_markers,
        male_endings,
        female_endings,
        unisex_endings,
        clan_prefixes,
        clan_suffixes,
        place_prefixes,
        place_suffixes,
    }
}

fn sorted_keys_by_weight(map: &BTreeMap<String, f64>) -> Vec<String> {
    let mut pairs: Vec<(&String, &f64)> = map.iter().collect();
    pairs.sort_by(|a, b| {
        b.1.partial_cmp(a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(b.0))
    });
    pairs.into_iter().map(|(k, _)| k.clone()).collect()
}

fn to_btreemap(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

fn build_flavor_model(
    flavor: StyleFlavor,
    script: ScriptKind,
    sig: &UserPhoneticSignature,
) -> FlavorModel {
    match (flavor, script) {
        (StyleFlavor::Auto, ScriptKind::Cyrillic) => {
            if sig.stem_count > 0 {
                // Build balanced fantasy-neutral backdrop so user's own inventory leads
                FlavorModel {
                    onsets: to_btreemap(&[
                        ("в", 1.8),
                        ("к", 1.8),
                        ("т", 1.8),
                        ("л", 1.8),
                        ("р", 1.8),
                        ("м", 1.6),
                        ("н", 1.6),
                        ("с", 1.6),
                        ("д", 1.5),
                        ("ш", 1.2),
                    ]),
                    nuclei_back: to_btreemap(&[
                        ("а", 2.0),
                        ("э", 1.6),
                        ("о", 1.6),
                        ("и", 1.8),
                        ("е", 1.6),
                        ("у", 1.1),
                    ]),
                    nuclei_front: to_btreemap(&[("е", 1.8), ("и", 1.8), ("а", 1.8), ("э", 1.4)]),
                    medials: to_btreemap(&[
                        ("р", 2.2),
                        ("л", 2.2),
                        ("н", 2.0),
                        ("м", 1.8),
                        ("в", 1.6),
                        ("т", 1.5),
                        ("к", 1.5),
                        ("д", 1.5),
                        ("с", 1.5),
                        ("нд", 1.0),
                        ("рн", 1.0),
                    ]),
                    codas: to_btreemap(&[
                        ("р", 2.0),
                        ("н", 2.0),
                        ("л", 1.8),
                        ("с", 1.5),
                        ("к", 1.4),
                        ("т", 1.4),
                    ]),
                    harmony: VowelHarmony::MelodicOpen,
                    vowel_start_prob: sig.vowel_start_rate.clamp(0.12, 0.32),
                    coda_prob: sig.coda_rate.clamp(0.55, 0.85),
                }
            } else {
                build_flavor_model(StyleFlavor::HighFantasy, script, sig)
            }
        }
        (StyleFlavor::Auto, ScriptKind::Latin) => {
            if sig.stem_count > 0 {
                FlavorModel {
                    onsets: to_btreemap(&[
                        ("v", 1.8),
                        ("k", 1.8),
                        ("t", 1.8),
                        ("l", 1.8),
                        ("r", 1.8),
                        ("m", 1.6),
                        ("n", 1.6),
                        ("s", 1.6),
                        ("d", 1.5),
                        ("sh", 1.2),
                    ]),
                    nuclei_back: to_btreemap(&[
                        ("a", 2.0),
                        ("e", 1.8),
                        ("i", 1.8),
                        ("o", 1.6),
                        ("u", 1.1),
                    ]),
                    nuclei_front: to_btreemap(&[("e", 1.8), ("i", 1.8), ("a", 1.8), ("o", 1.4)]),
                    medials: to_btreemap(&[
                        ("r", 2.2),
                        ("l", 2.2),
                        ("n", 2.0),
                        ("m", 1.8),
                        ("v", 1.6),
                        ("t", 1.5),
                        ("k", 1.5),
                        ("d", 1.5),
                        ("s", 1.5),
                        ("nd", 1.0),
                        ("rn", 1.0),
                    ]),
                    codas: to_btreemap(&[
                        ("r", 2.0),
                        ("n", 2.0),
                        ("l", 1.8),
                        ("s", 1.5),
                        ("k", 1.4),
                        ("t", 1.4),
                    ]),
                    harmony: VowelHarmony::MelodicOpen,
                    vowel_start_prob: sig.vowel_start_rate.clamp(0.12, 0.32),
                    coda_prob: sig.coda_rate.clamp(0.55, 0.85),
                }
            } else {
                build_flavor_model(StyleFlavor::HighFantasy, script, sig)
            }
        }
        (StyleFlavor::Slavic, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("в", 3.2),
                ("р", 2.8),
                ("с", 3.0),
                ("м", 2.6),
                ("б", 2.4),
                ("д", 2.4),
                ("л", 2.6),
                ("з", 2.0),
                ("т", 2.2),
                ("к", 2.4),
                ("н", 2.0),
                ("п", 1.8),
                ("г", 1.6),
                ("ж", 1.3),
                ("ч", 1.2),
                ("сл", 1.3),
                ("вр", 1.1),
                ("бр", 1.2),
                ("др", 1.1),
                ("ст", 1.4),
                ("св", 1.2),
                ("зл", 0.9),
                ("вл", 1.0),
                ("гр", 1.0),
            ]),
            nuclei_back: to_btreemap(&[
                ("а", 3.6),
                ("о", 3.4),
                ("е", 2.6),
                ("и", 2.4),
                ("у", 1.2),
                ("я", 1.1),
            ]),
            nuclei_front: to_btreemap(&[("е", 2.6), ("и", 2.4), ("а", 3.2), ("о", 2.8)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("л", 3.2),
                ("н", 3.0),
                ("м", 2.6),
                ("в", 2.8),
                ("д", 2.5),
                ("т", 2.4),
                ("с", 2.4),
                ("з", 2.0),
                ("б", 1.8),
                ("г", 1.6),
                ("к", 1.8),
                ("ж", 1.3),
                ("ч", 1.1),
                ("ст", 1.4),
                ("сл", 1.2),
                ("вр", 1.0),
                ("др", 1.1),
                ("зн", 0.9),
                ("мл", 0.8),
                ("рд", 0.9),
                ("лс", 0.7),
            ]),
            codas: to_btreemap(&[
                ("р", 3.2),
                ("н", 3.0),
                ("л", 2.6),
                ("м", 2.2),
                ("д", 1.9),
                ("т", 1.8),
                ("с", 1.7),
                ("в", 2.0),
                ("к", 1.5),
                ("з", 1.2),
                ("г", 1.1),
                ("ж", 0.7),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.14,
            coda_prob: 0.72,
        },
        (StyleFlavor::Eastern, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("ш", 3.0),
                ("х", 2.9),
                ("з", 2.8),
                ("ф", 2.6),
                ("р", 2.8),
                ("м", 2.8),
                ("н", 2.6),
                ("с", 2.8),
                ("д", 2.2),
                ("т", 2.2),
                ("к", 2.4),
                ("б", 2.2),
                ("дж", 1.8),
                ("г", 1.6),
                ("л", 2.2),
            ]),
            nuclei_back: to_btreemap(&[("а", 4.5), ("и", 3.0), ("у", 2.4), ("е", 1.6), ("о", 1.2)]),
            nuclei_front: to_btreemap(&[("а", 4.2), ("и", 3.2), ("у", 2.2), ("е", 1.6)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("х", 2.8),
                ("ш", 2.6),
                ("м", 2.8),
                ("н", 2.8),
                ("л", 2.6),
                ("з", 2.5),
                ("ф", 2.2),
                ("д", 2.0),
                ("т", 2.0),
                ("к", 2.0),
                ("дж", 1.4),
                ("хт", 1.2),
                ("рд", 1.3),
                ("лм", 1.1),
                ("мр", 1.1),
                ("сл", 1.0),
                ("нд", 1.2),
                ("рз", 1.0),
            ]),
            codas: to_btreemap(&[
                ("р", 3.4),
                ("н", 3.2),
                ("м", 2.4),
                ("з", 2.2),
                ("х", 2.0),
                ("д", 2.0),
                ("т", 1.8),
                ("к", 1.8),
                ("ш", 1.6),
                ("л", 2.2),
                ("ф", 1.2),
                ("нд", 1.0),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.20,
            coda_prob: 0.78,
        },
        (StyleFlavor::Western, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("в", 2.6),
                ("г", 2.4),
                ("р", 2.8),
                ("м", 2.6),
                ("л", 2.5),
                ("к", 2.5),
                ("д", 2.4),
                ("т", 2.2),
                ("ф", 2.0),
                ("б", 2.2),
                ("с", 2.4),
                ("бр", 1.6),
                ("гр", 1.5),
                ("кл", 1.3),
                ("фр", 1.3),
                ("ст", 1.4),
                ("пр", 1.2),
            ]),
            nuclei_back: to_btreemap(&[("а", 3.2), ("е", 3.2), ("о", 2.8), ("и", 2.2), ("у", 1.3)]),
            nuclei_front: to_btreemap(&[("е", 3.2), ("а", 3.0), ("о", 2.5), ("и", 2.2)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("л", 3.0),
                ("н", 3.0),
                ("д", 2.4),
                ("т", 2.2),
                ("в", 2.2),
                ("м", 2.2),
                ("к", 2.0),
                ("с", 2.0),
                ("рд", 1.5),
                ("лд", 1.4),
                ("нт", 1.5),
                ("ст", 1.4),
                ("льв", 1.0),
                ("рн", 1.2),
                ("нд", 1.3),
                ("рк", 1.1),
            ]),
            codas: to_btreemap(&[
                ("р", 3.0),
                ("н", 3.0),
                ("д", 2.4),
                ("т", 2.4),
                ("л", 2.4),
                ("к", 2.0),
                ("с", 1.8),
                ("м", 1.6),
                ("рд", 1.1),
                ("нт", 1.1),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.18,
            coda_prob: 0.78,
        },
        (StyleFlavor::Nordic, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("х", 2.6),
                ("с", 2.8),
                ("т", 2.8),
                ("к", 2.6),
                ("р", 2.6),
                ("б", 2.4),
                ("г", 2.4),
                ("ф", 2.2),
                ("в", 2.4),
                ("д", 2.0),
                ("ск", 1.8),
                ("ст", 1.7),
                ("хр", 1.5),
                ("св", 1.3),
                ("фр", 1.3),
                ("бь", 1.1),
                ("гр", 1.2),
            ]),
            nuclei_back: to_btreemap(&[("о", 3.4), ("а", 3.2), ("у", 2.4), ("е", 2.2), ("и", 2.0)]),
            nuclei_front: to_btreemap(&[("о", 3.0), ("а", 2.8), ("е", 2.4), ("и", 2.0)]),
            medials: to_btreemap(&[
                ("р", 3.2),
                ("л", 2.8),
                ("к", 2.6),
                ("г", 2.4),
                ("т", 2.4),
                ("д", 2.2),
                ("н", 2.6),
                ("в", 2.0),
                ("рн", 1.6),
                ("льф", 1.3),
                ("ст", 1.5),
                ("ск", 1.4),
                ("льд", 1.4),
                ("рг", 1.5),
                ("нд", 1.3),
                ("льв", 1.0),
            ]),
            codas: to_btreemap(&[
                ("р", 3.2),
                ("н", 2.8),
                ("к", 2.4),
                ("д", 2.2),
                ("т", 2.2),
                ("л", 2.2),
                ("рн", 1.3),
                ("льд", 1.2),
                ("рг", 1.3),
                ("льф", 1.0),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.16,
            coda_prob: 0.84,
        },
        (StyleFlavor::Steppe, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("т", 3.0),
                ("к", 3.0),
                ("б", 2.8),
                ("с", 2.6),
                ("м", 2.4),
                ("н", 2.2),
                ("д", 2.4),
                ("ж", 2.0),
                ("ш", 1.8),
                ("г", 2.0),
                ("ч", 1.7),
                ("х", 1.6),
                ("р", 1.6),
            ]),
            nuclei_back: to_btreemap(&[("а", 4.2), ("о", 2.6), ("у", 2.6), ("ы", 1.6)]),
            nuclei_front: to_btreemap(&[("е", 3.4), ("и", 3.0), ("ю", 1.2)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("л", 3.0),
                ("н", 2.8),
                ("м", 2.4),
                ("т", 2.4),
                ("к", 2.4),
                ("б", 2.0),
                ("г", 1.9),
                ("з", 1.8),
                ("ш", 1.6),
                ("й", 1.5),
                ("рг", 1.3),
                ("лт", 1.3),
                ("рк", 1.2),
                ("нд", 1.3),
                ("мб", 0.9),
            ]),
            codas: to_btreemap(&[
                ("р", 3.4),
                ("н", 3.2),
                ("к", 2.8),
                ("т", 2.4),
                ("л", 2.4),
                ("з", 1.8),
                ("ш", 1.6),
                ("м", 1.8),
                ("й", 1.6),
                ("г", 1.4),
            ]),
            harmony: VowelHarmony::TurkicFrontBack,
            vowel_start_prob: 0.22,
            coda_prob: 0.82,
        },
        (StyleFlavor::Mediterranean, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("л", 3.0),
                ("м", 2.8),
                ("к", 2.8),
                ("в", 2.6),
                ("т", 2.5),
                ("с", 2.6),
                ("п", 2.4),
                ("ф", 2.0),
                ("д", 2.2),
                ("н", 2.2),
                ("р", 2.4),
                ("ц", 1.5),
                ("кл", 1.2),
                ("пр", 1.1),
                ("тр", 1.0),
            ]),
            nuclei_back: to_btreemap(&[("а", 3.6), ("о", 3.2), ("и", 3.0), ("е", 2.8), ("у", 1.6)]),
            nuclei_front: to_btreemap(&[("а", 3.6), ("о", 3.0), ("и", 3.0), ("е", 2.8)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("л", 3.4),
                ("н", 3.2),
                ("м", 2.6),
                ("в", 2.4),
                ("с", 2.4),
                ("т", 2.2),
                ("к", 2.0),
                ("д", 2.0),
                ("нт", 1.4),
                ("лл", 1.2),
                ("сс", 1.0),
                ("рц", 0.9),
                ("нд", 1.1),
            ]),
            codas: to_btreemap(&[
                ("р", 3.0),
                ("н", 3.0),
                ("л", 2.8),
                ("с", 2.6),
                ("т", 2.0),
                ("м", 2.0),
                ("д", 1.5),
                ("к", 1.4),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.26,
            coda_prob: 0.65,
        },
        (StyleFlavor::HighFantasy, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("л", 3.4),
                ("р", 2.8),
                ("н", 2.8),
                ("м", 2.6),
                ("ф", 2.4),
                ("в", 2.6),
                ("т", 2.2),
                ("с", 2.4),
                ("к", 2.0),
                ("г", 1.8),
                ("гл", 1.2),
                ("фл", 1.0),
                ("сл", 1.0),
            ]),
            nuclei_back: to_btreemap(&[("а", 3.2), ("е", 3.4), ("и", 3.4), ("о", 2.8), ("э", 1.6)]),
            nuclei_front: to_btreemap(&[("е", 3.4), ("и", 3.4), ("а", 3.0), ("о", 2.6)]),
            medials: to_btreemap(&[
                ("л", 3.8),
                ("р", 3.4),
                ("н", 3.4),
                ("м", 2.6),
                ("в", 2.4),
                ("д", 2.0),
                ("т", 1.8),
                ("с", 2.0),
                ("нд", 1.6),
                ("лд", 1.4),
                ("рн", 1.4),
                ("лл", 1.3),
                ("льв", 1.1),
                ("нт", 1.1),
            ]),
            codas: to_btreemap(&[
                ("л", 3.4),
                ("н", 3.4),
                ("р", 3.2),
                ("с", 2.0),
                ("д", 1.8),
                ("м", 2.0),
                ("нд", 1.1),
                ("рн", 1.0),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.30,
            coda_prob: 0.72,
        },
        (StyleFlavor::Dwarven, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("д", 3.2),
                ("к", 3.2),
                ("г", 3.0),
                ("б", 3.0),
                ("т", 2.8),
                ("х", 2.6),
                ("р", 2.4),
                ("м", 2.2),
                ("з", 2.0),
                ("др", 1.8),
                ("кр", 1.7),
                ("бр", 1.7),
                ("хр", 1.6),
                ("гр", 1.6),
                ("кх", 1.4),
            ]),
            nuclei_back: to_btreemap(&[("о", 3.6), ("а", 3.4), ("у", 3.0), ("и", 1.8), ("е", 1.6)]),
            nuclei_front: to_btreemap(&[("о", 3.4), ("а", 3.2), ("у", 2.8), ("е", 1.8)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("д", 2.8),
                ("г", 2.6),
                ("к", 2.6),
                ("б", 2.4),
                ("м", 2.4),
                ("н", 2.4),
                ("з", 2.2),
                ("рг", 1.8),
                ("рд", 1.8),
                ("рн", 1.7),
                ("зд", 1.5),
                ("мр", 1.3),
                ("лт", 1.2),
            ]),
            codas: to_btreemap(&[
                ("р", 3.4),
                ("м", 3.0),
                ("н", 2.8),
                ("к", 2.8),
                ("д", 2.6),
                ("г", 2.4),
                ("рн", 1.4),
                ("рд", 1.4),
                ("рг", 1.3),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.12,
            coda_prob: 0.90,
        },
        (StyleFlavor::Grimdark, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("з", 3.2),
                ("м", 3.0),
                ("к", 2.8),
                ("г", 2.8),
                ("ш", 2.6),
                ("ж", 2.4),
                ("х", 2.6),
                ("н", 2.4),
                ("в", 2.2),
                ("кх", 1.8),
                ("гх", 1.6),
                ("зг", 1.5),
                ("кр", 1.5),
                ("др", 1.4),
                ("ск", 1.4),
            ]),
            nuclei_back: to_btreemap(&[("а", 3.6), ("у", 3.2), ("о", 3.0), ("э", 1.8), ("и", 1.6)]),
            nuclei_front: to_btreemap(&[("а", 3.2), ("у", 3.0), ("о", 2.8), ("е", 1.8)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("г", 2.8),
                ("з", 2.8),
                ("к", 2.6),
                ("ш", 2.4),
                ("м", 2.4),
                ("н", 2.4),
                ("х", 2.2),
                ("рг", 1.7),
                ("зг", 1.6),
                ("кх", 1.4),
                ("рт", 1.4),
                ("нз", 1.3),
                ("шт", 1.2),
            ]),
            codas: to_btreemap(&[
                ("р", 3.2),
                ("г", 2.8),
                ("к", 2.8),
                ("з", 2.6),
                ("т", 2.4),
                ("ш", 2.0),
                ("х", 2.0),
                ("рг", 1.4),
                ("н", 2.4),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.12,
            coda_prob: 0.88,
        },
        (StyleFlavor::Arcane, ScriptKind::Cyrillic) => FlavorModel {
            onsets: to_btreemap(&[
                ("в", 3.2),
                ("с", 3.0),
                ("л", 3.0),
                ("т", 2.6),
                ("з", 2.6),
                ("к", 2.4),
                ("р", 2.6),
                ("м", 2.4),
                ("н", 2.4),
                ("ф", 2.2),
                ("кл", 1.3),
                ("тр", 1.3),
                ("ств", 1.0),
                ("зр", 1.1),
            ]),
            nuclei_back: to_btreemap(&[("а", 3.4), ("е", 3.4), ("и", 3.2), ("о", 3.0), ("э", 2.0)]),
            nuclei_front: to_btreemap(&[("е", 3.4), ("и", 3.4), ("а", 3.0), ("о", 2.6)]),
            medials: to_btreemap(&[
                ("р", 3.4),
                ("л", 3.4),
                ("н", 3.0),
                ("с", 2.8),
                ("в", 2.6),
                ("т", 2.4),
                ("з", 2.2),
                ("м", 2.2),
                ("кс", 1.6),
                ("ст", 1.5),
                ("нт", 1.4),
                ("льв", 1.2),
                ("ри", 1.1),
            ]),
            codas: to_btreemap(&[
                ("р", 3.2),
                ("н", 3.2),
                ("л", 3.0),
                ("с", 2.8),
                ("т", 2.2),
                ("кс", 1.4),
                ("нт", 1.2),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.30,
            coda_prob: 0.72,
        },

        // Latin models
        (StyleFlavor::Slavic, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("v", 3.0),
                ("r", 2.8),
                ("s", 3.0),
                ("m", 2.6),
                ("b", 2.4),
                ("d", 2.4),
                ("l", 2.6),
                ("z", 2.0),
                ("t", 2.2),
                ("k", 2.4),
                ("sl", 1.4),
                ("br", 1.3),
                ("dr", 1.2),
                ("sv", 1.2),
                ("st", 1.3),
            ]),
            nuclei_back: to_btreemap(&[("a", 3.6), ("o", 3.4), ("e", 2.6), ("i", 2.4), ("u", 1.2)]),
            nuclei_front: to_btreemap(&[("a", 3.2), ("o", 3.0), ("e", 2.6), ("i", 2.4)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("l", 3.2),
                ("n", 3.0),
                ("m", 2.6),
                ("v", 2.8),
                ("d", 2.4),
                ("t", 2.2),
                ("s", 2.2),
                ("z", 1.8),
                ("b", 1.8),
                ("sl", 1.2),
                ("st", 1.3),
                ("dr", 1.1),
                ("rd", 1.0),
            ]),
            codas: to_btreemap(&[
                ("r", 3.2),
                ("n", 3.0),
                ("l", 2.6),
                ("m", 2.2),
                ("v", 2.0),
                ("d", 1.8),
                ("k", 1.6),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.14,
            coda_prob: 0.76,
        },
        (StyleFlavor::Eastern, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("sh", 2.8),
                ("kh", 2.6),
                ("z", 2.8),
                ("f", 2.6),
                ("r", 2.8),
                ("m", 2.8),
                ("n", 2.6),
                ("s", 2.8),
                ("d", 2.2),
                ("t", 2.2),
                ("k", 2.4),
                ("b", 2.2),
                ("j", 2.0),
                ("h", 2.4),
            ]),
            nuclei_back: to_btreemap(&[("a", 4.5), ("i", 3.0), ("u", 2.4), ("e", 1.5), ("o", 1.2)]),
            nuclei_front: to_btreemap(&[("a", 4.2), ("i", 3.2), ("u", 2.2), ("e", 1.5)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("h", 2.6),
                ("sh", 2.4),
                ("m", 2.8),
                ("n", 2.8),
                ("l", 2.6),
                ("z", 2.4),
                ("f", 2.2),
                ("d", 2.0),
                ("k", 2.0),
                ("rd", 1.2),
                ("lm", 1.1),
                ("nd", 1.2),
                ("kh", 1.1),
            ]),
            codas: to_btreemap(&[
                ("r", 3.4),
                ("n", 3.2),
                ("m", 2.4),
                ("z", 2.2),
                ("d", 2.0),
                ("k", 1.8),
                ("l", 2.2),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.22,
            coda_prob: 0.78,
        },
        (StyleFlavor::Nordic, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("h", 2.6),
                ("s", 2.8),
                ("t", 2.8),
                ("k", 2.6),
                ("r", 2.6),
                ("b", 2.4),
                ("g", 2.4),
                ("f", 2.2),
                ("v", 2.2),
                ("th", 1.8),
                ("sk", 1.8),
                ("st", 1.7),
                ("hr", 1.5),
                ("fr", 1.3),
            ]),
            nuclei_back: to_btreemap(&[("o", 3.4), ("a", 3.2), ("u", 2.4), ("e", 2.2), ("i", 2.0)]),
            nuclei_front: to_btreemap(&[("o", 3.0), ("a", 2.8), ("e", 2.4), ("i", 2.0)]),
            medials: to_btreemap(&[
                ("r", 3.2),
                ("l", 2.8),
                ("k", 2.6),
                ("g", 2.4),
                ("t", 2.4),
                ("d", 2.2),
                ("n", 2.6),
                ("rn", 1.6),
                ("lf", 1.3),
                ("st", 1.5),
                ("sk", 1.4),
                ("ld", 1.4),
                ("rg", 1.5),
                ("nd", 1.3),
            ]),
            codas: to_btreemap(&[
                ("r", 3.2),
                ("n", 2.8),
                ("k", 2.4),
                ("d", 2.2),
                ("t", 2.2),
                ("rn", 1.3),
                ("ld", 1.2),
                ("rg", 1.2),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.16,
            coda_prob: 0.84,
        },
        (StyleFlavor::Steppe, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("t", 3.0),
                ("k", 3.0),
                ("b", 2.8),
                ("s", 2.6),
                ("m", 2.4),
                ("n", 2.2),
                ("d", 2.4),
                ("j", 2.0),
                ("sh", 1.8),
                ("g", 2.0),
                ("ch", 1.6),
            ]),
            nuclei_back: to_btreemap(&[("a", 4.2), ("o", 2.6), ("u", 2.6), ("y", 1.4)]),
            nuclei_front: to_btreemap(&[("e", 3.4), ("i", 3.0), ("u", 1.4)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("l", 3.0),
                ("n", 2.8),
                ("m", 2.4),
                ("t", 2.4),
                ("k", 2.4),
                ("b", 2.0),
                ("g", 1.9),
                ("z", 1.8),
                ("rg", 1.3),
                ("lt", 1.3),
            ]),
            codas: to_btreemap(&[
                ("r", 3.4),
                ("n", 3.2),
                ("k", 2.8),
                ("t", 2.4),
                ("l", 2.4),
                ("z", 1.8),
                ("y", 1.4),
            ]),
            harmony: VowelHarmony::TurkicFrontBack,
            vowel_start_prob: 0.22,
            coda_prob: 0.82,
        },
        (StyleFlavor::Mediterranean, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("l", 3.0),
                ("m", 2.8),
                ("c", 2.8),
                ("v", 2.8),
                ("t", 2.5),
                ("s", 2.6),
                ("p", 2.4),
                ("f", 2.0),
                ("d", 2.2),
                ("n", 2.2),
                ("r", 2.4),
                ("cl", 1.2),
                ("pr", 1.1),
            ]),
            nuclei_back: to_btreemap(&[("a", 3.6), ("o", 3.2), ("i", 3.0), ("e", 2.8), ("u", 1.8)]),
            nuclei_front: to_btreemap(&[("a", 3.6), ("o", 3.0), ("i", 3.0), ("e", 2.8)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("l", 3.4),
                ("n", 3.2),
                ("m", 2.6),
                ("v", 2.4),
                ("s", 2.4),
                ("t", 2.2),
                ("c", 2.0),
                ("nt", 1.4),
                ("ll", 1.2),
                ("ss", 1.0),
            ]),
            codas: to_btreemap(&[
                ("r", 3.0),
                ("n", 3.0),
                ("l", 2.8),
                ("s", 2.6),
                ("t", 2.0),
                ("m", 2.0),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.26,
            coda_prob: 0.68,
        },
        (StyleFlavor::HighFantasy, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("l", 3.4),
                ("r", 2.8),
                ("n", 2.8),
                ("m", 2.6),
                ("f", 2.4),
                ("v", 2.6),
                ("th", 2.2),
                ("s", 2.4),
                ("c", 2.0),
                ("g", 1.8),
                ("gl", 1.2),
            ]),
            nuclei_back: to_btreemap(&[
                ("a", 3.2),
                ("e", 3.4),
                ("i", 3.4),
                ("o", 2.8),
                ("ae", 1.4),
            ]),
            nuclei_front: to_btreemap(&[("e", 3.4), ("i", 3.4), ("a", 3.0), ("o", 2.6)]),
            medials: to_btreemap(&[
                ("l", 3.8),
                ("r", 3.4),
                ("n", 3.4),
                ("m", 2.6),
                ("v", 2.4),
                ("d", 2.0),
                ("th", 1.8),
                ("nd", 1.6),
                ("ld", 1.4),
                ("rn", 1.4),
                ("ll", 1.3),
            ]),
            codas: to_btreemap(&[
                ("l", 3.4),
                ("n", 3.4),
                ("r", 3.2),
                ("s", 2.0),
                ("d", 1.8),
                ("nd", 1.1),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.30,
            coda_prob: 0.72,
        },
        (StyleFlavor::Dwarven, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("d", 3.2),
                ("k", 3.2),
                ("g", 3.0),
                ("b", 3.0),
                ("t", 2.8),
                ("kh", 2.6),
                ("r", 2.4),
                ("m", 2.2),
                ("th", 2.0),
                ("dr", 1.8),
                ("kr", 1.7),
                ("br", 1.7),
                ("gr", 1.6),
            ]),
            nuclei_back: to_btreemap(&[("o", 3.6), ("a", 3.4), ("u", 3.0), ("i", 1.8), ("e", 1.6)]),
            nuclei_front: to_btreemap(&[("o", 3.4), ("a", 3.2), ("u", 2.8), ("e", 1.8)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("d", 2.8),
                ("g", 2.6),
                ("k", 2.6),
                ("b", 2.4),
                ("m", 2.4),
                ("n", 2.4),
                ("rg", 1.8),
                ("rd", 1.8),
                ("rn", 1.7),
                ("zd", 1.4),
            ]),
            codas: to_btreemap(&[
                ("r", 3.4),
                ("m", 3.0),
                ("n", 2.8),
                ("k", 2.8),
                ("d", 2.6),
                ("g", 2.4),
                ("rn", 1.3),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.12,
            coda_prob: 0.90,
        },
        (StyleFlavor::Grimdark, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("z", 3.2),
                ("m", 3.0),
                ("k", 2.8),
                ("g", 2.8),
                ("sh", 2.6),
                ("kh", 2.4),
                ("n", 2.4),
                ("v", 2.2),
                ("gh", 1.6),
                ("kr", 1.5),
                ("dr", 1.4),
            ]),
            nuclei_back: to_btreemap(&[("a", 3.6), ("u", 3.2), ("o", 3.0), ("e", 1.8), ("i", 1.6)]),
            nuclei_front: to_btreemap(&[("a", 3.2), ("u", 3.0), ("o", 2.8), ("e", 1.8)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("g", 2.8),
                ("z", 2.8),
                ("k", 2.6),
                ("sh", 2.4),
                ("m", 2.4),
                ("n", 2.4),
                ("rg", 1.7),
                ("zg", 1.5),
                ("kh", 1.3),
                ("rt", 1.4),
            ]),
            codas: to_btreemap(&[
                ("r", 3.2),
                ("g", 2.8),
                ("k", 2.8),
                ("z", 2.6),
                ("t", 2.4),
                ("sh", 2.0),
                ("n", 2.4),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.12,
            coda_prob: 0.88,
        },
        (StyleFlavor::Arcane, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("v", 3.2),
                ("s", 3.0),
                ("l", 3.0),
                ("t", 2.6),
                ("z", 2.6),
                ("c", 2.4),
                ("r", 2.6),
                ("m", 2.4),
                ("n", 2.4),
                ("ph", 2.0),
                ("cl", 1.3),
                ("tr", 1.3),
            ]),
            nuclei_back: to_btreemap(&[
                ("a", 3.4),
                ("e", 3.4),
                ("i", 3.2),
                ("o", 3.0),
                ("ae", 1.6),
            ]),
            nuclei_front: to_btreemap(&[("e", 3.4), ("i", 3.4), ("a", 3.0), ("o", 2.6)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("l", 3.4),
                ("n", 3.0),
                ("s", 2.8),
                ("v", 2.6),
                ("t", 2.4),
                ("z", 2.2),
                ("x", 1.6),
                ("st", 1.5),
                ("nt", 1.4),
                ("lv", 1.2),
            ]),
            codas: to_btreemap(&[
                ("r", 3.2),
                ("n", 3.2),
                ("l", 3.0),
                ("s", 2.8),
                ("t", 2.2),
                ("x", 1.5),
            ]),
            harmony: VowelHarmony::MelodicOpen,
            vowel_start_prob: 0.30,
            coda_prob: 0.72,
        },
        // Western Latin + fallback
        (_, ScriptKind::Latin) => FlavorModel {
            onsets: to_btreemap(&[
                ("w", 2.4),
                ("g", 2.4),
                ("r", 2.8),
                ("m", 2.6),
                ("l", 2.5),
                ("c", 2.4),
                ("k", 2.0),
                ("d", 2.4),
                ("t", 2.2),
                ("f", 2.2),
                ("b", 2.2),
                ("br", 1.6),
                ("gr", 1.5),
                ("cl", 1.3),
                ("fr", 1.3),
                ("st", 1.4),
            ]),
            nuclei_back: to_btreemap(&[("a", 3.2), ("e", 3.2), ("o", 2.8), ("i", 2.2), ("u", 1.3)]),
            nuclei_front: to_btreemap(&[("e", 3.2), ("a", 3.0), ("o", 2.5), ("i", 2.2)]),
            medials: to_btreemap(&[
                ("r", 3.4),
                ("l", 3.0),
                ("n", 3.0),
                ("d", 2.4),
                ("t", 2.2),
                ("v", 2.2),
                ("m", 2.2),
                ("c", 1.8),
                ("rd", 1.5),
                ("ld", 1.4),
                ("nt", 1.5),
                ("st", 1.4),
                ("rn", 1.2),
                ("nd", 1.3),
            ]),
            codas: to_btreemap(&[
                ("r", 3.0),
                ("n", 3.0),
                ("d", 2.4),
                ("t", 2.4),
                ("l", 2.4),
                ("k", 1.8),
                ("s", 1.8),
            ]),
            harmony: VowelHarmony::None,
            vowel_start_prob: 0.18,
            coda_prob: 0.78,
        },
    }
}

// ---------------------------------------------------------------------------
// 4. Syllable-Level Stem Synthesizer + Gender Dimorphism + Anti-Splice
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn generate_column_items<R: Rng>(
    rng: &mut R,
    count: usize,
    category: NameCategory,
    place_subkind: PlaceSubkind,
    flavor: StyleFlavor,
    script: ScriptKind,
    creativity: f64,
    exotic_boost: bool,
    model: &FlavorModel,
    signature: &UserPhoneticSignature,
    auto_profile: Option<&AutoConlangProfile>,
    extracted: &ExtractedCorpus,
    alphabet: &AlphabetConfig,
    global_used_names: &mut BTreeSet<String>,
) -> Result<Vec<GeneratedItem>, OnomasticonError> {
    let mut items = Vec::with_capacity(count);
    let mut column_roots = BTreeSet::new();
    let mut used_meanings = BTreeSet::new();
    let mut prefix3_counts: BTreeMap<String, usize> = BTreeMap::new();

    let max_attempts = (count * 320).max(1600);
    let relax_threshold = (max_attempts * 7) / 10;

    for attempt in 0..max_attempts {
        if items.len() >= count {
            break;
        }
        let relaxed_anti_splice = attempt >= relax_threshold;
        let strict_4gram = creativity >= 0.20 && !relaxed_anti_splice;

        // Designate ~17% unisex slots in MaleName and FemaleName columns
        let is_unisex = matches!(category, NameCategory::MaleName | NameCategory::FemaleName)
            && is_unisex_slot(items.len(), count);

        let gender_bias = match category {
            NameCategory::MaleName => {
                if is_unisex {
                    StemGenderBias::Unisex
                } else {
                    StemGenderBias::Masculine
                }
            }
            NameCategory::FemaleName => {
                if is_unisex {
                    StemGenderBias::Unisex
                } else {
                    StemGenderBias::Feminine
                }
            }
            _ => StemGenderBias::Neutral,
        };

        let (syl_range, prefer_coda, mut affix_choice) = choose_shape_plan(
            rng,
            category,
            place_subkind,
            flavor,
            script,
            is_unisex,
            exotic_boost,
            auto_profile,
        );

        let synthesized = synthesize_stem(
            rng,
            syl_range,
            prefer_coda,
            flavor,
            script,
            creativity,
            gender_bias,
            model,
            signature,
        );
        let adapted = adapt_stem_to_flavor(&synthesized, flavor, script, rng);
        let stem = apply_orthographic_euphony(&adapted, script);
        let stem_chars: Vec<char> = stem.chars().collect();
        if stem_chars.len() < 3 || !stem_chars.iter().any(|c| is_vowel_for_script(*c, script)) {
            continue;
        }

        if !passes_anti_splice(&stem, extracted, strict_4gram, !relaxed_anti_splice) {
            continue;
        }

        // For ExoticDouble or ExoticBridge, synthesize a contrasting short second stem dynamically
        let mut second_stem_for_meaning: Option<String> = None;
        if let AffixPlan::ExoticDouble { sep, .. } = &affix_choice {
            let s2_raw = synthesize_stem(
                rng,
                (1, 2),
                gender_bias != StemGenderBias::Feminine,
                flavor,
                script,
                creativity,
                gender_bias,
                model,
                signature,
            );
            let s2 = apply_orthographic_euphony(
                &adapt_stem_to_flavor(&s2_raw, flavor, script, rng),
                script,
            );
            if s2.chars().count() < 3 || s2 == stem {
                continue;
            }
            let mut s2_final = s2.clone();
            if gender_bias == StemGenderBias::Feminine
                && !s2_final
                    .chars()
                    .last()
                    .map(|c| is_vowel_for_script(c, script))
                    .unwrap_or(false)
            {
                s2_final.push(if script == ScriptKind::Latin {
                    'a'
                } else {
                    'а'
                });
            }
            second_stem_for_meaning = Some(s2_final.clone());
            affix_choice = AffixPlan::ExoticDouble {
                sep: *sep,
                second: AlphabetConfig::capitalize_word(&s2_final),
            };
        } else if let AffixPlan::ExoticBridge { bridge, .. } = &affix_choice {
            let s2_raw = synthesize_stem(
                rng,
                (1, 2),
                true,
                flavor,
                script,
                creativity,
                StemGenderBias::Neutral,
                model,
                signature,
            );
            let s2 = apply_orthographic_euphony(
                &adapt_stem_to_flavor(&s2_raw, flavor, script, rng),
                script,
            );
            if s2.chars().count() < 3 || s2 == stem {
                continue;
            }
            second_stem_for_meaning = Some(s2.clone());
            affix_choice = AffixPlan::ExoticBridge {
                bridge: bridge.clone(),
                second: AlphabetConfig::capitalize_word(&s2),
            };
        }

        if !relaxed_anti_splice && !column_roots.insert(stem.clone()) {
            continue;
        }

        let shaped = shape_item(&stem, &affix_choice, flavor, script, alphabet);
        let final_name = apply_orthographic_euphony_preserving_case(&shaped, script);
        let norm_final = AlphabetConfig::normalize_word(&final_name);

        if extracted.forbidden_exact.contains(&norm_final) {
            continue;
        }
        if !passes_anti_splice(&norm_final, extracted, strict_4gram, false) {
            continue;
        }

        // Gender dimorphism guard for non-unisex MaleName / FemaleName
        if !relaxed_anti_splice {
            if category == NameCategory::MaleName && !is_unisex && ends_feminine_like(&norm_final) {
                continue;
            }
            if category == NameCategory::FemaleName
                && !is_unisex
                && ends_harsh_masculine_like(&norm_final, script)
            {
                continue;
            }
        }

        let p3: String = norm_final
            .chars()
            .filter(|c| c.is_alphabetic())
            .take(3)
            .collect();
        if !relaxed_anti_splice
            && p3.chars().count() == 3
            && *prefix3_counts.get(&p3).unwrap_or(&0) >= 2
        {
            continue;
        }

        if !global_used_names.insert(norm_final) {
            continue;
        }
        *prefix3_counts.entry(p3).or_insert(0) += 1;

        let resolved_cat = resolve_item_category(category, place_subkind, &affix_choice);
        let gender_tag = is_unisex.then(|| "унисекс".to_string());

        let mut meaning = compose_item_meaning(
            &stem,
            second_stem_for_meaning.as_deref(),
            &affix_choice,
            resolved_cat,
            flavor,
            is_unisex,
            items.len(),
            true,
        );
        if !used_meanings.insert(meaning.clone()) {
            for alt_shift in 1..=8 {
                let alt = compose_item_meaning(
                    &stem,
                    second_stem_for_meaning.as_deref(),
                    &affix_choice,
                    resolved_cat,
                    flavor,
                    is_unisex,
                    items.len() + alt_shift,
                    false,
                );
                if used_meanings.insert(alt.clone()) {
                    meaning = alt;
                    break;
                }
            }
        }

        items.push(GeneratedItem {
            name: final_name,
            root: AlphabetConfig::capitalize_word(&stem),
            category: resolved_cat,
            language_id: format!("flavor:{}", flavor.slug()),
            meaning,
            gender_tag,
        });
    }

    if items.is_empty() {
        return Err(OnomasticonError::GenerationExhausted);
    }

    Ok(items)
}

fn is_unisex_slot(idx: usize, count: usize) -> bool {
    if count >= 6 {
        (idx + 1).is_multiple_of(5)
    } else if count >= 4 {
        idx == count - 1
    } else {
        false
    }
}

fn ends_feminine_like(word_lower: &str) -> bool {
    const FEM_ENDINGS: &[&str] = &[
        "а", "я", "ия", "ея", "елла", "ора", "ина", "a", "ia", "ea", "ella",
    ];
    FEM_ENDINGS.iter().any(|e| word_lower.ends_with(e))
}

fn ends_harsh_masculine_like(word_lower: &str, script: ScriptKind) -> bool {
    let last = match word_lower.chars().last() {
        Some(c) => c,
        None => return false,
    };
    if is_vowel_for_script(last, script) {
        return false;
    }
    // Allowed soft/cultural consonant-final female endings (e.g. -эль, -дис, -хильд, -нур, -гюль, -wen, -iel)
    const ALLOWED_FEM_CONS: &[&str] = &[
        "ь",
        "дис",
        "хильд",
        "борг",
        "нур",
        "гюль",
        "гуль",
        "жан",
        "ай",
        "вен",
        "лин",
        "hild",
        "dis",
        "borg",
        "nur",
        "gul",
        "jan",
        "ay",
        "wen",
        "lyn",
        "iel",
        "el",
    ];
    !ALLOWED_FEM_CONS.iter().any(|e| word_lower.ends_with(e))
}

fn passes_anti_splice(
    candidate: &str,
    extracted: &ExtractedCorpus,
    forbid_4grams: bool,
    forbid_5grams: bool,
) -> bool {
    let norm = AlphabetConfig::normalize_word(candidate);
    if extracted.forbidden_exact.contains(&norm) {
        return false;
    }

    let alpha_chars: Vec<char> = norm.chars().filter(|c| c.is_alphabetic()).collect();
    if forbid_4grams && alpha_chars.len() >= 4 {
        for w in alpha_chars.windows(4) {
            let chunk: String = w.iter().collect();
            if extracted.forbidden_4grams.contains(&chunk) {
                return false;
            }
        }
    }
    if forbid_5grams && alpha_chars.len() >= 5 {
        for w in alpha_chars.windows(5) {
            let chunk: String = w.iter().collect();
            if extracted.forbidden_5grams.contains(&chunk) {
                return false;
            }
        }
    }

    true
}

#[allow(clippy::too_many_arguments)]
fn synthesize_stem<R: Rng>(
    rng: &mut R,
    syl_range: (usize, usize),
    prefer_coda: bool,
    flavor: StyleFlavor,
    script: ScriptKind,
    creativity: f64,
    gender_bias: StemGenderBias,
    model: &FlavorModel,
    signature: &UserPhoneticSignature,
) -> String {
    let min_syl = syl_range.0.max(1);
    let max_syl = syl_range.1.max(min_syl);
    let num_syl = if min_syl == max_syl {
        min_syl
    } else {
        rng.gen_range(min_syl..=max_syl)
    };

    let user_ratio = if signature.stem_count == 0 {
        0.0
    } else if flavor == StyleFlavor::Auto {
        (0.88 - creativity * 0.16).clamp(0.70, 0.90)
    } else {
        let n = signature.stem_count as f64;
        (n / (n + 2.0)).clamp(0.55, 0.85) * (1.0 - creativity * 0.40)
    };
    let flavor_ratio = 1.0 - user_ratio;
    let temp = 0.72 + creativity * 0.65;

    let mut onset_weights =
        blend_tables(&model.onsets, &signature.onsets, flavor_ratio, user_ratio);
    let mut medial_weights =
        blend_tables(&model.medials, &signature.medials, flavor_ratio, user_ratio);
    let mut coda_weights = blend_tables(&model.codas, &signature.codas, flavor_ratio, user_ratio);

    apply_gender_bias_to_consonants(&mut onset_weights, gender_bias, false);
    apply_gender_bias_to_consonants(&mut medial_weights, gender_bias, true);
    apply_gender_bias_to_consonants(&mut coda_weights, gender_bias, false);

    let v_start_prob =
        model.vowel_start_prob * flavor_ratio + signature.vowel_start_rate * user_ratio;

    let mut out = String::new();
    let mut front_harmony = rng.gen_bool(0.38);
    let mut prev_vowel = if script == ScriptKind::Latin {
        "a".to_string()
    } else {
        "а".to_string()
    };

    let motif_prob = if signature.syllable_motifs.is_empty() {
        0.0
    } else if flavor == StyleFlavor::Auto {
        (0.78 - creativity * 0.25).clamp(0.45, 0.85)
    } else {
        0.68 * (1.0 - creativity * 0.35)
    };

    let mut remaining_syl_start = 1;
    if rng.gen_bool(motif_prob.clamp(0.0, 0.85)) {
        if let Some(motif) = sample_table(rng, &signature.syllable_motifs, temp) {
            out.push_str(&motif);
            if let Some(last_v) = motif
                .chars()
                .rev()
                .find(|c| is_vowel_for_script(*c, script))
            {
                prev_vowel = last_v.to_string();
                if model.harmony == VowelHarmony::TurkicFrontBack {
                    front_harmony = matches!(prev_vowel.as_str(), "е" | "и" | "ю" | "e" | "i");
                }
            }
            let motif_ends_in_cons = motif
                .chars()
                .last()
                .map(|c| !is_vowel_for_script(c, script))
                .unwrap_or(false);
            if motif_ends_in_cons && num_syl >= 2 {
                let base_nuclei = if model.harmony == VowelHarmony::TurkicFrontBack {
                    if front_harmony {
                        &model.nuclei_front
                    } else {
                        &model.nuclei_back
                    }
                } else {
                    &model.nuclei_back
                };
                let mut blended_nuclei =
                    blend_tables(base_nuclei, &signature.nuclei, flavor_ratio, user_ratio);
                apply_gender_bias_to_vowels(&mut blended_nuclei, gender_bias);
                let next_v =
                    sample_table(rng, &blended_nuclei, temp).unwrap_or_else(|| prev_vowel.clone());
                out.push_str(&next_v);
                prev_vowel = next_v;
                remaining_syl_start = 2;
            }
        }
    }

    if out.is_empty() {
        if !rng.gen_bool(v_start_prob.clamp(0.05, 0.45)) {
            if let Some(onset) = sample_table(rng, &onset_weights, temp) {
                out.push_str(&onset);
            }
        }

        let first_nuclei_base = if model.harmony == VowelHarmony::TurkicFrontBack && front_harmony {
            &model.nuclei_front
        } else {
            &model.nuclei_back
        };
        let mut first_nuclei = blend_tables(
            first_nuclei_base,
            &signature.nuclei,
            flavor_ratio,
            user_ratio,
        );
        apply_gender_bias_to_vowels(&mut first_nuclei, gender_bias);

        let v0 = sample_table(rng, &first_nuclei, temp).unwrap_or_else(|| prev_vowel.clone());
        if model.harmony == VowelHarmony::TurkicFrontBack {
            front_harmony = matches!(v0.as_str(), "е" | "и" | "ю" | "e" | "i");
        }
        out.push_str(&v0);
        prev_vowel = v0;
    }

    for _ in remaining_syl_start..num_syl {
        let med = sample_non_repeating_consonant(rng, &medial_weights, &out, temp);
        out.push_str(&med);

        let base_nuclei = if model.harmony == VowelHarmony::TurkicFrontBack {
            if front_harmony {
                &model.nuclei_front
            } else {
                &model.nuclei_back
            }
        } else {
            &model.nuclei_back
        };
        let mut blended_nuclei =
            blend_tables(base_nuclei, &signature.nuclei, flavor_ratio, user_ratio);
        apply_gender_bias_to_vowels(&mut blended_nuclei, gender_bias);

        let mut next_v =
            sample_table(rng, &blended_nuclei, temp).unwrap_or_else(|| prev_vowel.clone());
        if model.harmony == VowelHarmony::MelodicOpen && next_v == prev_vowel && rng.gen_bool(0.65)
        {
            if let Some(alt) = sample_table(rng, &blended_nuclei, temp * 1.15) {
                next_v = alt;
            }
        }
        out.push_str(&next_v);
        prev_vowel = next_v;
    }

    let ends_in_vowel = out
        .chars()
        .last()
        .map(|c| is_vowel_for_script(c, script))
        .unwrap_or(true);

    let coda_p = match gender_bias {
        StemGenderBias::Masculine => 0.96,
        _ if prefer_coda => 0.92,
        StemGenderBias::Feminine => 0.72,
        _ => (model.coda_prob * flavor_ratio + signature.coda_rate * user_ratio).clamp(0.45, 0.90),
    };
    if ends_in_vowel && rng.gen_bool(coda_p) {
        let coda = sample_non_repeating_consonant(rng, &coda_weights, &out, temp);
        out.push_str(&coda);
    }

    out
}

fn apply_gender_bias_to_consonants(
    weights: &mut BTreeMap<String, f64>,
    bias: StemGenderBias,
    is_medial: bool,
) {
    if bias == StemGenderBias::Neutral {
        return;
    }
    for (unit, w) in weights.iter_mut() {
        let len = unit.chars().count();
        let has_sonorant = unit.chars().any(|c| "лмнйвсlmnvs".contains(c));
        let has_hard = unit.chars().any(|c| "кдтгбхрзkdgtbxrz".contains(c));

        match bias {
            StemGenderBias::Masculine => {
                if has_hard {
                    *w *= 1.28;
                }
            }
            StemGenderBias::Feminine => {
                if has_sonorant {
                    *w *= 1.38;
                }
                if is_medial && len >= 2 && !has_sonorant {
                    // Soften heavy non-sonorant clusters in feminine stems
                    *w *= 0.35;
                }
            }
            StemGenderBias::Unisex => {
                if unit.chars().any(|c| "лнрсйlnrs".contains(c)) {
                    *w *= 1.35;
                }
            }
            StemGenderBias::Neutral => {}
        }
    }
}

fn apply_gender_bias_to_vowels(weights: &mut BTreeMap<String, f64>, bias: StemGenderBias) {
    match bias {
        StemGenderBias::Feminine => {
            for (v, w) in weights.iter_mut() {
                if matches!(v.as_str(), "а" | "и" | "е" | "я" | "a" | "i" | "e") {
                    *w *= 1.30;
                }
            }
        }
        StemGenderBias::Masculine => {
            for (v, w) in weights.iter_mut() {
                if matches!(v.as_str(), "о" | "у" | "а" | "o" | "u" | "a") {
                    *w *= 1.20;
                }
            }
        }
        _ => {}
    }
}

fn sample_non_repeating_consonant<R: Rng>(
    rng: &mut R,
    weights: &BTreeMap<String, f64>,
    current: &str,
    temp: f64,
) -> String {
    let last_char = current.chars().last();
    for _ in 0..6 {
        if let Some(cand) = sample_table(rng, weights, temp) {
            let first_char = cand.chars().next();
            if first_char != last_char {
                return cand;
            }
        }
    }
    sample_table(rng, weights, temp).unwrap_or_default()
}

fn blend_tables(
    flavor_tbl: &BTreeMap<String, f64>,
    user_tbl: &BTreeMap<String, f64>,
    flavor_ratio: f64,
    user_ratio: f64,
) -> BTreeMap<String, f64> {
    let flavor_sum: f64 = flavor_tbl.values().sum::<f64>().max(1e-6);
    let user_sum: f64 = user_tbl.values().sum::<f64>();

    let mut out = BTreeMap::new();
    for (k, &v) in flavor_tbl {
        *out.entry(k.clone()).or_insert(0.0) += (v / flavor_sum) * flavor_ratio;
    }
    if user_sum > 0.0 && user_ratio > 0.0 {
        for (k, &v) in user_tbl {
            if k.chars().count() <= 2 {
                *out.entry(k.clone()).or_insert(0.0) += (v / user_sum) * user_ratio;
            }
        }
    }
    out
}

fn sample_table<R: Rng>(
    rng: &mut R,
    map: &BTreeMap<String, f64>,
    temperature: f64,
) -> Option<String> {
    if map.is_empty() {
        return None;
    }
    let inv_t = 1.0 / temperature.clamp(0.25, 2.2);
    let mut items = Vec::with_capacity(map.len());
    let mut total = 0.0_f64;

    for (k, &w) in map {
        let scaled = if w > 0.0 { w.powf(inv_t) } else { 0.0 };
        total += scaled;
        items.push((k, scaled));
    }

    if total <= 0.0 || !total.is_finite() {
        let idx = rng.gen_range(0..items.len());
        return Some(items[idx].0.clone());
    }

    let mut roll = rng.gen_range(0.0..total);
    for (k, w) in &items {
        roll -= *w;
        if roll <= 0.0 {
            return Some((*k).clone());
        }
    }
    items.last().map(|(k, _)| (*k).clone())
}

// ---------------------------------------------------------------------------
// 5. Category Shaping, Exotic Structures & Orthographic Euphony
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum AffixPlan {
    Bare,
    Suffix(String),
    Prefix(String),
    SibilantAwareSlavicSurname,
    ExoticDouble {
        sep: char,
        second: String,
    },
    ExoticBridge {
        bridge: String,
        second: String,
    },
    PlaceKind {
        subkind: NameCategory,
        prefix: Option<String>,
        suffix: Option<String>,
    },
}

fn exotic_probability(
    flavor: StyleFlavor,
    exotic_boost: bool,
    auto_profile: Option<&AutoConlangProfile>,
) -> f64 {
    if exotic_boost {
        return 0.62;
    }
    match flavor {
        StyleFlavor::Grimdark | StyleFlavor::Arcane | StyleFlavor::Eastern => 0.30,
        StyleFlavor::Steppe | StyleFlavor::HighFantasy | StyleFlavor::Dwarven => 0.25,
        StyleFlavor::Auto => {
            if auto_profile.map(|p| p.has_exotic_markers).unwrap_or(false) {
                0.34
            } else {
                0.18
            }
        }
        _ => 0.10,
    }
}

#[allow(clippy::too_many_arguments)]
fn choose_shape_plan<R: Rng>(
    rng: &mut R,
    category: NameCategory,
    place_subkind: PlaceSubkind,
    flavor: StyleFlavor,
    script: ScriptKind,
    is_unisex: bool,
    exotic_boost: bool,
    auto_profile: Option<&AutoConlangProfile>,
) -> ((usize, usize), bool, AffixPlan) {
    let exotic_p = exotic_probability(flavor, exotic_boost, auto_profile);

    // Unisex exceptions across MaleName and FemaleName
    if is_unisex {
        if rng.gen_bool(exotic_p.max(0.24)) {
            let sep = pick_exotic_sep(rng, flavor, script, exotic_boost);
            return (
                (1, 2),
                true,
                AffixPlan::ExoticDouble {
                    sep,
                    second: String::new(),
                },
            );
        }
        if let Some(auto) = auto_profile {
            let suf = auto.unisex_endings.choose(rng).cloned().unwrap_or_else(|| {
                if script == ScriptKind::Latin {
                    "-el".into()
                } else {
                    "-эль".into()
                }
            });
            return ((1, 2), true, AffixPlan::Suffix(suf));
        }
        let suf = (*unisex_suffixes(flavor, script)
            .choose(rng)
            .unwrap_or(&"-эль"))
        .to_string();
        return ((1, 2), true, AffixPlan::Suffix(suf));
    }

    match category {
        NameCategory::MaleName => {
            if rng.gen_bool(exotic_p) {
                let sep = pick_exotic_sep(rng, flavor, script, exotic_boost);
                return (
                    (1, 2),
                    true,
                    AffixPlan::ExoticDouble {
                        sep,
                        second: String::new(),
                    },
                );
            }
            if rng.gen_bool(0.56) {
                ((2, 3), true, AffixPlan::Bare)
            } else if let Some(auto) = auto_profile {
                let suf = auto.male_endings.choose(rng).cloned().unwrap_or_else(|| {
                    if script == ScriptKind::Latin {
                        "-ar".into()
                    } else {
                        "-ар".into()
                    }
                });
                ((1, 2), true, AffixPlan::Suffix(suf))
            } else {
                let list = male_suffixes(flavor, script);
                let suf = (*list.choose(rng).unwrap_or(&"")).to_string();
                ((1, 2), true, AffixPlan::Suffix(suf))
            }
        }
        NameCategory::FemaleName => {
            if rng.gen_bool(exotic_p * 0.85) {
                let sep = pick_exotic_sep(rng, flavor, script, exotic_boost);
                return (
                    (1, 2),
                    true,
                    AffixPlan::ExoticDouble {
                        sep,
                        second: String::new(),
                    },
                );
            }
            if let Some(auto) = auto_profile {
                let suf = auto.female_endings.choose(rng).cloned().unwrap_or_else(|| {
                    if script == ScriptKind::Latin {
                        "-a".into()
                    } else {
                        "-а".into()
                    }
                });
                ((1, 2), true, AffixPlan::Suffix(suf))
            } else {
                let list = female_suffixes(flavor, script);
                let suf = (*list.choose(rng).unwrap_or(&"-а")).to_string();
                ((1, 2), true, AffixPlan::Suffix(suf))
            }
        }
        NameCategory::Surname => {
            if rng.gen_bool(exotic_p) {
                if let Some(bridge) = pick_surname_bridge(rng, flavor, script) {
                    return (
                        (1, 2),
                        true,
                        AffixPlan::ExoticBridge {
                            bridge,
                            second: String::new(),
                        },
                    );
                }
                let sep = pick_exotic_sep(rng, flavor, script, exotic_boost);
                return (
                    (1, 2),
                    true,
                    AffixPlan::ExoticDouble {
                        sep,
                        second: String::new(),
                    },
                );
            }
            if let Some(auto) = auto_profile {
                if !auto.clan_prefixes.is_empty() && rng.gen_bool(0.32) {
                    let p = auto.clan_prefixes.choose(rng).cloned().unwrap();
                    return ((2, 2), true, AffixPlan::Prefix(p));
                }
                let s = auto.clan_suffixes.choose(rng).cloned().unwrap_or_else(|| {
                    if script == ScriptKind::Latin {
                        "-en".into()
                    } else {
                        "-ан".into()
                    }
                });
                return ((1, 2), true, AffixPlan::Suffix(s));
            }
            if flavor == StyleFlavor::Slavic && script == ScriptKind::Cyrillic && rng.gen_bool(0.75)
            {
                return ((1, 2), true, AffixPlan::SibilantAwareSlavicSurname);
            }
            let (prefs, sufs, pref_prob) = surname_affixes(flavor, script);
            if !prefs.is_empty() && rng.gen_bool(pref_prob) {
                let p = (*prefs.choose(rng).unwrap_or(&"")).to_string();
                ((2, 2), true, AffixPlan::Prefix(p))
            } else {
                let s = (*sufs.choose(rng).unwrap_or(&"")).to_string();
                ((1, 2), true, AffixPlan::Suffix(s))
            }
        }
        _ => {
            let effective_cat = match place_subkind {
                PlaceSubkind::Settlement => NameCategory::Settlement,
                PlaceSubkind::Hydrology => NameCategory::Hydrology,
                PlaceSubkind::Region => NameCategory::Region,
                PlaceSubkind::All => {
                    let roll = rng.gen_range(0..100);
                    if roll < 52 {
                        NameCategory::Settlement
                    } else if roll < 76 {
                        NameCategory::Hydrology
                    } else {
                        NameCategory::Region
                    }
                }
            };

            if rng.gen_bool(exotic_p) {
                if let Some(bridge) = pick_place_bridge(rng, flavor, effective_cat, script) {
                    return (
                        (1, 2),
                        true,
                        AffixPlan::ExoticBridge {
                            bridge,
                            second: String::new(),
                        },
                    );
                }
                let sep = pick_exotic_sep(rng, flavor, script, exotic_boost);
                return (
                    (1, 2),
                    true,
                    AffixPlan::ExoticDouble {
                        sep,
                        second: String::new(),
                    },
                );
            }

            if let Some(auto) = auto_profile {
                let roll: f64 = rng.gen();
                if roll < 0.25 {
                    return (
                        (2, 3),
                        rng.gen_bool(0.65),
                        AffixPlan::PlaceKind {
                            subkind: effective_cat,
                            prefix: None,
                            suffix: None,
                        },
                    );
                } else if !auto.place_prefixes.is_empty() && roll < 0.45 {
                    let p = auto.place_prefixes.choose(rng).cloned().unwrap();
                    return (
                        (2, 2),
                        true,
                        AffixPlan::PlaceKind {
                            subkind: effective_cat,
                            prefix: Some(p),
                            suffix: None,
                        },
                    );
                } else {
                    let s = auto.place_suffixes.choose(rng).cloned().unwrap_or_else(|| {
                        if script == ScriptKind::Latin {
                            "-dor".into()
                        } else {
                            "-дор".into()
                        }
                    });
                    return (
                        (1, 2),
                        true,
                        AffixPlan::PlaceKind {
                            subkind: effective_cat,
                            prefix: None,
                            suffix: Some(s),
                        },
                    );
                }
            }

            let (prefs, sufs, bare_prob) = place_affixes(flavor, effective_cat, script);
            let roll: f64 = rng.gen();
            if roll < bare_prob {
                (
                    (2, 3),
                    rng.gen_bool(0.65),
                    AffixPlan::PlaceKind {
                        subkind: effective_cat,
                        prefix: None,
                        suffix: None,
                    },
                )
            } else if !prefs.is_empty() && rng.gen_bool(0.26) {
                let p = (*prefs.choose(rng).unwrap_or(&"")).to_string();
                (
                    (2, 2),
                    true,
                    AffixPlan::PlaceKind {
                        subkind: effective_cat,
                        prefix: Some(p),
                        suffix: None,
                    },
                )
            } else {
                let s = (*sufs.choose(rng).unwrap_or(&"")).to_string();
                (
                    (1, 2),
                    true,
                    AffixPlan::PlaceKind {
                        subkind: effective_cat,
                        prefix: None,
                        suffix: Some(s),
                    },
                )
            }
        }
    }
}

fn pick_exotic_sep<R: Rng>(
    rng: &mut R,
    flavor: StyleFlavor,
    script: ScriptKind,
    exotic_boost: bool,
) -> char {
    match (flavor, script) {
        (StyleFlavor::Grimdark | StyleFlavor::Arcane, _) if rng.gen_bool(0.45) => '\'',
        (StyleFlavor::HighFantasy, ScriptKind::Cyrillic) if rng.gen_bool(0.30) => '\'',
        (StyleFlavor::Western, ScriptKind::Latin) if !exotic_boost => '-',
        _ => '-',
    }
}

fn pick_surname_bridge<R: Rng>(
    rng: &mut R,
    flavor: StyleFlavor,
    script: ScriptKind,
) -> Option<String> {
    let options: &[&str] = match (flavor, script) {
        (StyleFlavor::Eastern, ScriptKind::Cyrillic) => &["-и-", "-ад-"],
        (StyleFlavor::Western, ScriptKind::Cyrillic) => &["-де-", "-фон-"],
        (StyleFlavor::Mediterranean, ScriptKind::Cyrillic) => &["-ди-", "-дель-"],
        (StyleFlavor::Eastern, ScriptKind::Latin) => &["-al-", "-ad-"],
        (StyleFlavor::Western, ScriptKind::Latin) => &["-de-", "-von-"],
        (StyleFlavor::Mediterranean, ScriptKind::Latin) => &["-di-", "-del-"],
        _ => return None,
    };
    options.choose(rng).map(|s| (*s).to_string())
}

fn pick_place_bridge<R: Rng>(
    rng: &mut R,
    flavor: StyleFlavor,
    cat: NameCategory,
    script: ScriptKind,
) -> Option<String> {
    let options: &[&str] = match (flavor, cat, script) {
        (StyleFlavor::Eastern, _, ScriptKind::Cyrillic) => &["-и-", "-ад-"],
        (StyleFlavor::Slavic, NameCategory::Settlement, ScriptKind::Cyrillic) => &["-на-"],
        (StyleFlavor::Western, NameCategory::Settlement, ScriptKind::Cyrillic) => {
            &["-он-", "-сюр-"]
        }
        (StyleFlavor::Western, NameCategory::Settlement, ScriptKind::Latin) => &["-on-", "-upon-"],
        (StyleFlavor::Eastern, _, ScriptKind::Latin) => &["-i-", "-ad-"],
        _ => return None,
    };
    options.choose(rng).map(|s| (*s).to_string())
}

fn shape_item(
    stem: &str,
    plan: &AffixPlan,
    flavor: StyleFlavor,
    script: ScriptKind,
    alphabet: &AlphabetConfig,
) -> String {
    let morph = MorphologyConfig::default();
    let conn = match (flavor, script) {
        (StyleFlavor::Mediterranean | StyleFlavor::Arcane, ScriptKind::Cyrillic) => Some('и'),
        (StyleFlavor::Mediterranean | StyleFlavor::Arcane, ScriptKind::Latin) => Some('i'),
        (_, ScriptKind::Cyrillic) => Some('о'),
        (_, ScriptKind::Latin) => Some('o'),
    };

    match plan {
        AffixPlan::Bare => AlphabetConfig::capitalize_word(stem),
        AffixPlan::Suffix(suf) => {
            MorphologyBuilder::join_stem_and_suffix(stem, suf, alphabet, &morph, conn)
        }
        AffixPlan::Prefix(pref) => {
            let cap = AlphabetConfig::capitalize_word(stem);
            MorphologyBuilder::join_prefix_and_base(pref, &cap, alphabet, &morph)
        }
        AffixPlan::SibilantAwareSlavicSurname => {
            let last = stem.chars().last().unwrap_or('н');
            let suf = if matches!(last, 'ж' | 'ш' | 'ч' | 'щ' | 'ц') {
                "-ев"
            } else if matches!(last, 'н' | 'р' | 'л' | 'т' | 'д') {
                "-ов"
            } else {
                "-ин"
            };
            MorphologyBuilder::join_stem_and_suffix(stem, suf, alphabet, &morph, None)
        }
        AffixPlan::ExoticDouble { sep, second } => {
            format!("{}{}{}", AlphabetConfig::capitalize_word(stem), sep, second)
        }
        AffixPlan::ExoticBridge { bridge, second } => {
            format!(
                "{}{}{}",
                AlphabetConfig::capitalize_word(stem),
                bridge,
                second
            )
        }
        AffixPlan::PlaceKind {
            prefix: Some(pref), ..
        } => {
            let cap = AlphabetConfig::capitalize_word(stem);
            MorphologyBuilder::join_prefix_and_base(pref, &cap, alphabet, &morph)
        }
        AffixPlan::PlaceKind {
            suffix: Some(suf), ..
        } => MorphologyBuilder::join_stem_and_suffix(stem, suf, alphabet, &morph, conn),
        AffixPlan::PlaceKind { .. } => AlphabetConfig::capitalize_word(stem),
    }
}

fn resolve_item_category(
    requested: NameCategory,
    place_subkind: PlaceSubkind,
    plan: &AffixPlan,
) -> NameCategory {
    match plan {
        AffixPlan::PlaceKind { subkind, .. } => *subkind,
        _ => match requested {
            NameCategory::Settlement | NameCategory::Hydrology | NameCategory::Region => {
                match place_subkind {
                    PlaceSubkind::Hydrology => NameCategory::Hydrology,
                    PlaceSubkind::Region => NameCategory::Region,
                    _ => NameCategory::Settlement,
                }
            }
            other => other,
        },
    }
}

fn unisex_suffixes(flavor: StyleFlavor, script: ScriptKind) -> &'static [&'static str] {
    match (flavor, script) {
        (StyleFlavor::Slavic, ScriptKind::Cyrillic) => &["-слав", "-мир", "-ень", "-ля", "-ша"],
        (StyleFlavor::Eastern, ScriptKind::Cyrillic) => &["-нур", "-джан", "-шах", "-и", "-фар"],
        (StyleFlavor::Steppe, ScriptKind::Cyrillic) => &["-жан", "-нур", "-тай", "-ай", "-су"],
        (StyleFlavor::Nordic, ScriptKind::Cyrillic) => &["-рун", "-инг", "-ли", "-сиг"],
        (StyleFlavor::Dwarven, ScriptKind::Cyrillic) => &["-рин", "-ди", "-таль", "-ин"],
        (StyleFlavor::Grimdark, ScriptKind::Cyrillic) => &["-зул", "-мор", "-никс", "-аш"],
        (StyleFlavor::Arcane, ScriptKind::Cyrillic) => &["-рис", "-эль", "-арис", "-ми", "-кс"],
        (StyleFlavor::HighFantasy, ScriptKind::Cyrillic) => &["-эль", "-лин", "-ри", "-эн", "-иль"],
        (_, ScriptKind::Latin) => &["-el", "-rin", "-ris", "-lan", "-nur", "-mi"],
        (_, ScriptKind::Cyrillic) => &["-эль", "-рин", "-рис", "-лан", "-ми"],
    }
}

fn male_suffixes(flavor: StyleFlavor, script: ScriptKind) -> &'static [&'static str] {
    match (flavor, script) {
        (StyleFlavor::Slavic, ScriptKind::Cyrillic) => {
            &["-мир", "-слав", "-яр", "-дан", "-бор", "-ан", "-ей"]
        }
        (StyleFlavor::Eastern, ScriptKind::Cyrillic) => {
            &["-шах", "-дин", "-яр", "-хан", "-бек", "-ан", "-ур"]
        }
        (StyleFlavor::Western, ScriptKind::Cyrillic) => {
            &["-рик", "-ард", "-альд", "-ан", "-он", "-ерт"]
        }
        (StyleFlavor::Nordic, ScriptKind::Cyrillic) => {
            &["-вальд", "-гар", "-рик", "-мунд", "-вар", "-бьёрн"]
        }
        (StyleFlavor::Steppe, ScriptKind::Cyrillic) => {
            &["-бек", "-хан", "-тай", "-бай", "-жан", "-ар"]
        }
        (StyleFlavor::Mediterranean, ScriptKind::Cyrillic) => {
            &["-иан", "-ий", "-ор", "-андр", "-еон", "-елл"]
        }
        (StyleFlavor::HighFantasy, ScriptKind::Cyrillic) => {
            &["-ион", "-дор", "-дир", "-рон", "-ор", "-ар"]
        }
        (StyleFlavor::Dwarven, ScriptKind::Cyrillic) => {
            &["-ин", "-ор", "-ур", "-грим", "-рик", "-дар", "-бор"]
        }
        (StyleFlavor::Grimdark, ScriptKind::Cyrillic) => {
            &["-зул", "-гар", "-мор", "-кхан", "-рот", "-шар", "-ур"]
        }
        (StyleFlavor::Arcane, ScriptKind::Cyrillic) => {
            &["-ион", "-арис", "-орион", "-теон", "-зар", "-вель"]
        }
        (StyleFlavor::Slavic, ScriptKind::Latin) => {
            &["-mir", "-slav", "-yar", "-dan", "-bor", "-an"]
        }
        (StyleFlavor::Eastern, ScriptKind::Latin) => {
            &["-shah", "-din", "-yar", "-khan", "-an", "-ur"]
        }
        (StyleFlavor::Nordic, ScriptKind::Latin) => {
            &["-vald", "-gar", "-rik", "-mund", "-var", "-bjorn"]
        }
        (StyleFlavor::Steppe, ScriptKind::Latin) => {
            &["-bek", "-khan", "-tay", "-bay", "-jan", "-ar"]
        }
        (StyleFlavor::Mediterranean, ScriptKind::Latin) => {
            &["-ian", "-ius", "-or", "-ander", "-eon", "-ell"]
        }
        (StyleFlavor::HighFantasy, ScriptKind::Latin) => {
            &["-ion", "-dor", "-dir", "-ron", "-or", "-ar"]
        }
        (StyleFlavor::Dwarven, ScriptKind::Latin) => {
            &["-in", "-or", "-ur", "-grim", "-rik", "-dar"]
        }
        (StyleFlavor::Grimdark, ScriptKind::Latin) => {
            &["-zul", "-gar", "-mor", "-khan", "-roth", "-shar"]
        }
        (StyleFlavor::Arcane, ScriptKind::Latin) => {
            &["-ion", "-aris", "-orion", "-theon", "-zar", "-vel"]
        }
        (_, ScriptKind::Latin) => &["-ric", "-ard", "-ald", "-an", "-on", "-ert"],
        (_, ScriptKind::Cyrillic) => &["-мир", "-ан", "-ор", "-ар"],
    }
}

fn female_suffixes(flavor: StyleFlavor, script: ScriptKind) -> &'static [&'static str] {
    match (flavor, script) {
        (StyleFlavor::Slavic, ScriptKind::Cyrillic) => &[
            "-а",
            "-я",
            "-ия",
            "-ина",
            "-слава",
            "-мира",
            "-лада",
            "-яна",
        ],
        (StyleFlavor::Eastern, ScriptKind::Cyrillic) => {
            &["-а", "-ия", "-нур", "-мина", "-зира", "-ана", "-гюль"]
        }
        (StyleFlavor::Western, ScriptKind::Cyrillic) => &[
            "-а",
            "-ия",
            "-елла",
            "-алия",
            "-етта",
            "-инда",
            "-ора",
            "-ена",
        ],
        (StyleFlavor::Nordic, ScriptKind::Cyrillic) => {
            &["-а", "-хильд", "-дис", "-руна", "-рид", "-борг", "-иль"]
        }
        (StyleFlavor::Steppe, ScriptKind::Cyrillic) => {
            &["-гуль", "-жан", "-ай", "-сулу", "-бике", "-ая"]
        }
        (StyleFlavor::Mediterranean, ScriptKind::Cyrillic) => {
            &["-ия", "-ея", "-ина", "-елла", "-иана", "-ора"]
        }
        (StyleFlavor::HighFantasy, ScriptKind::Cyrillic) => {
            &["-иэль", "-вен", "-рия", "-лин", "-ана", "-иа"]
        }
        (StyleFlavor::Dwarven, ScriptKind::Cyrillic) => {
            &["-а", "-дис", "-хильд", "-руна", "-брин", "-ора"]
        }
        (StyleFlavor::Grimdark, ScriptKind::Cyrillic) => {
            &["-шара", "-нага", "-мора", "-зула", "-ира", "-ея"]
        }
        (StyleFlavor::Arcane, ScriptKind::Cyrillic) => {
            &["-ия", "-селеста", "-ария", "-элла", "-лира", "-тея"]
        }
        (StyleFlavor::Slavic, ScriptKind::Latin) => {
            &["-a", "-ya", "-ina", "-slava", "-mira", "-lada", "-yana"]
        }
        (StyleFlavor::Eastern, ScriptKind::Latin) => {
            &["-a", "-iya", "-nur", "-mina", "-zira", "-ana", "-gul"]
        }
        (StyleFlavor::Nordic, ScriptKind::Latin) => {
            &["-a", "-hild", "-dis", "-runa", "-rid", "-borg"]
        }
        (StyleFlavor::Steppe, ScriptKind::Latin) => {
            &["-gul", "-jan", "-ay", "-sulu", "-bike", "-aya"]
        }
        (StyleFlavor::Mediterranean, ScriptKind::Latin) => {
            &["-ia", "-ea", "-ina", "-ella", "-iana", "-ora"]
        }
        (StyleFlavor::HighFantasy, ScriptKind::Latin) => {
            &["-iel", "-wen", "-ria", "-lyn", "-ana", "-ia"]
        }
        (StyleFlavor::Dwarven, ScriptKind::Latin) => {
            &["-a", "-dis", "-hild", "-runa", "-bryn", "-ora"]
        }
        (StyleFlavor::Grimdark, ScriptKind::Latin) => {
            &["-shara", "-naga", "-mora", "-zula", "-ira", "-ea"]
        }
        (StyleFlavor::Arcane, ScriptKind::Latin) => {
            &["-ia", "-aria", "-ella", "-lyra", "-thea", "-celesta"]
        }
        (_, ScriptKind::Latin) => &[
            "-a", "-ia", "-ella", "-alia", "-etta", "-inda", "-ora", "-ena",
        ],
        (_, ScriptKind::Cyrillic) => &["-а", "-ия", "-ина", "-ора"],
    }
}

fn surname_affixes(
    flavor: StyleFlavor,
    script: ScriptKind,
) -> (&'static [&'static str], &'static [&'static str], f64) {
    match (flavor, script) {
        (StyleFlavor::Slavic, ScriptKind::Cyrillic) => {
            (&[], &["-ов", "-ев", "-ин", "-ский", "-ович", "-енко"], 0.0)
        }
        (StyleFlavor::Eastern, ScriptKind::Cyrillic) => (
            &["аль-", "ибн "],
            &["-заде", "-и", "-хани", "-пур", "-оглы"],
            0.35,
        ),
        (StyleFlavor::Western, ScriptKind::Cyrillic) => (
            &["ван ", "фон ", "де "],
            &["-сон", "-форд", "-монт", "-вель", "-ман", "-берг"],
            0.32,
        ),
        (StyleFlavor::Nordic, ScriptKind::Cyrillic) => (
            &[],
            &["-ссон", "-сен", "-хольм", "-вальд", "-гард", "-квист"],
            0.0,
        ),
        (StyleFlavor::Steppe, ScriptKind::Cyrillic) => {
            (&[], &["-улы", "-тай", "-беков", "-ханов", "-бай"], 0.0)
        }
        (StyleFlavor::Mediterranean, ScriptKind::Cyrillic) => (
            &["ди ", "дель "],
            &["-ини", "-елло", "-арий", "-енти", "-идис"],
            0.28,
        ),
        (StyleFlavor::HighFantasy, ScriptKind::Cyrillic) => (
            &["дом ", "эл-"],
            &["-вен", "-гард", "-ион", "-дор", "-риэль"],
            0.22,
        ),
        (StyleFlavor::Dwarven, ScriptKind::Cyrillic) => (
            &["Камне-", "Сталь-"],
            &["-сон", "-дар", "-бород", "-молот", "-щит"],
            0.28,
        ),
        (StyleFlavor::Grimdark, ScriptKind::Cyrillic) => (
            &["Зул'", "Мор-", "Кхар'"],
            &["-рот", "-драк", "-морн", "-кхар", "-дарк"],
            0.36,
        ),
        (StyleFlavor::Arcane, ScriptKind::Cyrillic) => (
            &["Валь'", "Арк-", "Соль-"],
            &["-ариус", "-вель", "-некс", "-орион", "-мант"],
            0.34,
        ),
        (StyleFlavor::Slavic, ScriptKind::Latin) => {
            (&[], &["-ov", "-ev", "-in", "-ski", "-ovich", "-enko"], 0.0)
        }
        (StyleFlavor::Eastern, ScriptKind::Latin) => {
            (&["al-", "ibn "], &["-zade", "-i", "-khani", "-pur"], 0.35)
        }
        (StyleFlavor::Nordic, ScriptKind::Latin) => (
            &[],
            &["-sson", "-sen", "-holm", "-vald", "-gard", "-qvist"],
            0.0,
        ),
        (StyleFlavor::Steppe, ScriptKind::Latin) => {
            (&[], &["-uly", "-tay", "-bekov", "-khanov"], 0.0)
        }
        (StyleFlavor::Mediterranean, ScriptKind::Latin) => (
            &["di ", "del "],
            &["-ini", "-ello", "-arius", "-enti"],
            0.28,
        ),
        (StyleFlavor::HighFantasy, ScriptKind::Latin) => {
            (&["el-"], &["-wen", "-gard", "-ion", "-dor", "-riel"], 0.20)
        }
        (StyleFlavor::Dwarven, ScriptKind::Latin) => (
            &["Stone-", "Iron-"],
            &["-son", "-dar", "-beard", "-hammer", "-shield"],
            0.28,
        ),
        (StyleFlavor::Grimdark, ScriptKind::Latin) => (
            &["Zul'", "Mor-", "Khar'"],
            &["-roth", "-drak", "-morn", "-khar"],
            0.36,
        ),
        (StyleFlavor::Arcane, ScriptKind::Latin) => (
            &["Val'", "Arc-", "Sol-"],
            &["-arius", "-vel", "-nex", "-orion"],
            0.34,
        ),
        (_, ScriptKind::Latin) => (
            &["van ", "von ", "de "],
            &["-son", "-ford", "-mont", "-well", "-berg"],
            0.30,
        ),
        (_, ScriptKind::Cyrillic) => (&[], &["-ов", "-ин", "-ский"], 0.0),
    }
}

fn place_affixes(
    flavor: StyleFlavor,
    cat: NameCategory,
    script: ScriptKind,
) -> (&'static [&'static str], &'static [&'static str], f64) {
    match (flavor, cat, script) {
        (StyleFlavor::Slavic, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Ново-", "Бело-", "Усть-"],
            &["-ск", "-град", "-славль", "-поль", "-бор", "-ка"],
            0.20,
        ),
        (StyleFlavor::Slavic, NameCategory::Hydrology, ScriptKind::Cyrillic) => (
            &["Тихий ", "Белый "],
            &["-ва", "-ица", "-вод", "-речье", "-яга"],
            0.20,
        ),
        (StyleFlavor::Slavic, NameCategory::Region, ScriptKind::Cyrillic) => (
            &["Верхнее ", "За"],
            &["-горье", "-край", "-долье", "-лесье", "-ория"],
            0.25,
        ),
        (StyleFlavor::Eastern, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Аль-", "Бендер-"],
            &["-абад", "-кент", "-кала", "-сарай", "-шахр"],
            0.20,
        ),
        (StyleFlavor::Eastern, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&["Нур-"], &["-дарья", "-су", "-руд", "-чай"], 0.25)
        }
        (StyleFlavor::Eastern, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&[], &["-стан", "-таг", "-дашт", "-бад", "-ия"], 0.28)
        }
        (StyleFlavor::Western, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Сент-", "Порт-"],
            &["-бург", "-форд", "-хейвен", "-шир", "-валь"],
            0.18,
        ),
        (StyleFlavor::Western, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&[], &["-брук", "-уотер", "-ривер", "-мер"], 0.25)
        }
        (StyleFlavor::Western, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&[], &["-ленд", "-шир", "-марка", "-долина", "-вэйл"], 0.25)
        }
        (StyleFlavor::Nordic, NameCategory::Settlement, ScriptKind::Cyrillic) => {
            (&[], &["-хейм", "-вик", "-хольм", "-гард", "-стад"], 0.18)
        }
        (StyleFlavor::Nordic, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&[], &["-фьорд", "-ван", "-эльв", "-мер"], 0.22)
        }
        (StyleFlavor::Nordic, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&[], &["-фьелль", "-марк", "-даль", "-хейм"], 0.22)
        }
        (StyleFlavor::Steppe, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Ак-", "Кара-"],
            &["-орда", "-курган", "-кала", "-балык"],
            0.20,
        ),
        (StyleFlavor::Steppe, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&["Ак-", "Кара-"], &["-су", "-булак", "-куль", "-сай"], 0.20)
        }
        (StyleFlavor::Steppe, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&[], &["-тау", "-дала", "-стан", "-юрт"], 0.24)
        }
        (StyleFlavor::Mediterranean, NameCategory::Settlement, ScriptKind::Cyrillic) => {
            (&[], &["-полис", "-ория", "-ум", "-ия", "-ея"], 0.26)
        }
        (StyleFlavor::Mediterranean, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&[], &["-ис", "-ос", "-маре", "-ия"], 0.30)
        }
        (StyleFlavor::Mediterranean, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&[], &["-ория", "-ика", "-ия", "-монте"], 0.30)
        }
        (StyleFlavor::HighFantasy, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Эль-"],
            &["-лор", "-дор", "-гард", "-хейвен", "-тир"],
            0.26,
        ),
        (StyleFlavor::HighFantasy, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&[], &["-луин", "-ривер", "-мер", "-лин"], 0.28)
        }
        (StyleFlavor::HighFantasy, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&[], &["-валь", "-долье", "-рия", "-дор"], 0.28)
        }
        (StyleFlavor::Dwarven, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Кхазад-", "Дур-"],
            &["-дум", "-гарак", "-холд", "-горн", "-кузня"],
            0.16,
        ),
        (StyleFlavor::Dwarven, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&[], &["-грунд", "-поток", "-руд", "-ключ"], 0.20)
        }
        (StyleFlavor::Dwarven, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&["Под-"], &["-таль", "-глубь", "-хребет", "-камень"], 0.20)
        }
        (StyleFlavor::Grimdark, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Мор-", "Нар-", "Зул-"],
            &["-горот", "-дум", "-гул", "-карат"],
            0.18,
        ),
        (StyleFlavor::Grimdark, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&["Чёрный "], &["-мор", "-сток", "-омут", "-иг"], 0.22)
        }
        (StyleFlavor::Grimdark, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&["Мор-"], &["-пустошь", "-пепел", "-рок", "-мрак"], 0.22)
        }
        (StyleFlavor::Arcane, NameCategory::Settlement, ScriptKind::Cyrillic) => (
            &["Арк-", "Соль-", "Этер-"],
            &["-санктум", "-орион", "-нексус", "-полис"],
            0.22,
        ),
        (StyleFlavor::Arcane, NameCategory::Hydrology, ScriptKind::Cyrillic) => {
            (&["Астра-"], &["-луин", "-поток", "-эфир", "-ис"], 0.24)
        }
        (StyleFlavor::Arcane, NameCategory::Region, ScriptKind::Cyrillic) => {
            (&["Этер-"], &["-сфера", "-престол", "-ория", "-край"], 0.24)
        }
        // Latin variants
        (StyleFlavor::Slavic, _, ScriptKind::Latin) => (
            &["Novo-", "Belo-"],
            &["-grad", "-sk", "-slavl", "-bor", "-ia"],
            0.22,
        ),
        (StyleFlavor::Eastern, _, ScriptKind::Latin) => (
            &["Al-", "Bandar-"],
            &["-abad", "-kent", "-qala", "-saray", "-stan"],
            0.22,
        ),
        (StyleFlavor::Nordic, _, ScriptKind::Latin) => (
            &[],
            &["-heim", "-vik", "-holm", "-gard", "-fjord", "-fell"],
            0.20,
        ),
        (StyleFlavor::Steppe, _, ScriptKind::Latin) => (
            &["Aq-", "Qara-"],
            &["-orda", "-tau", "-su", "-bulak", "-stan"],
            0.22,
        ),
        (StyleFlavor::Mediterranean, _, ScriptKind::Latin) => {
            (&[], &["-polis", "-oria", "-um", "-ia", "-mare"], 0.28)
        }
        (StyleFlavor::HighFantasy, _, ScriptKind::Latin) => (
            &["El-"],
            &["-lor", "-dor", "-garde", "-haven", "-tir", "-vale"],
            0.28,
        ),
        (StyleFlavor::Dwarven, _, ScriptKind::Latin) => (
            &["Khazad-", "Dur-"],
            &["-dum", "-hold", "-forge", "-delve", "-peak"],
            0.18,
        ),
        (StyleFlavor::Grimdark, _, ScriptKind::Latin) => (
            &["Mor-", "Nar-", "Zul-"],
            &["-goroth", "-gul", "-spire", "-blight"],
            0.18,
        ),
        (StyleFlavor::Arcane, _, ScriptKind::Latin) => (
            &["Arc-", "Sol-", "Aether-"],
            &["-sanctum", "-orion", "-nexus", "-polis"],
            0.22,
        ),
        (_, NameCategory::Hydrology, ScriptKind::Latin) => {
            (&["Silver "], &["-brook", "-mere", "-wash", "-river"], 0.25)
        }
        (_, NameCategory::Region, ScriptKind::Latin) => {
            (&["North "], &["-shire", "-vale", "-march", "-reach"], 0.25)
        }
        (_, _, ScriptKind::Latin) => (
            &["Port ", "Saint-"],
            &["-burg", "-ford", "-haven", "-shire", "-vale"],
            0.20,
        ),
        (_, _, ScriptKind::Cyrillic) => (&[], &["-дор", "-тир", "-ия"], 0.25),
    }
}

/// Applies Cyrillic/Latin orthographic euphony rules to a lowercase stem.
pub fn apply_orthographic_euphony(word: &str, script: ScriptKind) -> String {
    let mut chars: Vec<char> = AlphabetConfig::normalize_word(word).chars().collect();
    if chars.is_empty() {
        return String::new();
    }

    match script {
        ScriptKind::Cyrillic => {
            let mut out = Vec::with_capacity(chars.len());
            let mut i = 0;
            while i < chars.len() {
                let c = chars[i];
                let next = chars.get(i + 1).copied();

                if c == 'ъ' && i + 1 == chars.len() {
                    i += 1;
                    continue;
                }

                if c == 'й' {
                    if let Some(nv) = next {
                        let fused = match nv {
                            'а' => Some('я'),
                            'у' => Some('ю'),
                            'е' => Some('е'),
                            'и' | 'ы' => Some('и'),
                            _ => None,
                        };
                        if let Some(f) = fused {
                            out.push(f);
                            i += 2;
                            continue;
                        }
                    }
                }

                out.push(c);

                if let Some(nv) = next {
                    let prev_is_cons = is_cyrillic_char(c)
                        && !is_vowel_for_script(c, ScriptKind::Cyrillic)
                        && c != 'ь'
                        && c != 'ъ';
                    if nv == 'ы' && matches!(c, 'ж' | 'ш' | 'ч' | 'щ' | 'г' | 'к' | 'х' | 'ц')
                    {
                        out.push('и');
                        i += 2;
                        continue;
                    }
                    if nv == 'я' && matches!(c, 'ч' | 'щ') {
                        out.push('а');
                        i += 2;
                        continue;
                    }
                    if nv == 'ю' && matches!(c, 'ч' | 'щ') {
                        out.push('у');
                        i += 2;
                        continue;
                    }
                    if nv == 'э' && prev_is_cons {
                        out.push('е');
                        i += 2;
                        continue;
                    }
                }
                i += 1;
            }
            chars = out;
        }
        ScriptKind::Latin => {
            let mut dedup = Vec::with_capacity(chars.len());
            for c in chars {
                let n = dedup.len();
                if n >= 2 && dedup[n - 1] == c && dedup[n - 2] == c {
                    continue;
                }
                dedup.push(c);
            }
            chars = dedup;
        }
    }

    chars.into_iter().collect()
}

fn apply_orthographic_euphony_preserving_case(word: &str, script: ScriptKind) -> String {
    let mut out = String::new();
    let mut seg = String::new();

    for ch in word.chars() {
        if crate::phonology::is_word_separator(ch) {
            if !seg.is_empty() {
                let starts_upper = seg
                    .chars()
                    .next()
                    .map(|c| c.is_uppercase())
                    .unwrap_or(false);
                let clean = apply_orthographic_euphony(&seg, script);
                if starts_upper {
                    out.push_str(&AlphabetConfig::capitalize_word(&clean));
                } else {
                    out.push_str(&clean);
                }
                seg.clear();
            }
            out.push(ch);
        } else {
            seg.push(ch);
        }
    }

    if !seg.is_empty() {
        let starts_upper = seg
            .chars()
            .next()
            .map(|c| c.is_uppercase())
            .unwrap_or(false);
        let clean = apply_orthographic_euphony(&seg, script);
        if starts_upper {
            out.push_str(&AlphabetConfig::capitalize_word(&clean));
        } else {
            out.push_str(&clean);
        }
    }

    out
}

// ---------------------------------------------------------------------------
// 6. Diachronic Flavor Adaptation Lens
// ---------------------------------------------------------------------------

fn adapt_stem_to_flavor<R: Rng>(
    stem: &str,
    flavor: StyleFlavor,
    script: ScriptKind,
    rng: &mut R,
) -> String {
    let chars: Vec<char> = AlphabetConfig::normalize_word(stem).chars().collect();
    if chars.is_empty() {
        return String::new();
    }

    match (flavor, script) {
        (StyleFlavor::Eastern, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for (idx, &ch) in chars.iter().enumerate() {
                match ch {
                    'о' => {
                        if idx == 0 || rng.gen_bool(0.75) {
                            out.push('а');
                        } else {
                            out.push('у');
                        }
                    }
                    'ц' => out.push(if rng.gen_bool(0.6) { 'з' } else { 'с' }),
                    'щ' => out.push('ш'),
                    'ы' => out.push('и'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Eastern, ScriptKind::Latin) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'o' if rng.gen_bool(0.75) => out.push('a'),
                    'w' => out.push('v'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Nordic, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'ж' => out.push('г'),
                    'ч' => out.push('к'),
                    'щ' => {
                        out.push('с');
                        out.push('к');
                    }
                    'ш' if rng.gen_bool(0.45) => {
                        out.push('с');
                        out.push('к');
                    }
                    'з' if rng.gen_bool(0.45) => out.push('р'),
                    other => out.push(other),
                }
            }
            let vowel_count = out
                .iter()
                .filter(|c| is_vowel_for_script(**c, ScriptKind::Cyrillic))
                .count();
            if out.len() >= 4
                && vowel_count >= 2
                && is_vowel_for_script(*out.last().unwrap(), ScriptKind::Cyrillic)
            {
                out.pop();
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Nordic, ScriptKind::Latin) => {
            let mut out = chars;
            let vowel_count = out
                .iter()
                .filter(|c| is_vowel_for_script(**c, ScriptKind::Latin))
                .count();
            if out.len() >= 4
                && vowel_count >= 2
                && is_vowel_for_script(*out.last().unwrap(), ScriptKind::Latin)
            {
                out.pop();
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Dwarven, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'ф' => out.push('б'),
                    'ж' => out.push('г'),
                    'ч' => out.push('к'),
                    'ш' => out.push('х'),
                    'ю' => out.push('у'),
                    'я' => out.push('а'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Grimdark, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'л' if rng.gen_bool(0.35) => out.push('р'),
                    'ю' => out.push('у'),
                    'я' => out.push('а'),
                    'ф' => out.push('х'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Arcane, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'ы' => out.push('и'),
                    'ж' => out.push('з'),
                    'ш' => out.push('с'),
                    'х' => out.push('к'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Western, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'ж' => out.push('г'),
                    'щ' => {
                        out.push('с');
                        out.push('т');
                    }
                    'ы' => out.push('и'),
                    'х' if rng.gen_bool(0.55) => out.push('к'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Steppe, script_kind) => {
            let first_vowel = chars
                .iter()
                .copied()
                .find(|c| is_vowel_for_script(*c, script_kind));
            let is_front = matches!(first_vowel, Some('е' | 'и' | 'ю' | 'я' | 'e' | 'i'));
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                let mapped = match (script_kind, is_front, ch) {
                    (ScriptKind::Cyrillic, true, 'а') => 'е',
                    (ScriptKind::Cyrillic, true, 'о' | 'у' | 'ы') => 'и',
                    (ScriptKind::Cyrillic, false, 'е' | 'я') => 'а',
                    (ScriptKind::Cyrillic, false, 'и') => {
                        if rng.gen_bool(0.45) {
                            'ы'
                        } else {
                            'а'
                        }
                    }
                    (ScriptKind::Cyrillic, false, 'ю') => 'у',
                    (ScriptKind::Cyrillic, _, 'ф') => 'б',
                    (ScriptKind::Cyrillic, _, 'ц') => 'ч',
                    (ScriptKind::Latin, true, 'a' | 'o') => 'e',
                    (ScriptKind::Latin, true, 'u' | 'y') => 'i',
                    (ScriptKind::Latin, false, 'e') => 'a',
                    (ScriptKind::Latin, false, 'i') => 'a',
                    (_, _, other) => other,
                };
                out.push(mapped);
            }
            out.into_iter().collect()
        }
        (StyleFlavor::Mediterranean, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'ы' => out.push('и'),
                    'ш' => out.push('с'),
                    'ж' => out.push('з'),
                    'х' => out.push('к'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        (StyleFlavor::HighFantasy, ScriptKind::Cyrillic) => {
            let mut out = Vec::with_capacity(chars.len());
            for &ch in &chars {
                match ch {
                    'ы' => out.push('и'),
                    'ж' => out.push('л'),
                    'ш' => out.push('с'),
                    'х' => out.push('ф'),
                    'г' if rng.gen_bool(0.35) => out.push('л'),
                    other => out.push(other),
                }
            }
            out.into_iter().collect()
        }
        _ => chars.into_iter().collect(),
    }
}

// ---------------------------------------------------------------------------
// 7. Verified Compositional Onomastic Semantics & Etymology Engine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuGender {
    Masc,
    Fem,
    Neut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AcousticTexture {
    BrightSonorant,
    HeroicRhotic,
    HardPlosive,
    SibilantAspirate,
}

/// Public helper generating an accurate, grammatically agreed etymological meaning for any name/toponym.
pub fn describe_name_meaning(
    full_name: &str,
    root: &str,
    category: NameCategory,
    flavor: StyleFlavor,
    variant_idx: usize,
) -> String {
    let norm_full = AlphabetConfig::normalize_word(full_name);

    // Inspect exotic separators first ('-' or apostrophes)
    for sep in ['-', '\'', '’', 'ʼ'] {
        if let Some((left, right)) = norm_full.split_once(sep) {
            let left_cap = AlphabetConfig::capitalize_word(left);
            let right_cap = AlphabetConfig::capitalize_word(right);
            let canon_sep = if sep == '-' { '-' } else { '\'' };
            let known_pref = format!("{left_cap}{canon_sep}");
            if matches!(
                known_pref.as_str(),
                "Ново-"
                    | "Бело-"
                    | "Усть-"
                    | "Аль-"
                    | "Бендер-"
                    | "Сент-"
                    | "Порт-"
                    | "Ак-"
                    | "Кара-"
                    | "Эль-"
                    | "Кхазад-"
                    | "Дур-"
                    | "Под-"
                    | "Мор-"
                    | "Нар-"
                    | "Зул-"
                    | "Арк-"
                    | "Соль-"
                    | "Этер-"
                    | "Астра-"
                    | "Зул'"
                    | "Кхар'"
                    | "Валь'"
                    | "Novo-"
                    | "Belo-"
                    | "Al-"
                    | "Bandar-"
                    | "Aq-"
                    | "Qara-"
                    | "El-"
                    | "Khazad-"
                    | "Dur-"
                    | "Mor-"
                    | "Nar-"
                    | "Zul-"
                    | "Arc-"
                    | "Sol-"
                    | "Aether-"
                    | "Stone-"
                    | "Iron-"
                    | "Saint-"
                    | "Zul'"
                    | "Khar'"
                    | "Val'"
            ) {
                let (plan_pref, suffix_opt) =
                    detect_prefix_and_suffix(&right_cap, &known_pref, category);
                let plan = match category {
                    NameCategory::Settlement | NameCategory::Hydrology | NameCategory::Region => {
                        AffixPlan::PlaceKind {
                            subkind: category,
                            prefix: Some(plan_pref),
                            suffix: suffix_opt,
                        }
                    }
                    _ => AffixPlan::Prefix(plan_pref),
                };
                return compose_item_meaning(
                    right,
                    None,
                    &plan,
                    category,
                    flavor,
                    false,
                    variant_idx,
                    true,
                );
            }

            // Two-root compound like "Ак-Су" or "Гуль-Мина"
            let (_, suffix_opt) = detect_prefix_and_suffix(&right_cap, "", category);
            if matches!(
                category,
                NameCategory::Settlement | NameCategory::Hydrology | NameCategory::Region
            ) && matches!(right, "су" | "su" | "тау" | "tau" | "кал" | "кала")
            {
                let plan = AffixPlan::PlaceKind {
                    subkind: category,
                    prefix: Some(format!("{left_cap}-")),
                    suffix: Some(format!("-{right}")),
                };
                return compose_item_meaning(
                    left,
                    Some(right),
                    &plan,
                    category,
                    flavor,
                    false,
                    variant_idx,
                    true,
                );
            }
            if suffix_opt.is_none() && left.chars().count() >= 2 && right.chars().count() >= 2 {
                let plan = AffixPlan::ExoticDouble {
                    sep,
                    second: right_cap,
                };
                return compose_item_meaning(
                    left,
                    Some(right),
                    &plan,
                    category,
                    flavor,
                    false,
                    variant_idx,
                    true,
                );
            }
        }
    }

    let (_, suffix_opt) = detect_prefix_and_suffix(&norm_full, "", category);
    let plan = match category {
        NameCategory::MaleName => match suffix_opt {
            Some(s) => AffixPlan::Suffix(s),
            None => AffixPlan::Bare,
        },
        NameCategory::FemaleName => AffixPlan::Suffix(suffix_opt.unwrap_or_else(|| "-а".into())),
        NameCategory::Surname => AffixPlan::Suffix(suffix_opt.unwrap_or_else(|| "-ов".into())),
        NameCategory::Settlement | NameCategory::Hydrology | NameCategory::Region => {
            AffixPlan::PlaceKind {
                subkind: category,
                prefix: None,
                suffix: suffix_opt,
            }
        }
    };

    compose_item_meaning(
        root,
        None,
        &plan,
        category,
        flavor,
        false,
        variant_idx,
        true,
    )
}

fn detect_prefix_and_suffix(
    word_lower: &str,
    prefix: &str,
    category: NameCategory,
) -> (String, Option<String>) {
    let w = AlphabetConfig::normalize_word(word_lower);
    let candidates: &[&str] = match category {
        NameCategory::MaleName => &[
            "-мир",
            "-слав",
            "-яр",
            "-дан",
            "-бор",
            "-шах",
            "-дин",
            "-хан",
            "-бек",
            "-вальд",
            "-гар",
            "-рик",
            "-мунд",
            "-грим",
            "-зул",
            "-мор",
            "-ион",
            "-арис",
        ],
        NameCategory::FemaleName => &[
            "-слава",
            "-мира",
            "-лада",
            "-иэль",
            "-хильд",
            "-селеста",
            "-нур",
            "-гюль",
            "-гуль",
            "-дис",
            "-вен",
            "-шара",
            "-мора",
            "-ария",
            "-элла",
            "-лира",
            "-ия",
            "-а",
        ],
        NameCategory::Surname => &[
            "-ович",
            "-евич",
            "-ский",
            "-енко",
            "-ссон",
            "-заде",
            "-беков",
            "-ханов",
            "-хольм",
            "-вальд",
            "-форд",
            "-монт",
            "-ов",
            "-ев",
            "-ин",
            "-улы",
        ],
        NameCategory::Settlement | NameCategory::Hydrology | NameCategory::Region => &[
            "-санктум",
            "-славль",
            "-курган",
            "-хейвен",
            "-горот",
            "-полис",
            "-град",
            "-бург",
            "-гард",
            "-абад",
            "-кент",
            "-кала",
            "-сарай",
            "-хейм",
            "-дарья",
            "-фьорд",
            "-речье",
            "-водье",
            "-горье",
            "-долье",
            "-ск",
            "-вод",
            "-тау",
            "-су",
            "-ва",
        ],
    };

    let found_suf = candidates
        .iter()
        .find(|s| {
            let bare = s.trim_start_matches('-');
            w.len() > bare.len() + 1 && w.ends_with(bare)
        })
        .map(|s| (*s).to_string());

    (prefix.to_string(), found_suf)
}

#[allow(clippy::too_many_arguments)]
fn compose_item_meaning(
    stem: &str,
    second_stem: Option<&str>,
    plan: &AffixPlan,
    category: NameCategory,
    flavor: StyleFlavor,
    is_unisex: bool,
    variant_idx: usize,
    prefer_known_root: bool,
) -> String {
    let (anthro_masc, anthro_fem, place_adj) =
        resolve_root_semantics(stem, flavor, variant_idx, prefer_known_root);

    let mut base_meaning = match (plan, category) {
        (AffixPlan::ExoticDouble { .. }, NameCategory::MaleName) => {
            if let Some(s2) = second_stem {
                let (m2, _, _) =
                    resolve_root_semantics(s2, flavor, variant_idx + 1, prefer_known_root);
                format!("{anthro_masc}, {m2}")
            } else {
                anthro_masc
            }
        }
        (AffixPlan::ExoticDouble { .. }, NameCategory::FemaleName) => {
            if let Some(s2) = second_stem {
                let (_, f2, _) =
                    resolve_root_semantics(s2, flavor, variant_idx + 1, prefer_known_root);
                format!("{anthro_fem}, {f2}")
            } else {
                anthro_fem
            }
        }
        (
            AffixPlan::ExoticDouble { .. } | AffixPlan::ExoticBridge { .. },
            NameCategory::Surname,
        ) => {
            format!("двойной дом из {} края", inflect_adj_genitive(&place_adj))
        }
        (AffixPlan::ExoticDouble { .. } | AffixPlan::ExoticBridge { .. }, _) => {
            let (noun, gender) = match category {
                NameCategory::Hydrology => ("двуречье", RuGender::Neut),
                NameCategory::Region => ("пограничный край", RuGender::Masc),
                _ => ("священный град", RuGender::Masc),
            };
            format!("{} {noun}", inflect_adj(&place_adj, gender))
        }
        (_, NameCategory::MaleName) => match plan {
            AffixPlan::Bare => anthro_masc,
            AffixPlan::Suffix(suf) => compose_male_suffix_meaning(&anthro_masc, suf),
            _ => anthro_masc,
        },
        (_, NameCategory::FemaleName) => match plan {
            AffixPlan::Suffix(suf) => compose_female_suffix_meaning(&anthro_fem, suf),
            _ => anthro_fem,
        },
        (_, NameCategory::Surname) => match plan {
            AffixPlan::SibilantAwareSlavicSurname => {
                format!("род потомков («{anthro_masc}»)")
            }
            AffixPlan::Prefix(pref) => {
                let p = pref.trim();
                if p.starts_with("ибн") || p.starts_with("ibn") {
                    format!("сын или потомок («{anthro_masc}»)")
                } else if p.starts_with("Камне") || p.starts_with("Stone") {
                    format!("горный клан камнерезов («{anthro_masc}»)")
                } else if p.starts_with("Сталь") || p.starts_with("Iron") {
                    format!("клан железных кузнецов («{anthro_masc}»)")
                } else {
                    format!("род из {} удела", inflect_adj_genitive(&place_adj))
                }
            }
            AffixPlan::Suffix(suf) => {
                let s = suf.trim_start_matches('-');
                if matches!(
                    s,
                    "ский"
                        | "ski"
                        | "хольм"
                        | "holm"
                        | "форд"
                        | "ford"
                        | "монт"
                        | "mont"
                        | "вель"
                        | "well"
                        | "берг"
                        | "berg"
                        | "гард"
                        | "gard"
                        | "вен"
                        | "wen"
                ) {
                    format!("выходцы из {} края", inflect_adj_genitive(&place_adj))
                } else {
                    format!("потомки рода («{anthro_masc}»)")
                }
            }
            _ => format!("древний род («{anthro_masc}»)"),
        },
        (_, NameCategory::Settlement | NameCategory::Hydrology | NameCategory::Region) => {
            compose_place_meaning(&place_adj, category, plan, variant_idx)
        }
    };

    if is_unisex && !base_meaning.contains("муж./жен.") {
        base_meaning.push_str(" (общ. муж./жен.)");
    }

    base_meaning
}

fn compose_male_suffix_meaning(anthro: &str, raw_suf: &str) -> String {
    let s = raw_suf.trim_start_matches('-');
    match s {
        "мир" | "mir" => format!("{anthro}, хранящий мир"),
        "слав" | "slav" => format!("прославленный ({anthro})"),
        "яр" | "yar" => format!("пламенный духом, {anthro}"),
        "бор" | "bor" => format!("непобедимый в бою ({anthro})"),
        "дан" | "dan" => format!("дарованный судьбой ({anthro})"),
        "шах" | "shah" | "хан" | "khan" | "бек" | "bek" | "вальд" | "vald" | "рик" | "ric" =>
        {
            format!("владыка ({anthro})")
        }
        "дин" | "din" => format!("светоч веры, {anthro}"),
        "гар" | "gar" | "дор" | "dor" => format!("могучий страж ({anthro})"),
        "мунд" | "mund" | "вард" => format!("защитник рода ({anthro})"),
        "бьёрн" | "bjorn" => format!("сильный как медведь ({anthro})"),
        "грим" | "grim" => format!("суровый мастер рун ({anthro})"),
        "зул" | "zul" | "мор" | "mor" | "рот" | "roth" => {
            format!("тёмный воитель ({anthro})")
        }
        "арис" | "aris" | "орион" | "orion" | "теон" | "theon" => {
            format!("звёздный маг ({anthro})")
        }
        "ион" | "ion" | "иан" | "ian" | "ий" | "ius" => format!("благородный ({anthro})"),
        _ => format!("{anthro}, одарённый силой"),
    }
}

fn compose_female_suffix_meaning(anthro_fem: &str, raw_suf: &str) -> String {
    let s = raw_suf.trim_start_matches('-');
    match s {
        "нур" | "nur" => format!("луч света ({anthro_fem})"),
        "гюль" | "гуль" | "gul" => format!("нежный цветок ({anthro_fem})"),
        "хильд" | "hild" | "дис" | "dis" | "борг" | "borg" => {
            format!("хранительница чести ({anthro_fem})")
        }
        "слава" | "slava" | "мира" | "mira" | "лада" | "lada" => {
            format!("несущая согласие и славу ({anthro_fem})")
        }
        "иэль" | "iel" | "вен" | "wen" | "эль" | "el" => {
            format!("звёздная дева ({anthro_fem})")
        }
        "шара" | "shara" | "мора" | "mora" | "зула" | "zula" => {
            format!("владычица теней ({anthro_fem})")
        }
        "селеста" | "celesta" | "лира" | "lyra" | "тея" | "thea" => {
            format!("хранительница тайн ({anthro_fem})")
        }
        _ => anthro_fem.to_string(),
    }
}

fn compose_place_meaning(
    place_adj_masc: &str,
    cat: NameCategory,
    plan: &AffixPlan,
    variant_idx: usize,
) -> String {
    let (prefix_opt, suffix_opt) = match plan {
        AffixPlan::PlaceKind { prefix, suffix, .. } => (prefix.as_deref(), suffix.as_deref()),
        _ => (None, None),
    };

    if let Some(pref) = prefix_opt {
        let p = pref.trim();
        let (noun, gender) = match cat {
            NameCategory::Hydrology => ("река", RuGender::Fem),
            NameCategory::Region => ("край", RuGender::Masc),
            _ => ("город", RuGender::Masc),
        };
        let adj = inflect_adj(place_adj_masc, gender);

        // Guard against tautologies (e.g. Ак- -> чистая светлая, Бело- -> белокаменная, never "белокаменный (белокаменный)")
        let pref_desc = match p {
            "Ново-" | "Novo-" | "New" => format!("новое поселение, {adj} {noun}"),
            "Бело-" | "Belo-" => {
                let b_adj = inflect_adj("белокаменный", gender);
                if place_adj_masc == "белокаменный" {
                    format!("{b_adj} {noun}")
                } else {
                    format!("{b_adj}, {adj} {noun}")
                }
            }
            "Ак-" | "Aq-" => {
                let clean_adj = inflect_adj("светлый", gender);
                let pure_adj = inflect_adj("чистый", gender);
                format!("{pure_adj} {clean_adj} {noun}")
            }
            "Кара-" | "Qara-" => {
                let dark_adj = inflect_adj("тёмный", gender);
                if place_adj_masc == "вороний" {
                    format!("{dark_adj} {noun}")
                } else {
                    format!("{dark_adj}, {adj} {noun}")
                }
            }
            "Усть-" => {
                let m_adj = inflect_adj(place_adj_masc, RuGender::Masc);
                format!("{m_adj} город у устья")
            }
            "Аль-" | "Al-" => format!("высокая цитадель, {adj} {noun}"),
            "Сент-" | "Saint-" => format!("священная обитель, {adj} {noun}"),
            "Порт-" | "Port" => format!(
                "морская гавань ({})",
                inflect_adj(place_adj_masc, RuGender::Fem)
            ),
            "Эль-" | "El-" => "древняя эльфийская твердыня".to_string(),
            "Кхазад-" | "Khazad-" | "Дур-" | "Dur-" => {
                format!(
                    "подгорные чертоги гномов ({})",
                    inflect_adj(place_adj_masc, RuGender::Masc)
                )
            }
            "Мор-" | "Mor-" | "Нар-" | "Nar-" | "Зул-" | "Zul-" => {
                format!(
                    "пепельная цитадель тьмы ({})",
                    inflect_adj(place_adj_masc, RuGender::Fem)
                )
            }
            "Арк-" | "Arc-" | "Соль-" | "Sol-" | "Этер-" | "Aether-" | "Астра-" => {
                format!(
                    "тайный оплот магов ({})",
                    inflect_adj(place_adj_masc, RuGender::Masc)
                )
            }
            _ => format!("{adj} {noun}"),
        };

        return pref_desc;
    }

    if let Some(raw_suf) = suffix_opt {
        let s = raw_suf.trim_start_matches('-');
        let (noun, gender): (&str, RuGender) = match s {
            "град" | "grad" | "бург" | "burg" | "гард" | "gard" | "garde" | "кала" | "qala"
            | "горот" | "goroth" => ("крепость", RuGender::Fem),
            "ск" | "sk" | "кент" | "kent" | "стад" | "вик" | "vik" | "полис" | "polis" | "ка" => {
                ("город", RuGender::Masc)
            }
            "абад" | "abad" | "хейм" | "heim" | "славль" | "slavl" | "хейвен" | "haven"
            | "санктум" | "sanctum" => ("обитель", RuGender::Fem),
            "дум" | "dum" | "кузня" | "forge" | "delve" => {
                ("подгорная твердыня", RuGender::Fem)
            }
            "сарай" | "saray" | "холд" | "hold" | "нексус" | "nexus" => {
                ("укреплённый оплот", RuGender::Masc)
            }
            "форд" | "ford" => ("переправа у брода", RuGender::Fem),
            "хольм" | "holm" => ("островная твердыня", RuGender::Fem),
            "бор" | "bor" => ("лесное урочище", RuGender::Neut),
            "ва" | "ица" | "су" | "su" | "дарья" | "руд" | "чай" | "луин" => {
                ("река", RuGender::Fem)
            }
            "речье" | "водье" | "вод" => ("полноводье", RuGender::Neut),
            "фьорд" | "fjord" | "мер" | "mere" | "куль" | "булак" | "bulak" => {
                ("водоём", RuGender::Masc)
            }
            "брук" | "brook" | "ривер" | "river" | "поток" => {
                ("быстрый поток", RuGender::Masc)
            }
            "тау" | "tau" | "горье" | "фьелль" | "fell" | "монте" | "горн" => {
                ("горный хребет", RuGender::Masc)
            }
            "долье" | "валь" | "vale" | "дал" | "даль" => ("долина", RuGender::Fem),
            "край" | "шир" | "shire" | "стан" | "stan" | "марка" | "march" | "орда" | "orda"
            | "таль" => ("край", RuGender::Masc),
            "пустошь" => ("пустошь", RuGender::Fem),
            _ => match cat {
                NameCategory::Hydrology => ("река", RuGender::Fem),
                NameCategory::Region => ("земля", RuGender::Fem),
                _ => ("поселение", RuGender::Neut),
            },
        };
        let adj = inflect_adj(place_adj_masc, gender);
        return format!("{adj} {noun}");
    }

    let bare_nouns: &[(&str, RuGender)] = match cat {
        NameCategory::Hydrology => &[
            ("быстрая река", RuGender::Fem),
            ("чистый исток", RuGender::Masc),
            ("полноводное русло", RuGender::Neut),
        ],
        NameCategory::Region => &[
            ("древняя земля", RuGender::Fem),
            ("вольный край", RuGender::Masc),
            ("высокое предгорье", RuGender::Neut),
        ],
        _ => &[
            ("вольный город", RuGender::Masc),
            ("укреплённая застава", RuGender::Fem),
            ("торговое селение", RuGender::Neut),
        ],
    };
    let (noun, gender) = bare_nouns[variant_idx % bare_nouns.len()];
    let adj = inflect_adj(place_adj_masc, gender);
    format!("{adj} {noun}")
}

fn inflect_adj(adj_masc: &str, gender: RuGender) -> String {
    if gender == RuGender::Masc {
        return adj_masc.to_string();
    }
    if let Some(stem) = adj_masc.strip_suffix("ый") {
        return match gender {
            RuGender::Fem => format!("{stem}ая"),
            RuGender::Neut => format!("{stem}ое"),
            RuGender::Masc => adj_masc.to_string(),
        };
    }
    if let Some(stem) = adj_masc.strip_suffix("ий") {
        return match gender {
            RuGender::Fem => format!("{stem}яя"),
            RuGender::Neut => format!("{stem}ее"),
            RuGender::Masc => adj_masc.to_string(),
        };
    }
    if let Some(stem) = adj_masc.strip_suffix("ой") {
        return match gender {
            RuGender::Fem => format!("{stem}ая"),
            RuGender::Neut => format!("{stem}ое"),
            RuGender::Masc => adj_masc.to_string(),
        };
    }
    adj_masc.to_string()
}

fn inflect_adj_genitive(adj_masc: &str) -> String {
    if let Some(stem) = adj_masc.strip_suffix("ый") {
        format!("{stem}ого")
    } else if let Some(stem) = adj_masc.strip_suffix("ий") {
        format!("{stem}его")
    } else if let Some(stem) = adj_masc.strip_suffix("ой") {
        format!("{stem}ого")
    } else {
        adj_masc.to_string()
    }
}

fn resolve_root_semantics(
    stem: &str,
    flavor: StyleFlavor,
    variant_idx: usize,
    prefer_known_root: bool,
) -> (String, String, String) {
    let norm = AlphabetConfig::normalize_word(stem);

    if prefer_known_root {
        if let Some((m, f, p)) = lookup_known_root_gloss(&norm, flavor) {
            return (m.to_string(), f.to_string(), p.to_string());
        }
    }

    phonosemantic_gloss(&norm, flavor, variant_idx)
}

/// Strict boundary-aware root lookup preventing false-positive substring matches
/// (e.g. "шакал" will NOT match "ак", "двор" will NOT match "вор").
fn lookup_known_root_gloss(
    stem: &str,
    flavor: StyleFlavor,
) -> Option<(&'static str, &'static str, &'static str)> {
    // 1. Exact short 2-char roots
    match stem {
        "ак" | "aq" => return Some(("светлый духом", "светлая и чистая", "светлый")),
        "яр" | "yar" => return Some(("солнечный, яростный", "лучезарная", "солнечный")),
        "эл" | "el" | "аэ" | "ae" => {
            return Some(("звёздное сияние", "звёздная дева", "звёздный"))
        }
        "су" | "su" => return Some(("живая вода", "чистый родник", "речной")),
        _ => {}
    }

    // 2. Context-sensitive "мор"
    if stem.starts_with("мороз") || stem.starts_with("хлад") || stem.starts_with("frost") {
        return Some(("закалённый стужей", "хладнокровная", "студёный"));
    }
    if stem.starts_with("мор") && flavor == StyleFlavor::Grimdark {
        return Some(("пепельный вестник", "тень пепла", "сумрачный"));
    }

    // 3. 3-char roots checked strictly via starts_with
    const PREFIX3_ROOTS: &[(&[&str], &str, &str, &str)] = &[
        (
            &["бел", "bel", "alb"],
            "светлый духом",
            "светлая и чистая",
            "белокаменный",
        ),
        (
            &["мир", "mir", "сал", "sal"],
            "хранитель мира",
            "дарящая покой",
            "мирный",
        ),
        (
            &["вел", "vel", "бах", "val"],
            "величавый и сильный",
            "величавая",
            "великий",
        ),
        (
            &["рад", "rad"],
            "радующий сердца",
            "отрадная",
            "благодатный",
        ),
        (
            &["лад", "lad", "мил", "mil"],
            "живущий в ладу",
            "милая сердцу",
            "тихий",
        ),
        (
            &["зер", "zer"],
            "ясный как гладь озера",
            "чистая как родник",
            "озёрный",
        ),
        (
            &["гор", "gor", "тау", "tau"],
            "непреклонный как скала",
            "стойкая духом",
            "нагорный",
        ),
        (
            &["вар", "var", "ульф", "ulf"],
            "бесстрашный воин",
            "смелая защитница",
            "сторожевой",
        ),
        (
            &["там", "тем", "tim", "fer"],
            "железная воля",
            "твёрдая духом",
            "железный",
        ),
        (
            &["зар", "zar", "алт", "alt", "aur"],
            "златокудрый, щедрый",
            "золотая",
            "золотой",
        ),
        (
            &["фар", "far", "вед", "ved"],
            "озарённый мудростью",
            "мудрая",
            "заповедный",
        ),
        (
            &["тор", "thor"],
            "подобный грому",
            "неукротимая",
            "грозовой",
        ),
        (
            &["шир", "shir", "арс", "ars", "лев", "leon"],
            "отважный лев",
            "царственная",
            "львиный",
        ),
        (
            &["бор", "bor", "лес"],
            "дитя дубрав",
            "лесная дева",
            "лесной",
        ),
        (
            &["вод", "vod", "рек", "riv"],
            "стремительный поток",
            "живая вода",
            "речной",
        ),
        (&["нур", "nur"], "луч рассвета", "лучезарная", "светлый"),
        (&["шах", "shah"], "царственный духом", "царица", "стольный"),
        (
            &["зул", "zul"],
            "клинок теней",
            "королева ночи",
            "сумрачный",
        ),
        (&["арк", "arc"], "хранитель тайны", "чародейка", "тайный"),
        (&["сол", "sol"], "сын солнца", "солнечная", "солнечный"),
        (
            &["вор", "кар", "kar"],
            "зоркий ворон",
            "таинственная",
            "вороний",
        ),
    ];

    for (patterns, m, f, p) in PREFIX3_ROOTS {
        if patterns.iter().any(|pat| stem.starts_with(pat)) {
            return Some((*m, *f, *p));
        }
    }

    // 4. Unambiguous 4+ char roots checked via starts_with or ends_with
    const LONG_ROOTS: &[(&[&str], &str, &str, &str)] = &[
        (
            &["свет", "svet", "элен", "elen"],
            "несущий свет",
            "златозарная",
            "светлый",
        ),
        (
            &["слав", "slav", "hrod"],
            "достойный славы",
            "прославленная",
            "славный",
        ),
        (
            &["злат", "gold"],
            "златокудрый, щедрый",
            "золотая",
            "золотой",
        ),
        (
            &["тамер", "темир", "желез", "iron"],
            "железная воля",
            "твёрдая духом",
            "железный",
        ),
        (
            &["камен", "stone"],
            "крепкий как камень",
            "непреклонная",
            "каменный",
        ),
        (
            &["ворон", "raven", "corv"],
            "зоркий ворон",
            "таинственная",
            "вороний",
        ),
        (
            &["сокол", "falcon"],
            "стремительный сокол",
            "вольная",
            "соколиный",
        ),
        (
            &["гром", "гроз", "thunder"],
            "подобный грому",
            "неукротимая",
            "грозовой",
        ),
        (&["черн", "black"], "тёмный клинок", "загадочная", "тёмный"),
        (
            &["гуль", "цвет"],
            "цветущий сад",
            "нежный цветок",
            "цветущий",
        ),
        (
            &["кхаз", "khaz", "гном"],
            "владыка подгорий",
            "дочь камня",
            "подгорный",
        ),
        (&["драк", "drak"], "дух дракона", "огненная", "драконий"),
        (
            &["астр", "astr", "звезд"],
            "звёздный маг",
            "звёздная дева",
            "звёздный",
        ),
        (
            &["сильв", "silv"],
            "хранитель рощи",
            "лесная дева",
            "лесной",
        ),
        (
            &["аврел", "валер", "valer"],
            "доблестный и сильный",
            "сияющая доблестью",
            "доблестный",
        ),
    ];

    for (patterns, m, f, p) in LONG_ROOTS {
        if patterns
            .iter()
            .any(|pat| stem.starts_with(pat) || stem.ends_with(pat))
        {
            return Some((*m, *f, *p));
        }
    }

    None
}

fn classify_acoustic_texture(stem: &str) -> AcousticTexture {
    let mut sonorants = 0usize;
    let mut rhotics = 0usize;
    let mut plosives = 0usize;
    let mut sibilants = 0usize;

    for ch in stem.chars() {
        match ch {
            'л' | 'м' | 'н' | 'й' | 'l' | 'm' | 'n' => sonorants += 1,
            'р' | 'в' | 'д' | 'з' | 'r' | 'v' | 'd' | 'z' => rhotics += 1,
            'к' | 'г' | 'т' | 'б' | 'п' | 'k' | 'g' | 't' | 'b' | 'p' | 'c' => plosives += 1,
            'ш' | 'ж' | 'ч' | 'щ' | 'с' | 'ф' | 'х' | 's' | 'f' | 'h' | 'j' => {
                sibilants += 1
            }
            _ => {}
        }
    }

    let max = sonorants.max(rhotics).max(plosives).max(sibilants);
    if max == 0 || sonorants == max {
        AcousticTexture::BrightSonorant
    } else if rhotics == max {
        AcousticTexture::HeroicRhotic
    } else if plosives == max {
        AcousticTexture::HardPlosive
    } else {
        AcousticTexture::SibilantAspirate
    }
}

fn phonosemantic_gloss(
    stem: &str,
    flavor: StyleFlavor,
    variant_idx: usize,
) -> (String, String, String) {
    let hash: usize = stem
        .chars()
        .enumerate()
        .map(|(i, c)| (c as usize) * (i + 3))
        .sum();
    let idx = (hash + variant_idx) % 8;

    let texture = classify_acoustic_texture(stem);

    let table: &[(&str, &str, &str); 8] = match texture {
        AcousticTexture::BrightSonorant => &[
            ("певец утренней зари", "светлая как рассвет", "рассветный"),
            ("хранитель ясного слова", "чистая душой", "лазурный"),
            ("добрый спутник", "нежная и верная", "тихий"),
            ("сын лунных ночей", "лунноокая", "лунный"),
            ("дарящий согласие", "гармоничная", "благодатный"),
            ("звёздный странник", "звёздная", "звёздный"),
            ("искусный мастер", "искусница", "цветущий"),
            ("кроткий мудрец", "кроткая и мудрая", "зелёный"),
        ],
        AcousticTexture::HeroicRhotic => &[
            ("стремительный как ветер", "быстрая как лань", "ветреный"),
            ("защитник рубежей", "стойкая защитница", "пограничный"),
            ("благородный витязь", "гордая и смелая", "рыцарский"),
            ("верный клятве", "верная слову", "славный"),
            ("повелитель дорог", "путеводная", "просторный"),
            ("зоркий сокол", "вольная птица", "соколиный"),
            ("пылкое сердце", "страстная духом", "пламенный"),
            ("наследник чести", "благородная", "высокий"),
        ],
        AcousticTexture::HardPlosive => &[
            ("твёрдый как гранит", "непреклонная", "каменный"),
            ("кузнец судьбы", "сильная волей", "железный"),
            ("могучий страж", "храбрая", "укреплённый"),
            ("несокрушимый воин", "горделивая", "скалистый"),
            ("владыка скал", "властная", "нагорный"),
            ("непоколебимый", "стойкая", "древний"),
            ("хранитель камня", "строгая", "рудный"),
            ("сын бури", "смелая", "суровый"),
        ],
        AcousticTexture::SibilantAspirate => &[
            ("знающий тайны", "загадочная", "заповедный"),
            ("идущий в тишине", "тихая тень", "туманный"),
            ("мудрый звездочёт", "вещая", "дальний"),
            ("пламя пустыни", "лучистая", "южный"),
            ("стрела в ночи", "неуловимая", "сумрачный"),
            ("хранитель свитков", "мудрая", "песчаный"),
            ("певец ветров", "воздушная", "серебряный"),
            ("вечный скиталец", "вольная", "солнечный"),
        ],
    };

    let (m, f, p) = table[idx];
    let flavored_p = match (flavor, idx % 3) {
        (StyleFlavor::Eastern, 0) => "восточный",
        (StyleFlavor::Nordic, 0) => "студёный",
        (StyleFlavor::Steppe, 0) => "степной",
        (StyleFlavor::Dwarven, 0) => "подгорный",
        (StyleFlavor::Grimdark, 0) => "пепельный",
        (StyleFlavor::Arcane, 0) => "астральный",
        _ => p,
    };

    (m.to_string(), f.to_string(), flavored_p.to_string())
}
