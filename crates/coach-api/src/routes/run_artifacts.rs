//! Run-bound artifacts: named field maps (4.1 Field Mapping) and label
//! suggestion sets (4.2 Label Strategy), stored per run in a clean folder
//! structure:
//!
//! ```text
//! <data_dir>/runs/<run_id>/field_maps/<name>.json
//! <data_dir>/runs/<run_id>/label_suggestions/<name>.json
//! ```
//!
//! Each file wraps the artifact: `{ "updated_at": <rfc3339>, "data": <artifact> }`.
//! Names are validated (ASCII alnum plus `. _ -`, no leading dot) so a name
//! can never escape its folder.

use axum::extract::{Path as AxumPath, State as AxumState};
use axum::Json;
use serde_json::{json, Value};

use crate::api_error::ApiError;
use crate::state::AppState;

const FIELD_MAPS: &str = "field_maps";
const LABEL_SUGGESTIONS: &str = "label_suggestions";

/// Artifact names must be simple file stems — no path separators, no
/// dotfiles. Spaces and unicode letters/digits are allowed (user-facing
/// names like "Map 1"); traversal stays impossible because path separators
/// are excluded from the charset.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-'))
}

fn artifact_dir(state: &AppState, run_id: &str, kind: &str) -> Result<std::path::PathBuf, ApiError> {
    if !valid_name(run_id) {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(format!(
            "invalid run id: {run_id}"
        ))));
    }
    Ok(state.data_dir.join("runs").join(run_id).join(kind))
}

fn artifact_path(state: &AppState, run_id: &str, kind: &str, name: &str) -> Result<std::path::PathBuf, ApiError> {
    if !valid_name(name) {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(format!(
            "invalid artifact name: {name}"
        ))));
    }
    Ok(artifact_dir(state, run_id, kind)?.join(format!("{name}.json")))
}

fn list_artifacts(state: &AppState, run_id: &str, kind: &str) -> Result<Json<Value>, ApiError> {
    let dir = artifact_dir(state, run_id, kind)?;
    let mut items: Vec<Value> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let wrapped = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .unwrap_or(Value::Null);
            items.push(json!({
                "name": name,
                "data": wrapped.get("data").cloned().unwrap_or(Value::Null),
                "updated_at": wrapped.get("updated_at").and_then(|v| v.as_str()).unwrap_or(""),
            }));
        }
    }
    items.sort_by(|a, b| {
        a.get("name")
            .and_then(|v| v.as_str())
            .cmp(&b.get("name").and_then(|v| v.as_str()))
    });
    Ok(Json(json!({ "items": items })))
}

fn put_artifact(state: &AppState, run_id: &str, kind: &str, name: &str, data: Value) -> Result<Json<Value>, ApiError> {
    let path = artifact_path(state, run_id, kind, name)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            ApiError(coach_core::CoreError::InvalidQuery(format!("cannot create {}: {e}", parent.display())))
        })?;
    }
    let wrapped = json!({
        "updated_at": coach_core::model::now().to_rfc3339(),
        "data": data,
    });
    std::fs::write(&path, serde_json::to_string_pretty(&wrapped).unwrap_or_default()).map_err(|e| {
        ApiError(coach_core::CoreError::InvalidQuery(format!("cannot write {}: {e}", path.display())))
    })?;
    Ok(Json(json!({ "ok": true, "name": name })))
}

fn delete_artifact(state: &AppState, run_id: &str, kind: &str, name: &str) -> Result<Json<Value>, ApiError> {
    let path = artifact_path(state, run_id, kind, name)?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(Json(json!({ "ok": true, "name": name }))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Json(json!({ "ok": true, "name": name, "note": "not found" }))),
        Err(e) => Err(ApiError(coach_core::CoreError::InvalidQuery(format!(
            "cannot delete {}: {e}",
            path.display()
        )))),
    }
}

// --- Field maps (4.1) --------------------------------------------------------

pub async fn list_field_maps(
    AxumState(state): AxumState<AppState>,
    AxumPath(run_id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    list_artifacts(&state, &run_id, FIELD_MAPS)
}

pub async fn put_field_map(
    AxumState(state): AxumState<AppState>,
    AxumPath((run_id, name)): AxumPath<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    put_artifact(&state, &run_id, FIELD_MAPS, &name, body)
}

pub async fn delete_field_map(
    AxumState(state): AxumState<AppState>,
    AxumPath((run_id, name)): AxumPath<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    delete_artifact(&state, &run_id, FIELD_MAPS, &name)
}

// --- Label suggestion sets (4.2) ---------------------------------------------

pub async fn list_label_suggestions(
    AxumState(state): AxumState<AppState>,
    AxumPath(run_id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    list_artifacts(&state, &run_id, LABEL_SUGGESTIONS)
}

pub async fn put_label_suggestion(
    AxumState(state): AxumState<AppState>,
    AxumPath((run_id, name)): AxumPath<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    put_artifact(&state, &run_id, LABEL_SUGGESTIONS, &name, body)
}

pub async fn delete_label_suggestion(
    AxumState(state): AxumState<AppState>,
    AxumPath((run_id, name)): AxumPath<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    delete_artifact(&state, &run_id, LABEL_SUGGESTIONS, &name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_names_accept_simple_stems() {
        assert!(valid_name("baseline"));
        assert!(valid_name("bfo-v2"));
        assert!(valid_name("map_2026.01"));
        assert!(valid_name("550e8400-e29b-41d4-a716-446655440000"));
        assert!(valid_name("Map 1"));
        assert!(valid_name("Mapping Übersicht"));
    }

    #[test]
    fn valid_names_reject_path_traversal_and_dotfiles() {
        assert!(!valid_name(""));
        assert!(!valid_name("../etc"));
        assert!(!valid_name("a/b"));
        assert!(!valid_name(".hidden"));
        assert!(!valid_name("a\\b"));
        assert!(!valid_name(&"x".repeat(65)));
    }
}
