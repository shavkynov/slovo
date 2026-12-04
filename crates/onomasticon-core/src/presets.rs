use crate::morphology::{CategoryMorphology, MorphologyConfig, NameCategory};
use crate::phonology::{SoundChangeChain, SoundChangeRule};
use crate::storage::{CanonEntry, LanguageNode, OnomasticonProject};

impl OnomasticonProject {
    /// Builds a rich ready-to-use starter project with Cyrillic and Latin language families.
    pub fn starter_project() -> Self {
        let mut project = OnomasticonProject {
            version: "1.0".to_string(),
            name: "Хроники Севера и Эльдории".to_string(),
            description: "Стартовая языковая экосистема (кириллица + латиница)".to_string(),
            families: Vec::new(),
            languages: Vec::new(),
            canon: Vec::new(),
        };

        // 1. Northern Slavic family (Cyrillic)
        let slavic_fam = project.add_family(
            "Северно-славянская семья",
            "Древние северные наречия с мягкими сонорными и формантами -град/-дар",
        );

        let slavic_corpus = vec![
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
            "волколак",
            "берестен",
            "каменног",
            "сребродар",
            "черногор",
            "твердислав",
            "любомир",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let mut old_north = LanguageNode::new_base(
            slavic_fam.id.clone(),
            "Старосеверный праязык",
            slavic_corpus,
        );
        old_north.description = "Базовый славяно-фэнтезийный праязык".to_string();
        old_north.morphology = slavic_morphology();
        let old_north_id = old_north.id.clone();
        project.languages.push(old_north);

        if let Ok(mut south_river) = project.add_dialect(&old_north_id, "Южноречный диалект")
        {
            south_river.description =
                "Озвончение глухих между гласными, начальное к->г и сужение ор->ур".to_string();
            south_river.sound_changes = SoundChangeChain::new(vec![
                SoundChangeRule::new(
                    "Интервокальное озвончение т -> д",
                    "т",
                    "д",
                    Some("{V}".into()),
                    Some("{V}".into()),
                ),
                SoundChangeRule::new(
                    "Начальное озвончение к -> г",
                    "к",
                    "г",
                    Some("#".into()),
                    None,
                ),
                SoundChangeRule::new(
                    "Сужение в исходе ор -> ур",
                    "ор",
                    "ур",
                    None,
                    Some("#".into()),
                ),
                SoundChangeRule::new(
                    "Оглушение звонких на конце слова",
                    "{voiced}",
                    "{voiceless}",
                    None,
                    Some("#".into()),
                ),
            ]);
            project.languages.push(south_river);
        }

        // 2. Eldarin-Nordic family (Latin)
        let eldarin_fam = project.add_family(
            "Eldarin-Nordic Family",
            "Elvish and northern highland tongues with liquid clusters and -heim/-dor formants",
        );

        let latin_corpus = vec![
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
            "maedhros",
            "fingolfin",
            "elwing",
            "nimrodel",
            "calaquen",
            "tirion",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let mut high_aeloria =
            LanguageNode::new_base(eldarin_fam.id.clone(), "High Aeloria", latin_corpus);
        high_aeloria.description = "Classical Latin-script proto-tongue".to_string();
        high_aeloria.morphology = eldarin_morphology();
        let high_aeloria_id = high_aeloria.id.clone();
        project.languages.push(high_aeloria);

        if let Ok(mut ironfjord) = project.add_dialect(&high_aeloria_id, "Ironfjord Dialect") {
            ironfjord.description =
                "Harsh northern consonant hardening and final -on -> -un shift".to_string();
            ironfjord.sound_changes = SoundChangeChain::new(vec![
                SoundChangeRule::new("Initial th -> d", "th", "d", Some("#".into()), None),
                SoundChangeRule::new(
                    "Pre-rhotic lowering e -> a",
                    "e",
                    "a",
                    None,
                    Some("r".into()),
                ),
                SoundChangeRule::new(
                    "Final rounding on -> un",
                    "on",
                    "un",
                    None,
                    Some("#".into()),
                ),
            ]);
            project.languages.push(ironfjord);
        }

        // Seed initial Canon entries so the Canon/Export tab is immediately demonstrable.
        project.canon.push(CanonEntry {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Светоград".to_string(),
            root: "Свето".to_string(),
            category: NameCategory::Settlement,
            language_id: old_north_id.clone(),
            language_name: "Старосеверный праязык".to_string(),
            family_name: slavic_fam.name.clone(),
            notes: "Стольный город на слиянии двух рек".to_string(),
            meaning: "светлая крепость у слияния рек".to_string(),
            tags: vec!["столица".to_string(), "север".to_string()],
        });
        project.canon.push(CanonEntry {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Valandorheim".to_string(),
            root: "Valandor".to_string(),
            category: NameCategory::Settlement,
            language_id: high_aeloria_id,
            language_name: "High Aeloria".to_string(),
            family_name: eldarin_fam.name,
            notes: "Highland citadel".to_string(),
            meaning: "обитель могучих владык".to_string(),
            tags: vec!["citadel".to_string()],
        });

        project
    }
}

fn slavic_morphology() -> MorphologyConfig {
    MorphologyConfig {
        avoid_double_letters: true,
        smooth_vowel_hiatus: true,
        categories: vec![
            CategoryMorphology {
                category: NameCategory::MaleName,
                prefix_probability: 0.0,
                suffix_probability: 0.25,
                connecting_vowel: None,
                prefixes: vec![],
                suffixes: vec!["-мир".into(), "-слав".into(), "-бор".into(), "-яр".into()],
            },
            CategoryMorphology {
                category: NameCategory::FemaleName,
                prefix_probability: 0.0,
                suffix_probability: 0.90,
                connecting_vowel: None,
                prefixes: vec![],
                suffixes: vec![
                    "-а".into(),
                    "-ия".into(),
                    "-слава".into(),
                    "-мира".into(),
                    "-лада".into(),
                ],
            },
            CategoryMorphology {
                category: NameCategory::Surname,
                prefix_probability: 0.15,
                suffix_probability: 0.95,
                connecting_vowel: None,
                prefixes: vec!["из рода ".into()],
                suffixes: vec!["-ов".into(), "-ин".into(), "-ский".into(), "-вич".into()],
            },
            CategoryMorphology {
                category: NameCategory::Settlement,
                prefix_probability: 0.25,
                suffix_probability: 0.85,
                connecting_vowel: Some("о".into()),
                prefixes: vec![
                    "Ново-".into(),
                    "Бело-".into(),
                    "Усть-".into(),
                    "Велико-".into(),
                ],
                suffixes: vec![
                    "-град".into(),
                    "-дар".into(),
                    "-славль".into(),
                    "-ск".into(),
                    "-бор".into(),
                ],
            },
            CategoryMorphology {
                category: NameCategory::Hydrology,
                prefix_probability: 0.15,
                suffix_probability: 0.85,
                connecting_vowel: Some("о".into()),
                prefixes: vec!["Тихо-".into(), "Быстро-".into()],
                suffixes: vec!["-вод".into(), "-речье".into(), "-ица".into(), "-яга".into()],
            },
            CategoryMorphology {
                category: NameCategory::Region,
                prefix_probability: 0.20,
                suffix_probability: 0.85,
                connecting_vowel: Some("о".into()),
                prefixes: vec!["Верхне-".into(), "За-".into()],
                suffixes: vec![
                    "-тау".into(),
                    "-горск".into(),
                    "-хребет".into(),
                    "-край".into(),
                    "-долье".into(),
                ],
            },
        ],
    }
}

fn eldarin_morphology() -> MorphologyConfig {
    MorphologyConfig {
        avoid_double_letters: true,
        smooth_vowel_hiatus: true,
        categories: vec![
            CategoryMorphology {
                category: NameCategory::MaleName,
                prefix_probability: 0.0,
                suffix_probability: 0.25,
                connecting_vowel: None,
                prefixes: vec![],
                suffixes: vec!["-ion".into(), "-or".into(), "-il".into(), "-rand".into()],
            },
            CategoryMorphology {
                category: NameCategory::FemaleName,
                prefix_probability: 0.0,
                suffix_probability: 0.85,
                connecting_vowel: None,
                prefixes: vec![],
                suffixes: vec!["-iel".into(), "-wen".into(), "-eth".into(), "-ia".into()],
            },
            CategoryMorphology {
                category: NameCategory::Surname,
                prefix_probability: 0.65,
                suffix_probability: 0.45,
                connecting_vowel: None,
                prefixes: vec!["van ".into(), "von ".into(), "al-".into()],
                suffixes: vec!["-son".into(), "-born".into(), "-gard".into()],
            },
            CategoryMorphology {
                category: NameCategory::Settlement,
                prefix_probability: 0.20,
                suffix_probability: 0.90,
                connecting_vowel: Some("o".into()),
                prefixes: vec!["al-".into(), "High ".into(), "Port ".into()],
                suffixes: vec![
                    "-heim".into(),
                    "-burg".into(),
                    "-dor".into(),
                    "-hold".into(),
                ],
            },
            CategoryMorphology {
                category: NameCategory::Hydrology,
                prefix_probability: 0.20,
                suffix_probability: 0.85,
                connecting_vowel: Some("a".into()),
                prefixes: vec!["Silver ".into(), "al-".into()],
                suffixes: vec![
                    "-mere".into(),
                    "-wash".into(),
                    "-fjord".into(),
                    "-run".into(),
                ],
            },
            CategoryMorphology {
                category: NameCategory::Region,
                prefix_probability: 0.15,
                suffix_probability: 0.85,
                connecting_vowel: Some("a".into()),
                prefixes: vec!["North ".into()],
                suffixes: vec![
                    "-peak".into(),
                    "-vale".into(),
                    "-march".into(),
                    "-fell".into(),
                ],
            },
        ],
    }
}
