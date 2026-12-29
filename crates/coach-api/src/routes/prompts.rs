//! Saved prompts: user-level prompts (label analysis, chat seeds) and
//! system-prompt drafts/editable standards. JSON-file store — same pattern
//! as the assistant profiles (`<data_dir>/prompts.json`).

use axum::extract::{Path as AxumPath, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api_error::ApiError;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPrompt {
    /// Empty on create (server assigns); set on update (upsert key).
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// "user" = user prompts (label analysis etc.); "system" = system-prompt
    /// drafts (schema-awareness variants, assistant profiles).
    #[serde(default = "default_scope")]
    pub scope: String,
    /// Pipeline reference ("4 Data Processing — Label-Strategie" etc.);
    /// free text, drives the flow-diagram placement in the UI.
    #[serde(default)]
    pub purpose: String,
    pub content: String,
    #[serde(default)]
    pub updated_at: String,
    /// True when a saved entry (same id as a builtin) overrides the builtin.
    #[serde(default)]
    pub overridden: bool,
}

fn default_scope() -> String {
    "user".into()
}

fn prompts_path() -> std::path::PathBuf {
    crate::state::resolve_data_dir().join("prompts.json")
}

fn load_prompts() -> Vec<SavedPrompt> {
    std::fs::read_to_string(prompts_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn store_prompts(list: &[SavedPrompt]) -> Result<(), ApiError> {
    let path = prompts_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| {
            ApiError(coach_core::CoreError::InvalidQuery(format!(
                "cannot create data dir: {e}"
            )))
        })?;
    }
    let text = serde_json::to_string_pretty(list)
        .map_err(|e| ApiError(coach_core::CoreError::InvalidQuery(format!("serialize: {e}"))))?;
    std::fs::write(&path, text).map_err(|e| {
        ApiError(coach_core::CoreError::InvalidQuery(format!(
            "write prompts: {e}"
        )))
    })?;
    Ok(())
}

/// Effective content of a builtin prompt at runtime: a saved entry with the
/// same id wins over the compiled constant / profile prompt.
pub fn builtin_content(builtin_id: &str, fallback: String) -> String {
    load_prompts()
        .into_iter()
        .find(|p| p.id == builtin_id)
        .map(|p| p.content)
        .unwrap_or(fallback)
}

/// Fallback instruction template for Stage 4 (ai_annotate) when the
/// Instruction field is empty. Run-level placeholders ({run_id},
/// {target_component}, {target_mode}, {output_format}) are rendered once per
/// call; {labels}/{text} are replaced per item.
pub const ANNOTATE_DEFAULT_TEMPLATE: &str = r#"---
prompt: annotate-default-instruction
pipeline_stage: "4 Data Processing — ai_annotate (fallback when the Instruction field is empty)"
run_id: {run_id}
target_component: {target_component}
target_mode: {target_mode}
---

<instructions>
## Role
You are the annotation step of a spaCy training-data pipeline (target component:
{target_component}; mode: {target_mode}). You receive ONE item and the label
vocabulary, and you assign labels to that item. Ground every label in the
item's text — never invent labels outside the vocabulary.

## Output format
{output_format}

## Rules
- Choose ONLY labels from the vocabulary below.
- Example types (example, negative, contrastive, relation) describe the dataset
  format — they are never valid labels.
- Instruction following: an additional user instruction (appended after the
  item) takes priority over these rules.
</instructions>

## Vocabulary
{labels}

## Item
{text}
"#;

/// Builtin system prompts that do NOT live in prompts.json — inventoried
/// from code and profiles.json (read-only in the UI; "Create copy" makes
/// them editable). updated_at stays empty ⇒ the UI shows "(built-in)".
fn builtin_prompts() -> Vec<SavedPrompt> {
    let mut out: Vec<SavedPrompt> = Vec::new();

    // 1) Assistant profiles (their system_prompt is the first block).
    let profiles_path = crate::state::resolve_data_dir()
        .join("assistant")
        .join("profiles.json");
    if let Ok(text) = std::fs::read_to_string(profiles_path) {
        if let Ok(Value::Array(list)) = serde_json::from_str::<Value>(&text) {
            for p in &list {
                let (Some(name), Some(sp)) = (
                    p.get("name").and_then(|v| v.as_str()),
                    p.get("system_prompt").and_then(|v| v.as_str()),
                ) else {
                    continue;
                };
                if sp.trim().is_empty() {
                    continue;
                }
                let id = p.get("id").and_then(|v| v.as_str()).unwrap_or("x");
                out.push(SavedPrompt {
                    id: format!("builtin-profile-{id}"),
                    name: format!("Assistant profile: {name}"),
                    scope: "system".into(),
                    purpose: "Assistant chat — profile system prompt".into(),
                    content: sp.to_string(),
                    updated_at: String::new(),
                    overridden: false,
                });
            }
        }
    }

    // 2) Fixed protocol block in every assistant prompt.
    out.push(SavedPrompt {
        id: "builtin-protocol".into(),
        name: "Assistant protocol (fixed)".into(),
        scope: "system".into(),
        purpose: "Assistant chat — fixed JSON protocol block (appended after the profile prompt)".into(),
        content: crate::routes::assistant::PROTOCOL_PROMPT.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 3) Suggest-labels analyzer (Prompt A, system side).
    out.push(SavedPrompt {
        id: "builtin-suggest-labels".into(),
        name: "Suggest-labels analyzer (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: … → 4 Data Processing. Acts in the run's label strategy as the system prompt of the \"Get label suggestions\" call (Prompt A); {context} is replaced by source + schema-awareness block.".into(),
        content: crate::routes::assistant::SUGGEST_LABELS_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 4) Annotate default instruction (Prompt B, fallback when empty).
    out.push(SavedPrompt {
        id: "builtin-annotate-default".into(),
        name: "Annotate default instruction (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 1 Data Input Selection → 2 Pre-Processing → 3 Data Output Settings → 4 Data Processing. In Stage 4 (ai_annotate) acts as the fallback instruction when the instruction field is empty (single-label default shown; multi_label runs use a mode-specific default unless overridden); {labels}/{text} placeholders are replaced per item.".into(),
        content: ANNOTATE_DEFAULT_TEMPLATE.into(),
        updated_at: String::new(),
        overridden: false,
    });

    // 5) Example-curation call (Prompt C, system side) — ONE template for the
    // initial per-type call AND the retry, so the two cannot drift apart.
    out.push(SavedPrompt {
        id: "builtin-generate-examples".into(),
        name: "Example curation (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 5 Examples Curation (Human Check). System prompt of the per-example-type 'Generate examples' call; {expertise} {mode} {mode_rule} {labels} {type} {rule} {target_count} {retry_note} {output_format} {rendered_at} are rendered per call.".into(),
        content: crate::routes::assistant::GENERATE_EXAMPLES_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 6) Label-vocabulary mapping call (map-labels).
    out.push(SavedPrompt {
        id: "builtin-map-labels".into(),
        name: "Map labels onto vocabulary (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 4 Data Processing. System prompt of the map-labels call that maps proposed labels onto the file's existing vocabulary.".into(),
        content: crate::routes::assistant::MAP_LABELS_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 7) Label-vocabulary revision call (revise-labels).
    out.push(SavedPrompt {
        id: "builtin-revise-labels".into(),
        name: "Revise label vocabulary (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 4 Data Processing. System prompt of the revise-labels call that applies the user's mapping decisions to a raw proposal JSON.".into(),
        content: crate::routes::assistant::REVISE_LABELS_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 8) Field-mapping suggestion (4.1, suggest-mapping-llm).
    out.push(SavedPrompt {
        id: "builtin-suggest-mapping".into(),
        name: "Field-mapping suggestion (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 4 Data Processing, 4.1 Field Mapping. System prompt of the suggest-mapping-llm call that proposes the field roles (text/label/spans/passthrough/reference).".into(),
        content: crate::routes::assistant::SUGGEST_MAPPING_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 9) Whole-file analysis, chunk step (analyze-file, map step).
    out.push(SavedPrompt {
        id: "builtin-analyze-chunk".into(),
        name: "File analysis chunk prompt (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 2 Pre-Processing. System prompt for one chunk of the whole-file LLM analysis (analyze-file).".into(),
        content: crate::routes::assistant::ANALYZE_CHUNK_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 10) Whole-file analysis, reduce step (analyze-file).
    out.push(SavedPrompt {
        id: "builtin-analyze-reduce".into(),
        name: "File analysis reduce prompt (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 2 Pre-Processing. System prompt of the reduce step that merges the per-chunk summaries into the overall file analysis.".into(),
        content: crate::routes::assistant::ANALYZE_REDUCE_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    // 11) Label-discovery batch calls (suggest-labels map-reduce).
    out.push(SavedPrompt {
        id: "builtin-discover-labels".into(),
        name: "Label discovery batches (fixed)".into(),
        scope: "system".into(),
        purpose: "Pipeline: 4 Data Processing, 4.2 Label Strategy. System prompt of the batch calls that discover distinct label values in rows that did not fit into the main suggest-labels prompt.".into(),
        content: crate::routes::assistant::DISCOVER_LABELS_SYSTEM.to_string(),
        updated_at: String::new(),
        overridden: false,
    });

    out
}

/// Which runs use a user prompt as label_analysis_prompt?
/// Scans the stage lists of all data runs (ai_annotate, exact content).
fn run_usage(state: &AppState, content: &str) -> Vec<Value> {
    let needle = content.trim();
    let mut used: Vec<Value> = Vec::new();
    let runs = state.storage.list_data_runs(None).unwrap_or_default();
    for run in &runs {
        let stages = match run.stages.as_array() {
            Some(s) => s,
            None => continue,
        };
        let hit = stages.iter().any(|st| {
            st.get("kind").and_then(|k| k.as_str()) == Some("ai_annotate")
                && st
                    .get("config")
                    .and_then(|c| c.get(crate::routes::LABEL_ANALYSIS_PROMPT_KEY))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim() == needle)
                    .unwrap_or(false)
        });
        if hit {
            used.push(json!({ "id": run.id, "name": run.name, "status": run.status }));
        }
    }
    used
}

/// `GET /api/prompts?scope=user|system` — builtin system prompts + all saved prompts, newest first.
/// Saved user prompts get `used_in_runs`: the runs that configured this
/// prompt as label_analysis_prompt.
pub async fn list_prompts(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Json<Value> {
    let scope = q.get("scope").cloned();
    let saved = load_prompts();
    let override_ids: std::collections::HashSet<String> = saved
        .iter()
        .filter(|p| p.id.starts_with("builtin-"))
        .map(|p| p.id.clone())
        .collect();
    let mut items: Vec<SavedPrompt> = builtin_prompts();
    for b in items.iter_mut() {
        if let Some(o) = saved.iter().find(|p| p.id == b.id) {
            b.content = o.content.clone();
            b.overridden = true;
        }
    }
    items.extend(saved.into_iter().filter(|p| !override_ids.contains(&p.id)));
    items.retain(|p| scope.as_deref().map(|s| p.scope == s).unwrap_or(true));
    items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

    // Run references for saved user prompts (pipeline cross-reference).
    let items: Vec<Value> = items
        .into_iter()
        .map(|p| {
            let mut v = serde_json::to_value(&p).unwrap_or(json!({}));
            if p.scope == "user" && !p.updated_at.is_empty() {
                v["used_in_runs"] = json!(run_usage(&state, &p.content));
            }
            v
        })
        .collect();

    Json(json!({ "prompts": items }))
}

/// `POST /api/prompts` — create or update (upsert by id; new id when absent).
pub async fn save_prompt(
    State(_state): State<AppState>,
    Json(mut body): Json<SavedPrompt>,
) -> Result<Json<Value>, ApiError> {
    body.name = body.name.trim().to_string();
    if body.name.is_empty() {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(
            "prompt name is required".into(),
        )));
    }
    if body.content.trim().is_empty() {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(
            "prompt content is required".into(),
        )));
    }
    // A saved entry whose id equals an existing builtin id is an OVERRIDE of
    // that builtin (pipeline uses it; the library row shows it as overridden).
    // Unknown builtin-* ids stay reserved to prevent accidental shadowing.
    if body.id.starts_with("builtin-") && !builtin_prompts().iter().any(|b| b.id == body.id) {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(
            "unknown builtin id".into(),
        )));
    }
    if body.scope != "user" && body.scope != "system" {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(
            "scope must be 'user' or 'system'".into(),
        )));
    }
    body.updated_at = coach_core::model::now().to_rfc3339();
    let id = if body.id.is_empty() {
        body.id = coach_core::model::new_id();
        body.id.clone()
    } else {
        body.id.clone()
    };
    let mut items = load_prompts();
    match items.iter_mut().find(|p| p.id == id) {
        Some(existing) => *existing = body,
        None => items.push(body),
    }
    store_prompts(&items)?;
    Ok(Json(json!({ "saved": true, "id": id })))
}

/// `DELETE /api/prompts/{id}` — remove one saved prompt.
pub async fn delete_prompt(
    State(_state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let mut items = load_prompts();
    let before = items.len();
    items.retain(|p| p.id != id);
    if items.len() == before {
        return Err(ApiError(coach_core::CoreError::NotFound(format!(
            "prompt {id}"
        ))));
    }
    store_prompts(&items)?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serializes tests that touch the shared prompts.json store.
    static STORE_LOCK: Mutex<()> = Mutex::new(());

    fn with_store<T>(f: impl FnOnce() -> T) -> T {
        let _g = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Redirect? Not possible without dependency injection; tests use the
        // real data dir and remove their own rows afterwards.
        f()
    }

    #[test]
    fn store_roundtrip_preserves_fields() {
        with_store(|| {
            let original = SavedPrompt {
                id: "test-rt-1".into(),
                name: "Roundtrip".into(),
                scope: "user".into(),
                purpose: "test purpose".into(),
                content: "Classify text.".into(),
                updated_at: "2025-01-01T00:00:00Z".into(),
                overridden: false,
            };
            let mut items = load_prompts();
            items.retain(|p| p.id != "test-rt-1");
            items.push(original.clone());
            store_prompts(&items).unwrap();

            let loaded = load_prompts();
            let back = loaded.iter().find(|p| p.id == "test-rt-1").unwrap();
            assert_eq!(back.name, original.name);
            assert_eq!(back.scope, original.scope);
            assert_eq!(back.purpose, original.purpose);
            assert_eq!(back.content, original.content);

            // cleanup
            let mut items = load_prompts();
            items.retain(|p| p.id != "test-rt-1");
            store_prompts(&items).unwrap();
        });
    }

    #[test]
    fn builtin_content_uses_override_from_store() {
        with_store(|| {
            // absent override -> fallback constant
            assert_eq!(
                builtin_content("builtin-tr-test", "fallback".into()),
                "fallback"
            );
            // seeded override wins
            let mut items = load_prompts();
            items.retain(|p| p.id != "builtin-tr-test");
            items.push(SavedPrompt {
                id: "builtin-tr-test".into(),
                name: "Test override".into(),
                scope: "system".into(),
                purpose: String::new(),
                content: "override body".into(),
                updated_at: "2025-01-01T00:00:00Z".into(),
                overridden: false,
            });
            store_prompts(&items).unwrap();
            assert_eq!(
                builtin_content("builtin-tr-test", "fallback".into()),
                "override body"
            );
            let mut items = load_prompts();
            items.retain(|p| p.id != "builtin-tr-test");
            store_prompts(&items).unwrap();
        });
    }

    #[test]
    fn scope_defaults_to_user_when_missing() {
        let raw = r#"{"name":"n","content":"c"}"#;
        let p: SavedPrompt = serde_json::from_str(raw).unwrap();
        assert_eq!(p.scope, "user");
        assert_eq!(p.id, "");
        assert_eq!(p.purpose, "");
    }
}
