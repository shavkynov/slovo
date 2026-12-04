use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::analyzer::{parse_corpus_input, AlphabetConfig, Analyzer, LanguageProfile, LengthStats};
use crate::generator::{GenerationConfig, WordGenerator};
use crate::morphology::{GeneratedItem, MorphologyBuilder, MorphologyConfig, NameCategory};
use crate::phonology::SoundChangeChain;
use crate::OnomasticonError;

/// Export format supported for canon lists and generated results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    Json,
    Csv,
    Txt,
    Markdown,
}

impl ExportFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ExportFormat::Json => "json",
            ExportFormat::Csv => "csv",
            ExportFormat::Txt => "txt",
            ExportFormat::Markdown => "md",
        }
    }
}

/// Top-level grouping in the World Tree (e.g. a linguistic family or cultural region).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LanguageFamily {
    pub id: String,
    pub name: String,
    pub description: String,
}

impl LanguageFamily {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            description: description.into(),
        }
    }
}

/// Either a base proto-language (`parent_id: None`) or a dialect/ethnos (`parent_id: Some(..)`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LanguageNode {
    pub id: String,
    pub family_id: String,
    pub name: String,
    pub description: String,
    pub inherit_parent_corpus: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub alphabet: AlphabetConfig,
    pub generation_config: GenerationConfig,
    pub sound_changes: SoundChangeChain,
    pub morphology: MorphologyConfig,
    pub corpus: Vec<String>,
}

impl LanguageNode {
    pub fn new_base(
        family_id: impl Into<String>,
        name: impl Into<String>,
        corpus: Vec<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            family_id: family_id.into(),
            name: name.into(),
            description: String::new(),
            inherit_parent_corpus: false,
            parent_id: None,
            alphabet: AlphabetConfig::default(),
            generation_config: GenerationConfig::default(),
            sound_changes: SoundChangeChain::default(),
            morphology: MorphologyConfig::default(),
            corpus,
        }
    }

    pub fn new_dialect(parent: &LanguageNode, name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            family_id: parent.family_id.clone(),
            name: name.into(),
            description: String::new(),
            inherit_parent_corpus: true,
            parent_id: Some(parent.id.clone()),
            alphabet: parent.alphabet.clone(),
            generation_config: parent.generation_config.clone(),
            sound_changes: SoundChangeChain::default(),
            morphology: parent.morphology.clone(),
            corpus: Vec::new(),
        }
    }
}

/// Approved name or toponym saved to the project's permanent Canon.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CanonEntry {
    pub id: String,
    pub name: String,
    pub root: String,
    pub category: NameCategory,
    pub language_id: String,
    pub language_name: String,
    pub family_name: String,
    pub notes: String,
    #[serde(default)]
    pub meaning: String,
    pub tags: Vec<String>,
}

/// Summary statistics and corpus sound-shift preview for UI display.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LanguageAnalysisSummary {
    pub language_id: String,
    pub effective_corpus_count: usize,
    pub length_stats: LengthStats,
    pub top_cv_patterns: Vec<(String, usize)>,
    pub attested_consonant_clusters: Vec<String>,
    pub shift_preview: Vec<(String, String)>,
}

/// Result batch from a generation call.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GenerationBatch {
    pub items: Vec<GeneratedItem>,
    pub seed_used: u64,
}

/// Complete serializable worldbuilding linguistic ecosystem.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OnomasticonProject {
    pub version: String,
    pub name: String,
    pub description: String,
    pub families: Vec<LanguageFamily>,
    pub languages: Vec<LanguageNode>,
    pub canon: Vec<CanonEntry>,
}

impl Default for OnomasticonProject {
    fn default() -> Self {
        Self {
            version: "1.0".to_string(),
            name: "Новый мир".to_string(),
            description: "Лингвистический проект Onomasticon Engine".to_string(),
            families: Vec::new(),
            languages: Vec::new(),
            canon: Vec::new(),
        }
    }
}

impl OnomasticonProject {
    pub fn find_family(&self, family_id: &str) -> Option<&LanguageFamily> {
        self.families.iter().find(|f| f.id == family_id)
    }

    pub fn find_language(&self, language_id: &str) -> Option<&LanguageNode> {
        self.languages.iter().find(|l| l.id == language_id)
    }

    pub fn find_language_mut(&mut self, language_id: &str) -> Option<&mut LanguageNode> {
        self.languages.iter_mut().find(|l| l.id == language_id)
    }

    pub fn add_family(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
    ) -> LanguageFamily {
        let fam = LanguageFamily::new(name, description);
        self.families.push(fam.clone());
        fam
    }

    pub fn clone_family(&mut self, family_id: &str) -> Result<LanguageFamily, OnomasticonError> {
        let source = self
            .find_family(family_id)
            .cloned()
            .ok_or_else(|| OnomasticonError::FamilyNotFound(family_id.to_string()))?;

        let cloned_fam = LanguageFamily::new(
            format!("{} (копия)", source.name),
            source.description.clone(),
        );
        self.families.push(cloned_fam.clone());

        // Clone all languages belonging to this family and remap parent_id links.
        let family_langs: Vec<LanguageNode> = self
            .languages
            .iter()
            .filter(|l| l.family_id == family_id)
            .cloned()
            .collect();

        let mut id_map = std::collections::BTreeMap::new();
        for lang in &family_langs {
            id_map.insert(lang.id.clone(), Uuid::new_v4().to_string());
        }

        for mut lang in family_langs {
            let new_id = id_map
                .get(&lang.id)
                .cloned()
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            lang.id = new_id;
            lang.family_id = cloned_fam.id.clone();
            if let Some(ref pid) = lang.parent_id {
                lang.parent_id = id_map.get(pid).cloned();
            }
            self.languages.push(lang);
        }

        Ok(cloned_fam)
    }

    pub fn delete_family(&mut self, family_id: &str) -> Result<(), OnomasticonError> {
        if !self.families.iter().any(|f| f.id == family_id) {
            return Err(OnomasticonError::FamilyNotFound(family_id.to_string()));
        }
        self.families.retain(|f| f.id != family_id);
        self.languages.retain(|l| l.family_id != family_id);
        Ok(())
    }

    pub fn add_base_language(
        &mut self,
        family_id: &str,
        name: impl Into<String>,
        corpus: Vec<String>,
    ) -> Result<LanguageNode, OnomasticonError> {
        if self.find_family(family_id).is_none() {
            return Err(OnomasticonError::FamilyNotFound(family_id.to_string()));
        }
        let node = LanguageNode::new_base(family_id, name, corpus);
        self.languages.push(node.clone());
        Ok(node)
    }

    pub fn add_dialect(
        &mut self,
        parent_id: &str,
        name: impl Into<String>,
    ) -> Result<LanguageNode, OnomasticonError> {
        let parent = self
            .find_language(parent_id)
            .cloned()
            .ok_or_else(|| OnomasticonError::LanguageNotFound(parent_id.to_string()))?;
        let dialect = LanguageNode::new_dialect(&parent, name);
        self.languages.push(dialect.clone());
        Ok(dialect)
    }

    pub fn clone_language(&mut self, language_id: &str) -> Result<LanguageNode, OnomasticonError> {
        let source = self
            .find_language(language_id)
            .cloned()
            .ok_or_else(|| OnomasticonError::LanguageNotFound(language_id.to_string()))?;

        let mut cloned = source;
        cloned.id = Uuid::new_v4().to_string();
        cloned.name = format!("{} (копия)", cloned.name);
        self.languages.push(cloned.clone());
        Ok(cloned)
    }

    pub fn delete_language(&mut self, language_id: &str) -> Result<(), OnomasticonError> {
        if self.find_language(language_id).is_none() {
            return Err(OnomasticonError::LanguageNotFound(language_id.to_string()));
        }
        // Cascade-delete descendants cleanly to avoid dangling parent references.
        let mut to_remove = BTreeSet::new();
        to_remove.insert(language_id.to_string());
        loop {
            let before = to_remove.len();
            for lang in &self.languages {
                if let Some(pid) = &lang.parent_id {
                    if to_remove.contains(pid) {
                        to_remove.insert(lang.id.clone());
                    }
                }
            }
            if to_remove.len() == before {
                break;
            }
        }
        self.languages.retain(|l| !to_remove.contains(&l.id));
        Ok(())
    }

    /// Collects the ancestor chain from root proto-language down to `language_id`.
    fn ancestor_chain(&self, language_id: &str) -> Result<Vec<&LanguageNode>, OnomasticonError> {
        let mut chain = Vec::new();
        let mut visited = BTreeSet::new();
        let mut current_id = Some(language_id.to_string());

        while let Some(id) = current_id {
            if !visited.insert(id.clone()) {
                break;
            }
            let node = self
                .find_language(&id)
                .ok_or_else(|| OnomasticonError::LanguageNotFound(id.clone()))?;
            chain.push(node);
            current_id = node.parent_id.clone();
        }

        chain.reverse();
        Ok(chain)
    }

    /// Resolves the effective corpus for a language or dialect (inheriting parent corpus if enabled).
    pub fn resolve_effective_corpus(
        &self,
        language_id: &str,
    ) -> Result<Vec<String>, OnomasticonError> {
        let chain = self.ancestor_chain(language_id)?;
        let leaf = *chain
            .last()
            .ok_or_else(|| OnomasticonError::LanguageNotFound(language_id.to_string()))?;

        let mut words = Vec::new();
        let mut seen = BTreeSet::new();

        if leaf.inherit_parent_corpus || leaf.corpus.is_empty() {
            for node in &chain {
                for entry in &node.corpus {
                    for w in parse_corpus_input(entry) {
                        if seen.insert(w.clone()) {
                            words.push(w);
                        }
                    }
                }
            }
        } else {
            for entry in &leaf.corpus {
                for w in parse_corpus_input(entry) {
                    if seen.insert(w.clone()) {
                        words.push(w);
                    }
                }
            }
        }

        if words.is_empty() {
            return Err(OnomasticonError::EmptyCorpus);
        }

        Ok(words)
    }

    /// Collects the cumulative sound-change chain along the language/dialect lineage.
    pub fn resolve_sound_changes(
        &self,
        language_id: &str,
    ) -> Result<SoundChangeChain, OnomasticonError> {
        let chain = self.ancestor_chain(language_id)?;
        let mut rules = Vec::new();
        for node in chain {
            rules.extend(node.sound_changes.rules.clone());
        }
        Ok(SoundChangeChain::new(rules))
    }

    /// Analyzes the effective corpus of a language and returns summary metrics + dialect shift preview.
    pub fn analyze_language(
        &self,
        language_id: &str,
    ) -> Result<LanguageAnalysisSummary, OnomasticonError> {
        let node = self
            .find_language(language_id)
            .ok_or_else(|| OnomasticonError::LanguageNotFound(language_id.to_string()))?;
        let corpus = self.resolve_effective_corpus(language_id)?;
        let profile: LanguageProfile = Analyzer::analyze(&corpus, &node.alphabet)?;

        let mut cv_vec: Vec<(String, usize)> = profile.cv_frequencies.into_iter().collect();
        cv_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        cv_vec.truncate(8);

        let clusters: Vec<String> = profile
            .attested_consonant_clusters
            .into_iter()
            .filter(|c| c.chars().count() >= 2)
            .take(16)
            .collect();

        let shift_preview = self.preview_corpus_shifts(language_id, 15)?;

        Ok(LanguageAnalysisSummary {
            language_id: language_id.to_string(),
            effective_corpus_count: corpus.len(),
            length_stats: profile.length_stats,
            top_cv_patterns: cv_vec,
            attested_consonant_clusters: clusters,
            shift_preview,
        })
    }

    /// Returns `(original_corpus_word, shifted_dialect_word)` preview pairs.
    pub fn preview_corpus_shifts(
        &self,
        language_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String)>, OnomasticonError> {
        let node = self
            .find_language(language_id)
            .ok_or_else(|| OnomasticonError::LanguageNotFound(language_id.to_string()))?;
        let corpus = self.resolve_effective_corpus(language_id)?;
        let chain = self.resolve_sound_changes(language_id)?;

        let pairs = corpus
            .into_iter()
            .take(limit)
            .map(|word| {
                let shifted = chain.apply_word(&word, &node.alphabet);
                (
                    AlphabetConfig::capitalize_word(&word),
                    AlphabetConfig::capitalize_word(&shifted),
                )
            })
            .collect();

        Ok(pairs)
    }

    /// Generates categorized names or toponyms for the specified language or dialect.
    pub fn generate_for_language(
        &self,
        language_id: &str,
        category: NameCategory,
        override_seed: Option<u64>,
    ) -> Result<GenerationBatch, OnomasticonError> {
        let node = self
            .find_language(language_id)
            .ok_or_else(|| OnomasticonError::LanguageNotFound(language_id.to_string()))?;

        let effective_corpus = self.resolve_effective_corpus(language_id)?;
        let profile = Analyzer::analyze(&effective_corpus, &node.alphabet)?;
        let sound_chain = self.resolve_sound_changes(language_id)?;

        let mut gen_cfg = node.generation_config.sanitized();
        if override_seed.is_some() {
            gen_cfg.seed = override_seed;
        }
        let target_count = gen_cfg.count;
        // Oversample slightly so dialect sound-shift collapses or morphological collisions still yield target_count.
        gen_cfg.count = (target_count * 2).max(target_count + 8);

        let raw_output = WordGenerator::generate(&profile, &node.alphabet, &gen_cfg)?;
        let mut morph_rng = ChaCha8Rng::seed_from_u64(raw_output.seed_used ^ 0x9E37_79B9_7F4A_7C15);

        let shifted_corpus_set: BTreeSet<String> = effective_corpus
            .iter()
            .map(|w| AlphabetConfig::normalize_word(&sound_chain.apply_word(w, &node.alphabet)))
            .collect();

        let mut items = Vec::with_capacity(target_count);
        let mut seen_names = BTreeSet::new();

        for raw_stem in raw_output.words {
            if items.len() >= target_count {
                break;
            }
            let shifted_stem = sound_chain.apply_word(&raw_stem, &node.alphabet);
            let normalized_shifted = AlphabetConfig::normalize_word(&shifted_stem);

            if gen_cfg.phonotactics.forbid_corpus_duplicates
                && shifted_corpus_set.contains(&normalized_shifted)
            {
                continue;
            }

            let full_name = MorphologyBuilder::apply_to_root(
                &shifted_stem,
                category,
                &node.alphabet,
                &node.morphology,
                &mut morph_rng,
            );

            if gen_cfg.phonotactics.forbid_batch_duplicates
                && !seen_names.insert(AlphabetConfig::normalize_word(&full_name))
            {
                continue;
            }

            let meaning = crate::flavors::describe_name_meaning(
                &full_name,
                &shifted_stem,
                category,
                crate::flavors::StyleFlavor::Auto,
                items.len(),
            );

            items.push(GeneratedItem {
                name: full_name,
                root: AlphabetConfig::capitalize_word(&shifted_stem),
                category,
                language_id: language_id.to_string(),
                meaning,
                gender_tag: None,
            });
        }

        if items.is_empty() {
            return Err(OnomasticonError::GenerationExhausted);
        }

        Ok(GenerationBatch {
            items,
            seed_used: raw_output.seed_used,
        })
    }

    /// Generates a single replacement name not matching any entry in `exclude_names`.
    pub fn regenerate_single(
        &self,
        language_id: &str,
        category: NameCategory,
        exclude_names: &[String],
        seed: Option<u64>,
    ) -> Result<GeneratedItem, OnomasticonError> {
        let excluded: BTreeSet<String> = exclude_names
            .iter()
            .map(|n| AlphabetConfig::normalize_word(n))
            .collect();

        let batch = self.generate_for_language(language_id, category, seed)?;
        if let Some(item) = batch
            .items
            .into_iter()
            .find(|item| !excluded.contains(&AlphabetConfig::normalize_word(&item.name)))
        {
            return Ok(item);
        }

        // Retry with a fresh derived seed if all initial candidates collided with excluded names.
        let fallback_seed = batch.seed_used.wrapping_add(1337);
        let retry = self.generate_for_language(language_id, category, Some(fallback_seed))?;
        retry
            .items
            .into_iter()
            .find(|item| !excluded.contains(&AlphabetConfig::normalize_word(&item.name)))
            .ok_or(OnomasticonError::GenerationExhausted)
    }

    /// Pins a generated name to the project's permanent Canon list.
    pub fn add_to_canon(
        &mut self,
        item: GeneratedItem,
        notes: impl Into<String>,
        tags: Vec<String>,
    ) -> CanonEntry {
        let language_name = self
            .find_language(&item.language_id)
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "Неизвестный язык".to_string());
        let family_name = self
            .find_language(&item.language_id)
            .and_then(|l| self.find_family(&l.family_id))
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "Без семьи".to_string());

        let entry = CanonEntry {
            id: Uuid::new_v4().to_string(),
            name: item.name,
            root: item.root,
            category: item.category,
            language_id: item.language_id,
            language_name,
            family_name,
            notes: notes.into(),
            meaning: item.meaning,
            tags,
        };
        self.canon.push(entry.clone());
        entry
    }

    pub fn remove_from_canon(&mut self, canon_id: &str) {
        self.canon.retain(|c| c.id != canon_id);
    }

    pub fn to_json(&self) -> Result<String, OnomasticonError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(data: &str) -> Result<Self, OnomasticonError> {
        Ok(serde_json::from_str(data)?)
    }

    pub fn to_toml(&self) -> Result<String, OnomasticonError> {
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn from_toml(data: &str) -> Result<Self, OnomasticonError> {
        Ok(toml::from_str(data)?)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), OnomasticonError> {
        let is_toml = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("toml"))
            .unwrap_or(false);

        let content = if is_toml {
            self.to_toml()?
        } else {
            self.to_json()?
        };

        write_atomic(path, content.as_bytes())?;
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Result<Self, OnomasticonError> {
        let content = fs::read_to_string(path)?;
        let is_toml = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("toml"))
            .unwrap_or(false);

        if is_toml {
            Self::from_toml(&content)
        } else {
            Self::from_json(&content)
        }
    }

    pub fn export_canon(&self, format: ExportFormat) -> Result<String, OnomasticonError> {
        export_entries(&self.canon, &self.name, format)
    }
}

/// Writes `data` to `path` atomically: the bytes go to a temporary sibling file which is
/// flushed to disk and then renamed over the target. A crash or a full disk mid-write
/// leaves the previous file intact instead of a truncated one.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "onomasticon".to_string());
    let tmp_path = dir.join(format!(".{file_name}.{}.tmp", Uuid::new_v4().simple()));

    let result = (|| {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

/// Serializes any slice of `CanonEntry` records to JSON, CSV, TXT, or Markdown.
pub fn export_entries(
    entries: &[CanonEntry],
    project_name: &str,
    format: ExportFormat,
) -> Result<String, OnomasticonError> {
    match format {
        ExportFormat::Json => {
            #[derive(Serialize)]
            struct JsonExport<'a> {
                project: &'a str,
                count: usize,
                entries: &'a [CanonEntry],
            }
            let payload = JsonExport {
                project: project_name,
                count: entries.len(),
                entries,
            };
            Ok(serde_json::to_string_pretty(&payload)?)
        }
        ExportFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "name",
                "category",
                "category_ru",
                "language",
                "family",
                "root",
                "tags",
                "notes",
                "meaning",
            ])?;
            for entry in entries {
                writer.write_record([
                    entry.name.as_str(),
                    entry.category.slug(),
                    entry.category.label_ru(),
                    entry.language_name.as_str(),
                    entry.family_name.as_str(),
                    entry.root.as_str(),
                    entry.tags.join("; ").as_str(),
                    entry.notes.as_str(),
                    entry.meaning.as_str(),
                ])?;
            }
            let bytes = writer
                .into_inner()
                .map_err(|e| OnomasticonError::Io(e.into_error()))?;
            String::from_utf8(bytes).map_err(|e| OnomasticonError::InvalidExport(e.to_string()))
        }
        ExportFormat::Txt => {
            let mut out = String::new();
            out.push_str(&format!("# Onomasticon: {project_name}\n\n"));
            let mut current_group = String::new();
            let mut sorted = entries.to_vec();
            sorted.sort_by(|a, b| {
                a.language_name
                    .cmp(&b.language_name)
                    .then_with(|| a.category.cmp(&b.category))
                    .then_with(|| a.name.cmp(&b.name))
            });

            for entry in sorted {
                let group = format!("[{} — {}]", entry.language_name, entry.category.label_ru());
                if group != current_group {
                    if !current_group.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&group);
                    out.push('\n');
                    current_group = group;
                }
                let mut line = if entry.meaning.trim().is_empty() {
                    entry.name.clone()
                } else {
                    format!("{} — {}", entry.name, entry.meaning)
                };
                if !entry.notes.trim().is_empty() {
                    line.push_str(&format!("  # {}", entry.notes));
                }
                out.push_str(&line);
                out.push('\n');
            }
            Ok(out)
        }
        ExportFormat::Markdown => {
            let mut out = String::new();
            out.push_str(&format!("# Onomasticon: {project_name}\n\n"));
            out.push_str("| Название | Категория | Основа | Язык | Семья | Заметки | Значение |\n");
            out.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");
            for entry in entries {
                let esc = |s: &str| s.replace('|', "\\|").replace('\n', " ");
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} | {} |\n",
                    esc(&entry.name),
                    entry.category.label_ru(),
                    esc(&entry.root),
                    esc(&entry.language_name),
                    esc(&entry.family_name),
                    esc(&entry.notes),
                    esc(&entry.meaning),
                ));
            }
            Ok(out)
        }
    }
}
