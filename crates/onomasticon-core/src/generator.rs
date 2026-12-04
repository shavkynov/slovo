use std::collections::{BTreeMap, BTreeSet};

use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::analyzer::{
    extract_clusters, AlphabetConfig, LanguageProfile, MarkovOrder, PhonemeClass, PositionalTable,
};
use crate::OnomasticonError;

/// Phonotactic constraints enforced on generated stems.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PhonotacticsConfig {
    pub max_consonant_cluster: usize,
    pub max_vowel_cluster: usize,
    pub allow_corpus_clusters: bool,
    pub forbid_corpus_duplicates: bool,
    pub forbid_batch_duplicates: bool,
}

impl Default for PhonotacticsConfig {
    fn default() -> Self {
        Self {
            max_consonant_cluster: 2,
            max_vowel_cluster: 2,
            allow_corpus_clusters: true,
            forbid_corpus_duplicates: true,
            forbid_batch_duplicates: true,
        }
    }
}

/// Parameters controlling stochastic Markov word generation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GenerationConfig {
    pub count: usize,
    pub temperature: f64,
    pub markov_order: MarkovOrder,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    pub phonotactics: PhonotacticsConfig,
}

impl Default for GenerationConfig {
    fn default() -> Self {
        Self {
            count: 16,
            temperature: 1.0,
            markov_order: MarkovOrder::Auto,
            min_length: None,
            max_length: None,
            seed: None,
            phonotactics: PhonotacticsConfig::default(),
        }
    }
}

/// Upper bound on stems produced by a single generation pass.
///
/// Values arrive from the UI and from user-editable project files, so they must be
/// bounded before they drive allocations and attempt-loop sizes.
pub const MAX_GENERATION_COUNT: usize = 200;

/// Hard cap on raw stems requested from `WordGenerator` in one pass (includes oversampling).
pub const MAX_STEMS_PER_PASS: usize = 2 * MAX_GENERATION_COUNT + 24;

/// Upper bound (in characters) on configurable stem length.
pub const MAX_WORD_LENGTH: usize = 64;

/// Lower bound (in characters) on configurable stem length.
pub const MIN_WORD_LENGTH: usize = 2;

impl GenerationConfig {
    /// Returns a copy with `count`, `min_length` and `max_length` clamped to safe ranges.
    pub fn sanitized(&self) -> Self {
        let mut cfg = self.clone();
        cfg.count = cfg.count.clamp(1, MAX_GENERATION_COUNT);
        cfg.min_length = cfg
            .min_length
            .map(|v| v.clamp(MIN_WORD_LENGTH, MAX_WORD_LENGTH));
        cfg.max_length = cfg
            .max_length
            .map(|v| v.clamp(MIN_WORD_LENGTH, MAX_WORD_LENGTH));
        cfg
    }
}

/// Output of a word-stem generation pass along with the resolved RNG seed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationOutput {
    pub words: Vec<String>,
    pub seed_used: u64,
}

/// Validates generated words against naturalness and corpus-uniqueness rules.
pub struct PhonotacticsValidator;

impl PhonotacticsValidator {
    pub fn validate_word(
        word: &str,
        profile: &LanguageProfile,
        alphabet: &AlphabetConfig,
        config: &PhonotacticsConfig,
    ) -> bool {
        let lower = AlphabetConfig::normalize_word(word);
        let chars: Vec<char> = lower.chars().collect();
        if chars.len() < 2 {
            return false;
        }

        // Must contain at least one vowel.
        if !chars.iter().any(|c| alphabet.is_vowel(*c)) {
            return false;
        }

        if config.forbid_corpus_duplicates && profile.corpus_set.contains(&lower) {
            return false;
        }

        // Reject words starting with a modifier ('ь', 'ъ') or ending with hard sign 'ъ' unless attested.
        if alphabet.is_modifier(chars[0]) {
            return false;
        }
        if *chars.last().unwrap_or(&' ') == 'ъ'
            && !profile.corpus_set.iter().any(|w| w.ends_with('ъ'))
        {
            return false;
        }

        // Reject 3 identical consecutive characters or consecutive modifiers.
        for win in chars.windows(2) {
            if alphabet.is_modifier(win[0]) && alphabet.is_modifier(win[1]) {
                return false;
            }
            // Modifier cannot follow a vowel directly in Cyrillic/Latin stems unless attested.
            if alphabet.is_vowel(win[0]) && alphabet.is_modifier(win[1]) {
                return false;
            }
        }
        for win in chars.windows(3) {
            if win[0] == win[1] && win[1] == win[2] {
                return false;
            }
        }

        // Reject >1 modifier inside a single consonant cluster.
        let mut mods_in_cluster = 0usize;
        for &c in &chars {
            match alphabet.classify_char(c) {
                PhonemeClass::Vowel => mods_in_cluster = 0,
                PhonemeClass::Consonant => {}
                PhonemeClass::Modifier => {
                    mods_in_cluster += 1;
                    if mods_in_cluster > 1 {
                        return false;
                    }
                }
            }
        }

        let (c_clusters, v_clusters) = extract_clusters(&lower, alphabet);
        for cc in c_clusters {
            let len = cc.chars().count();
            if len > config.max_consonant_cluster
                && !(config.allow_corpus_clusters
                    && profile.attested_consonant_clusters.contains(&cc))
            {
                return false;
            }
        }

        for vc in v_clusters {
            let len = vc.chars().count();
            if len > config.max_vowel_cluster
                && !(config.allow_corpus_clusters && profile.attested_vowel_clusters.contains(&vc))
            {
                return false;
            }
        }

        true
    }
}

/// Weighted stochastic word-stem generator using positional Markov chains.
pub struct WordGenerator;

impl WordGenerator {
    pub fn generate(
        profile: &LanguageProfile,
        alphabet: &AlphabetConfig,
        config: &GenerationConfig,
    ) -> Result<GenerationOutput, OnomasticonError> {
        // Callers may oversample (see `OnomasticonProject::generate_for_language`), so the
        // per-pass cap is looser than `MAX_GENERATION_COUNT`; it only guards allocations.
        let count = config.count.clamp(1, MAX_STEMS_PER_PASS);
        let seed_used = config.seed.unwrap_or_else(|| rand::thread_rng().gen());
        let mut rng = ChaCha8Rng::seed_from_u64(seed_used);

        let (min_len, max_len) = resolve_length_bounds(profile, config);
        let base_temp = config.temperature.clamp(0.15, 2.5);

        let mut results = Vec::with_capacity(count);
        let mut seen = BTreeSet::new();

        let max_attempts = (count * 350).max(1500);
        let relax_threshold = (max_attempts * 6) / 10;

        for attempt in 0..max_attempts {
            if results.len() >= count {
                break;
            }

            let relaxed = attempt >= relax_threshold;
            let effective_temp = if relaxed {
                base_temp.max(1.35)
            } else {
                base_temp
            };
            let effective_order = if relaxed {
                MarkovOrder::Order2
            } else {
                config.markov_order
            };

            let target_len = sample_target_length(
                &mut rng,
                min_len,
                max_len,
                profile.length_stats.median_chars,
            );

            if let Some(candidate) = generate_candidate(
                &mut rng,
                profile,
                min_len,
                max_len,
                target_len,
                effective_temp,
                effective_order,
            ) {
                if !PhonotacticsValidator::validate_word(
                    &candidate,
                    profile,
                    alphabet,
                    &config.phonotactics,
                ) {
                    continue;
                }
                if config.phonotactics.forbid_batch_duplicates && !seen.insert(candidate.clone()) {
                    continue;
                }
                results.push(candidate);
            }
        }

        if results.is_empty() {
            return Err(OnomasticonError::GenerationExhausted);
        }

        Ok(GenerationOutput {
            words: results,
            seed_used,
        })
    }
}

fn resolve_length_bounds(profile: &LanguageProfile, config: &GenerationConfig) -> (usize, usize) {
    let default_min = profile.length_stats.min_chars.max(3);
    let min_len = config
        .min_length
        .unwrap_or(default_min)
        .clamp(MIN_WORD_LENGTH, MAX_WORD_LENGTH);
    let default_max = (profile.length_stats.max_chars + 1).max(min_len + 2);
    let max_len = config
        .max_length
        .unwrap_or(default_max)
        .clamp(min_len, MAX_WORD_LENGTH.max(min_len));
    (min_len, max_len)
}

fn sample_target_length<R: Rng>(rng: &mut R, min_len: usize, max_len: usize, median: f64) -> usize {
    if min_len >= max_len {
        return min_len;
    }
    let choices: Vec<(usize, f64)> = (min_len..=max_len)
        .map(|len| {
            let dist = (len as f64 - median).abs();
            let weight = 1.0 / (1.0 + dist * 0.45);
            (len, weight)
        })
        .collect();

    sample_weighted_slice(rng, &choices, 1.0).unwrap_or(min_len)
}

fn generate_candidate<R: Rng>(
    rng: &mut R,
    profile: &LanguageProfile,
    min_len: usize,
    max_len: usize,
    target_len: usize,
    temperature: f64,
    order: MarkovOrder,
) -> Option<String> {
    let starter_table = match order {
        MarkovOrder::Auto => {
            if profile.corpus_set.len() < 12 && !profile.chain_order2.starters.is_empty() {
                &profile.chain_order2
            } else if !profile.chain_order3.starters.is_empty() {
                &profile.chain_order3
            } else {
                &profile.chain_order2
            }
        }
        MarkovOrder::Order3 => {
            if !profile.chain_order3.starters.is_empty() {
                &profile.chain_order3
            } else {
                &profile.chain_order2
            }
        }
        MarkovOrder::Order2 => &profile.chain_order2,
    };

    let starter = sample_from_map(rng, &starter_table.starters, temperature)?;
    let mut chars: Vec<char> = starter.chars().collect();

    while chars.len() < max_len {
        let cur_len = chars.len();
        let near_end = cur_len + 2 >= target_len;

        // Allow natural termination once minimum length and target zone are reached.
        if cur_len >= min_len && cur_len + 1 >= target_len {
            let term_weight = terminal_weight(profile, &chars, order);
            if term_weight > 0.0 {
                let stop_prob = if cur_len >= target_len { 0.78 } else { 0.35 };
                if rng.gen_bool(stop_prob) {
                    break;
                }
            } else if cur_len > target_len {
                break;
            }
        }

        let next_ch =
            sample_next_char(rng, profile, &chars, order, near_end, temperature).or_else(|| {
                // Fallback to any order-1 transition if specific context ended.
                sample_next_char(
                    rng,
                    profile,
                    &chars,
                    MarkovOrder::Order2,
                    near_end,
                    temperature,
                )
            });

        match next_ch {
            Some(ch) => chars.push(ch),
            None => break,
        }
    }

    if chars.len() < min_len || chars.len() > max_len {
        return None;
    }

    Some(chars.into_iter().collect())
}

fn terminal_weight(profile: &LanguageProfile, chars: &[char], order: MarkovOrder) -> f64 {
    let tables: &[&PositionalTable] = match order {
        MarkovOrder::Order3 | MarkovOrder::Auto => &[
            &profile.chain_order3,
            &profile.chain_order2,
            &profile.chain_order1,
        ],
        MarkovOrder::Order2 => &[&profile.chain_order2, &profile.chain_order1],
    };

    for table in tables {
        if chars.len() >= table.order {
            let ctx: String = chars[chars.len() - table.order..].iter().collect();
            if let Some(&w) = table.terminal_contexts.get(&ctx) {
                if w > 0.0 {
                    return w;
                }
            }
        }
    }
    0.0
}

fn sample_next_char<R: Rng>(
    rng: &mut R,
    profile: &LanguageProfile,
    chars: &[char],
    order: MarkovOrder,
    near_end: bool,
    temperature: f64,
) -> Option<char> {
    let explore_backoff =
        temperature > 1.15 && rng.gen_bool(((temperature - 1.15) * 0.25).min(0.35));

    let tables: Vec<&PositionalTable> = match order {
        MarkovOrder::Order3 | MarkovOrder::Auto => {
            if explore_backoff {
                vec![
                    &profile.chain_order2,
                    &profile.chain_order1,
                    &profile.chain_order3,
                ]
            } else {
                vec![
                    &profile.chain_order3,
                    &profile.chain_order2,
                    &profile.chain_order1,
                ]
            }
        }
        MarkovOrder::Order2 => {
            if explore_backoff {
                vec![&profile.chain_order1, &profile.chain_order2]
            } else {
                vec![&profile.chain_order2, &profile.chain_order1]
            }
        }
    };

    for table in tables {
        if chars.len() < table.order {
            continue;
        }
        let ctx: String = chars[chars.len() - table.order..].iter().collect();
        let mut blended = collect_positional_weights(table, &ctx, chars.len(), near_end);

        // On sparse corpora, avoid deterministic verbatim word replay in Auto mode
        // by mixing in order-2 continuations when order-3 has only a single transition.
        if order == MarkovOrder::Auto && table.order == 3 && blended.len() == 1 && chars.len() >= 2
        {
            let ctx2: String = chars[chars.len() - 2..].iter().collect();
            let backoff =
                collect_positional_weights(&profile.chain_order2, &ctx2, chars.len(), near_end);
            let backoff_sum: f64 = backoff.values().sum();
            if backoff_sum > 0.0 {
                let primary_total: f64 = blended.values().sum();
                let scale = (0.35 * primary_total) / backoff_sum;
                for (ch, w) in backoff {
                    *blended.entry(ch).or_insert(0.0) += w * scale;
                }
            }
        }

        if !blended.is_empty() {
            return sample_from_map(rng, &blended, temperature);
        }
    }

    None
}

fn collect_positional_weights(
    table: &PositionalTable,
    ctx: &str,
    cur_len: usize,
    near_end: bool,
) -> BTreeMap<char, f64> {
    let mut combined: BTreeMap<char, f64> = BTreeMap::new();

    if near_end {
        if let Some(end_map) = table.end_transitions.get(ctx) {
            for (&ch, &w) in end_map {
                *combined.entry(ch).or_insert(0.0) += w * 0.80;
            }
        }
        if let Some(mid_map) = table.middle_transitions.get(ctx) {
            for (&ch, &w) in mid_map {
                *combined.entry(ch).or_insert(0.0) += w * 0.20;
            }
        }
    } else if cur_len <= table.order {
        if let Some(start_map) = table.start_transitions.get(ctx) {
            for (&ch, &w) in start_map {
                *combined.entry(ch).or_insert(0.0) += w * 0.80;
            }
        }
        if let Some(mid_map) = table.middle_transitions.get(ctx) {
            for (&ch, &w) in mid_map {
                *combined.entry(ch).or_insert(0.0) += w * 0.20;
            }
        }
    } else {
        if let Some(mid_map) = table.middle_transitions.get(ctx) {
            for (&ch, &w) in mid_map {
                *combined.entry(ch).or_insert(0.0) += w * 0.85;
            }
        }
        if let Some(start_map) = table.start_transitions.get(ctx) {
            for (&ch, &w) in start_map {
                *combined.entry(ch).or_insert(0.0) += w * 0.15;
            }
        }
    }

    // Fallback to any available positional bucket if primary buckets had no match.
    if combined.is_empty() {
        for map in [
            table.middle_transitions.get(ctx),
            table.end_transitions.get(ctx),
            table.start_transitions.get(ctx),
        ]
        .into_iter()
        .flatten()
        {
            for (&ch, &w) in map {
                *combined.entry(ch).or_insert(0.0) += w;
            }
        }
    }

    combined
}

fn sample_from_map<K: Clone, R: Rng>(
    rng: &mut R,
    map: &BTreeMap<K, f64>,
    temperature: f64,
) -> Option<K> {
    if map.is_empty() {
        return None;
    }
    let items: Vec<(K, f64)> = map.iter().map(|(k, &v)| (k.clone(), v)).collect();
    sample_weighted_slice(rng, &items, temperature)
}

fn sample_weighted_slice<K: Clone, R: Rng>(
    rng: &mut R,
    items: &[(K, f64)],
    temperature: f64,
) -> Option<K> {
    if items.is_empty() {
        return None;
    }

    let inv_temp = 1.0 / temperature.max(0.15);
    let mut weights = Vec::with_capacity(items.len());
    let mut total = 0.0_f64;

    for (_, raw_w) in items {
        let w = if *raw_w > 0.0 {
            raw_w.powf(inv_temp)
        } else {
            0.0
        };
        weights.push(w);
        total += w;
    }

    if total <= 0.0 || !total.is_finite() {
        let idx = rng.gen_range(0..items.len());
        return Some(items[idx].0.clone());
    }

    let mut roll = rng.gen_range(0.0..total);
    for (idx, w) in weights.iter().enumerate() {
        roll -= *w;
        if roll <= 0.0 {
            return Some(items[idx].0.clone());
        }
    }

    items.last().map(|(k, _)| k.clone())
}
