#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Mutex;

use onomasticon_core::{
    export_entries, parse_corpus_input, CanonEntry, ExportFormat, FlavorEngine, FlavorRequest,
    FlavorSuite, GeneratedItem, GenerationBatch, LanguageAnalysisSummary, LanguageNode,
    NameCategory, OnomasticonProject, PlaceSubkind, SoundChangeRule, StyleFlavor,
};
use serde::Serialize;
use tauri::State;

struct AppState {
    project: Mutex<OnomasticonProject>,
    current_file: Mutex<Option<PathBuf>>,
}

#[derive(Serialize)]
struct ProjectStateDto {
    project: OnomasticonProject,
    current_file: Option<String>,
}

#[derive(Serialize)]
struct CreateLanguageResponse {
    project: OnomasticonProject,
    new_language_id: String,
}

#[tauri::command]
fn get_state(state: State<'_, AppState>) -> Result<ProjectStateDto, String> {
    let project = state.project.lock().map_err(|e| e.to_string())?.clone();
    let current_file = state
        .current_file
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .map(|p| p.display().to_string());

    Ok(ProjectStateDto {
        project,
        current_file,
    })
}

#[tauri::command]
fn analyze_language(
    state: State<'_, AppState>,
    language_id: String,
) -> Result<LanguageAnalysisSummary, String> {
    let project = state.project.lock().map_err(|e| e.to_string())?;
    project
        .analyze_language(&language_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn update_project_meta(
    state: State<'_, AppState>,
    name: String,
    description: String,
) -> Result<OnomasticonProject, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    project.name = name;
    project.description = description;
    Ok(project.clone())
}

#[tauri::command]
fn create_family(state: State<'_, AppState>, name: String) -> Result<OnomasticonProject, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Название семьи не может быть пустым".to_string());
    }
    project.add_family(trimmed, "");
    Ok(project.clone())
}

#[tauri::command]
fn clone_family(
    state: State<'_, AppState>,
    family_id: String,
) -> Result<OnomasticonProject, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    project
        .clone_family(&family_id)
        .map_err(|e| e.to_string())?;
    Ok(project.clone())
}

#[tauri::command]
fn delete_family(
    state: State<'_, AppState>,
    family_id: String,
) -> Result<OnomasticonProject, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    project
        .delete_family(&family_id)
        .map_err(|e| e.to_string())?;
    Ok(project.clone())
}

#[tauri::command]
fn create_language(
    state: State<'_, AppState>,
    family_id: String,
    parent_id: Option<String>,
    name: String,
) -> Result<CreateLanguageResponse, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Название языка не может быть пустым".to_string());
    }

    let created = if let Some(pid) = parent_id {
        project
            .add_dialect(&pid, trimmed)
            .map_err(|e| e.to_string())?
    } else {
        let starter_corpus = vec![
            "аэнор".to_string(),
            "валар".to_string(),
            "дарион".to_string(),
            "миран".to_string(),
            "талор".to_string(),
            "элион".to_string(),
        ];
        project
            .add_base_language(&family_id, trimmed, starter_corpus)
            .map_err(|e| e.to_string())?
    };

    Ok(CreateLanguageResponse {
        new_language_id: created.id,
        project: project.clone(),
    })
}

#[tauri::command]
fn clone_language(
    state: State<'_, AppState>,
    language_id: String,
) -> Result<CreateLanguageResponse, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    let cloned = project
        .clone_language(&language_id)
        .map_err(|e| e.to_string())?;
    Ok(CreateLanguageResponse {
        new_language_id: cloned.id,
        project: project.clone(),
    })
}

#[tauri::command]
fn delete_language(
    state: State<'_, AppState>,
    language_id: String,
) -> Result<OnomasticonProject, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    project
        .delete_language(&language_id)
        .map_err(|e| e.to_string())?;
    Ok(project.clone())
}

#[tauri::command]
fn update_language(
    state: State<'_, AppState>,
    language: LanguageNode,
) -> Result<LanguageAnalysisSummary, String> {
    for rule in &language.sound_changes.rules {
        rule.validate().map_err(|e| e.to_string())?;
    }
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    let target = project
        .find_language_mut(&language.id)
        .ok_or_else(|| format!("Язык {} не найден", language.id))?;
    *target = language.clone();

    project
        .analyze_language(&language.id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn parse_sound_rule(notation: String, name: String) -> Result<SoundChangeRule, String> {
    let mut rule = SoundChangeRule::parse(&notation).map_err(|e| e.to_string())?;
    if !name.trim().is_empty() {
        rule.name = name.trim().to_string();
    }
    Ok(rule)
}

#[tauri::command]
fn generate_names(
    state: State<'_, AppState>,
    language_id: String,
    category: NameCategory,
    override_seed: Option<u64>,
) -> Result<GenerationBatch, String> {
    let project = state.project.lock().map_err(|e| e.to_string())?;
    project
        .generate_for_language(&language_id, category, override_seed)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn regenerate_single_name(
    state: State<'_, AppState>,
    language_id: String,
    category: NameCategory,
    exclude: Vec<String>,
) -> Result<GeneratedItem, String> {
    let project = state.project.lock().map_err(|e| e.to_string())?;
    project
        .regenerate_single(&language_id, category, &exclude, None)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn add_to_canon(
    state: State<'_, AppState>,
    item: GeneratedItem,
    notes: String,
    tags: Vec<String>,
) -> Result<Vec<CanonEntry>, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    project.add_to_canon(item, notes, tags);
    Ok(project.canon.clone())
}

#[tauri::command]
fn remove_from_canon(
    state: State<'_, AppState>,
    canon_id: String,
) -> Result<Vec<CanonEntry>, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    project.remove_from_canon(&canon_id);
    Ok(project.canon.clone())
}

#[tauri::command]
fn clear_canon(state: State<'_, AppState>) -> Result<Vec<CanonEntry>, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    project.canon.clear();
    Ok(project.canon.clone())
}

#[tauri::command]
fn new_project(state: State<'_, AppState>, use_starter: bool) -> Result<ProjectStateDto, String> {
    let next = if use_starter {
        OnomasticonProject::starter_project()
    } else {
        let mut empty = OnomasticonProject::default();
        let fam = empty.add_family("Основная семья", "");
        let _ = empty.add_base_language(
            &fam.id,
            "Новый язык",
            vec![
                "аэнор".into(),
                "валар".into(),
                "дарион".into(),
                "миран".into(),
                "талор".into(),
            ],
        );
        empty
    };

    {
        let mut guard = state.project.lock().map_err(|e| e.to_string())?;
        *guard = next.clone();
    }
    {
        let mut file_guard = state.current_file.lock().map_err(|e| e.to_string())?;
        *file_guard = None;
    }

    Ok(ProjectStateDto {
        project: next,
        current_file: None,
    })
}

#[tauri::command]
async fn save_project_dialog(
    state: State<'_, AppState>,
    preferred_format: Option<String>,
) -> Result<Option<String>, String> {
    let ext = preferred_format.unwrap_or_else(|| "json".to_string());
    let project_snapshot = state.project.lock().map_err(|e| e.to_string())?.clone();
    let default_name = format!(
        "{}.{}",
        project_snapshot
            .name
            .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_"),
        ext
    );

    let file = rfd::AsyncFileDialog::new()
        .set_title("Сохранить проект Onomasticon")
        .set_file_name(&default_name)
        .add_filter("Onomasticon JSON", &["json"])
        .add_filter("Onomasticon TOML", &["toml"])
        .save_file()
        .await;

    let Some(handle) = file else {
        return Ok(None);
    };

    let mut path = handle.path().to_path_buf();
    if path.extension().is_none() {
        path.set_extension(&ext);
    }

    project_snapshot
        .save_to_file(&path)
        .map_err(|e| e.to_string())?;

    let path_str = path.display().to_string();
    *state.current_file.lock().map_err(|e| e.to_string())? = Some(path);

    Ok(Some(path_str))
}

#[tauri::command]
async fn open_project_dialog(
    state: State<'_, AppState>,
) -> Result<Option<ProjectStateDto>, String> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Открыть проект Onomasticon")
        .add_filter("Onomasticon Project", &["json", "toml"])
        .pick_file()
        .await;

    let Some(handle) = file else {
        return Ok(None);
    };

    let path = handle.path().to_path_buf();
    let loaded = OnomasticonProject::load_from_file(&path).map_err(|e| e.to_string())?;
    let path_str = path.display().to_string();

    *state.project.lock().map_err(|e| e.to_string())? = loaded.clone();
    *state.current_file.lock().map_err(|e| e.to_string())? = Some(path);

    Ok(Some(ProjectStateDto {
        project: loaded,
        current_file: Some(path_str),
    }))
}

#[tauri::command]
fn export_canon_string(
    state: State<'_, AppState>,
    format: ExportFormat,
    items_override: Option<Vec<CanonEntry>>,
) -> Result<String, String> {
    let project = state.project.lock().map_err(|e| e.to_string())?;
    let entries = items_override.as_deref().unwrap_or(&project.canon);
    export_entries(entries, &project.name, format).map_err(|e| e.to_string())
}

#[tauri::command]
async fn export_canon_dialog(
    state: State<'_, AppState>,
    format: ExportFormat,
    items_override: Option<Vec<CanonEntry>>,
) -> Result<Option<String>, String> {
    let (project_name, content) = {
        let project = state.project.lock().map_err(|e| e.to_string())?;
        let entries = items_override.as_deref().unwrap_or(&project.canon);
        let text = export_entries(entries, &project.name, format).map_err(|e| e.to_string())?;
        (project.name.clone(), text)
    };

    let ext = format.extension();
    let default_name = format!("onomasticon_export.{ext}");

    let file = rfd::AsyncFileDialog::new()
        .set_title(format!("Экспорт канона ({project_name})"))
        .set_file_name(&default_name)
        .add_filter(ext.to_uppercase(), &[ext])
        .save_file()
        .await;

    let Some(handle) = file else {
        return Ok(None);
    };

    let mut path = handle.path().to_path_buf();
    if path.extension().is_none() {
        path.set_extension(ext);
    }

    onomasticon_core::write_atomic(&path, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn generate_flavor_suite(
    examples: String,
    flavor: StyleFlavor,
    creativity: f64,
    count: usize,
    place_subkind: PlaceSubkind,
    exotic_boost: Option<bool>,
    seed: Option<u64>,
) -> Result<FlavorSuite, String> {
    let req = FlavorRequest {
        examples: parse_corpus_input(&examples),
        flavor,
        creativity,
        count,
        place_subkind,
        exotic_boost: exotic_boost.unwrap_or(false),
        script_override: None,
        seed,
    };
    FlavorEngine::generate_suite(&req).map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn regenerate_flavor_column(
    examples: String,
    flavor: StyleFlavor,
    creativity: f64,
    count: usize,
    category: NameCategory,
    place_subkind: PlaceSubkind,
    exotic_boost: Option<bool>,
    exclude: Vec<String>,
) -> Result<Vec<GeneratedItem>, String> {
    let req = FlavorRequest {
        examples: parse_corpus_input(&examples),
        flavor,
        creativity,
        count,
        place_subkind,
        exotic_boost: exotic_boost.unwrap_or(false),
        script_override: None,
        seed: None,
    };
    FlavorEngine::regenerate_column(&req, category, &exclude).map_err(|e| e.to_string())
}

/// Toggles a generated item in Canon/Favorites: adds it if absent, removes if already saved.
#[tauri::command]
fn toggle_favorite(
    state: State<'_, AppState>,
    item: GeneratedItem,
    flavor_label: String,
) -> Result<Vec<CanonEntry>, String> {
    let mut project = state.project.lock().map_err(|e| e.to_string())?;
    // Toggle: remove if the same name & category already exist in favorites.
    if let Some(existing) = project
        .canon
        .iter()
        .find(|c| c.name == item.name && c.category == item.category)
    {
        let existing_id = existing.id.clone();
        project.remove_from_canon(&existing_id);
        return Ok(project.canon.clone());
    }

    project.add_to_canon(item, "", vec![]);
    if let Some(last) = project.canon.last_mut() {
        if !flavor_label.trim().is_empty() {
            last.language_name = flavor_label;
            last.family_name = "Быстрый подбор".to_string();
        }
    }
    Ok(project.canon.clone())
}

fn main() {
    let app_state = AppState {
        project: Mutex::new(OnomasticonProject::starter_project()),
        current_file: Mutex::new(None),
    };

    tauri::Builder::default()
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            get_state,
            analyze_language,
            update_project_meta,
            create_family,
            clone_family,
            delete_family,
            create_language,
            clone_language,
            delete_language,
            update_language,
            parse_sound_rule,
            generate_names,
            regenerate_single_name,
            add_to_canon,
            remove_from_canon,
            clear_canon,
            new_project,
            save_project_dialog,
            open_project_dialog,
            export_canon_string,
            export_canon_dialog,
            generate_flavor_suite,
            regenerate_flavor_column,
            toggle_favorite,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Onomasticon Engine");
}
