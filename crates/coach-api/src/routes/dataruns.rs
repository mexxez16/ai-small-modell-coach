//! Training-data sessions + runs: the configurable curation pipeline.
//!
//! A DataRun is a user-defined list of stages; `execute` walks them in order
//! and writes produced items (with kind + provenance) into the run's dataset.
//! Stage kinds:
//!
//! - `structured_import`: structured JSON source (entities with
//!   examples/negative_examples/contrastive_examples, relations with
//!   examples) -> data items with kind example/negative/contrastive/pair,
//!   kebab labels, skipped-with-reason records, per-kind stats.
//! - `chunk`: plain-text chunking into raw items.
//! - `ai_annotate`: OpenAI-compatible provider call; results stay draft.
//! - `export`: per-head view over the dataset (kind filters, triple
//!   serialization) — artifact stats recorded on the run.

use axum::extract::{Path as AxumPath, State};
use axum::Json;
use coach_core::model::{new_id, now, DataItem, DataItemHistory, DataItemKind, DataItemStatus, DataRun, DataSession, DataSplit, Dataset, InputFields};
use coach_core::CoreError;
use serde_json::{json, Value};

use crate::api_error::ApiError;
use crate::state::AppState;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

// --- Sessions CRUD -----------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateDataSession {
    pub name: String,
    #[serde(default)]
    pub notes: String,
}

#[utoipa::path(post, path = "/api/data-sessions", request_body = CreateDataSession, responses((status = 200, body = DataSession)))]
pub async fn create_data_session(
    State(state): State<AppState>,
    Json(body): Json<CreateDataSession>,
) -> Result<Json<DataSession>, ApiError> {
    let ts = now();
    let session = DataSession {
        id: new_id(),
        name: body.name.trim().to_string(),
        notes: body.notes,
        created_at: ts,
        updated_at: ts,
    };
    if session.name.is_empty() {
        return Err(CoreError::InvalidQuery("session name required".into()).into());
    }
    Ok(Json(state.storage.put_data_session(session)?))
}

#[utoipa::path(get, path = "/api/data-sessions", responses((status = 200, body = [DataSession])))]
pub async fn list_data_sessions(
    State(state): State<AppState>,
) -> Result<Json<Vec<DataSession>>, ApiError> {
    Ok(Json(state.storage.list_data_sessions()?))
}

#[utoipa::path(get, path = "/api/data-sessions/{id}", responses((status = 200, body = DataSession)))]
pub async fn get_data_session(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<DataSession>, ApiError> {
    Ok(Json(state.storage.get_data_session(&id)?))
}

#[utoipa::path(delete, path = "/api/data-sessions/{id}", responses((status = 200)))]
pub async fn delete_data_session(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.storage.delete_data_session(&id)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/api/data-sessions/{id}/runs", responses((status = 200, body = [DataRun])))]
pub async fn list_data_session_runs(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<DataRun>>, ApiError> {
    state.storage.get_data_session(&id)?;
    Ok(Json(state.storage.list_data_runs(Some(&id))?))
}

// --- Runs CRUD ---------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateDataRun {
    pub name: String,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Stage list: [{kind, config}]; editable later via PUT.
    #[serde(default)]
    pub stages: Vec<Value>,
    #[serde(default)]
    pub dataset_id: Option<String>,
    /// Run version for export folder naming; 0/missing normalizes to 1.
    #[serde(default)]
    pub version: u32,
}

#[utoipa::path(post, path = "/api/data-runs", request_body = CreateDataRun, responses((status = 200, body = DataRun)))]
pub async fn create_data_run(
    State(state): State<AppState>,
    Json(body): Json<CreateDataRun>,
) -> Result<Json<DataRun>, ApiError> {
    let ts = now();
    if let Some(sid) = &body.session_id {
        state.storage.get_data_session(sid)?;
    }
    let run = DataRun {
        id: new_id(),
        session_id: body.session_id,
        name: body.name.trim().to_string(),
        status: "draft".into(),
        version: if body.version == 0 { 1 } else { body.version },
        stages: Value::Array(body.stages),
        dataset_id: body.dataset_id,
        results: json!({}),
        created_at: ts,
        updated_at: ts,
    };
    if run.name.is_empty() {
        return Err(CoreError::InvalidQuery("run name required".into()).into());
    }
    Ok(Json(state.storage.put_data_run(run)?))
}

#[utoipa::path(get, path = "/api/data-runs", params(("session_id" = Option<String>, Query)), responses((status = 200, body = [DataRun])))]
pub async fn list_data_runs(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<DataRun>>, ApiError> {
    Ok(Json(
        state
            .storage
            .list_data_runs(params.get("session_id").map(String::as_str))?,
    ))
}

#[utoipa::path(get, path = "/api/data-runs/{id}", responses((status = 200, body = DataRun)))]
pub async fn get_data_run(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<DataRun>, ApiError> {
    Ok(Json(state.storage.get_data_run(&id)?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct UpdateDataRun {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub stages: Option<Value>,
    #[serde(default)]
    pub version: Option<u32>,
}

#[utoipa::path(put, path = "/api/data-runs/{id}", request_body = UpdateDataRun, responses((status = 200, body = DataRun)))]
pub async fn update_data_run(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateDataRun>,
) -> Result<Json<DataRun>, ApiError> {
    let mut run = state.storage.get_data_run(&id)?;
    if let Some(name) = body.name {
        run.name = name.trim().to_string();
    }
    if let Some(sid) = body.session_id {
        if !sid.is_empty() {
            state.storage.get_data_session(&sid)?;
        }
        run.session_id = if sid.is_empty() { None } else { Some(sid) };
    }
    if let Some(stages) = body.stages {
        run.stages = stages;
    }
    if let Some(version) = body.version {
        run.version = version.max(1);
    }
    run.updated_at = now();
    Ok(Json(state.storage.put_data_run(run)?))
}

#[utoipa::path(delete, path = "/api/data-runs/{id}", responses((status = 200)))]
pub async fn delete_data_run(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.storage.delete_data_run(&id)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

// --- Pipeline engine ---------------------------------------------------------

/// Slug for export folder/file names. Unicode letters and digits are kept
/// (user-facing names may contain umlauts etc.); anything else becomes '-'.
fn kebab(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let mut out = cleaned
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if out.is_empty() {
        out = "unlabeled".into();
    }
    out
}

/// Result of one structured-import extraction pass.
struct ExtractOutput {
    items: Vec<DataItem>,
    skipped: Vec<Value>,
    stats: Value,
}

/// Structured-import extractor: understands the entity/relation
/// registry layout (see below). Unknown shapes are rejected with
/// a descriptive error — better than silently producing an empty dataset.
fn extract_structured_import(content: &str, dataset_id: &str, label_map: &Value) -> Result<ExtractOutput, CoreError> {
    use std::collections::BTreeMap;

    let root: Value = serde_json::from_str(content).map_err(|e| {
        CoreError::InvalidQuery(format!("source is not valid JSON: {e}"))
    })?;
    let fallback_label = |code: &str, class: &str| -> String {
        // Optional per-code label overrides from stage config. Labels stay
        // VERBATIM (trimmed, case-sensitive) — consistent with the verbatim
        // vocabulary diff in check-vocabulary (M8): case is semantic.
        label_map
            .get(code)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| class.trim().to_string())
    };

    let mut items: Vec<DataItem> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut per_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut per_label: BTreeMap<String, usize> = BTreeMap::new();

    let push = |dataset_id: &str,
                kind: DataItemKind,
                label: String,
                fields: InputFields,
                source: String,
                items: &mut Vec<DataItem>,
                per_kind: &mut BTreeMap<String, usize>,
                per_label: &mut BTreeMap<String, usize>| {
        let kind_key = format!("{kind:?}").to_lowercase();
        let label_key = label.clone();
        let item = DataItem {
            id: new_id(),
            dataset_id: dataset_id.to_string(),
            input_fields: fields,
            label,
            kind,
            source,
            status: DataItemStatus::Raw,
            split: DataSplit::Unassigned,
            assignee: None,
            notes: None,
            updated_at: now(),
        };
        *per_kind.entry(kind_key).or_default() += 1;
        *per_label.entry(label_key).or_default() += 1;
        items.push(item);
    };

    let mut matched = false;

    // Entities: {code -> {class, examples, negative_examples, contrastive_examples}}
    // ("bfo_class" is accepted as a legacy key for pre-existing sources.)
    if let Some(entities) = root.get("entities").and_then(|v| v.as_object()) {
        for (code, ent) in entities {
            let class = ent
                .get("class")
                .or_else(|| ent.get("bfo_class"))
                .and_then(|v| v.as_str())
                .unwrap_or(code);
            let label = fallback_label(code, class);
            let src = format!("entity#{code}");
            let take_strs = |key: &str| -> Vec<String> {
                ent.get(key)
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default()
            };
            for text in take_strs("examples") {
                push(dataset_id, DataItemKind::Example, label.clone(),
                     InputFields { text: Some(text), ..Default::default() }, src.clone(),
                     &mut items, &mut per_kind, &mut per_label);
            }
            for text in take_strs("negative_examples") {
                push(dataset_id, DataItemKind::Negative, "not-an-entity".into(),
                     InputFields { text: Some(text), ..Default::default() }, src.clone(),
                     &mut items, &mut per_kind, &mut per_label);
            }
            for text in take_strs("contrastive_examples") {
                push(dataset_id, DataItemKind::Contrastive, label.clone(),
                     InputFields { text: Some(text), ..Default::default() }, src.clone(),
                     &mut items, &mut per_kind, &mut per_label);
            }
        }
        matched = true;
    }

    // Relations: {code -> {relation_name, edge_relation_type, examples}} ->
    // formal triples split at the surface infix; misses are skipped with reason.
    if let Some(relations) = root.get("relations").and_then(|v| v.as_object()) {
        for (code, rel) in relations {
            let name = rel
                .get("relation_name")
                .and_then(|v| v.as_str())
                .unwrap_or(code);
            let label = fallback_label(code, name);
            let src = format!("relation#{code}");
            let surfaces: Vec<String> = [
                rel.get("relation_name").and_then(|v| v.as_str()),
                rel.get("edge_relation_type").and_then(|v| v.as_str()),
            ]
            .into_iter()
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .collect();
            for text in rel
                .get("examples")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
            {
                let padded = format!(" {text} ");
                let hit = surfaces
                    .iter()
                    .find(|surface| padded.contains(&format!(" {surface} ")));
                let Some(surface) = hit else {
                    skipped.push(json!({"code": code, "text": truncate(&text, 120), "reason": "relation surface not found in text"}));
                    continue;
                };
                let text_norm = text.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_string();
                let mut parts = text_norm.splitn(2, surface.as_str());
                let subject = parts.next().unwrap_or("").trim().trim_matches(|c: char| "- :;.".contains(c)).to_string();
                let rest = parts.next().unwrap_or("");
                let object = rest.trim_start_matches(surface.as_str()).trim().trim_matches(|c: char| "- :;.".contains(c)).to_string();
                if subject.is_empty() || object.is_empty() {
                    skipped.push(json!({"code": code, "text": truncate(&text, 120), "reason": "empty subject or object"}));
                    continue;
                }
                push(dataset_id, DataItemKind::Pair, label.clone(),
                     InputFields { subject: Some(subject), predicate: Some(surface.clone()), object: Some(object), text: None, spans: None, ..Default::default() },
                     src.clone(), &mut items, &mut per_kind, &mut per_label);
            }
        }
        matched = true;
    }

    if !matched {
        return Err(CoreError::InvalidQuery(
            "source JSON matches no known import shape (expected top-level 'entities' and/or 'relations' objects)".into(),
        ));
    }

    let classes = per_label.len();
    let skipped_count = skipped.len();
    let skipped_examples: Vec<Value> = skipped.iter().take(10).cloned().collect();
    let per_label_values: Vec<usize> = per_label.values().copied().collect();
    let min = per_label_values.iter().min().copied().unwrap_or(0);
    let max = per_label_values.iter().max().copied().unwrap_or(0);
    let avg = if per_label_values.is_empty() {
        0.0
    } else {
        per_label_values.iter().sum::<usize>() as f64 / per_label_values.len() as f64
    };

    Ok(ExtractOutput {
        items,
        skipped,
        stats: json!({
            "per_kind": per_kind,
            "per_label": per_label,
            "label_classes": classes,
            "min_per_class": min,
            "max_per_class": max,
            "avg_per_class": (avg * 100.0).round() / 100.0,
            "skipped": skipped_count,
            "skipped_examples": skipped_examples,
        }),
    })
}

fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let cut: String = value.chars().take(max).collect();
    format!("{cut}…")
}

fn chunk_text(content: &str, strategy: &str, max_chars: usize, overlap: usize) -> Vec<String> {
    fn push_generic(out: &mut Vec<String>, buf: &str) {
        let trimmed = buf.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    let mut out = Vec::new();
    match strategy {
        "sentence" => {
            let mut buf = String::new();
            let mut chars = content.chars().peekable();
            while let Some(c) = chars.next() {
                buf.push(c);
                if matches!(c, '.' | '!' | '?') {
                    if chars.peek().map(|n| n.is_whitespace()).unwrap_or(true) {
                        push_generic(&mut out, &buf);
                        buf.clear();
                    }
                }
            }
            push_generic(&mut out, &buf);
        }
        "window" => {
            let max = max_chars.max(1);
            let overlap = overlap.min(max - 1);
            let chars: Vec<char> = content.chars().collect();
            let mut start = 0usize;
            while start < chars.len() {
                let end = (start + max).min(chars.len());
                push_generic(&mut out, &chars[start..end].iter().collect::<String>());
                if end >= chars.len() {
                    break;
                }
                start += max - overlap;
            }
        }
        _ => {
            for para in content.split("\n\n") {
                let para = para.trim();
                if para.chars().count() <= max_chars {
                    push_generic(&mut out, para);
                } else {
                    out.extend(chunk_text(para, "window", max_chars, overlap));
                }
            }
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

/// Config health of one pipeline stage — server-side mirror of the run
/// dashboard's stage dot (see stageHealth in apps/web DataRuns.tsx):
/// error = settings wrong, execution breaks at this stage;
/// warn  = runs, but may break or produce faulty results;
/// ok    = settings correct; neutral = unknown kind.
pub fn stage_health(stage: &Value) -> Value {
    let kind = stage.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let c = stage.get("config").cloned().unwrap_or_else(|| json!({}));
    let get_str = |k: &str| c.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let get_num = |k: &str, dflt: f64| -> f64 {
        match c.get(k) {
            None | Some(Value::Null) => dflt,
            Some(Value::String(s)) if s.is_empty() => dflt,
            Some(v) => v.as_f64().unwrap_or(dflt),
        }
    };
    let (level, reason) = match kind {
        "structured_import" | "ssot_import" => {
            if get_str("source_id").is_empty() {
                ("error", "No source selected — stage fails (needs source_id).".to_string())
            } else {
                ("ok", "Source selected for import.".to_string())
            }
        }
        "chunk" => {
            if get_str("source_id").is_empty() {
                ("error", "No source selected — stage fails (needs source_id).".to_string())
            } else {
                let max_chars = get_num("max_chars", 600.0);
                let overlap = get_num("overlap", 0.0);
                let min_len = get_num("min_len", 0.0);
                let max_len = get_num("max_len", 0.0);
                if overlap > 0.0 && overlap >= max_chars {
                    ("warn", format!(
                        "overlap ({overlap}) >= max_chars ({max_chars}) — chunks fully overlap; dedup drops most of them."
                    ))
                } else if min_len > 0.0 && max_len > 0.0 && min_len > max_len {
                    ("warn", format!(
                        "min_len ({min_len}) > max_len ({max_len}) — every item fails the length gate; dataset stays empty."
                    ))
                } else {
                    ("ok", "Pre-processing config valid.".to_string())
                }
            }
        }
        "ai_annotate" => {
            if get_str("provider_id").is_empty() {
                ("error", "No LLM provider selected — stage fails (needs provider_id).".to_string())
            } else {
                let labels = c
                    .get("labels")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter(|l| l.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false)).count())
                    .unwrap_or(0);
                let strict = c.get("strict_labels").and_then(|v| v.as_bool()).unwrap_or(true);
                if labels == 0 && strict {
                    ("warn", "No labels but strict vocabulary ON — every unknown LLM label discards its item.".to_string())
                } else {
                    let kinds = c.get("kinds").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    if kinds == 0 {
                        ("warn", "No example types selected — nothing to annotate.".to_string())
                    } else {
                        ("ok", "Provider, labels and example types set.".to_string())
                    }
                }
            }
        }
        "curation" => {
            if get_str("generated_examples").trim().is_empty() {
                ("neutral", "No generated examples saved (section 5.1) — stage imports nothing.".to_string())
            } else {
                ("ok", "Generated examples are imported as reviewable items (one per label, status raw).".to_string())
            }
        }
        "export" => {
            let has_schema = c
                .get("target_schema")
                .and_then(|s| s.get("component"))
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            let heads = c.get("heads").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
            if !has_schema && heads == 0 {
                ("warn", "No target schema and no export heads — export would be empty.".to_string())
            } else {
                ("ok", "Export config valid.".to_string())
            }
        }
        _ => ("neutral", "Unknown stage kind.".to_string()),
    };
    json!({ "level": level, "reason": reason })
}

/// Per-stage health + execution outcome for one run. Consumed by the
/// assistant's get_run_status tool so it can see where a pipeline would
/// break (error), might produce faulty results (warn), or is fine (ok).
pub fn run_stage_health(run: &DataRun) -> Vec<Value> {
    let stages = match &run.stages {
        Value::Array(a) => a,
        _ => return Vec::new(),
    };
    let results = run.results.as_object();
    let errors: Vec<String> = run
        .results
        .get("errors")
        .and_then(|e| e.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    stages
        .iter()
        .enumerate()
        .map(|(idx, stage)| {
            let kind = stage.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let executed = results
                .map(|r| r.contains_key(format!("stage_{idx}_{kind}").as_str()))
                .unwrap_or(false);
            let error = errors
                .iter()
                .find(|e| e.starts_with(&format!("stage {idx} (")))
                .cloned();
            json!({
                "index": idx,
                "kind": kind,
                "health": stage_health(stage),
                "executed": executed,
                "error": error,
            })
        })
        .collect()
}

/// Execute the run pipeline (`POST /api/data-runs/{id}/execute`). Stages run
/// in order; each produces items in the run's dataset and per-stage stats in
/// the run's `results`. Any stage failure aborts with status=failed and the
/// stage index in the error.
#[utoipa::path(post, path = "/api/data-runs/{id}/execute", responses((status = 200, body = DataRun)))]
pub async fn execute_data_run(
    State(state): State<AppState>,
    AxumPath(run_id): AxumPath<String>,
) -> Result<Json<DataRun>, ApiError> {
    let mut run = state.storage.get_data_run(&run_id)?;
    let stages = run.stages.clone();
    let Value::Array(stage_list) = &stages else {
        run.status = "failed".into();
        return Ok(Json(state.storage.put_data_run(run)?));
    };

    // Resolve (or lazily create) the output dataset for this run.
    let dataset_id = match &run.dataset_id {
        Some(id) => {
            state.storage.get_dataset(id)?;
            id.clone()
        }
        None => {
            let ds = state.storage.create_dataset(Dataset {
                id: new_id(),
                name: format!("tdrun-{}", run.name.replace(' ', "-").to_lowercase()),
                source_ref: format!("data-run:{run_id}"),
                schema_version: 1,
                created_at: now(),
                updated_at: now(),
                versions: vec![],
                tags: vec![],
            })?;
            run.dataset_id = Some(ds.id.clone());
            ds.id
        }
    };

    run.status = "running".into();
    run.updated_at = now();
    state.storage.put_data_run(run.clone())?;

    let mut results = serde_json::Map::new();
    let mut stage_errors = Vec::new();
    // Items already added by earlier stages of THIS run (used by
    // stage_chunk with `chunk: false` to avoid duplicate full-doc items).
    let mut prior_added = 0usize;
    let mut existing_texts = state
        .storage
        .list_data_items(&dataset_id, None)?
        .into_iter()
        .filter_map(|i| {
            if i.input_fields.text.is_some() {
                i.input_fields.text
            } else if i.input_fields.subject.is_some() {
                Some(triple_text(&i))
            } else {
                None
            }
        })
        .collect::<std::collections::HashSet<_>>();

    for (idx, stage) in stage_list.iter().enumerate() {
        let kind = stage.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let config = stage.get("config").cloned().unwrap_or(json!({}));
        let outcome: Result<Value, CoreError> = match kind {
            "structured_import" | "ssot_import" => self::stage_structured_import(
                &state, &config, &dataset_id, &mut existing_texts,
            ),
            "chunk" => self::stage_chunk(
                &state, &config, &dataset_id, &mut existing_texts, prior_added,
            ),
            "ai_annotate" => self::stage_ai_annotate(
                &state, &config, &dataset_id,
            ).await,
            "curation" => self::stage_curation(&state, &config, &dataset_id),
            "export" => self::stage_export(&state, &config, &dataset_id),
            unknown => Err(CoreError::InvalidQuery(format!("unknown stage kind: {unknown}"))),
        };
        match outcome {
            Ok(stats) => {
                if kind == "structured_import" || kind == "ssot_import" {
                    prior_added += stats.get("added").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                }
                results.insert(format!("stage_{idx}_{kind}"), stats);
            }
            Err(err) => {
                stage_errors.push(format!("stage {idx} ({kind}): {err}"));
                break;
            }
        }
    }

    if stage_errors.is_empty() {
        run.status = "completed".into();
    } else {
        run.status = "failed".into();
        results.insert(
            "errors".into(),
            Value::Array(stage_errors.iter().map(|e| Value::String(e.clone())).collect()),
        );
    }
    run.results = Value::Object(results);
    run.updated_at = now();
    Ok(Json(state.storage.put_data_run(run)?))
}

// --- Stage implementations ---------------------------------------------------

fn stage_structured_import(
    state: &crate::state::AppState,
    config: &Value,
    dataset_id: &str,
    existing_texts: &mut std::collections::HashSet<String>,
) -> Result<Value, CoreError> {
    let source_id = config
        .get("source_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| CoreError::InvalidQuery("structured_import needs source_id".into()))?;
    let doc = state.storage.get_source_doc(source_id)?;
    let label_map = config.get("label_overrides").cloned().unwrap_or(json!({}));
    // Generic import path: a field mapping for this source (run-config override
    // beats the stored per-source mapping) drives arbitrary JSON shapes.
    // 4.1 activation checkbox: when the run deactivates field mapping, neither
    // the run snapshot nor the stored per-source default applies — the import
    // falls back to the structured (entities) path.
    let use_field_mapping = config
        .get("use_field_mapping")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let mapping: Option<crate::routes::import_mapping::FieldMapping> = if use_field_mapping {
        config
            .get("mapping")
            .and_then(|m| serde_json::from_value(m.clone()).ok())
            .or_else(|| crate::routes::import_mapping::load_mapping(state, source_id))
    } else {
        None
    };
    let out = if let Some(mapping) = &mapping {
        let generic = crate::routes::import_mapping::extract_generic(&doc.content, mapping, dataset_id)?;
        ExtractOutput { items: generic.items, skipped: generic.skipped, stats: generic.stats }
    } else {
        extract_structured_import(&doc.content, dataset_id, &label_map)?
    };
    let mut added = 0usize;
    for item in &out.items {
        let text_key = item
            .input_fields
            .text
            .clone()
            .or_else(|| Some(triple_text(item)));
        if let Some(key) = text_key {
            if existing_texts.contains(&key) {
                continue;
            }
            existing_texts.insert(key);
        }
        state.storage.put_data_item(item.clone())?;
        state.storage.append_item_history(DataItemHistory {
            id: new_id(),
            item_id: item.id.clone(),
            timestamp: now(),
            actor: "structured-import".into(),
            field: "created".into(),
            old_value: Value::Null,
            new_value: json!({"kind": item.kind, "source": item.source}),
        })?;
        added += 1;
    }
    Ok(json!({"added": added, "extracted_total": out.items.len(), "skipped": out.skipped, "stats": out.stats}))
}

fn triple_text(item: &DataItem) -> String {
    format!(
        "{} <SEP> {} <SEP> {}",
        item.input_fields.subject.as_deref().unwrap_or(""),
        item.input_fields.predicate.as_deref().unwrap_or(""),
        item.input_fields.object.as_deref().unwrap_or(""),
    )
}

/// Surface text of an item for ALL export paths — one helper so the paths
/// cannot drift. Pair items serialize as subject <sep> predicate <sep> object
/// ONLY when they actually carry a relation triple; pair items with plain
/// text only (e.g. from the curation stage) export their text, never an
/// empty " <SEP>  <SEP> " shell.
pub(crate) fn item_surface_text(item: &DataItem, sep: &str) -> String {
    if matches!(item.kind, DataItemKind::Pair) && item.input_fields.subject.is_some() {
        format!(
            "{}{sep}{}{sep}{}",
            item.input_fields.subject.as_deref().unwrap_or(""),
            item.input_fields.predicate.as_deref().unwrap_or(""),
            item.input_fields.object.as_deref().unwrap_or(""),
        )
    } else {
        item.input_fields.text.clone().unwrap_or_default()
    }
}

/// Canonical text form: REAL NFC normalization (Unicode Consortium tables),
/// plus ligature expansions (compatibility chars NFC does NOT decompose),
/// typographic punctuation to ASCII and zero-width char removal.
/// s.chars() -> NFC via unicode-normalization.
fn tidy_unicode(s: &str) -> String {
    // Multi-char expansions first: NFC keeps compatibility chars (ﬁ etc.)
    // that we still want canonicalized.
    let s = s
        .replace('\u{FB00}', "ff")
        .replace('\u{FB01}', "fi")
        .replace('\u{FB02}', "fl")
        .replace('\u{FB03}', "ffi")
        .replace('\u{FB04}', "ffl")
        .replace('\u{2026}', "...");
    s.chars()
        .filter(|c| !matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}'))
        .nfc()
        .map(|c| match c {
            '\u{00A0}' | '\u{2007}' | '\u{202F}' => ' ',
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            _ => c,
        })
        .collect()
}

/// Strip markup: HTML via ammonia (real HTML5 parser — only real tags are
/// removed, entities decoded; free-standing "<"/">" in text survive), then
/// Markdown via pulldown-cmark (only Text events are kept, so emphasis/
/// headings/code markers vanish while intra-word `_`/`*` stay literal).
fn strip_markup(s: &str) -> String {
    let html_stripped = {
        let mut cleaner = ammonia::Builder::new();
        // No tags survive: text-only output; URLs/attrs irrelevant then.
        cleaner.tags(std::collections::HashSet::new())
            .clean(s)
            .to_string()
    };
    let parser = pulldown_cmark::Parser::new(&html_stripped);
    let mut out = String::with_capacity(html_stripped.len());
    for event in parser {
        use pulldown_cmark::Event::*;
        match event {
            Text(t) => out.push_str(&t),
            Code(t) => out.push_str(&t),
            SoftBreak | HardBreak => out.push(' '),
            _ => {}
        }
    }
    out
}

/// PII replacement artifacts — literal, so items stay auditable in exports.
const PLC_EMAIL: &str = "[email]";
const PLC_URL: &str = "[url]";
const PLC_PHONE: &str = "[phone]";

/// Compiled-once PII patterns. Match-based replacement preserves surrounding
/// punctuation (token borders are NOT eaten, unlike the previous heuristic).
/// Note: digit runs with separators (incl. ISO dates like 2024-01-15) are
/// conservatively treated as phones when PII redaction is enabled.
static RE_URL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
static RE_EMAIL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
static RE_PHONE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();

/// Redact obvious PII: emails, URLs, phone-number-like digit runs.
fn redact_pii(s: &str) -> String {
    let url = RE_URL.get_or_init(|| Regex::new(r"https?://[^\s<>]+").unwrap());
    let email = RE_EMAIL.get_or_init(|| {
        Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+\b").unwrap()
    });
    let phone = RE_PHONE.get_or_init(|| Regex::new(r"\b\+?\(?\d[\d\-./ ]{4,}\d\b").unwrap());
    let s = url.replace_all(s, PLC_URL);
    let s = email.replace_all(&s, PLC_EMAIL);
    let s = phone.replace_all(&s, PLC_PHONE);
    s.into_owned()
}

/// Collapse whitespace runs: tabs/CR -> space, 2+ spaces -> 1, 3+ newlines -> 2.
fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    let mut nl = 0usize;
    for c in s.chars() {
        if c == '\n' {
            nl += 1;
            space = false;
            if nl <= 2 {
                out.push('\n');
            }
        } else if c.is_whitespace() {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
            nl = 0;
        }
    }
    out
}

fn stage_chunk(
    state: &crate::state::AppState,
    config: &Value,
    dataset_id: &str,
    existing_texts: &mut std::collections::HashSet<String>,
    prior_items: usize,
) -> Result<Value, CoreError> {
    let source_id = config
        .get("source_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| CoreError::InvalidQuery("chunk needs source_id".into()))?;
    let doc = state.storage.get_source_doc(source_id)?;
    let strategy = config.get("strategy").and_then(|v| v.as_str()).unwrap_or("paragraph");
    let max_chars = config.get("max_chars").and_then(|v| v.as_u64()).unwrap_or(600).clamp(40, 20_000) as usize;
    let overlap = config.get("overlap").and_then(|v| v.as_u64()).unwrap_or(0).min(10_000) as usize;
    let label = config
        .get("label")
        .and_then(|v| v.as_str())
        .map(kebab)
        .unwrap_or_else(|| "imported-chunk".into());

    // Pre-Processing flags (all optional; see "2 · Pre-Processing" card):
    // transforms run on the full text BEFORE chunking, gates (length/lang)
    // run on every produced item. `chunk=false` imports the whole (already
    // transformed) document as a single item.
    let do_chunk = config.get("chunk").and_then(|v| v.as_bool()).unwrap_or(true);
    let pp_ws = config.get("normalize_whitespace").and_then(|v| v.as_bool()).unwrap_or(false);
    let pp_unicode = config.get("normalize_unicode").and_then(|v| v.as_bool()).unwrap_or(false);
    let pp_strip = config.get("strip_markup").and_then(|v| v.as_bool()).unwrap_or(false);
    let pp_lower = config.get("lowercase").and_then(|v| v.as_bool()).unwrap_or(false);
    let pp_pii = config.get("redact_pii").and_then(|v| v.as_bool()).unwrap_or(false);
    let pp_dedup = config.get("dedup").and_then(|v| v.as_bool()).unwrap_or(false);
    let pp_min = config.get("min_len").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let pp_max = config.get("max_len").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    // With chunking off, the whole (transformed) document becomes ONE item —
    // but only when no earlier stage of this run already imported the source
    // (otherwise the doc would land twice in the dataset).
    if !do_chunk && prior_items > 0 {
        return Ok(json!({
            "added": 0, "skipped": 0, "chunking": false,
            "note": "source already imported by a previous stage; skipped"
        }));
    }

    let mut text = doc.content.clone();
    if pp_strip {
        text = strip_markup(&text);
    }
    if pp_unicode {
        text = tidy_unicode(&text);
    }
    if pp_pii {
        text = redact_pii(&text);
    }
    if pp_ws {
        text = collapse_ws(&text);
    }
    if pp_lower {
        text = text.to_lowercase();
    }

    let chunks = if do_chunk {
        chunk_text(&text, strategy, max_chars, overlap)
    } else {
        vec![text.trim().to_string()]
    };

    let mut added = 0usize;
    let mut skipped = 0usize;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        if !chunk.is_empty() && pp_min > 0 && chunk.chars().count() < pp_min {
            skipped += 1;
            continue;
        }
        if pp_max > 0 && chunk.chars().count() > pp_max {
            skipped += 1;
            continue;
        }
        if pp_dedup && existing_texts.contains(&chunk) {
            skipped += 1;
            continue;
        }
        existing_texts.insert(chunk.clone());
        let item = DataItem {
            id: new_id(),
            dataset_id: dataset_id.to_string(),
            input_fields: InputFields { text: Some(chunk), ..Default::default() },
            label: label.clone(),
            kind: DataItemKind::Example,
            source: format!("{}#{}", doc.name, idx),
            status: DataItemStatus::Raw,
            split: DataSplit::Unassigned,
            assignee: None,
            notes: None,
            updated_at: now(),
        };
        state.storage.put_data_item(item)?;
        added += 1;
    }
    Ok(json!({
        "added": added, "strategy": strategy, "max_chars": max_chars,
        "overlap": overlap, "skipped": skipped, "chunking": do_chunk,
        "preprocessing": {
            "whitespace": pp_ws, "unicode": pp_unicode, "strip_markup": pp_strip,
            "lowercase": pp_lower, "redact_pii": pp_pii, "dedup": pp_dedup,
            "min_len": pp_min, "max_len": pp_max,
        }
    }))
}

/// Curation stage: imports the examples generated/extracted in section 5.1
/// (`generated_examples`, a {"examples": [...]} document saved into the stage
/// config) into the dataset as reviewable items (status raw).
///
/// Mapping rules:
/// - Multi-label examples become ONE ITEM PER LABEL (single-label training
///   and the review deck stay clean); examples without labels (negatives)
///   get the configured `negative_label` (default "negative").
/// - `type` maps onto the item kind (example/negative/contrastive/pair);
///   a `relation` object {subject,predicate,object} becomes triple fields.
/// - Re-runs never duplicate: dedupe on (text, label) against the items
///   already in the dataset.
/// - Reconcile: raw leftovers of earlier imports whose text is gone from
///   the new document are deleted (user-decided items are never touched).
/// - Target-schema-dependent: with `multi_label: true` in the stage config
///   one item per example is created (label = most specific entry,
///   input_fields.labels = full path) for the textcat multi_label export;
///   otherwise one item per label as before.
fn stage_curation(
    state: &crate::state::AppState,
    config: &Value,
    dataset_id: &str,
) -> Result<Value, CoreError> {
    let raw = match config.get("generated_examples") {
        Some(Value::String(s)) => s.clone(),
        Some(v @ Value::Object(_)) => v.to_string(),
        _ => String::new(),
    };
    if raw.trim().is_empty() {
        return Ok(json!({
            "added": 0, "skipped": 0,
            "reason": "no generated_examples in the stage config (section 5.1)",
        }));
    }
    let parsed: Value = serde_json::from_str(&raw).map_err(|e| {
        CoreError::InvalidQuery(format!("generated_examples is not valid JSON: {e}"))
    })?;
    let examples = parsed
        .get("examples")
        .and_then(|e| e.as_array())
        .cloned()
        .unwrap_or_default();
    let negative_label = config
        .get("negative_label")
        .and_then(|v| v.as_str())
        .unwrap_or("negative")
        .trim()
        .to_string();
    // Target-schema-dependent import: multi_label runs get ONE item per
    // example (canonical label = most specific entry, full positive set in
    // input_fields.labels for the textcat multi_label export); single_label
    // runs keep one item per label.
    let multi_label = config
        .get("multi_label")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Text key of one example entry — shared by the reconcile pass and the
    // import loop so both agree on what "the same text" means (one
    // implementation, no drift).
    let example_text = |ex: &Value| -> String {
        if let Some(rel) = ex.get("relation").and_then(|r| r.as_object()) {
            let s = rel.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim();
            let p = rel
                .get("predicate")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let o = rel.get("object").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !s.is_empty() || !p.is_empty() || !o.is_empty() {
                return format!("{s} <SEP> {p} <SEP> {o}");
            }
        }
        ex.get("text")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let item_text = |i: &DataItem| -> String {
        i.input_fields.text.clone().unwrap_or_else(|| triple_text(i))
    };

    // Reconcile: raw items imported by THIS stage (source "generated#…")
    // whose text no longer appears in the new document are stale leftovers
    // of an earlier generation — remove them so re-imports do not accumulate
    // orphans. Items with a user decision (approved/curated/rejected) and
    // items from other stages are never touched.
    let new_texts: std::collections::HashSet<String> = examples
        .iter()
        .map(&example_text)
        .filter(|t| !t.is_empty())
        .collect();
    let mut removed_orphans = 0usize;
    for it in state.storage.list_data_items(dataset_id, None)? {
        let text = item_text(&it);
        if it.status == DataItemStatus::Raw
            && it.source.starts_with("generated#")
            && !text.is_empty()
            && !new_texts.contains(&text)
        {
            state.storage.delete_data_item(&it.id)?;
            removed_orphans += 1;
        }
    }

    // Existing (text, label) pairs of the surviving items — re-running the
    // pipeline must not duplicate.
    let mut seen: std::collections::HashSet<(String, String)> = state
        .storage
        .list_data_items(dataset_id, None)?
        .into_iter()
        .map(|i| (item_text(&i), i.label.clone()))
        .collect();

    let mut added = 0usize;
    let mut skipped = 0usize;
    let mut skip_reasons: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut per_kind: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for (idx, ex) in examples.iter().enumerate() {
        let ty = ex.get("type").and_then(|t| t.as_str()).unwrap_or("example");
        let kind = match ty {
            "negative" => DataItemKind::Negative,
            "contrastive" => DataItemKind::Contrastive,
            "pair" => DataItemKind::Pair,
            "example" => DataItemKind::Example,
            other => DataItemKind::Other(other.to_string()),
        };
        // Triple relation (pair/relation examples) or plain text.
        let rel = ex.get("relation");
        let input_fields = if let Some(rel) = rel.and_then(|r| r.as_object()) {
            let s = rel.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let p = rel.get("predicate").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let o = rel.get("object").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if s.is_empty() && p.is_empty() && o.is_empty() {
                InputFields { text: Some(String::new()), ..Default::default() }
            } else {
                InputFields {
                    subject: Some(s),
                    predicate: Some(p),
                    object: Some(o),
                    ..Default::default()
                }
            }
        } else {
            let text = ex.get("text").and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
            InputFields { text: Some(text), ..Default::default() }
        };
        let dedupe_text = example_text(ex);
        if dedupe_text.is_empty() {
            skipped += 1;
            *skip_reasons.entry("empty_text".into()).or_default() += 1;
            continue;
        }
        let mut labels: Vec<String> = ex
            .get("labels")
            .and_then(|l| l.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if labels.is_empty() {
            labels.push(negative_label.clone());
        }
        if multi_label {
            // One item per example: canonical label = most specific (last)
            // entry of the root-first path; the full positive set rides in
            // input_fields.labels, which the textcat multi_label export
            // reads as "labels".
            let canonical = labels.last().cloned().unwrap_or_else(|| negative_label.clone());
            if !seen.insert((dedupe_text.clone(), canonical.clone())) {
                skipped += 1;
                *skip_reasons.entry("duplicate_text_label".into()).or_default() += 1;
                continue;
            }
            let item = DataItem {
                id: new_id(),
                dataset_id: dataset_id.to_string(),
                input_fields: InputFields {
                    labels: labels.clone(),
                    ..input_fields.clone()
                },
                label: canonical,
                kind: kind.clone(),
                source: format!("generated#{idx}"),
                status: DataItemStatus::Raw,
                split: DataSplit::Unassigned,
                assignee: None,
                notes: None,
                updated_at: now(),
            };
            state.storage.put_data_item(item)?;
            added += 1;
            *per_kind
                .entry(format!("{kind:?}").to_lowercase())
                .or_default() += 1;
            continue;
        }
        for label in labels {
            if !seen.insert((dedupe_text.clone(), label.clone())) {
                skipped += 1;
                *skip_reasons.entry("duplicate_text_label".into()).or_default() += 1;
                continue;
            }
            let item = DataItem {
                id: new_id(),
                dataset_id: dataset_id.to_string(),
                input_fields: input_fields.clone(),
                label,
                kind: kind.clone(),
                source: format!("generated#{idx}"),
                status: DataItemStatus::Raw,
                split: DataSplit::Unassigned,
                assignee: None,
                notes: None,
                updated_at: now(),
            };
            state.storage.put_data_item(item)?;
            added += 1;
            *per_kind
                .entry(format!("{kind:?}").to_lowercase())
                .or_default() += 1;
        }
    }
    Ok(json!({
        "added": added,
        "skipped": skipped,
        "skip_reasons": skip_reasons,
        "removed_orphans": removed_orphans,
        "per_kind": per_kind,
        "source_examples": examples.len(),
        "mode": if multi_label { "multi_label" } else { "single_label" },
    }))
}

async fn stage_ai_annotate(
    state: &crate::state::AppState,
    config: &Value,
    dataset_id: &str,
) -> Result<Value, CoreError> {
    let items = state.storage.list_data_items(dataset_id, None)?;
    let kinds = config
        .get("kinds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|k| k.as_str())
                .map(|k| k.to_lowercase())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    // 0 means "no limit" (UI sends 0 for "alle") — usize::MAX would overflow
    // the u64 counter; map it explicitly.
    let limit_raw = config.get("limit").and_then(|v| v.as_u64()).unwrap_or(0);
    let limit: usize = if limit_raw == 0 { usize::MAX } else { limit_raw.min(usize::MAX as u64) as usize };
    let candidates: Vec<DataItem> = items
        .into_iter()
        .filter(|i| {
            let item_kind = format!("{:?}", i.kind).to_lowercase();
            kinds.is_empty() || kinds.contains(&item_kind)
        })
        .take(limit)
        .collect();

    if candidates.is_empty() {
        return Ok(json!({"annotated": 0, "note": "no matching items"}));
    }

    // Call the shared annotate handler synchronously over the dataset.
    // The chosen example types (output-settings step) flow into the prompt:
    // the model is told which kinds of examples it is producing/labeling.
    let kinds_hint = if kinds.is_empty() {
        String::new()
    } else {
        format!(
            "Example types in focus: {}.\n",
            kinds.join(", ")
        )
    };
    let base_instruction = config.get("instruction").and_then(|v| v.as_str()).unwrap_or("");
    // Inject the mapped source-field names into the prompt template: the
    // user's instruction can reference {text_field} / {label_field} and the
    // placeholders render as the actual field names chosen in step 1.
    // Field mapping: the run's own snapshot (4.1, stored in the stage config)
    // wins over the per-source default — same precedence as
    // stage_structured_import, so import and annotation never disagree.
    // Same 4.1 activation gate as stage_structured_import: deactivated means
    // no mapping at all, so {text_field}/{label_field} stay unrendered.
    let use_field_mapping = config
        .get("use_field_mapping")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let annotate_mapping = if use_field_mapping {
        config
            .get("mapping")
            .and_then(|m| serde_json::from_value::<crate::routes::import_mapping::FieldMapping>(m.clone()).ok())
            .or_else(|| {
                crate::routes::import_mapping::load_mapping(
                    state,
                    config
                        .get("source_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default(),
                )
            })
    } else {
        None
    };
    let base_instruction = match annotate_mapping {
        Some(m) if !m.text.is_empty() => base_instruction
            .replace("{text_field}", &m.text)
            .replace("{label_field}", m.label.as_deref().unwrap_or("")),
        _ => base_instruction.to_string(),
    };
    // Prompt + examples from the label strategy (card 4): concrete user
    // examples thus reach annotation stage 4 — previously this field only
    // lived in the suggestions call.
    let analysis_prompt = config
        .get(crate::routes::LABEL_ANALYSIS_PROMPT_KEY)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let base_instruction = if analysis_prompt.is_empty() {
        base_instruction
    } else {
        format!(
            "{base_instruction}\n\nLabel analysis prompt and examples from the labeling step:\n{analysis_prompt}"
        )
    };
    // LLM file analysis (pre-processing, card 2): only when the run
    // explicitly enabled it (use_file_analysis) does it flow into the
    // annotate instruction — the same text the label strategy
    // and the example curation see.
    let use_file_analysis = config
        .get(crate::routes::USE_FILE_ANALYSIS_KEY)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let file_analysis = config
        .get(crate::routes::FILE_ANALYSIS_KEY)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let base_instruction = if use_file_analysis && !file_analysis.is_empty() {
        format!(
            "{base_instruction}\n\nFile analysis (LLM, pre-processing):\n{file_analysis}"
        )
    } else {
        base_instruction
    };
    let payload = json!({
        "provider_id": config.get("provider_id").and_then(|v| v.as_str()).unwrap_or(""),
        "item_ids": candidates.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
        "instruction": format!("{kinds_hint}{base_instruction}"),
        "labels": config.get("labels").and_then(|v| v.as_array()).map(|a| a.clone()).unwrap_or_default(),
        // multi_label flows from the run config (target schema), so the
        // annotate stage validates/prompts accordingly.
        "multi_label": config.get("multi_label").and_then(|v| v.as_bool()).unwrap_or(false),
        // Deterministic vocabulary check — user-switchable (card 4).
        "strict_labels": config.get("strict_labels").and_then(|v| v.as_bool()).unwrap_or(true),
        // Items per LLM call (batch annotate; engine default 8 when absent).
        "batch_size": config.get("batch_size").and_then(|v| v.as_u64()),
        "model": config.get("model").and_then(|v| v.as_str()).map(|s| s.to_string()),
        // Rendered into the default instruction template's frontmatter.
        "run_id": config.get("run_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
        "target_component": config.get("target_component").and_then(|v| v.as_str()).map(|s| s.to_string()),
    });
    let state = state.clone();
    let response = crate::routes::api::annotate_items_blocking(state, payload).await?;

    Ok(response)
}

fn stage_export(
    state: &crate::state::AppState,
    config: &Value,
    dataset_id: &str,
) -> Result<Value, CoreError> {
    // Target schema (Variante A: exactly one per run) replaces free-form
    // heads and drives the artifact record shape; without one the existing
    // heads/default path stays authoritative (no regress for old runs).
    let target = crate::routes::target_schema::parse_target(config);
    let heads = match &target {
        Some(t) => crate::routes::target_schema::derive_head_specs(t)
            .as_array()
            .cloned()
            .unwrap_or_default(),
        None => config
            .get("heads")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_else(|| {
                vec![
                    json!({"name": "type", "kinds": ["example"]}),
                    json!({"name": "relation", "kinds": ["pair"], "triple_sep": " <SEP> "}),
                    json!({"name": "relevance", "kinds": ["example", "negative"], "labels": {"example": "entity", "negative": "not-an-entity"}}),
                ]
            }),
    };

    let items = state.storage.list_data_items(dataset_id, None)?;
    // Dataset label vocabulary — needed by textcat multi_label (full cats).
    let all_labels: Vec<String> = {
        let mut labs: Vec<String> = items
            .iter()
            .map(|i| i.label.clone())
            .filter(|l| !l.is_empty())
            .collect();
        labs.sort();
        labs.dedup();
        labs
    };
    let mut artifacts = Vec::new();
    for head in heads {
        let name = head.get("name").and_then(|v| v.as_str()).unwrap_or("head").to_string();
        let kinds: Vec<String> = head
            .get("kinds")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|k| k.as_str()).map(|k| k.to_lowercase()).collect())
            .unwrap_or(vec!["example".into()]);
        let sep = head.get("triple_sep").and_then(|v| v.as_str()).unwrap_or(" <SEP> ").to_string();
        let label_map = head.get("labels").cloned().unwrap_or(json!({}));

        let mut lines = Vec::new();
        for item in &items {
            let item_kind = format!("{:?}", item.kind).to_lowercase();
            if !kinds.contains(&item_kind) {
                continue;
            }
            let label = label_map
                .get(&item_kind)
                .and_then(|v| v.as_str())
                .map(kebab)
                .unwrap_or(item.label.clone());
            let mut line = if item_kind == "pair" && item.input_fields.subject.is_some() {
                let sep_text = item_surface_text(item, &sep);
                json!({
                    "subject": item.input_fields.subject,
                    "predicate": item.input_fields.predicate,
                    "object": item.input_fields.object,
                    "text": sep_text,
                    "label": label,
                    "kind": item_kind,
                    "source": item.source,
                })
            } else {
                json!({
                    "text": item.input_fields.text,
                    "label": label,
                    "kind": item_kind,
                    "source": item.source,
                })
            };
            // Passthrough fields (stored as a JSON object in notes) join the
            // record before the transforms — token-level exports read their
            // annotations (tags/morphs/…) from here.
            if let Some(notes) = &item.notes {
                if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(notes) {
                    if let Some(obj) = line.as_object_mut() {
                        for (k, v) in fields {
                            obj.entry(k).or_insert(v);
                        }
                    }
                }
            }
            // Span annotations ride along BEFORE the transform — spancat/ner
            // read them from the record. Multi-label positives ride along the
            // same way (textcat multi_label reads "labels").
            if let Some(obj) = line.as_object_mut() {
                if !item.input_fields.labels.is_empty() {
                    obj.insert("labels".into(), json!(item.input_fields.labels));
                }
                if let Some(spans) = &item.input_fields.spans {
                    obj.insert("spans".into(), spans.clone());
                }
            }
            let line = match &target {
                Some(t) => crate::routes::target_schema::transform_record(t, &line, &all_labels),
                None => Some(line),
            };
            let Some(line) = line else { continue; };
            lines.push(line.to_string());
        }

        // Persist the artifact so the UI can open/download it per head
        // (`GET /api/datasets/{id}/export/{head}`). Empty heads are skipped.
        let artifact_path = export_artifact_path(dataset_id, &name);
        if !lines.is_empty() {
            if let Some(parent) = artifact_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&artifact_path, lines.join("\n"));
        }
        let written = lines.is_empty() || artifact_path.exists();
        artifacts.push(json!({
            "head": name,
            "rows": lines.len(),
            "filename": format!("{dataset_id}.{name}.jsonl"),
            "written": written,
        }));
        if !lines.is_empty() {
            state.storage.append_item_history(DataItemHistory {
                id: new_id(),
                item_id: format!("{dataset_id}#{name}"),
                timestamp: now(),
                actor: "export-stage".into(),
                field: "artifact".into(),
                old_value: Value::Null,
                new_value: json!({"head": name, "rows": lines.len()}),
            })?;
        }
    }

    Ok(json!({
        "heads": artifacts,
        "note": "JSONL artifacts served via /api/datasets/{id}/export; DocBin via /export/docbin",
    }))
}

/// Directory holding per-head export artifacts of one data-run dataset.
fn export_artifact_path(dataset_id: &str, head: &str) -> std::path::PathBuf {
    crate::state::resolve_data_dir()
        .join("exports")
        .join(dataset_id)
        .join(format!("{head}.jsonl"))
}

/// Serve a stored export artifact (`GET /api/datasets/{id}/export/{head}`).
#[utoipa::path(get, path = "/api/datasets/{id}/export/{head}")]
pub async fn get_export_artifact(
    axum::extract::Path((dataset_id, head)): axum::extract::Path<(String, String)>,
) -> Result<axum::response::Response, ApiError> {
    use coach_core::CoreError;
    let path = export_artifact_path(&dataset_id, &head);
    if !path.exists() {
        return Err(CoreError::NotFound(format!(
            "artifact {head} for dataset {dataset_id} — run the export stage first"
        ))
        .into());
    }
    let body = std::fs::read_to_string(&path).map_err(CoreError::Io)?;
    Ok(axum::response::Response::builder()
        .status(200)
        .header("content-type", "application/x-ndjson")
        .body(axum::body::Body::from(body))
        .map_err(|e| CoreError::Serialization(serde_json::Error::io(std::io::Error::other(e))))?)
}

/// Absolute path + existence of a stored export artifact
/// (`GET /api/datasets/{id}/export/{head}/path`).
#[utoipa::path(get, path = "/api/datasets/{id}/export/{head}/path")]
pub async fn get_export_artifact_path(
    axum::extract::Path((dataset_id, head)): axum::extract::Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let path = export_artifact_path(&dataset_id, &head);
    Ok(Json(json!({ "path": path.display().to_string(), "exists": path.exists() })))
}

/// Compose the run's log text from the stored stage results (shared by the
/// log-file endpoint and the export bundle's logs/ folder).
fn compose_run_log(run: &DataRun) -> String {
    let mut text = String::new();
    text.push_str(&format!("Run {} — {}\n", run.id, run.name));
    text.push_str(&format!("Status: {}\n\n", run.status));
    match &run.results {
        Value::Object(map) => {
            if let Some(errors) = map.get("errors").and_then(|v| v.as_array()) {
                for e in errors {
                    if let Some(line) = e.as_str() {
                        text.push_str(&format!("[FEHLER] {line}\n"));
                    }
                }
                text.push('\n');
            }
            for (key, value) in map {
                if key == "errors" {
                    continue;
                }
                text.push_str(&format!("{key} {}\n", serde_flat(value)));
                text.push_str(&format!("{}\n\n", serde_json::to_string_pretty(value).unwrap_or_default()));
            }
            if !map.contains_key("errors") && !map.is_empty() {
                text.push_str("[OK] alle Stages abgeschlossen\n");
            }
        }
        other => text.push_str(&format!("{}\n", other)),
    }
    text
}

/// Write the run's stage results to a text log file and return its absolute
/// path (`GET /api/data-runs/{id}/log-file`). Refreshed on every call so the
/// file mirrors the stored run results.
#[utoipa::path(get, path = "/api/data-runs/{id}/log-file")]
pub async fn get_run_log_file(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let run = state.storage.get_data_run(&id)?;
    let text = compose_run_log(&run);
    let dir = crate::state::resolve_data_dir().join("logs");
    std::fs::create_dir_all(&dir).map_err(CoreError::Io)?;
    let file = dir.join(format!("datarun-{id}.log"));
    std::fs::write(&file, text).map_err(CoreError::Io)?;
    Ok(Json(json!({ "path": file.display().to_string() })))
}

/// Compact one-line summary of a stage result map for the log header.
fn serde_flat(value: &Value) -> String {
    match value {
        Value::Object(map) => map
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "stats" | "skipped"))
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" "),
        other => other.to_string(),
    }
}

// --- Export bundle -----------------------------------------------------------

/// Export category folder derived from the run's target schema (`export`
/// stage, `target_schema.component`) — the training goal decides the theme,
/// not the item kinds. Known components get thematic names; anything else
/// maps to the component id itself (transparent on disk).
fn category_from_target(run: &DataRun) -> Option<String> {
    let export_stage = run.stages.as_array()?.iter().find(|s| {
        s.get("kind").and_then(|k| k.as_str()) == Some("export")
    })?;
    let config = export_stage.get("config")?;
    let target = crate::routes::target_schema::parse_target(config)?;
    Some(match target.component.as_str() {
        "textcat" => "text_classification".to_string(),
        "ner" => "named_entity_recognition".to_string(),
        "dependency_parser" => "dependency_parsing".to_string(),
        "spancat" => "span_categorization".to_string(),
        other => other.to_string(),
    })
}

/// Fallback category derived from the dataset's item kinds (used when the
/// run has no target schema): pair items train relation extraction,
/// entity/span kinds train NER, everything else (examples / negatives /
/// contrastives) trains text classification.
fn export_category(items: &[DataItem]) -> &'static str {
    let mut has_pair = false;
    let mut has_entity = false;
    for it in items {
        match &it.kind {
            DataItemKind::Pair => has_pair = true,
            DataItemKind::Example | DataItemKind::Negative | DataItemKind::Contrastive => {}
            DataItemKind::Other(s) => {
                if s.contains("ent") || s.contains("span") {
                    has_entity = true;
                }
            }
        }
    }
    if has_pair {
        "relation_extraction"
    } else if has_entity {
        "named_entity_recognition"
    } else {
        "text_classification"
    }
}

/// Next repeat number for `{prefix}_r{n}_{timestamp}` folder names: scan the
/// parent directory, take the highest seen n, return n + 1.
fn next_repeat(category_dir: &std::path::Path, prefix: &str) -> usize {
    let mut max = 0usize;
    if let Ok(entries) = std::fs::read_dir(category_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(rest) = name.strip_prefix(prefix) else { continue };
            let Some(r) = rest.strip_prefix("_r") else { continue };
            let digits: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<usize>() {
                max = max.max(n);
            }
        }
    }
    max + 1
}

/// Same JSONL line shape as `GET /api/datasets/{id}/export` (spaCy-convert
/// compatible; pair items serialize as subj <SEP> pred <SEP> obj).
fn bundle_line(item: &DataItem) -> Value {
    let text = item_surface_text(item, " <SEP> ");
    let mut line = json!({
        "text": text,
        "label": item.label,
        "type": "textcat",
        "meta": {
            "item_id": item.id,
            "source": item.source,
            "status": format!("{:?}", item.status).to_lowercase(),
        }
    });
    // Multi-label positives ride along so bundle exports (6.1 train/dev
    // JSONL) do not lose the full label path — same convention as the
    // textcat head export.
    if !item.input_fields.labels.is_empty() {
        line.as_object_mut()
            .expect("bundle line is an object")
            .insert("labels".into(), json!(item.input_fields.labels));
    }
    line
}

/// Export bundle (`POST /api/data-runs/{id}/export-bundle`, body: dev_ratio):
/// runs the stratified train/dev split (shared helper) and writes a
/// self-contained export folder:
/// `data/exports/<category>/<slug>_v<version>_r<repeat>_<timestamp>/`
/// with `training_files/` (JSONL per split, `.spacy` when the render worker
/// is reachable), `input_files/` (copies of the run's source docs),
/// `training_config/config.json` (all stage configs + params + hash),
/// `logs/` (run log copy) and `README.md`. When the run belongs to a data
/// session, a session folder (`<session-slug>_<ts>/`) wraps the run folder
/// plus a session-level `config/`, `logs/` and `README.md`; an existing
/// session folder is reused instead of re-created. The older flat artifact
/// layout (`data/exports/{dataset_id}/`) and the download endpoints are
/// untouched — the bundle is written in addition.
#[utoipa::path(post, path = "/api/data-runs/{id}/export-bundle", responses((status = 200)))]
pub async fn create_export_bundle(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let dev_ratio = body
        .get("dev_ratio")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.2)
        .clamp(0.0, 0.5) as f64;
    let seed = body.get("seed").and_then(|v| v.as_u64()).unwrap_or(0x5EED);

    let mut run = state.storage.get_data_run(&id)?;
    let dataset_id = run
        .dataset_id
        .clone()
        .ok_or(coach_core::CoreError::Conflict(
            "run has no dataset yet — execute it first".into(),
        ))?;
    let dataset = state.storage.get_dataset(&dataset_id)?;

    // 1) Split over the dataset (also records the ConversionJob, same as the
    //    direct conversions endpoint).
    let job = crate::routes::api::run_stratified_conversion(
        state.storage.as_ref(),
        &dataset_id,
        dev_ratio,
        seed,
    )?;

    // 2) Folder naming (Variante C, category under the session). Standalone run:
    //      data/exports/<category>/<slug>_v<version>_r<repeat>_<ts>
    //    Run inside a session:
    //      data/exports/<session-slug>_<ts>/<category>/<run folder>
    //      (+ config/, logs/, README.md on the session level; an existing
    //      session folder is reused). Mixed sessions stay thematic: every
    //      run sorts under its own target-component category.
    let items = state.storage.list_data_items(&dataset_id, None)?;
    let target_component: Option<crate::routes::target_schema::TargetSchema> = run
        .stages
        .as_array()
        .and_then(|st| {
            st.iter().find(|s| s.get("kind").and_then(|k| k.as_str()) == Some("export"))
        })
        .and_then(|s| s.get("config"))
        .and_then(crate::routes::target_schema::parse_target);
    let (category, category_source) = if target_component.is_some() {
        (category_from_target(&run).unwrap_or_default(), "run target schema")
    } else {
        (export_category(&items).to_string(), "item kinds (no target schema)")
    };
    let slug = kebab(&run.name);
    let version = run.version.max(1);
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let exports_root = crate::state::resolve_data_dir().join("exports");

    let session = run.session_id.as_ref().map(|sid| {
        state.storage.get_data_session(sid).ok()
    }).flatten();

    // Run bundles always sort below a category folder; its parent is the
    // session folder (session case) or the exports root (standalone).
    let base_dir = match &session {
        Some(sess) => {
            let sess_slug = kebab(&sess.name);
            // Reuse an existing session folder if the session already has
            // one; otherwise create a fresh timestamped folder.
            let existing = std::fs::read_dir(&exports_root)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|e| e.file_name().to_string_lossy().to_string())
                        .find(|n| n.starts_with(&format!("{sess_slug}_")))
                })
                .unwrap_or(None);
            match existing {
                Some(name) => exports_root.join(name),
                None => exports_root.join(format!("{sess_slug}_{ts}")),
            }
        }
        None => exports_root.clone(),
    };
    std::fs::create_dir_all(&base_dir).map_err(CoreError::Io)?;

    let category_dir = base_dir.join(&category);
    std::fs::create_dir_all(&category_dir).map_err(CoreError::Io)?;
    let prefix = format!("{slug}_v{version}");
    let repeat = next_repeat(&category_dir, &prefix);
    let folder_name = format!("{prefix}_r{repeat}_{ts}");
    let bundle = category_dir.join(&folder_name);

    let training_dir = bundle.join("training_files");
    let input_dir = bundle.join("input_files");
    let config_dir = bundle.join("training_config");
    let logs_dir = bundle.join("logs");
    for dir in [&training_dir, &input_dir, &config_dir, &logs_dir] {
        std::fs::create_dir_all(dir).map_err(CoreError::Io)?;
    }

    // 3) training_files: JSONL per split over exportable items (approved +
    //    curated, same filter as /export); rejected/raw stay out.
    let mut train_lines = Vec::new();
    let mut dev_lines = Vec::new();
    for item in items.iter().filter(|i| {
        matches!(i.status, DataItemStatus::Approved | DataItemStatus::Curated)
    }) {
        match item.split {
            DataSplit::Dev => dev_lines.push(bundle_line(item).to_string()),
            _ => train_lines.push(bundle_line(item).to_string()),
        }
    }
    std::fs::write(training_dir.join("train.jsonl"), train_lines.join("\n")).map_err(CoreError::Io)?;
    std::fs::write(training_dir.join("dev.jsonl"), dev_lines.join("\n")).map_err(CoreError::Io)?;

    // 4) .spacy DocBins only when the render worker is reachable.
    let mut docbin_note = "skipped — no render worker reachable (JSONL is spaCy-convert ready)";
    if let Ok(train_bytes) =
        crate::routes::api::render_docbin_bytes(&state, &dataset_id, Some(DataSplit::Train)).await
    {
        let mut note = "train.spacy (dev.spacy skipped — dev split empty or worker error)";
        if let Ok(dev_bytes) =
            crate::routes::api::render_docbin_bytes(&state, &dataset_id, Some(DataSplit::Dev)).await
        {
            std::fs::write(training_dir.join("dev.spacy"), dev_bytes).map_err(CoreError::Io)?;
            note = "train.spacy + dev.spacy";
        }
        std::fs::write(training_dir.join("train.spacy"), train_bytes).map_err(CoreError::Io)?;
        docbin_note = note;
    }

    // 5) input_files: copies of the run's source docs.
    let source_ids: Vec<String> = run
        .stages
        .as_array()
        .map(|stages| {
            stages
                .iter()
                .filter(|s| {
                    matches!(
                        s.get("kind").and_then(|k| k.as_str()),
                        Some("structured_import") | Some("ssot_import")
                    )
                })
                .filter_map(|s| {
                    s.get("config")
                        .and_then(|c| c.get("source_id"))
                        .and_then(|v| v.as_str())
                        .map(String::from)
                })
                .collect()
        })
        .unwrap_or_default();
    let mut copied_sources: Vec<String> = Vec::new();
    let mut skipped_sources: Vec<String> = Vec::new();
    let mut used_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for sid in &source_ids {
        match state.storage.get_source_doc(sid) {
            Ok(doc) => {
                let safe = kebab(&doc.name);
                let base = if safe.is_empty() { format!("source-{sid}") } else { safe };
                // Distinct source names can slugify to the same file name
                // ("Map 1" vs "Map-1") — never overwrite silently.
                let mut name = base.clone();
                let mut n = 2;
                while !used_names.insert(name.clone()) {
                    name = format!("{base}-{n}");
                    n += 1;
                }
                std::fs::write(input_dir.join(format!("{name}.txt")), doc.content)
                    .map_err(CoreError::Io)?;
                copied_sources.push(format!("{name}.txt"));
            }
            Err(_) => skipped_sources.push(sid.clone()),
        }
    }

    // 6) training_config/config.json: everything needed to reproduce the run.
    let config_json = json!({
        "generated_at": now(),
        "run": {
            "id": run.id,
            "name": run.name,
            "version": version,
            "status": run.status,
            "session_id": run.session_id,
        },
        "dataset": { "id": dataset.id, "name": dataset.name },
        "target": match &target_component {
            Some(t) => serde_json::json!({
                "component": t.component,
                "architecture": t.architecture,
                "mode": t.mode,
                "category": category,
                "category_source": category_source,
            }),
            None => serde_json::json!({
                "component": null,
                "category": category,
                "category_source": category_source,
            }),
        },
        "params": { "dev_ratio": dev_ratio, "seed": seed },
        "conversion": {
            "pipeline": job.pipeline,
            "stats": job.stats,
            "artifacts": job.artifacts,
        },
        "stages": run.stages.clone(),
        "stage_results": run.results.clone(),
    });
    std::fs::write(
        config_dir.join("config.json"),
        serde_json::to_string_pretty(&config_json).unwrap_or_default(),
    )
    .map_err(CoreError::Io)?;

    // 7) README (bundle folder manifest, English per app copy convention).
    let session_note = run
        .session_id
        .as_deref()
        .unwrap_or("— (run is not part of a session)");
    let readme = format!(
        "# Export bundle — {run_name} (v{version}, repeat {repeat})\n\
         \n\
         Generated: {ts} (local time). Produced by the Coach-App data pipeline\n\
         (POST /api/data-runs/{run_id}/export-bundle).\n\
         \n\
         ## Contents\n\
         \n\
         - `training_files/` — {train_cnt} train + {dev_cnt} dev items as JSONL\n\
           (spaCy-convert ready). DocBin: {docbin_note}.\n\
         - `input_files/` — copies of the run's source documents ({copied_cnt} file(s)).\n\
         - `training_config/config.json` — all stage configs, dev ratio, seed,\n\
           dataset hash and per-stage results of this run.\n\
         - `logs/` — the run's execution log.\n\
         \n\
         ## Provenance\n\
         \n\
         - Run: {run_name} (id `{run_id}`)\n\
         - Dataset: {ds_name} (id `{ds_id}`)\n\
         - Session: {session_note}\n\
         - Target component: {target_component_note}\n\
         - Category: {category} (from the {category_source})\n\
         \n\
         No training is triggered by this bundle — Finetuning consumes these files.\n",
        run_name = run.name,
        version = version,
        repeat = repeat,
        ts = ts,
        run_id = run.id,
        train_cnt = train_lines.len(),
        dev_cnt = dev_lines.len(),
        docbin_note = docbin_note,
        copied_cnt = copied_sources.len(),
        ds_name = dataset.name,
        ds_id = dataset.id,
        category = category,
        category_source = category_source,
        target_component_note = target_component
            .as_ref()
            .map(|t| format!("{} ({})", t.component, t.architecture))
            .unwrap_or_else(|| "none — free export".to_string()),
    );
    std::fs::write(bundle.join("README.md"), readme).map_err(CoreError::Io)?;

    // 8) Record the bundle path on the run, compose the log, then write the
    //    log copies (bundle + shared data/logs) so they include the artifact.
    run.results["export_bundle"] = json!({
        "folder_path": bundle.display().to_string(),
        "category": category,
        "train": train_lines.len(),
        "dev": dev_lines.len(),
        "docbin": docbin_note,
        "created_at": ts,
    });
    run.updated_at = now();
    state.storage.put_data_run(run.clone())?;
    let log_text = compose_run_log(&run);
    std::fs::write(logs_dir.join(format!("datarun-{}.log", run.id)), &log_text)
        .map_err(CoreError::Io)?;
    // Refresh the shared data/logs copy as well (same content).
    {
        let shared_logs = crate::state::resolve_data_dir().join("logs");
        let _ = std::fs::create_dir_all(&shared_logs);
        let _ = std::fs::write(shared_logs.join(format!("datarun-{}.log", run.id)), &log_text);
    }

    // 9) Session level: when the run belongs to a data session, the session
    //    folder also carries config/, logs/ and README.md (aggregated).
    if let Some(sess) = &session {
        let sess_config = base_dir.join("config");
        let sess_logs = base_dir.join("logs");
        std::fs::create_dir_all(&sess_config).map_err(CoreError::Io)?;
        std::fs::create_dir_all(&sess_logs).map_err(CoreError::Io)?;
        // One config.json per run inside session config/ (name-slugged).
        let run_cfg_name = if slug.is_empty() { run.id.clone() } else { slug.clone() };
        std::fs::write(
            sess_config.join(format!("{run_cfg_name}.config.json")),
            serde_json::to_string_pretty(&config_json).unwrap_or_default(),
        )
        .map_err(CoreError::Io)?;
        std::fs::write(
            sess_logs.join(format!("datarun-{}.log", run.id)),
            &log_text,
        )
        .map_err(CoreError::Io)?;

        // Session README: manifest over all runs of the session, grouped
        // under their target-component category folder (Variante C).
        let sibling_runs = state.storage.list_data_runs(Some(&sess.id))?;
        let mut run_list = String::new();
        for r in &sibling_runs {
            let bundle_ref = r
                .results
                .get("export_bundle")
                .and_then(|v| v.get("folder_path"))
                .and_then(|v| v.as_str())
                .map(|p| format!(" — `{p}`"))
                .unwrap_or_default();
            let cat = category_from_target(r)
                .unwrap_or_else(|| "uncategorized".to_string());
            run_list.push_str(&format!(
                "- **{}** (v{}, {}) — category `{cat}`{bundle_ref}\n",
                r.name,
                r.version.max(1),
                r.status
            ));
        }
        let sess_readme = format!(
            "# Data session — {sess_name}\n\
             \n\
             Generated: {ts} (local time). Aggregated export folder for all\n\
             runs of this session (id `{sess_id}`).\n\
             \n\
             ## Structure\n\
             \n\
             - one folder per run bundle (see list below), each with\n\
               `training_files/`, `input_files/`, `training_config/`, `logs/` and README\n\
             - `config/` — one `*.config.json` per run\n\
             - `logs/` — one log file per run\n\
             \n\
             ## Runs\n\
             \n\
             {run_list}\n\
             No training is triggered here — Finetuning consumes these files.\n",
            sess_name = sess.name,
            sess_id = sess.id,
            ts = ts,
        );
        std::fs::write(base_dir.join("README.md"), sess_readme).map_err(CoreError::Io)?;
    }

    Ok(Json(json!({
        "folder_path": bundle.display().to_string(),
        "category": category,
        "session_folder": session.as_ref().map(|_| base_dir.display().to_string()),
        "train": train_lines.len(),
        "dev": dev_lines.len(),
        "docbin": docbin_note,
        "sources_copied": copied_sources.len(),
        "sources_skipped": skipped_sources,
        "repeat": repeat,
    })))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct RevealRequest {
    pub path: String,
}

/// Open the OS file manager at the given path
/// (`POST /api/system/reveal`). Restricted to paths inside the server's
/// data directory so the endpoint cannot browse arbitrary folders.
#[utoipa::path(post, path = "/api/system/reveal", request_body = RevealRequest)]
pub async fn reveal_path(
    Json(body): Json<RevealRequest>,
) -> Result<Json<Value>, ApiError> {
    use coach_core::CoreError;
    let target = std::path::PathBuf::from(body.path.trim());
    let resolved = target
        .canonicalize()
        .map_err(|e| CoreError::NotFound(format!("{} ({})", target.display(), e)))?;
    let data_dir = crate::state::resolve_data_dir();
    let root = data_dir
        .canonicalize()
        .unwrap_or_else(|_| data_dir.clone());
    if !resolved.starts_with(&root) {
        return Err(CoreError::InvalidQuery(format!(
            "path {} is outside the server data directory",
            resolved.display()
        ))
        .into());
    }
    #[cfg(target_os = "windows")]
    let spawned = std::process::Command::new("explorer").arg("/select,").arg(&resolved).spawn();
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg("-R").arg(&resolved).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let folder = resolved.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| resolved.clone());
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(&folder).spawn();
    spawned.map_err(|e| CoreError::Io(e))?;
    Ok(Json(json!({ "revealed": resolved.display().to_string() })))
}

#[cfg(test)]
mod preprocessing_tests {
    use super::*;

    #[test]
    fn snake_case_survives_strip_markup() {
        assert_eq!(strip_markup("run the snake_case id and *bold* text"), "run the snake_case id and bold text");
    }

    #[test]
    fn free_standing_comparison_survives() {
        assert_eq!(strip_markup("a < b and c > d"), "a < b and c > d");
    }

    #[test]
    fn html_tags_and_entities_stripped() {
        assert_eq!(strip_markup("<p>Hallo &amp; Welt</p>"), "Hallo & Welt");
    }

    #[test]
    fn pii_keeps_surrounding_punctuation() {
        assert_eq!(redact_pii("(Max@Example.COM), https://x.io/a und 030-1234567."),
                   "([email]), [url] und [phone].");
    }

    #[test]
    fn collapse_single_newlines_to_space() {
        // soft line breaks are preserved; 3+ newlines collapse to a blank line
        assert_eq!(collapse_ws("eins\nzwei\n\n\ndrei"), "eins\nzwei\n\ndrei");
    }
}

#[cfg(test)]
mod stage_health_tests {
    use super::*;

    fn stage(kind: &str, config: Value) -> Value {
        json!({ "kind": kind, "config": config })
    }

    #[test]
    fn missing_source_is_error() {
        let h = stage_health(&stage("structured_import", json!({})));
        assert_eq!(h["level"], "error");
        let h = stage_health(&stage("chunk", json!({ "source_id": "s1" })));
        assert_eq!(h["level"], "ok");
    }

    #[test]
    fn chunk_overlap_and_length_gates_warn() {
        let h = stage_health(&stage("chunk", json!({ "source_id": "s1", "max_chars": 100, "overlap": 100 })));
        assert_eq!(h["level"], "warn");
        assert!(h["reason"].as_str().unwrap().contains("overlap"));
        let h = stage_health(&stage("chunk", json!({ "source_id": "s1", "min_len": 500, "max_len": 100 })));
        assert_eq!(h["level"], "warn");
        assert!(h["reason"].as_str().unwrap().contains("min_len"));
    }

    #[test]
    fn ai_annotate_needs_provider_and_labels() {
        let h = stage_health(&stage("ai_annotate", json!({})));
        assert_eq!(h["level"], "error");
        let h = stage_health(&stage("ai_annotate", json!({ "provider_id": "p1", "labels": [], "strict_labels": true, "kinds": ["example"] })));
        assert_eq!(h["level"], "warn");
        let h = stage_health(&stage("ai_annotate", json!({ "provider_id": "p1", "labels": ["a"], "kinds": ["example"] })));
        assert_eq!(h["level"], "ok");
        let h = stage_health(&stage("ai_annotate", json!({ "provider_id": "p1", "labels": ["a"], "kinds": [] })));
        assert_eq!(h["level"], "warn");
    }

    #[test]
    fn export_without_schema_or_heads_warns() {
        let h = stage_health(&stage("export", json!({})));
        assert_eq!(h["level"], "warn");
        let h = stage_health(&stage("export", json!({ "target_schema": { "component": "textcat" } })));
        assert_eq!(h["level"], "ok");
        let h = stage_health(&stage("export", json!({ "heads": [{ "name": "type" }] })));
        assert_eq!(h["level"], "ok");
    }

    #[test]
    fn run_stage_health_marks_executed_and_error() {
        let run = DataRun {
            id: "r1".into(),
            session_id: None,
            name: "demo".into(),
            status: "failed".into(),
            stages: json!([
                { "kind": "structured_import", "config": { "source_id": "s1" } },
                { "kind": "chunk", "config": {} }
            ]),
            dataset_id: None,
            version: 1,
            results: json!({
                "stage_0_structured_import": { "added": 3 },
                "errors": ["stage 1 (chunk): chunk needs source_id"]
            }),
            created_at: now(),
            updated_at: now(),
        };
        let hs = run_stage_health(&run);
        assert_eq!(hs.len(), 2);
        assert_eq!(hs[0]["health"]["level"], "ok");
        assert_eq!(hs[0]["executed"], true);
        assert_eq!(hs[1]["health"]["level"], "error");
        assert_eq!(hs[1]["executed"], false);
        assert!(hs[1]["error"].as_str().unwrap().contains("chunk needs source_id"));
    }
}

#[cfg(test)]
mod kebab_tests {
    use super::kebab;

    #[test]
    fn keeps_unicode_letters_and_digits() {
        assert_eq!(kebab("Mapping Übersicht"), "mapping-übersicht");
        assert_eq!(kebab("Map 1"), "map-1");
        assert_eq!(kebab("BFO_Entity_Classification.json"), "bfo-entity-classification-json");
    }

    #[test]
    fn distinct_names_can_collide() {
        // Documents why the export loop de-duplicates file names.
        assert_eq!(kebab("Map 1"), kebab("Map-1"));
    }

    #[test]
    fn falls_back_when_nothing_remains() {
        assert_eq!(kebab(""), "unlabeled");
        assert_eq!(kebab("---"), "unlabeled");
    }
}
