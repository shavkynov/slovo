//! `onomasticon-core` — Deterministic local linguistic engine for names and toponyms.

pub mod analyzer;
pub mod flavors;
pub mod generator;
pub mod morphology;
pub mod phonology;
pub mod presets;
pub mod storage;

use thiserror::Error;

pub use analyzer::{
    count_syllables, extract_clusters, parse_corpus_input, word_to_cv_pattern, AlphabetConfig,
    Analyzer, LanguageProfile, LengthStats, MarkovOrder, PhonemeClass, PositionalTable,
};
pub use flavors::{
    apply_orthographic_euphony, describe_name_meaning, detect_script, FlavorEngine, FlavorRequest,
    FlavorSuite, PlaceSubkind, ScriptKind, StyleFlavor,
};
pub use generator::{
    GenerationConfig, GenerationOutput, PhonotacticsConfig, PhonotacticsValidator, WordGenerator,
    MAX_GENERATION_COUNT, MAX_STEMS_PER_PASS, MAX_WORD_LENGTH, MIN_WORD_LENGTH,
};
pub use morphology::{
    CategoryMorphology, GeneratedItem, MorphologyBuilder, MorphologyConfig, NameCategory,
};
pub use phonology::{SoundChangeChain, SoundChangeRule};
pub use storage::{
    export_entries, write_atomic, CanonEntry, ExportFormat, GenerationBatch,
    LanguageAnalysisSummary, LanguageFamily, LanguageNode, OnomasticonProject,
};

/// Errors produced by `onomasticon-core` modules.
#[derive(Debug, Error)]
pub enum OnomasticonError {
    #[error("Корпус опорных слов пуст или не содержит подходящих слов")]
    EmptyCorpus,

    #[error("Не удалось сгенерировать слова, удовлетворяющие правилам фонотактики")]
    GenerationExhausted,

    #[error("Некорректное правило звукового сдвига: {0}")]
    InvalidSoundRule(String),

    #[error("Языковая семья не найдена: {0}")]
    FamilyNotFound(String),

    #[error("Язык или диалект не найден: {0}")]
    LanguageNotFound(String),

    #[error("Ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),

    #[error("Ошибка JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Ошибка TOML (сериализация): {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("Ошибка TOML (чтение): {0}")]
    TomlDeserialize(#[from] toml::de::Error),

    #[error("Ошибка CSV: {0}")]
    Csv(#[from] csv::Error),

    #[error("Ошибка экспорта: {0}")]
    InvalidExport(String),
}
