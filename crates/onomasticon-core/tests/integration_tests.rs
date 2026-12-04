use std::collections::BTreeSet;

use onomasticon_core::{
    count_syllables, describe_name_meaning, export_entries, extract_clusters, parse_corpus_input,
    word_to_cv_pattern, AlphabetConfig, Analyzer, ExportFormat, FlavorEngine, FlavorRequest,
    GenerationConfig, MarkovOrder, MorphologyBuilder, MorphologyConfig, NameCategory,
    OnomasticonProject, PhonotacticsConfig, PhonotacticsValidator, PlaceSubkind, ScriptKind,
    SoundChangeChain, SoundChangeRule, StyleFlavor, WordGenerator,
};

#[test]
fn unicode_cyrillic_and_latin_analysis() {
    let alpha = AlphabetConfig::default();

    // Verify Cyrillic special letters (ё, й, ь, я, щ) and Latin diacritics (ä, ö, š, č)
    assert_eq!(word_to_cv_pattern("эльдар", &alpha), "VCCVC");
    assert_eq!(word_to_cv_pattern("щёлков", &alpha), "CVCCVC");
    assert_eq!(word_to_cv_pattern("страж", &alpha), "CCCVC");
    assert_eq!(word_to_cv_pattern("jörmungandr", &alpha), "CVCCVCCVCCC");
    assert_eq!(word_to_cv_pattern("český", &alpha), "CVCCV");

    assert_eq!(count_syllables("ярослав", &alpha), 3);
    assert_eq!(count_syllables("эльдар", &alpha), 2);
    assert_eq!(count_syllables("áënor", &alpha), 3);

    let (c_clusters, v_clusters) = extract_clusters("встреча", &alpha);
    assert_eq!(c_clusters, vec!["встр", "ч"]);
    assert_eq!(v_clusters, vec!["е", "а"]);

    let raw = "Эльдар, щёлков;\nЯрослав\nАэлин, Мёдвей, Šárka";
    let parsed = parse_corpus_input(raw);
    assert_eq!(
        parsed,
        vec!["эльдар", "щёлков", "ярослав", "аэлин", "мёдвей", "šárka"]
    );

    let profile = Analyzer::analyze(&parsed, &alpha).expect("profile should analyze");
    assert_eq!(profile.length_stats.min_chars, 5);
    assert_eq!(profile.length_stats.max_chars, 7);
    assert!((profile.length_stats.median_chars - 6.0).abs() < 0.01);
    assert!(profile.attested_consonant_clusters.contains("лд"));
}

#[test]
fn deterministic_generation_cyrillic_fantasy_corpus() {
    let alpha = AlphabetConfig::default();
    let corpus: Vec<String> = vec![
        "белояр",
        "светозар",
        "радомир",
        "ярослав",
        "велимир",
        "тихомир",
        "борислав",
        "всеволод",
        "ратибор",
        "добромысл",
        "ладомир",
        "златозар",
        "миролюб",
        "станислав",
        "ярополк",
        "гостомысл",
        "святогор",
        "твердислав",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let profile = Analyzer::analyze(&corpus, &alpha).expect("analyze cyrillic corpus");
    let config = GenerationConfig {
        count: 15,
        temperature: 0.95,
        markov_order: MarkovOrder::Auto,
        min_length: Some(5),
        max_length: Some(10),
        seed: Some(42),
        phonotactics: PhonotacticsConfig::default(),
    };

    let run1 = WordGenerator::generate(&profile, &alpha, &config).expect("generate run 1");
    let run2 = WordGenerator::generate(&profile, &alpha, &config).expect("generate run 2");

    assert_eq!(run1.seed_used, 42);
    assert_eq!(
        run1.words, run2.words,
        "fixed seed must be 100% deterministic"
    );
    assert_eq!(run1.words.len(), 15);

    let corpus_set: BTreeSet<String> = corpus.into_iter().collect();
    let mut batch_set = BTreeSet::new();
    for word in &run1.words {
        let len = word.chars().count();
        assert!(
            (5..=10).contains(&len),
            "word {word} length {len} out of bounds"
        );
        assert!(
            !corpus_set.contains(word),
            "generated word {word} duplicated corpus"
        );
        assert!(
            batch_set.insert(word.clone()),
            "generated batch contained duplicate {word}"
        );
        assert!(
            PhonotacticsValidator::validate_word(word, &profile, &alpha, &config.phonotactics),
            "generated word {word} failed phonotactics"
        );
    }
}

#[test]
fn deterministic_generation_latin_fantasy_corpus_and_phonotactics_filter() {
    let alpha = AlphabetConfig::default();
    let corpus: Vec<String> = vec![
        "aelindor",
        "thalorien",
        "celebrim",
        "valandor",
        "elendil",
        "galadhon",
        "mithrand",
        "lorien",
        "silmaril",
        "gondolin",
        "aragorn",
        "finrod",
        "turgon",
        "beren",
        "luthien",
        "feanor",
        "nimrodel",
        "tirion",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let profile = Analyzer::analyze(&corpus, &alpha).expect("analyze latin corpus");
    let config = GenerationConfig {
        count: 16,
        temperature: 1.0,
        markov_order: MarkovOrder::Order3,
        min_length: Some(5),
        max_length: Some(10),
        seed: Some(1337),
        phonotactics: PhonotacticsConfig::default(),
    };

    let output = WordGenerator::generate(&profile, &alpha, &config).expect("generate latin words");
    assert_eq!(output.words.len(), 16);

    // Explicitly verify PhonotacticsValidator rejects bad clusters & duplicates.
    assert!(!PhonotacticsValidator::validate_word(
        "aelindor",
        &profile,
        &alpha,
        &config.phonotactics
    ));
    assert!(!PhonotacticsValidator::validate_word(
        "brktpl",
        &profile,
        &alpha,
        &config.phonotactics
    ));
    assert!(!PhonotacticsValidator::validate_word(
        "aaaelin",
        &profile,
        &alpha,
        &config.phonotactics
    ));
    assert!(!PhonotacticsValidator::validate_word(
        "ьанор",
        &profile,
        &alpha,
        &config.phonotactics
    ));
}

#[test]
fn sound_changes_and_dialect_evolution() {
    let alpha = AlphabetConfig::default();

    let r1 = SoundChangeRule::parse("т -> д / {V}_{V}").expect("intervocalic voicing");
    let r2 = SoundChangeRule::parse("к -> г / #_").expect("initial voicing");
    let r3 = SoundChangeRule::parse("он -> ун / _#").expect("final vowel raising");
    let r4 = SoundChangeRule::parse("{voiced} -> {voiceless} / _#").expect("final devoicing");
    let mut r5 = SoundChangeRule::parse("т -> ть / _[еиёя]").expect("palatalization");
    r5.enabled = false;

    let chain = SoundChangeChain::new(vec![r1, r2, r3, r4, r5]);

    assert_eq!(chain.apply_word("катаон", &alpha), "гадаун");
    assert_eq!(chain.apply_word("карат", &alpha), "гарат");
    assert_eq!(chain.apply_word("город", &alpha), "горот");
    assert_eq!(chain.apply_word("море", &alpha), "море");
    assert_eq!(chain.apply_word("Каменград", &alpha), "Гаменграт");

    let transformed = chain.apply_corpus(&["катон".into(), "ветер".into(), "мир".into()], &alpha);
    assert_eq!(transformed, vec!["гадун", "ведер", "мир"]);

    let trace = chain.trace_word("катаон", &alpha);
    assert_eq!(trace.len(), 3);
    assert_eq!(trace[0].1, "кадаон");
    assert_eq!(trace[1].1, "гадаон");
    assert_eq!(trace[2].1, "гадаун");

    // Enabling palatalization rule changes 'те' -> 'тье'
    let mut active_palatal = chain.clone();
    active_palatal.rules[4].enabled = true;
    assert_eq!(active_palatal.apply_word("темир", &alpha), "тьемир");

    // Verify project-level dialect inheritance + generation works end-to-end.
    let project = OnomasticonProject::starter_project();
    let dialect = project
        .languages
        .iter()
        .find(|l| l.name == "Южноречный диалект")
        .expect("starter dialect present");

    let preview = project
        .preview_corpus_shifts(&dialect.id, 5)
        .expect("preview corpus shifts");
    assert_eq!(preview.len(), 5);

    let generated = project
        .generate_for_language(&dialect.id, NameCategory::Settlement, Some(99))
        .expect("dialect generation");
    assert!(!generated.items.is_empty());
}

#[test]
fn morphology_toponym_assembly_and_junction_dedup() {
    let alpha = AlphabetConfig::default();
    let cfg = MorphologyConfig::default();

    // Double-letter prevention at boundary: "тар" + "-ра" -> "Тара", "вал" + "-лхейм" -> "Валхейм"
    assert_eq!(
        MorphologyBuilder::join_stem_and_suffix("тар", "-ра", &alpha, &cfg, None),
        "Тара"
    );
    assert_eq!(
        MorphologyBuilder::join_stem_and_suffix("вал", "-лхейм", &alpha, &cfg, None),
        "Валхейм"
    );

    // Soft sign removal before consonant-initial suffix: "камень" + "-ск" -> "Каменск"
    assert_eq!(
        MorphologyBuilder::join_stem_and_suffix("камень", "-ск", &alpha, &cfg, None),
        "Каменск"
    );

    // Standard toponym formants
    assert_eq!(
        MorphologyBuilder::join_stem_and_suffix("светозар", "-град", &alpha, &cfg, None),
        "Светозарград"
    );
    assert_eq!(
        MorphologyBuilder::join_stem_and_suffix("алтай", "-тау", &alpha, &cfg, None),
        "Алтайтау"
    );

    // Connecting vowel bridge when 2+2 consonants collide
    assert_eq!(
        MorphologyBuilder::join_stem_and_suffix("светл", "-град", &alpha, &cfg, Some('о')),
        "Светлоград"
    );

    // Vowel hiatus smoothing
    assert_eq!(
        MorphologyBuilder::join_stem_and_suffix("миро", "-а", &alpha, &cfg, None),
        "Мира"
    );

    // Prefix styles: unbound particle ("ван "), hyphenated ("аль-", "Усть-"), bound ("Бел")
    assert_eq!(
        MorphologyBuilder::join_prefix_and_base("ван ", "Дарк", &alpha, &cfg),
        "ван Дарк"
    );
    assert_eq!(
        MorphologyBuilder::join_prefix_and_base("аль-", "Кабир", &alpha, &cfg),
        "аль-Кабир"
    );
    assert_eq!(
        MorphologyBuilder::join_prefix_and_base("Усть-", "Каменск", &alpha, &cfg),
        "Усть-Каменск"
    );
    assert_eq!(
        MorphologyBuilder::join_prefix_and_base("Бел", "Лояр", &alpha, &cfg),
        "Белояр"
    );
}

#[test]
fn project_roundtrip_json_toml_and_exports() {
    let project = OnomasticonProject::starter_project();

    // 1. JSON round-trip
    let json_str = project.to_json().expect("serialize JSON");
    let from_json = OnomasticonProject::from_json(&json_str).expect("deserialize JSON");
    assert_eq!(project, from_json);

    // 2. TOML round-trip
    let toml_str = project.to_toml().expect("serialize TOML");
    let from_toml = OnomasticonProject::from_toml(&toml_str).expect("deserialize TOML");
    assert_eq!(project, from_toml);

    // 3. File save/load round-trip in temp dir
    let temp_dir = std::env::temp_dir();
    let json_path = temp_dir.join("onomasticon_test_project.json");
    let toml_path = temp_dir.join("onomasticon_test_project.toml");

    project.save_to_file(&json_path).expect("save JSON file");
    project.save_to_file(&toml_path).expect("save TOML file");

    let loaded_json = OnomasticonProject::load_from_file(&json_path).expect("load JSON file");
    let loaded_toml = OnomasticonProject::load_from_file(&toml_path).expect("load TOML file");
    assert_eq!(project, loaded_json);
    assert_eq!(project, loaded_toml);

    let _ = std::fs::remove_file(&json_path);
    let _ = std::fs::remove_file(&toml_path);

    // 4. Exports in JSON, CSV, TXT, Markdown
    let exp_json =
        export_entries(&project.canon, &project.name, ExportFormat::Json).expect("export JSON");
    assert!(exp_json.contains("Светоград"));
    assert!(exp_json.contains("Valandorheim"));

    let exp_csv =
        export_entries(&project.canon, &project.name, ExportFormat::Csv).expect("export CSV");
    assert!(exp_csv.starts_with("name,category,category_ru,language,family,root,tags,notes"));
    assert!(exp_csv.contains("Светоград,settlement"));

    let exp_txt =
        export_entries(&project.canon, &project.name, ExportFormat::Txt).expect("export TXT");
    assert!(exp_txt.contains("Светоград"));

    let exp_md = export_entries(&project.canon, &project.name, ExportFormat::Markdown)
        .expect("export Markdown");
    assert!(exp_md.contains("| Название | Категория |"));
    assert!(exp_md.contains("| Светоград |"));
}

#[test]
fn world_tree_management_all_categories_and_single_regen() {
    let mut project = OnomasticonProject::starter_project();
    let initial_fam_count = project.families.len();
    let initial_lang_count = project.languages.len();

    let first_lang_id = project.languages[0].id.clone();

    // Generate across all 6 categories
    for &cat in NameCategory::all() {
        let batch = project
            .generate_for_language(&first_lang_id, cat, Some(2026))
            .expect("generate for category");
        assert!(!batch.items.is_empty(), "category {:?} returned empty", cat);
    }

    // Regenerate a single non-colliding item
    let batch = project
        .generate_for_language(&first_lang_id, NameCategory::Settlement, Some(77))
        .expect("initial batch");
    let exclude: Vec<String> = batch.items.iter().map(|i| i.name.clone()).collect();
    let replacement = project
        .regenerate_single(&first_lang_id, NameCategory::Settlement, &exclude, Some(88))
        .expect("single regen");
    assert!(!exclude.contains(&replacement.name));

    // Add to canon and remove from canon
    let added = project.add_to_canon(replacement.clone(), "Тестовая запись", vec!["тест".into()]);
    assert!(project.canon.iter().any(|c| c.id == added.id));
    project.remove_from_canon(&added.id);
    assert!(!project.canon.iter().any(|c| c.id == added.id));

    // Clone & delete language and family
    let cloned_lang = project.clone_language(&first_lang_id).expect("clone lang");
    assert_eq!(project.languages.len(), initial_lang_count + 1);
    project
        .delete_language(&cloned_lang.id)
        .expect("delete cloned lang");
    assert_eq!(project.languages.len(), initial_lang_count);

    let fam_id = project.families[0].id.clone();
    let cloned_fam = project.clone_family(&fam_id).expect("clone family");
    assert_eq!(project.families.len(), initial_fam_count + 1);
    project
        .delete_family(&cloned_fam.id)
        .expect("delete cloned family");
    assert_eq!(project.families.len(), initial_fam_count);
    assert_eq!(project.languages.len(), initial_lang_count);
}

#[test]
fn flavor_engine_prevents_verbatim_chunk_splicing() {
    let inputs = vec![
        "Белояр".to_string(),
        "Светозар".to_string(),
        "Радомир".to_string(),
        "Ярослав".to_string(),
        "Велимир".to_string(),
    ];

    let mut forbidden_4grams = BTreeSet::new();
    for word in &inputs {
        let chars: Vec<char> = AlphabetConfig::normalize_word(word).chars().collect();
        for w in chars.windows(4) {
            forbidden_4grams.insert(w.iter().collect::<String>());
        }
    }

    let req = FlavorRequest {
        examples: inputs.clone(),
        flavor: StyleFlavor::Slavic,
        creativity: 0.55,
        count: 12,
        place_subkind: PlaceSubkind::All,
        exotic_boost: false,
        script_override: None,
        seed: Some(101),
    };

    let suite = FlavorEngine::generate_suite(&req).expect("flavor suite");
    assert_eq!(suite.detected_script, ScriptKind::Cyrillic);
    assert_eq!(suite.resolved_flavor, StyleFlavor::Slavic);
    assert_eq!(suite.male_names.len(), 12);
    assert_eq!(suite.female_names.len(), 12);
    assert_eq!(suite.surnames.len(), 12);
    assert_eq!(suite.places.len(), 12);

    let input_lower: BTreeSet<String> = inputs
        .iter()
        .map(|s| AlphabetConfig::normalize_word(s))
        .collect();

    for item in suite
        .male_names
        .iter()
        .chain(&suite.female_names)
        .chain(&suite.surnames)
        .chain(&suite.places)
    {
        let norm_name = AlphabetConfig::normalize_word(&item.name);
        assert!(
            !input_lower.contains(&norm_name),
            "generated item {} matched input word",
            item.name
        );

        let root_chars: Vec<char> = AlphabetConfig::normalize_word(&item.root).chars().collect();
        for w in root_chars.windows(4) {
            let chunk: String = w.iter().collect();
            assert!(
                !forbidden_4grams.contains(&chunk),
                "generated root {} spliced verbatim 4-gram '{}' from inputs",
                item.root,
                chunk
            );
        }
    }
}

#[test]
fn flavor_engine_eastern_mixed_input_and_cyrillic_euphony() {
    let req = FlavorRequest {
        examples: vec![
            "Тамерлан".into(),
            "Самарканд".into(),
            "Аль-Фараби".into(),
            "Шираз".into(),
        ],
        flavor: StyleFlavor::Eastern,
        creativity: 0.60,
        count: 12,
        place_subkind: PlaceSubkind::All,
        exotic_boost: false,
        script_override: None,
        seed: Some(404),
    };

    let suite = FlavorEngine::generate_suite(&req).expect("eastern suite");
    assert_eq!(suite.detected_script, ScriptKind::Cyrillic);
    assert_eq!(suite.resolved_flavor, StyleFlavor::Eastern);

    let forbidden_bigrams = ["жы", "шы", "чя", "щя", "чю", "щю", "гы", "кы", "хы"];
    let cyr_vowels = "аеёиоуыэюяіїє";

    for item in suite
        .male_names
        .iter()
        .chain(&suite.female_names)
        .chain(&suite.surnames)
        .chain(&suite.places)
    {
        let lower = AlphabetConfig::normalize_word(&item.name);
        for bg in forbidden_bigrams {
            assert!(
                !lower.contains(bg),
                "forbidden Cyrillic bigram '{}' found in {}",
                bg,
                item.name
            );
        }

        // Ensure 'э' does not appear immediately after a Cyrillic consonant
        let chars: Vec<char> = lower.chars().collect();
        for win in chars.windows(2) {
            if win[1] == 'э' {
                let prev_is_cons = ('а'..='я').contains(&win[0]) && !cyr_vowels.contains(win[0]);
                assert!(!prev_is_cons, "post-consonantal 'э' found in {}", item.name);
            }
        }
    }

    assert_ne!(suite.male_names[0].name, suite.female_names[0].name);
    assert_ne!(suite.surnames[0].name, suite.places[0].name);
}

#[test]
fn flavor_engine_latin_autodetection() {
    let req = FlavorRequest {
        examples: vec![
            "Valerius".into(),
            "Aurelia".into(),
            "Corvin".into(),
            "Ravengard".into(),
        ],
        flavor: StyleFlavor::Western,
        creativity: 0.55,
        count: 10,
        place_subkind: PlaceSubkind::All,
        exotic_boost: false,
        script_override: None,
        seed: Some(909),
    };

    let suite = FlavorEngine::generate_suite(&req).expect("latin suite");
    assert_eq!(suite.detected_script, ScriptKind::Latin);
    assert_eq!(suite.male_names.len(), 10);
    assert_eq!(suite.female_names.len(), 10);
    assert_eq!(suite.surnames.len(), 10);
    assert_eq!(suite.places.len(), 10);

    for item in suite
        .male_names
        .iter()
        .chain(&suite.female_names)
        .chain(&suite.surnames)
        .chain(&suite.places)
    {
        assert!(
            item.name
                .chars()
                .all(|c| c.is_ascii_alphabetic() || c == ' ' || c == '-'),
            "expected Latin characters in {}",
            item.name
        );
    }
}

#[test]
fn flavor_engine_empty_examples_and_seed_determinism() {
    let flavors = [
        StyleFlavor::Slavic,
        StyleFlavor::Eastern,
        StyleFlavor::Western,
        StyleFlavor::Nordic,
        StyleFlavor::Steppe,
        StyleFlavor::Mediterranean,
        StyleFlavor::HighFantasy,
        StyleFlavor::Auto,
    ];

    for flavor in flavors {
        let req = FlavorRequest {
            examples: Vec::new(),
            flavor,
            creativity: 0.55,
            count: 6,
            place_subkind: PlaceSubkind::All,
            exotic_boost: false,
            script_override: None,
            seed: Some(777),
        };
        let s1 = FlavorEngine::generate_suite(&req).expect("empty examples run 1");
        let s2 = FlavorEngine::generate_suite(&req).expect("empty examples run 2");
        assert_eq!(s1, s2, "seed determinism failed for {:?}", flavor);
        assert_eq!(s1.male_names.len(), 6);
        assert_eq!(s1.female_names.len(), 6);
        assert_eq!(s1.surnames.len(), 6);
        assert_eq!(s1.places.len(), 6);
    }
}

#[test]
fn flavor_engine_examples_strongly_influence_output_across_flavors() {
    let req_a = FlavorRequest {
        examples: vec![
            "Варган".into(),
            "Хорс".into(),
            "Карфаген".into(),
            "Дрогомир".into(),
        ],
        flavor: StyleFlavor::Eastern,
        creativity: 0.40,
        count: 14,
        place_subkind: PlaceSubkind::All,
        exotic_boost: false,
        script_override: None,
        seed: Some(2026),
    };
    let req_b = FlavorRequest {
        examples: vec![
            "Лилиана".into(),
            "Милена".into(),
            "Эвелина".into(),
            "Амалия".into(),
        ],
        flavor: StyleFlavor::Eastern,
        creativity: 0.40,
        count: 14,
        place_subkind: PlaceSubkind::All,
        exotic_boost: false,
        script_override: None,
        seed: Some(2026),
    };

    let suite_a = FlavorEngine::generate_suite(&req_a).expect("suite A");
    let suite_b = FlavorEngine::generate_suite(&req_b).expect("suite B");

    let names_a: Vec<String> = suite_a
        .male_names
        .iter()
        .chain(&suite_a.female_names)
        .map(|i| i.root.clone())
        .collect();
    let names_b: Vec<String> = suite_b
        .male_names
        .iter()
        .chain(&suite_b.female_names)
        .map(|i| i.root.clone())
        .collect();
    assert_ne!(
        names_a, names_b,
        "user examples must strongly shape outputs"
    );

    let count_chars = |roots: &[String], set: &str| -> usize {
        roots
            .iter()
            .flat_map(|r| {
                AlphabetConfig::normalize_word(r)
                    .chars()
                    .collect::<Vec<_>>()
            })
            .filter(|c| set.contains(*c))
            .count()
    };

    let velar_rhotic_a = count_chars(&names_a, "вргкхд");
    let velar_rhotic_b = count_chars(&names_b, "вргкхд");
    let sonorant_a = count_chars(&names_a, "лмн");
    let sonorant_b = count_chars(&names_b, "лмн");

    assert!(
        velar_rhotic_a > velar_rhotic_b,
        "expected Set A velar/rhotic count ({velar_rhotic_a}) > Set B ({velar_rhotic_b})"
    );
    assert!(
        sonorant_b > sonorant_a,
        "expected Set B liquid/nasal sonorant count ({sonorant_b}) > Set A ({sonorant_a})"
    );
}

#[test]
fn every_generated_item_has_non_empty_semantic_meaning() {
    let cases = [
        (
            vec!["Яромир".into(), "Белозерск".into(), "Морозов".into()],
            StyleFlavor::Slavic,
        ),
        (
            vec!["Тамерлан".into(), "Шираз".into(), "Аль-Фараби".into()],
            StyleFlavor::Eastern,
        ),
        (
            vec!["Valerius".into(), "Aurelia".into(), "Ravengard".into()],
            StyleFlavor::Western,
        ),
    ];

    let mut project = OnomasticonProject::starter_project();

    for (examples, flavor) in cases {
        let suite = FlavorEngine::generate_suite(&FlavorRequest {
            examples,
            flavor,
            creativity: 0.45,
            count: 10,
            place_subkind: PlaceSubkind::All,
            exotic_boost: false,
            script_override: None,
            seed: Some(515),
        })
        .expect("suite");

        for col in [
            &suite.male_names,
            &suite.female_names,
            &suite.surnames,
            &suite.places,
        ] {
            let mut seen_meanings = BTreeSet::new();
            for item in col {
                assert!(
                    item.meaning.chars().count() >= 6,
                    "meaning too short for {}: '{}'",
                    item.name,
                    item.meaning
                );
                assert!(
                    seen_meanings.insert(item.meaning.clone()),
                    "duplicate meaning '{}' in column for {:?}",
                    item.meaning,
                    flavor
                );
            }
        }

        let entry = project.add_to_canon(suite.places[0].clone(), "", vec![]);
        assert_eq!(entry.meaning, suite.places[0].meaning);
    }

    let csv = project.export_canon(ExportFormat::Csv).expect("csv");
    assert!(csv.contains(",meaning"));
    let txt = project.export_canon(ExportFormat::Txt).expect("txt");
    assert!(txt.contains(" — "));
    let md = project.export_canon(ExportFormat::Markdown).expect("md");
    assert!(md.contains("| Значение |"));
    let json = project.export_canon(ExportFormat::Json).expect("json");
    assert!(json.contains("\"meaning\":"));
}

#[test]
fn etymology_accuracy_no_false_positives_or_gender_mismatches() {
    // 1. Ensure short roots like "ак" or "вор" do not match inside "Шакал", "Дракон", "Двор"
    let shakal = describe_name_meaning(
        "Шакал",
        "шакал",
        NameCategory::MaleName,
        StyleFlavor::Eastern,
        0,
    );
    assert!(
        !shakal.contains("светлый духом"),
        "false positive 'ак' in Шакал: {shakal}"
    );

    let drakon = describe_name_meaning(
        "Дракон",
        "дракон",
        NameCategory::MaleName,
        StyleFlavor::Grimdark,
        0,
    );
    assert!(
        !drakon.contains("светлый духом"),
        "false positive 'ак' in Дракон: {drakon}"
    );

    let dvor = describe_name_meaning(
        "Двор",
        "двор",
        NameCategory::MaleName,
        StyleFlavor::Slavic,
        0,
    );
    assert!(
        !dvor.contains("ворон"),
        "false positive 'вор' in Двор: {dvor}"
    );

    // 2. Ensure proper Russian gender agreement & no tautology on prefixed places
    let aksu = describe_name_meaning(
        "Ак-Су",
        "ак",
        NameCategory::Hydrology,
        StyleFlavor::Steppe,
        0,
    );
    assert!(
        !aksu.contains("белокаменный река"),
        "gender mismatch in Ак-Су: {aksu}"
    );
    assert!(
        aksu.contains("река") || aksu.contains("чистая"),
        "unexpected Ак-Су meaning: {aksu}"
    );

    let belograd = describe_name_meaning(
        "Белоград",
        "бел",
        NameCategory::Settlement,
        StyleFlavor::Slavic,
        0,
    );
    assert!(
        !belograd.contains("(белокаменный)"),
        "tautology in Белоград: {belograd}"
    );

    let ust = describe_name_meaning(
        "Усть-Каменск",
        "камень",
        NameCategory::Settlement,
        StyleFlavor::Slavic,
        0,
    );
    assert!(
        ust.contains("устья") && ust.contains("город"),
        "unexpected Усть-Каменск meaning: {ust}"
    );
}

#[test]
fn fantasy_flavors_dwarven_grimdark_arcane_generate_distinct_styles() {
    for (flavor, script) in [
        (StyleFlavor::Dwarven, ScriptKind::Cyrillic),
        (StyleFlavor::Grimdark, ScriptKind::Cyrillic),
        (StyleFlavor::Arcane, ScriptKind::Cyrillic),
        (StyleFlavor::Dwarven, ScriptKind::Latin),
        (StyleFlavor::Grimdark, ScriptKind::Latin),
        (StyleFlavor::Arcane, ScriptKind::Latin),
    ] {
        let suite = FlavorEngine::generate_suite(&FlavorRequest {
            examples: Vec::new(),
            flavor,
            creativity: 0.45,
            count: 10,
            place_subkind: PlaceSubkind::All,
            exotic_boost: false,
            script_override: Some(script),
            seed: Some(303),
        })
        .expect("fantasy suite");

        assert_eq!(suite.male_names.len(), 10);
        assert_eq!(suite.female_names.len(), 10);
        assert_eq!(suite.surnames.len(), 10);
        assert_eq!(suite.places.len(), 10);
        for item in suite
            .male_names
            .iter()
            .chain(&suite.female_names)
            .chain(&suite.surnames)
            .chain(&suite.places)
        {
            assert!(!item.meaning.is_empty());
        }
    }
}

#[test]
fn auto_mode_builds_bespoke_gendered_system_with_unisex_exceptions() {
    let suite = FlavorEngine::generate_suite(&FlavorRequest {
        examples: vec![
            "Кэлар".into(),
            "Тэрион".into(),
            "Дракхар".into(),
            "Лиара".into(),
            "Шайна".into(),
            "Миэлла".into(),
            "Валь-Кора".into(),
        ],
        flavor: StyleFlavor::Auto,
        creativity: 0.35,
        count: 12,
        place_subkind: PlaceSubkind::All,
        exotic_boost: false,
        script_override: None,
        seed: Some(808),
    })
    .expect("auto conlang suite");

    assert_eq!(suite.resolved_flavor, StyleFlavor::Auto);

    // Must not blindly fall back to Russian terrestrial -град/-ов
    assert!(
        !suite.places.iter().any(|p| p.name.ends_with("град")),
        "Auto conlang leaked terrestrial -град"
    );
    assert!(
        !suite
            .surnames
            .iter()
            .any(|s| s.name.ends_with("ов") || s.name.ends_with("ский")),
        "Auto conlang leaked terrestrial -ов/-ский"
    );

    // Verify gender dimorphism between non-unisex MaleName and FemaleName
    let male_non_unisex: Vec<_> = suite
        .male_names
        .iter()
        .filter(|i| i.gender_tag.is_none())
        .collect();
    let female_non_unisex: Vec<_> = suite
        .female_names
        .iter()
        .filter(|i| i.gender_tag.is_none())
        .collect();

    assert!(
        male_non_unisex
            .iter()
            .all(|i| !i.name.ends_with('а') && !i.name.ends_with('я')),
        "non-unisex male names should not end in -а/-я: {:?}",
        male_non_unisex.iter().map(|i| &i.name).collect::<Vec<_>>()
    );
    assert!(
        female_non_unisex
            .iter()
            .all(|i| i.name.ends_with('а') || i.name.ends_with('я') || i.name.ends_with("иа")),
        "non-unisex female names should carry open feminine endings: {:?}",
        female_non_unisex
            .iter()
            .map(|i| &i.name)
            .collect::<Vec<_>>()
    );

    // Verify Unisex exceptions exist in both columns
    let male_unisex_count = suite
        .male_names
        .iter()
        .filter(|i| i.gender_tag.as_deref() == Some("унисекс"))
        .count();
    let female_unisex_count = suite
        .female_names
        .iter()
        .filter(|i| i.gender_tag.as_deref() == Some("унисекс"))
        .count();
    assert!(
        male_unisex_count >= 1,
        "expected unisex exception in male column"
    );
    assert!(
        female_unisex_count >= 1,
        "expected unisex exception in female column"
    );
}

#[test]
fn exotic_hyphenated_and_apostrophe_names_supported() {
    let suite = FlavorEngine::generate_suite(&FlavorRequest {
        examples: vec!["Зул'Гарак".into(), "Мор-Кхар".into(), "Валь-Зар".into()],
        flavor: StyleFlavor::Grimdark,
        creativity: 0.45,
        count: 12,
        place_subkind: PlaceSubkind::All,
        exotic_boost: true,
        script_override: None,
        seed: Some(666),
    })
    .expect("exotic grimdark suite");

    let exotic_count = suite
        .male_names
        .iter()
        .chain(&suite.female_names)
        .chain(&suite.surnames)
        .chain(&suite.places)
        .filter(|i| i.name.contains('-') || i.name.contains('\''))
        .count();

    assert!(
        exotic_count >= 15,
        "expected many hyphenated/apostrophe names with exotic_boost=true, got {exotic_count}"
    );
}

// --- Regression tests: untrusted generation parameters and atomic saves -------------------

fn fresh_temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "onomasticon_{tag}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn oversized_count_from_project_file_is_clamped_not_panicking() {
    let mut project = OnomasticonProject::starter_project();
    let lang_id = project.languages[0].id.clone();

    // Simulate a hand-edited / corrupted project file.
    let json = project.to_json().expect("serialize");
    let mut value: serde_json::Value = serde_json::from_str(&json).expect("parse");
    value["languages"][0]["generation_config"]["count"] = serde_json::json!(u64::MAX / 2);
    project = OnomasticonProject::from_json(&value.to_string()).expect("load crafted project");

    let batch = project
        .generate_for_language(&lang_id, NameCategory::MaleName, Some(7))
        .expect("generation must succeed with a clamped count");
    assert!(!batch.items.is_empty());
    assert!(batch.items.len() <= onomasticon_core::MAX_GENERATION_COUNT);

    let direct = WordGenerator::generate(
        &Analyzer::analyze(
            &project.resolve_effective_corpus(&lang_id).unwrap(),
            &AlphabetConfig::default(),
        )
        .unwrap(),
        &AlphabetConfig::default(),
        &GenerationConfig {
            count: usize::MAX,
            seed: Some(7),
            ..GenerationConfig::default()
        },
    )
    .expect("direct generator call with usize::MAX count must not panic");
    assert!(direct.words.len() <= onomasticon_core::MAX_STEMS_PER_PASS);
}

#[test]
fn oversized_length_bounds_are_clamped_and_fast() {
    let mut project = OnomasticonProject::starter_project();
    let lang_id = project.languages[0].id.clone();
    {
        let gc = &mut project
            .find_language_mut(&lang_id)
            .unwrap()
            .generation_config;
        gc.min_length = Some(usize::MAX);
        gc.max_length = Some(1_000_000_000);
    }

    let started = std::time::Instant::now();
    let result = project.generate_for_language(&lang_id, NameCategory::MaleName, Some(3));
    // Before the fix this allocated a `max_length`-sized vector per attempt (OOM / minutes).
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "generation with absurd length bounds took {:?}",
        started.elapsed()
    );
    if let Ok(batch) = result {
        for item in &batch.items {
            assert!(item.root.chars().count() <= onomasticon_core::MAX_WORD_LENGTH);
        }
    }

    let sanitized = GenerationConfig {
        count: 0,
        min_length: Some(0),
        max_length: Some(usize::MAX),
        ..GenerationConfig::default()
    }
    .sanitized();
    assert_eq!(sanitized.count, 1);
    assert_eq!(
        sanitized.min_length,
        Some(onomasticon_core::MIN_WORD_LENGTH)
    );
    assert_eq!(
        sanitized.max_length,
        Some(onomasticon_core::MAX_WORD_LENGTH)
    );
}

#[test]
fn save_to_file_replaces_atomically_and_leaves_no_temp_files() {
    let dir = fresh_temp_dir("atomic_save");
    let path = dir.join("world.json");

    let mut project = OnomasticonProject::starter_project();
    project.save_to_file(&path).expect("first save");
    project.name = "Второе сохранение".to_string();
    project.save_to_file(&path).expect("overwrite save");

    let loaded = OnomasticonProject::load_from_file(&path).expect("load");
    assert_eq!(loaded.name, "Второе сохранение");

    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "world.json")
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_atomic_write_keeps_target_and_cleans_up() {
    let dir = fresh_temp_dir("atomic_fail");
    // The target is an existing non-empty directory, so the final rename must fail.
    let target = dir.join("occupied");
    std::fs::create_dir_all(target.join("inner")).unwrap();

    let err = onomasticon_core::write_atomic(&target, b"data");
    assert!(
        err.is_err(),
        "rename onto a non-empty directory should fail"
    );
    assert!(
        target.join("inner").is_dir(),
        "existing target must be untouched"
    );

    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "occupied")
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sound_rule_explicit_classes_and_uppercase_literals() {
    let alpha = AlphabetConfig::default();

    // Uppercase Latin letters in rules and contexts must act as literal characters,
    // NOT as Vowel / Consonant / Sonorant / Voiced / Voiceless wildcards.
    let s_to_z_before_a = SoundChangeRule::parse("S -> Z / #_A").expect("S -> Z / #_A");
    let chain_lit = SoundChangeChain::new(vec![s_to_z_before_a]);
    assert_eq!(chain_lit.apply_word("Sarin", &alpha), "Zarin");
    assert_eq!(chain_lit.apply_word("Selma", &alpha), "Selma");
    assert_eq!(chain_lit.apply_word("Larin", &alpha), "Larin");

    let t_after_s_before_v =
        SoundChangeRule::parse("T -> D / S_V").expect("T -> D / S_V should use literal s and v");
    let chain_sv = SoundChangeChain::new(vec![t_after_s_before_v]);
    assert_eq!(chain_sv.apply_word("stvor", &alpha), "sdvor");
    assert_eq!(chain_sv.apply_word("lta", &alpha), "lta");

    // Explicit {class} -> literal and {class} -> ∅ rules must transform words properly.
    let devoice_to_kh = SoundChangeRule::parse("{voiced} -> х / _#").expect("{voiced} -> х / _#");
    let drop_final_c = SoundChangeRule::parse("{C} -> ∅ / _#").expect("{C} -> ∅ / _#");
    let sonorant_to_n = SoundChangeRule::parse("{S} -> н / _#").expect("{S} -> н / _#");

    assert_eq!(
        SoundChangeChain::new(vec![devoice_to_kh]).apply_word("город", &alpha),
        "горох"
    );
    assert_eq!(
        SoundChangeChain::new(vec![drop_final_c]).apply_word("брат", &alpha),
        "бра"
    );
    assert_eq!(
        SoundChangeChain::new(vec![sonorant_to_n]).apply_word("мир", &alpha),
        "мин"
    );

    // Invalid class combinations & malformed contexts must be rejected with Err.
    for invalid in [
        "х -> {voiced}",
        "{voiced} -> {sonorant}",
        "{voiced} -> {voiced}",
        "{V} -> {C}",
        "{unknown} -> х",
        "{voiced -> х",
        "а -> б / {unknown}_",
        "а -> б / _#а",
        "0 -> а",
    ] {
        assert!(
            SoundChangeRule::parse(invalid).is_err(),
            "rule '{invalid}' unexpectedly parsed cleanly"
        );
    }
}

#[test]
fn apostrophe_separators_preserved_in_sound_changes() {
    let alpha = AlphabetConfig::default();
    let chain = SoundChangeChain::new(vec![
        SoundChangeRule::parse("к -> г / #_").expect("initial k -> g"),
        SoundChangeRule::parse("к -> х / _#").expect("final k -> kh"),
        SoundChangeRule::parse("т -> д / {V}_{V}").expect("intervocalic t -> d"),
    ]);

    assert_eq!(chain.apply_word("Зул'Карак", &alpha), "Зул'Гарах");
    assert_eq!(chain.apply_word("Валь'Катон", &alpha), "Валь'Гадон");
    assert_eq!(chain.apply_word("Zul'Karak", &alpha), "Zul'Karak");
    assert_eq!(chain.apply_word("O’Connor", &alpha), "O’Connor");
    assert_eq!(chain.apply_word("КалʼКата", &alpha), "ГалʼГада");
}

#[test]
fn comprehensive_generation_audit_all_modes() {
    let all_flavors = [
        StyleFlavor::Slavic,
        StyleFlavor::Eastern,
        StyleFlavor::Western,
        StyleFlavor::Nordic,
        StyleFlavor::Steppe,
        StyleFlavor::Mediterranean,
        StyleFlavor::HighFantasy,
        StyleFlavor::Dwarven,
        StyleFlavor::Grimdark,
        StyleFlavor::Arcane,
        StyleFlavor::Auto,
    ];

    // 1. Quick Mode across all 11 flavors (Cyrillic + Latin, empty and seeded examples)
    for script in [ScriptKind::Cyrillic, ScriptKind::Latin] {
        for &flavor in &all_flavors {
            let suite = FlavorEngine::generate_suite(&FlavorRequest {
                examples: Vec::new(),
                flavor,
                creativity: 0.45,
                count: 10,
                place_subkind: PlaceSubkind::All,
                exotic_boost: false,
                script_override: Some(script),
                seed: Some(505),
            })
            .expect("empty-corpus suite should generate");

            assert_eq!(suite.male_names.len(), 10);
            assert_eq!(suite.female_names.len(), 10);
            assert_eq!(suite.surnames.len(), 10);
            assert_eq!(suite.places.len(), 10);

            for item in suite
                .male_names
                .iter()
                .chain(&suite.female_names)
                .chain(&suite.surnames)
                .chain(&suite.places)
            {
                assert!(!item.name.trim().is_empty());
                assert!(!item.root.trim().is_empty());
                assert!(!item.meaning.trim().is_empty());
                assert!(
                    !item.name.contains("--") && !item.name.contains("''"),
                    "malformed separator in {:?}",
                    item
                );
            }
        }
    }

    // Typographic apostrophes & exotic boost + PlaceSubkind filters + regenerate_column
    for subkind in [
        PlaceSubkind::All,
        PlaceSubkind::Settlement,
        PlaceSubkind::Hydrology,
        PlaceSubkind::Region,
    ] {
        let suite = FlavorEngine::generate_suite(&FlavorRequest {
            examples: vec![
                "Зул’Гарак".into(),
                "Мор-Кхар".into(),
                "ВальʼОрион".into(),
                "Дракхар".into(),
            ],
            flavor: StyleFlavor::Grimdark,
            creativity: 0.45,
            count: 8,
            place_subkind: subkind,
            exotic_boost: true,
            script_override: None,
            seed: Some(717),
        })
        .expect("grimdark typographic apostrophe suite");
        assert_eq!(suite.places.len(), 8);

        let exclude: Vec<String> = suite.places.iter().map(|i| i.name.clone()).collect();
        let regen = FlavorEngine::regenerate_column(
            &FlavorRequest {
                examples: vec!["Зул’Гарак".into(), "Мор-Кхар".into()],
                flavor: StyleFlavor::Grimdark,
                creativity: 0.45,
                count: 4,
                place_subkind: subkind,
                exotic_boost: true,
                script_override: None,
                seed: Some(818),
            },
            NameCategory::Settlement,
            &exclude,
        )
        .expect("regenerate_column");
        assert_eq!(regen.len(), 4);
    }

    // Typographic apostrophe etymology recognition matches ASCII apostrophe
    let m_ascii = describe_name_meaning(
        "Зул'Гарак",
        "гарак",
        NameCategory::MaleName,
        StyleFlavor::Grimdark,
        0,
    );
    let m_typo = describe_name_meaning(
        "Зул’Гарак",
        "гарак",
        NameCategory::MaleName,
        StyleFlavor::Grimdark,
        0,
    );
    assert_eq!(m_ascii, m_typo);

    println!("=== Quick Mode sample (Slavic Cyrillic) ===");
    let sample_slavic = FlavorEngine::generate_suite(&FlavorRequest {
        examples: vec![
            "Яромир".into(),
            "Белозерск".into(),
            "Морозов".into(),
            "Лада".into(),
        ],
        flavor: StyleFlavor::Slavic,
        creativity: 0.40,
        count: 6,
        place_subkind: PlaceSubkind::All,
        exotic_boost: false,
        script_override: None,
        seed: Some(42),
    })
    .unwrap();
    for item in sample_slavic
        .male_names
        .iter()
        .take(3)
        .chain(sample_slavic.female_names.iter().take(3))
        .chain(sample_slavic.surnames.iter().take(3))
        .chain(sample_slavic.places.iter().take(3))
    {
        println!(
            "  [{}] {} — {}",
            item.category.slug(),
            item.name,
            item.meaning
        );
    }

    // 2. PRO Mode on minimal 5-word corpus (default starter for new base languages)
    let mut minimal = OnomasticonProject::default();
    let fam = minimal.add_family("Тест", "");
    let min_lang = minimal
        .add_base_language(
            &fam.id,
            "Новый язык",
            vec![
                "аэнор".into(),
                "валар".into(),
                "дарион".into(),
                "миран".into(),
                "талор".into(),
            ],
        )
        .expect("add base language");
    for &cat in NameCategory::all() {
        let batch = minimal
            .generate_for_language(&min_lang.id, cat, Some(99))
            .expect("minimal 5-word corpus should generate without error");
        assert!(!batch.items.is_empty());
        assert!(batch.items.iter().all(|i| !i.name.trim().is_empty()));
    }

    // 3. PRO Mode across all 4 starter languages/dialects and all 6 categories
    let project = OnomasticonProject::starter_project();
    for lang in &project.languages {
        for &cat in NameCategory::all() {
            let batch = project
                .generate_for_language(&lang.id, cat, Some(123))
                .expect("starter language generation");
            assert!(!batch.items.is_empty());
            let exclude: Vec<String> = batch.items.iter().map(|i| i.name.clone()).collect();
            let single = project
                .regenerate_single(&lang.id, cat, &exclude, Some(456))
                .expect("regenerate_single");
            assert!(!exclude.contains(&single.name));
        }
    }
}
