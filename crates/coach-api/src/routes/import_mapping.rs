//! Import field mapping: generic import path for arbitrary JSON sources.
//!
//! A `FieldMapping` declares which source field carries the text and which
//! carries the label; everything under `passthrough` travels unchanged into
//! export records. Per source stored under `<data_dir>/mappings/{id}.json`.

use axum::extract::{Path as AxumPath, State};
use base64::Engine as _;
use calamine::Reader as _;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api_error::ApiError;
use crate::state::AppState;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FieldMapping {
    /// Role "text": the field path of the item text.
    pub text: String,
    /// Role "label": optional field path of the class label.
    #[serde(default)]
    pub label: Option<String>,
    /// Role "spans": optional field path of a span annotation list
    /// ([start, end, label] triplets or {start, end, label} objects);
    /// feeds the spancat/ner export paths.
    #[serde(default)]
    pub spans: Option<String>,
    /// Key under which spancat stores the spans (defaults to "spans").
    #[serde(default)]
    pub spans_key: Option<String>,
    /// Field paths copied verbatim into export records.
    #[serde(default)]
    pub passthrough: Vec<String>,
    /// Reference/context fields (e.g. parent/category) — explicit only,
    /// never guessed by heuristics in the precision path.
    #[serde(default)]
    pub reference_fields: Vec<String>,
}

pub fn mapping_path(state: &AppState, source_id: &str) -> std::path::PathBuf {
    state.data_dir.join("mappings").join(format!("{source_id}.json"))
}

/// `GET /api/imports/{source_id}/mapping` — stored mapping or null.
pub async fn get_mapping(
    State(state): State<AppState>,
    AxumPath(source_id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let path = mapping_path(&state, &source_id);
    if !path.exists() {
        return Ok(Json(json!(null)));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| coach_core::CoreError::Io(e))?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| coach_core::CoreError::Serialization(e))?;
    Ok(Json(value))
}

/// `PUT /api/imports/{source_id}/mapping` — save a mapping for one source.
pub async fn put_mapping(
    State(state): State<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(mapping): Json<FieldMapping>,
) -> Result<Json<Value>, ApiError> {
    if mapping.text.trim().is_empty() {
        return Err(coach_core::CoreError::InvalidQuery("mapping.text must not be empty".into()).into());
    }
    let path = mapping_path(&state, &source_id);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = serde_json::to_string_pretty(&mapping)
        .map_err(|e| coach_core::CoreError::Serialization(e))?;
    std::fs::write(&path, body).map_err(|e| coach_core::CoreError::Io(e))?;
    Ok(Json(serde_json::to_value(&mapping).unwrap_or(json!(null))))
}

/// Load the stored mapping for a source, if any.
pub fn load_mapping(state: &AppState, source_id: &str) -> Option<FieldMapping> {
    let path = mapping_path(state, source_id);
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Deterministic role suggestion from the first rows of a JSON source.
/// Text candidates: string fields with high fill ratio and long values;
/// label candidates: string fields with few distinct values.
pub fn suggest(content: &str) -> Value {
    let root: Value = match serde_json::from_str(content) {
        Ok(v) => v,
        Err(_) => return json!({ "text": null, "label": null, "candidates": {} }),
    };
    // Shared row collection — handles top-level arrays, {"rows": [...]}, and
    // dict-of-objects shapes (registries). One implementation, no drift.
    let rows: Vec<Value> = collect_rows(&root);
    if rows.is_empty() {
        return json!({ "text": null, "label": null, "candidates": {} });
    }

    use std::collections::BTreeMap;
    let mut stats: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new(); // present, total_len, distinct
    let mut distinct: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    for row in &rows {
        if let Some(map) = row.as_object() {
            for (key, value) in map {
                let entry = stats.entry(key.clone()).or_insert((0, 0, 0));
                entry.0 += 1;
                if let Some(s) = value.as_str() {
                    entry.1 += s.chars().count();
                    if s.chars().count() > 500 {
                        distinct.entry(key.clone()).or_default().insert(truncate(s, 40));
                    } else {
                        distinct.entry(key.clone()).or_default().insert(s.to_string());
                    }
                }
                entry.2 = distinct.get(key).map(|d| d.len()).unwrap_or(0);
            }
        }
    }
    let total = rows.len();
    let mut text_pick: Option<String> = None;
    let mut label_pick: Option<String> = None;
    let mut text_best_len = 0usize;
    let mut label_best_distinct = usize::MAX;
    for (key, (present, len_sum, distinct_count)) in &stats {
        if *present < total / 2 {
            continue;
        }
        let is_text = *distinct_count > total / 2 && *len_sum / (*present).max(1) > 12;
        let is_label = *distinct_count > 1 && *distinct_count <= 30 && *present >= total / 2;
        if is_text && *len_sum > text_best_len && text_pick.is_none() {
            text_pick = Some(key.clone());
            text_best_len = *len_sum / (*present).max(1);
        }
        if is_label && *distinct_count < label_best_distinct && label_pick.is_none() {
            label_pick = Some(key.clone());
            label_best_distinct = *distinct_count;
        }
    }
    json!({
        "text": text_pick,
        "label": label_pick,
        "candidates": stats.keys().cloned().collect::<Vec<_>>(),
    })
}

fn truncate(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

/// `GET /api/imports/{source_id}/suggest` — role suggestions for a source.
pub async fn suggest_mapping(
    State(state): State<AppState>,
    AxumPath(source_id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let doc = state.storage.get_source_doc(&source_id)?;
    Ok(Json(suggest(&doc.content)))
}

// --- Generic import over a mapping ------------------------------------------

use coach_core::model::DataItem;

/// Items produced by the generic path (same shape as the BFO extractor).
pub struct ExtractOutput {
    pub items: Vec<DataItem>,
    pub skipped: Vec<Value>,
    pub stats: Value,
}

/// Items produced by the generic path (same shape as the BFO extractor).

/// Import rows from an arbitrary JSON source through the given mapping.
/// Accepts a JSON array of flat objects, JSONL, or `{"rows": [...]}`.
pub fn extract_generic(
    content: &str,
    mapping: &FieldMapping,
    dataset_id: &str,
) -> Result<ExtractOutput, coach_core::CoreError> {
    use coach_core::model::{now, new_id, DataItem, DataItemKind, DataItemStatus, DataSplit, InputFields};
    use std::collections::BTreeMap;
    use coach_core::CoreError;

    let root: Value = serde_json::from_str(content)
        .map_err(|e| CoreError::InvalidQuery(format!("source is not valid JSON: {e}")))?;
    // Shared row collection — handles top-level arrays, {"rows": [...]}, and
    // dict-of-objects shapes (registries like {"entities": {...}}). One
    // implementation, no drift with suggest()/gen-ex planning.
    let rows: Vec<Value> = collect_rows(&root);
    if rows.is_empty() {
        return Err(CoreError::InvalidQuery(
            "no row objects found (expected a JSON array of objects, {\"rows\": [...]}, or a dict of objects)".into(),
        ));
    }

    // Field path resolution: "a.b" walks nested objects; "[0]" indexes arrays.
    fn resolve<'a>(row: &'a Value, path: &str) -> Option<&'a Value> {
        let mut current = Some(row);
        for seg in path.split('.').filter(|s| !s.is_empty()) {
            current = match current? {
                Value::Object(map) => map.get(seg),
                Value::Array(list) => {
                    let idx: usize = seg.trim_matches(|c: char| c == '[' || c == ']').parse().ok()?;
                    list.get(idx)
                }
                _ => return None,
            };
        }
        current
    }

    let mut items = Vec::new();
    let mut skipped = Vec::new();
    let mut per_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut per_label: BTreeMap<String, usize> = BTreeMap::new();

    for (i, row) in rows.iter().enumerate() {
        let text = resolve(row, &mapping.text)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(text) = text else {
            skipped.push(json!({"row": i, "reason": "text field empty or missing"}));
            continue;
        };
        // Label role: a string is the canonical label; a JSON array of
        // strings becomes the multi-label list (first entry mirrors into
        // `label` so single-label tooling keeps working).
        let (label, label_list) = match resolve(row, mapping.label.as_deref().unwrap_or("")) {
            Some(Value::Array(items)) => {
                let parts: Vec<String> = items
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect();
                (parts.first().cloned().unwrap_or_default(), parts)
            }
            _ => {
                let label = resolve(row, mapping.label.as_deref().unwrap_or(""))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                (label.clone(), if label.is_empty() { Vec::new() } else { vec![label] })
            }
        };
        // Spans role: the raw annotation list travels with the item; the
        // spancat/ner export paths re-shape it into spaCy's formats.
        let spans = mapping
            .spans
            .as_deref()
            .filter(|p| !p.is_empty())
            .and_then(|p| resolve(row, p))
            .cloned()
            .filter(|v| v.is_array());
        if label.is_empty() && mapping.label.is_some() {
            skipped.push(json!({"row": i, "reason": format!("label field '{}' empty", mapping.label.as_deref().unwrap_or("")), "text": text}));
            continue;
        }
        let passthrough: Value = if mapping.passthrough.is_empty() {
            Value::Null
        } else {
            let mut obj = serde_json::Map::new();
            for field in &mapping.passthrough {
                if let Some(value) = resolve(row, field) {
                    obj.insert(field.clone(), value.clone());
                }
            }
            Value::Object(obj)
        };
        items.push(DataItem {
            id: new_id(),
            dataset_id: dataset_id.to_string(),
            input_fields: InputFields { text: Some(text.to_string()), spans, labels: label_list.clone(), ..Default::default() },
            label: label.to_string(),
            kind: if label.is_empty() { DataItemKind::Example } else { DataItemKind::Example },
            source: format!("mapping#{}/row/{}", mapping.text, i),
            status: DataItemStatus::Raw,
            split: DataSplit::Unassigned,
            assignee: None,
            notes: serde_json::to_string(&passthrough).ok().filter(|s| s != "null"),
            updated_at: now(),
        });
        *per_kind.entry("example".into()).or_default() += 1;
        *per_label.entry(label.to_string()).or_default() += 1;
    }

    let per_label_values: Vec<usize> = per_label.values().copied().collect();
    let skipped_count = skipped.len();
    let skipped_examples: Vec<Value> = skipped.iter().take(10).cloned().collect();
    Ok(ExtractOutput {
        items,
        skipped,
        stats: json!({
            "per_kind": per_kind,
            "per_label": per_label,
            "label_classes": per_label.len(),
            "min_per_class": per_label_values.iter().min().copied().unwrap_or(0),
            "max_per_class": per_label_values.iter().max().copied().unwrap_or(0),
            "skipped": skipped_count,
            "skipped_examples": skipped_examples,
            "mapping": { "text": mapping.text, "label": mapping.label, "passthrough": mapping.passthrough },
        }),
    })
}

// --- LLM-supported label proposals ------------------------------------------

use axum::extract::State as AxumState;

#[derive(Debug, Deserialize)]
pub struct SuggestLabelsRequest {
    /// Free user prompt steering the LLM proposal (empty allowed).
    #[serde(default)]
    pub user_prompt: String,
    /// OpenAI-compatible provider used for the proposal call.
    pub provider_id: String,
    /// When true: 3 calls, labels merged by majority vote (>=2) for stability.
    #[serde(default)]
    pub self_consistency: bool,
    /// Pipeline context from the run config (target_component, target_mode,
    /// example_types) so the LLM sees what the labels are used for.
    #[serde(default)]
    pub context: Value,
    /// Optional LLM file analysis (pre-processing) appended to the user prompt.
    #[serde(default)]
    pub file_analysis: Option<String>,
    /// When false, the stored field mapping is NOT used: the schema block
    /// falls back to the heuristic guess and no mapped fields render (4.2
    /// checkbox "use field mapping from 4.1").
    #[serde(default = "default_true")]
    pub use_mapping: bool,
    /// Optional edited prompt overrides from the live preview (4.2) — they
    /// win over the generated prompts when non-empty.
    #[serde(default)]
    pub system_override: Option<String>,
    #[serde(default)]
    pub user_override: Option<String>,
    /// Prompt-chunking mode for the suggestion calls: "off" (legacy: sample
    /// + discovery batches), "auto" (single call when all rows fit the chunk
    /// budget, else chunk calls), "on" (always chunk at the chunk size).
    #[serde(default)]
    pub chunk_mode: Option<String>,
    /// Chunk size in tokens (converted to chars via CHARS_PER_TOKEN).
    #[serde(default)]
    pub chunk_tokens: Option<usize>,
    /// Max chunk calls per suggestion run (even-spread cap).
    #[serde(default)]
    pub chunk_max_calls: Option<usize>,
    /// Character budget for the row sample in the prompt (4.2 UI "Sample
    /// budget"). Overrides pipeline.json suggest.sample_char_budget.
    #[serde(default)]
    pub sample_char_budget: Option<usize>,
}

fn default_true() -> bool {
    true
}


/// Describe the LLM's job so it proposes labels that fit the target schema:
/// the model sees the chosen spaCy component (classification vs. token-level),
/// the example types it will annotate, and the mapped source fields.

/// Expertise list for the persona, rendered dynamically from the pipeline
/// pre-selection (target component, mode, example types).
fn expertise_block(target_component: &str, multi_label: bool, example_types: &[String]) -> String {
    let mut items: Vec<&str> = vec!["data labeling / annotation", "dataset curation / data engineering"];
    match target_component {
        "ner" => items.push("named-entity recognition annotation"),
        "spancat" => items.push("span annotation"),
        "textcat" if multi_label => items.push("multi-label text classification (co-occurring labels)"),
        "textcat" => items.push("single-label text classification"),
        _ => {}
    }
    if example_types.iter().any(|t| t == "negative" || t == "contrastive") {
        items.push("hard-negative mining / contrastive example selection");
    }
    if example_types.iter().any(|t| t == "example") {
        items.push("few-shot / in-context example selection");
    }
    if example_types.iter().any(|t| t == "relation") {
        items.push("relation extraction (triplets)");
    }
    items.push("weak supervision (LLM-generated labels)");
    items.join(", ")
}

fn label_context_block(context: &Value, mapping: Option<&FieldMapping>) -> String {
    let target = context
        .get("target_component")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let mode = context
        .get("target_mode")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let kinds = context
        .get("example_types")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|k| k.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty());
    let mut lines = Vec::new();
    match target {
        Some("textcat") => lines.push(format!(
            "Target component: spaCy TextCategorizer\nDefinition (local vendor docs: docs/vendor/spacy/textcategorizer.md; upstream: https://spacy.io/api/textcategorizer): a label is a category assigned to the whole document; in multi-label mode (mode: {}) a document can carry several categories at once.",
            mode.unwrap_or("single_label")
        )),
        Some("spancat") => lines.push(
            "Target component: spaCy SpanCategorizer\nDefinition (local vendor docs: docs/vendor/spacy/spancategorizer.md; upstream: https://spacy.io/api/spancategorizer): a label is a span type — a category for a span of tokens within the document.".into(),
        ),
        Some("ner") => lines.push(
            "Target component: spaCy EntityRecognizer (NER)\nDefinition (local vendor docs: docs/vendor/spacy/entityrecognizer.md; upstream: https://spacy.io/api/entityrecognizer): a label is an entity type — a category for a contiguous token span representing a real-world entity.".into(),
        ),
        Some(other) => lines.push(format!(
            "Target component: spaCy {other} (token-level annotation; proposals concern the values being annotated)"
        )),
        None => lines.push(
            "No target schema selected — proposals follow from the data and the example-type mix.".into(),
        ),
    }
    if let Some(k) = kinds {
        lines.push(format!(
            "Example types in this run: {k} — these describe the annotation FORMAT of the items, never label candidates."
        ));
    }
    if let Some(m) = mapping {
        lines.push(format!("Source text field: {}", m.text));
        if let Some(label) = &m.label {
            lines.push(format!("Existing label field: {label}"));
        }
        if let Some(spans) = &m.spans {
            lines.push(format!("Spans field: {spans}"));
        }
    }
    lines.join("\n")
}

/// Replace every {placeholder} in the template. Plain string replacement (not
/// format!) so JSON braces in the template stay intact.
fn render_prompt(template: &str, values: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (k, v) in values {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

fn settings_block(
    context: &Value,
    mapping: Option<&FieldMapping>,
    source_name: &str,
    source_path: &str,
    total: usize,
    included: usize,
) -> String {
    let mode = context
        .get("target_mode")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("single_label");
    let mut lines = vec![format!("Target mode: {mode}")];
    let label_field = mapping.and_then(|m| m.label.clone()).filter(|s| !s.is_empty());
    match label_field {
        Some(lf) => lines.push(format!("Label field: present (\"{lf}\")")),
        None => lines.push("Label field: absent — derive the vocabulary from the content".into()),
    }
    let refs = context
        .get("reference_fields")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
        .filter(|s| !s.is_empty());
    if let Some(r) = refs {
        if mode == "multi_label" {
            lines.push(format!(
                "Reference/context fields (supply additional labels in multi_label mode): {r}"
            ));
        } else {
            lines.push(format!("Reference/context fields (data only, not labels in this mode): {r}"));
        }
    }
    lines.push(format!(
        "Source: {source_name} ({source_path}) — {total} items, {included} included"
    ));
    if let Some(n) = context.get("chunk_count").and_then(|v| v.as_u64()) {
        let dir = context.get("chunks_dir").and_then(|v| v.as_str()).unwrap_or("(chunks dir)");
        lines.push(format!("Chunks: {n} under {dir}"));
    }
    lines.join("\n")
}

fn output_format_block(mode: &str) -> String {
    if mode == "multi_label" {
        "Respond ONLY with a JSON object:\n{\"labels\": [{\"label\": \"<label>\", \"description\": \"<one short sentence>\", \"top_level\": true|false}]}\nExample: {\"labels\": [{\"label\": \"<top-level category>\", \"description\": \"…\", \"top_level\": true}, {\"label\": \"<specific label>\", \"description\": \"…\", \"top_level\": false}]}\nLabels may co-occur on one item. Include reference/context labels as top_level: true entries.".to_string()
    } else {
        "Respond ONLY with a JSON object:\n{\"labels\": [{\"label\": \"<label>\", \"description\": \"<one short sentence>\"}]}\nExample: {\"labels\": [{\"label\": \"<category>\", \"description\": \"…\"}]}\nLabels are mutually exclusive — exactly one applies per item. Do not mix hierarchy levels in one vocabulary.".to_string()
    }
}

/// Normalize the model's answer into a flat label list: accepts
/// {"labels":[{"label":..,"description":..},..]}, {"labels":["a","b"]} or a
/// plain array of strings/objects.
fn normalize_label_proposals(parsed: &Value) -> Vec<Value> {
    let entries = parsed
        .get("labels")
        .or_else(|| parsed.get("vorschlaege"))
        .cloned()
        .unwrap_or(parsed.clone());
    let list = match entries {
        Value::Array(items) => items,
        Value::Object(map) => map
            .into_iter()
            .map(|(label, description)| json!({ "label": label, "description": description }))
            .collect(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for entry in list {
        match entry {
            Value::String(label) => {
                if seen.insert(label.clone()) {
                    out.push(json!({ "label": label, "description": "" }));
                }
            }
            Value::Object(map) => {
                let label = map
                    .get("label")
                    .or_else(|| map.get("name"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                if label.is_empty() || !seen.insert(label.clone()) {
                    continue;
                }
                out.push(json!({
                    "label": label,
                    "description": map.get("description").or_else(|| map.get("begruendung")).and_then(|v| v.as_str()).unwrap_or(""),
                }));
            }
            _ => {}
        }
    }
    out
}

/// `POST /api/imports/{source_id}/map-labels` — let the LLM map proposed
/// labels onto the file's existing vocabulary (deterministic heuristics are
/// only a display aid; the model does the semantic mapping).
pub async fn map_labels(
    AxumState(state): AxumState<AppState>,
    AxumPath(_source_id): AxumPath<String>,
    Json(body): Json<MapLabelsRequest>,
) -> Result<Json<Value>, ApiError> {
    let provider = state
        .provider_store
        .get(&body.provider_id)
        .ok_or_else(|| {
            coach_core::CoreError::InvalidQuery(format!("unknown provider {}", body.provider_id))
        })?;
    let system = crate::routes::prompts::builtin_content("builtin-map-labels", crate::routes::assistant::MAP_LABELS_SYSTEM.to_string());
    let user = format!(
        "Existing vocabulary (from the file):\n{}\n\nProposed labels:\n{}",
        body.vocabulary.join("\n"),
        body.suggestions.join("\n")
    );
    let messages = vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": user }),
    ];
    let content = crate::routes::assistant::call_model_once(&state, &provider, &messages).await?;
    let parsed = crate::routes::api::extract_json(&content)
        .ok_or_else(|| coach_core::CoreError::InvalidQuery("no JSON in model output".into()))?;
    Ok(Json(json!({ "raw": content, "mapping": parsed.get("mapping").cloned().unwrap_or(json!([])) })))
}

#[derive(Debug, Deserialize)]
pub struct MapLabelsRequest {
    pub provider_id: String,
    pub suggestions: Vec<String>,
    pub vocabulary: Vec<String>,
}

/// `POST /api/imports/{source_id}/update-proposals` — the LLM rewrites the raw
/// proposal JSON honoring the user's current mapping selections (map to file
/// label / drop / keep as new label), so the raw data panel reflects them.
pub async fn update_proposals(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<UpdateProposalsRequest>,
) -> Result<Json<Value>, ApiError> {
    let _ = source_id;
    let provider = state
        .provider_store
        .get(&body.provider_id)
        .ok_or_else(|| {
            coach_core::CoreError::InvalidQuery(format!("unknown provider {}", body.provider_id))
        })?;
    let system = crate::routes::prompts::builtin_content("builtin-revise-labels", crate::routes::assistant::REVISE_LABELS_SYSTEM.to_string());
    let user = format!(
        "Current raw proposal:\n{}\n\nUser decisions (mapping proposed->target, null=drop):\n{}\n\nLabels to add:\n{}\n\nExisting file vocabulary:\n{}",
        body.raw,
        serde_json::to_string_pretty(&body.mapping).unwrap_or_default(),
        body.add_missing.join("\n"),
        body.vocabulary.join("\n")
    );
    let messages = vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": user }),
    ];
    let content = crate::routes::assistant::call_model_once(&state, &provider, &messages).await?;
    let parsed = crate::routes::api::extract_json(&content)
        .ok_or_else(|| coach_core::CoreError::InvalidQuery("no JSON in model output".into()))?;
    Ok(Json(json!({
        "raw": content,
        "labels": normalize_label_proposals(&parsed),
    })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateProposalsRequest {
    pub provider_id: String,
    pub raw: String,
    #[serde(default)]
    pub mapping: Value,
    #[serde(default)]
    pub add_missing: Vec<String>,
    #[serde(default)]
    pub vocabulary: Vec<String>,
}

/// Per-type rule line for the generate-examples prompt. Each enabled type gets
/// its own focused LLM call (per-type batching), so the model only has to get
/// one kind of example right per call instead of a huge mixed JSON document.
fn example_type_rule(t: &str) -> &'static str {
    match t {
        "negative" => "type \"negative\": labels MUST be [] and the text must genuinely not belong to any label.",
        "contrastive" => "type \"contrastive\": MUST compare two items with different labels (\"A ... vs B ...\"); labels = the positive side's label set.",
        "relation" => "type \"relation\": use \"relation\": {\"subject\": ..., \"predicate\": ..., \"object\": ...}.",
        "pair" => "type \"pair\": text compares two items (\"A ... vs B ...\"); labels = the union of both sides' label sets (all ancestors up to the root).",
        _ => "type \"example\": labels = the complete applicable label set (all ancestors up to the root), text taken from or derived from the source.",
    }
}

/// Output-format block for the example-curation call — same shape as the
/// label-strategy formatter (output_format_block): instruction, JSON shape,
/// one example.
fn examples_output_format() -> String {
    "Respond ONLY with a JSON object:\n{\"examples\": [{\"text\": \"<the example text>\", \"labels\": [\"<label>\", ...], \"type\": \"<example|negative|contrastive|pair>\"}]}\nExample: {\"examples\": [{\"text\": \"a laptop\", \"labels\": [\"Object\"], \"type\": \"example\"}]}\nNo prose, no markdown fences.".to_string()
}

/// Render the per-type example-curation system prompt from the builtin
/// template (builtin-generate-examples, overridable in the prompt library).
/// ONE function for the initial call AND the retry — the two cannot drift.
fn gen_ex_system(
    t: &str,
    mode: &str,
    expertise: &str,
    labels_line: &str,
    vocabulary_section: &str,
    target_count: u32,
    retry: bool,
) -> String {
    let mode_rule = if mode == "extract" {
        format!(
            "Extract the EXISTING examples of this type from the source data below — verbatim, with their full label set; never invent new ones. Aim for up to {target_count} examples per label."
        )
    } else {
        format!(
            "Generate new training examples of this type from the source data below. Aim for about {target_count} diverse, high-quality examples."
        )
    };
    let retry_note = if retry {
        "A previous attempt failed to return valid JSON. Retry now: keep it SHORT and valid.\n".to_string()
    } else {
        String::new()
    };
    let tpl = crate::routes::prompts::builtin_content(
        "builtin-generate-examples",
        crate::routes::assistant::GENERATE_EXAMPLES_SYSTEM.to_string(),
    );
    render_prompt(
        &tpl,
        &[
            ("mode", mode.to_string()),
            ("type", t.to_string()),
            ("target_count", target_count.to_string()),
            ("rendered_at", coach_core::model::now().to_rfc3339()),
            ("expertise", expertise.to_string()),
            ("mode_rule", mode_rule),
            ("labels", labels_line.to_string()),
            ("vocabulary", vocabulary_section.to_string()),
            ("rule", example_type_rule(t).to_string()),
            ("retry_note", retry_note),
            ("output_format", examples_output_format()),
        ],
    )
}

/// Salvage complete example objects from possibly truncated LLM output:
/// walks every balanced {...} span and keeps the ones that parse to an object
/// with a string "text" field. Elements cut off mid-object are dropped, the
/// rest survive — so a truncated response still yields usable examples.
fn salvage_examples(raw: &str) -> Vec<Value> {
    let cleaned = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    let mut found: Vec<Value> = Vec::new();
    let bytes = cleaned.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        // brace-match from position i, honoring strings and escapes
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        let mut j = i;
        let mut closed = false;
        while j < bytes.len() {
            let c = bytes[j];
            if in_str {
                if esc {
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                } else if c == b'"' {
                    in_str = false;
                }
            } else if c == b'"' {
                in_str = true;
            } else if c == b'{' {
                depth += 1;
            } else if c == b'}' {
                depth -= 1;
                if depth == 0 {
                    closed = true;
                    break;
                }
            }
            j += 1;
        }
        if closed {
            if let Ok(v) = serde_json::from_str::<Value>(&cleaned[i..=j]) {
                if v.get("text").and_then(|t| t.as_str()).is_some() {
                    found.push(v);
                }
            }
        }
        // Advance by one so nested objects inside a larger span are also tried
        // (an outer span may be truncated or a non-example container).
        i += 1;
    }
    found
}

/// `POST /api/imports/{source_id}/generate-examples` — LLM generates or
/// extracts training examples from the source, using the stage-4 labels and
/// the stage-3 example types. mode: "extract" (examples already exist in the
/// file, e.g. BFO) or "generate" (derive new examples from the text).
///
/// Strategy against hallucination/truncation: one focused LLM call PER enabled
/// example type (small JSON per call), no hard minimum in the prompt, forced
/// `type` per example, partial-parse salvage of truncated output, and one
/// targeted retry per type that still yielded zero examples. Rows fit the
/// context budget → ONE call sees the whole file (large API models); rows
/// exceed it → map-reduce chunking via chunk_rows, merged + deduped below.
/// Deterministic plan behind the generate-examples calls: row collection,
/// context-budget chunking and the per-call prompts. Shared by the real
/// endpoint and the preview endpoint so the rendered preview can never
/// drift from what the LLM actually receives.
struct GenExPlan {
    provider: crate::providers::Provider,
    doc_name: String,
    doc_chars: usize,
    total_items: usize,
    all_rows_empty: bool,
    all_rows: Vec<Value>,
    include_budget: usize,
    strategic_excerpt: String,
    chunks: Vec<(String, usize)>,
    chunks_total: usize,
    chunk_sampled: bool,
    types: Vec<String>,
    mode: String,
    expertise: String,
    labels_line: String,
    vocabulary_section: String,
    target_count: u32,
    instruction: String,
    file_analysis: Option<String>,
    num_ctx: u32,
}

impl GenExPlan {
    fn n_chunks(&self) -> usize {
        self.chunks.len()
    }

    /// User prompt builder shared by the real calls, the zero-example retry
    /// and the preview — one implementation, no drift.
    fn build_user(&self, chunk_text: &str, chunk_rows_n: usize, ci: usize) -> String {
        let n_chunks = self.n_chunks();
        let head = if self.all_rows_empty {
            format!(
                "Source file: {} ({} chars)\nNot a flat table format. Content excerpt ({} of {} chars, spans head/middle/tail):\n{}",
                self.doc_name,
                self.doc_chars,
                self.include_budget.min(self.doc_chars),
                self.doc_chars,
                chunk_text
            )
        } else {
            let note = if n_chunks > 1 {
                if self.chunk_sampled {
                    format!(
                        " — CHUNK {}/{} shown of {} chunks (evenly spaced across the whole file)",
                        ci + 1,
                        n_chunks,
                        self.chunks_total
                    )
                } else {
                    format!(" — chunk {}/{}", ci + 1, n_chunks)
                }
            } else {
                String::new()
            };
            format!(
                "Source file: {} ({} chars){}\n{} of {} items in this chunk:\n{}",
                self.doc_name, self.doc_chars, note, chunk_rows_n, self.total_items, chunk_text
            )
        };
        let mut u = if self.instruction.trim().is_empty() {
            head
        } else {
            format!("{head}\n\nAdditional instruction:\n{}", self.instruction)
        };
        if let Some(fa) = &self.file_analysis {
            u = append_file_analysis(u, fa);
        }
        u
    }

    /// User prompt for chunk `ci` (real call and preview identical).
    fn user_prompt(&self, ci: usize) -> String {
        let (chunk_text, chunk_rows_n) = &self.chunks[ci];
        self.build_user(chunk_text, *chunk_rows_n, ci)
    }

    /// System prompt for the call on type `t` (retry flag selects the
    /// short retry variant).
    fn system_prompt(&self, t: &str, retry: bool) -> String {
        gen_ex_system(
            t,
            &self.mode,
            &self.expertise,
            &self.labels_line,
            &self.vocabulary_section,
            self.target_count,
            retry,
        )
    }
}

/// Build the deterministic plan for a generate-examples request: collect the
/// rows, derive the context budget from the provider, chunk when needed.
fn plan_gen_ex(
    state: &crate::state::AppState,
    source_id: &str,
    body: &GenerateExamplesRequest,
) -> Result<GenExPlan, ApiError> {
    let doc = state.storage.get_source_doc(source_id)?;
    let provider = state
        .provider_store
        .get(&body.provider_id)
        .ok_or_else(|| {
            coach_core::CoreError::InvalidQuery(format!("unknown provider {}", body.provider_id))
        })?;
    let expertise = expertise_block(&body.target_component, body.multi_label, &body.example_types);
    let cfg = crate::pipeline_config::PipelineConfig::load(&state.data_dir);
    let target_count = body
        .examples_per_label
        .unwrap_or(cfg.examples_default_per_label())
        .max(1);
    let types: Vec<String> = if body.example_types.is_empty() {
        vec!["example".to_string()]
    } else {
        body.example_types.clone()
    };
    // A structured vocabulary travels in the SYSTEM prompt (own section),
    // so the labels line and the vocabulary can no longer contradict each
    // other. Free-text instructions still go to the user prompt.
    let vocabulary_section = match &body.label_vocabulary {
        Some(Value::Array(entries)) if !entries.is_empty() => {
            let lines: Vec<String> = entries
                .iter()
                .map(|e| {
                    if let Some(obj) = e.as_object() {
                        let label = obj.get("label").and_then(|l| l.as_str()).unwrap_or("");
                        let desc = obj.get("description").and_then(|d| d.as_str()).unwrap_or("");
                        if desc.is_empty() {
                            format!("- {label}")
                        } else {
                            format!("- {label}: {desc}")
                        }
                    } else if let Some(s) = e.as_str() {
                        format!("- {s}")
                    } else {
                        String::new()
                    }
                })
                .filter(|l| !l.is_empty() && l != "- ")
                .collect();
            if lines.is_empty() {
                String::new()
            } else {
                format!("## Label vocabulary (use ONLY these labels)\n{}\n", lines.join("\n"))
            }
        }
        _ => String::new(),
    };
    let labels_line = if !body.labels.is_empty() {
        body.labels.join(", ")
    } else if !vocabulary_section.is_empty() {
        "(see the Label vocabulary section below — use ONLY those labels)".to_string()
    } else {
        "(none given — infer from the source)".to_string()
    };
    // The LLM sees the rows, not a flat 12k excerpt. ALL rows go into ONE
    // call when they fit the context budget (large API models see the whole
    // file at once); otherwise the rows are CHUNKED and every chunk gets its
    // own per-type call (map-reduce, merged + deduped below) — even a small
    // local model then sees every row across chunks, not a truncated sample.
    let root: Value = serde_json::from_str(&doc.content).unwrap_or(Value::Null);
    let all_rows = collect_rows(&root);
    let total_items = all_rows.len();
    let num_ctx = provider.effective_num_ctx();
    let include_budget = cfg
        .sample_char_budget()
        .max((num_ctx as f64 * crate::pipeline_config::CHARS_PER_TOKEN
            * cfg.preprocessing.context_safety_factor
            * 0.5) as usize);
    let total_chars: usize = all_rows
        .iter()
        .map(|r| serde_json::to_string(r).map(|s| s.len()).unwrap_or(0))
        .sum();
    let strategic_excerpt = excerpt_strategic(&doc.content, include_budget);
    let max_chunks = cfg.examples_max_chunks();
    let (chunks, chunks_total, chunk_sampled) = if all_rows.is_empty() {
        // Not a flat table: strategic excerpt as the single chunk.
        (vec![(strategic_excerpt.clone(), 0usize)], 1usize, false)
    } else if total_chars <= include_budget {
        let lines: Vec<String> = all_rows
            .iter()
            .map(|r| format!("- {}", serde_json::to_string(r).unwrap_or_default()))
            .collect();
        (vec![(lines.join("\n"), total_items)], 1usize, false)
    } else {
        chunk_rows(&all_rows, (include_budget * 4 / 5).max(2000), max_chunks)
    };
    Ok(GenExPlan {
        provider,
        doc_name: doc.name.clone(),
        doc_chars: doc.content.chars().count(),
        total_items,
        all_rows_empty: all_rows.is_empty(),
        all_rows,
        include_budget,
        strategic_excerpt,
        chunks,
        chunks_total,
        chunk_sampled,
        types,
        mode: body.mode.clone(),
        expertise,
        labels_line,
        vocabulary_section,
        target_count,
        instruction: body.instruction.clone(),
        file_analysis: body.file_analysis.clone(),
        num_ctx,
    })
}

pub async fn generate_examples(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<GenerateExamplesRequest>,
) -> Result<Json<Value>, ApiError> {
    let plan = plan_gen_ex(&state, &source_id, &body)?;
    let provider = plan.provider.clone();
    let n_chunks = plan.n_chunks();
    let mut all_examples: Vec<Value> = Vec::new();
    let mut systems: Vec<String> = Vec::new();
    let mut raw_calls: Vec<String> = Vec::new();
    let mut any_truncated = false;
    let mut per_type: serde_json::Map<String, Value> = serde_json::Map::new();

    // One focused call per enabled example type AND per chunk (per-type
    // batching × chunking); results merge + dedupe below.
    for ci in 0..n_chunks {
        let user = plan.user_prompt(ci);
        for t in &plan.types {
            let system = plan.system_prompt(t, false);
            let messages = vec![
                json!({ "role": "system", "content": system }),
                json!({ "role": "user", "content": user }),
            ];
            let content =
                crate::routes::assistant::call_model_once(&state, &provider, &messages).await?;
            let parsed = crate::routes::api::extract_json(&content);
            let mut examples: Vec<Value> = match &parsed {
                Some(p) => p
                    .get("examples")
                    .and_then(|e| e.as_array())
                    .cloned()
                    .unwrap_or_default(),
                None => {
                    any_truncated = true;
                    salvage_examples(&content)
                }
            };
            // The call was single-type — force the type, never trust the model here.
            for ex in &mut examples {
                if let Some(obj) = ex.as_object_mut() {
                    obj.insert("type".into(), json!(t));
                }
            }
            let prev = per_type.get(t).and_then(|v| v.as_u64()).unwrap_or(0);
            per_type.insert(t.clone(), json!(prev + examples.len() as u64));
            systems.push(format!(
                "=== LLM call for type \"{t}\" (chunk {ci}/{n_chunks}) ===\n{system}"
            ));
            raw_calls.push(format!("=== type: {t} · chunk {ci}/{n_chunks} ===\n{content}"));
            all_examples.extend(examples);
        }
    }

    // Server-side validation + targeted retry: any enabled type that yielded
    // zero examples gets one short, focused second call over a stratified
    // sample of the whole file.
    let (retry_rows, retry_included) = sample_rows_for_prompt(&plan.all_rows, plan.include_budget);
    let retry_user = if retry_rows.is_empty() {
        plan.build_user(&plan.strategic_excerpt, 0, 0)
    } else {
        let lines: Vec<String> = retry_rows
            .iter()
            .map(|r| format!("- {}", serde_json::to_string(r).unwrap_or_default()))
            .collect();
        let head = format!(
            "Source file: {} ({} chars)\n{} of {} items included (stratified sample across the file):\n{}",
            plan.doc_name,
            plan.doc_chars,
            retry_included,
            plan.total_items,
            lines.join("\n")
        );
        let mut u = if plan.instruction.trim().is_empty() {
            head
        } else {
            format!("{head}\n\nAdditional instruction:\n{}", plan.instruction)
        };
        if let Some(fa) = &plan.file_analysis {
            u = append_file_analysis(u, fa);
        }
        u
    };
    for t in &plan.types {
        let n = per_type.get(t).and_then(|v| v.as_u64()).unwrap_or(0);
        if n > 0 {
            continue;
        }
        let system = plan.system_prompt(t, true);
        let messages = vec![
            json!({ "role": "system", "content": system }),
            json!({ "role": "user", "content": retry_user }),
        ];
        if let Ok(content) =
            crate::routes::assistant::call_model_once(&state, &provider, &messages).await
        {
            let parsed = crate::routes::api::extract_json(&content);
            let mut examples: Vec<Value> = match &parsed {
                Some(p) => p
                    .get("examples")
                    .and_then(|e| e.as_array())
                    .cloned()
                    .unwrap_or_default(),
                None => {
                    any_truncated = true;
                    salvage_examples(&content)
                }
            };
            for ex in &mut examples {
                if let Some(obj) = ex.as_object_mut() {
                    obj.insert("type".into(), json!(t));
                }
            }
            per_type.insert(t.clone(), json!(examples.len()));
            systems.push(format!("=== Retry LLM call for type \"{t}\" ===\n{system}"));
            raw_calls.push(format!("=== retry type: {t} ===\n{content}"));
            all_examples.extend(examples);
        }
    }

    // Dedupe by (text, type): the same text may legitimately appear under
    // different example types — only exact duplicates within a type go.
    let mut seen = std::collections::HashSet::new();
    all_examples.retain(|ex| {
        let text = ex.get("text").and_then(|t| t.as_str()).unwrap_or("");
        let ty = ex.get("type").and_then(|t| t.as_str()).unwrap_or("");
        seen.insert(format!("{text}\u{1}{ty}"))
    });

    let count = all_examples.len();
    // `raw` stays a single {"examples": [...]} document — the UI saves it
    // verbatim into the run config (curation stage).
    let raw = serde_json::to_string_pretty(&json!({ "examples": &all_examples }))
        .unwrap_or_else(|_| "{\"examples\": []}".into());
    Ok(Json(json!({
        "raw": raw,
        "system": systems.join("\n\n"),
        "raw_calls": raw_calls.join("\n\n"),
        "truncated": any_truncated,
        "count": count,
        "examples": all_examples,
        "per_type": Value::Object(per_type),
        "chunks": n_chunks,
        "chunks_total": plan.chunks_total,
        "chunk_sampled": plan.chunk_sampled,
    })))
}

/// `POST /api/imports/{source_id}/generate-examples/preview` — deterministic
/// render of the EXACT system/user prompts the generate-examples calls will
/// send (one system per type × chunk, one user per chunk), plus the
/// token/call analysis. NO LLM call is made; same plan as the real endpoint.
pub async fn generate_examples_preview(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<GenerateExamplesRequest>,
) -> Result<Json<Value>, ApiError> {
    let plan = plan_gen_ex(&state, &source_id, &body)?;
    let n_chunks = plan.n_chunks();
    let n_types = plan.types.len();
    let cpt = crate::pipeline_config::CHARS_PER_TOKEN as usize;
    let mut systems: Vec<String> = Vec::new();
    let mut users: Vec<String> = Vec::new();
    let mut chunk_stats: Vec<Value> = Vec::new();
    let mut per_call_max = 0usize;
    let mut est_total = 0usize;
    let mut sys_chars = 0usize;
    let mut sys_est_sum = 0usize;
    let mut usr_chars = 0usize;
    let mut usr_est_max = 0usize;
    let mut usr_est_total = 0usize;
    for ci in 0..n_chunks {
        let user = plan.user_prompt(ci);
        let u_chars = user.chars().count();
        let u_est = u_chars / cpt + 1;
        usr_chars += u_chars;
        usr_est_max = usr_est_max.max(u_est);
        usr_est_total += u_est * n_types;
        chunk_stats.push(json!({
            "i": ci + 1,
            "rows": plan.chunks[ci].1,
            "chars": u_chars,
            "est_tokens": u_est,
        }));
        users.push(format!("=== chunk {}/{} ===\n{}", ci + 1, n_chunks, user));
        for t in &plan.types {
            let system = plan.system_prompt(t, false);
            let s_chars = system.chars().count();
            let s_est = s_chars / cpt + 1;
            sys_chars += s_chars;
            sys_est_sum += s_est;
            let call_est = s_est + u_est;
            per_call_max = per_call_max.max(call_est);
            est_total += call_est;
            systems.push(format!(
                "=== LLM call for type \"{t}\" (chunk {ci}/{n_chunks}) ===\n{system}"
            ));
        }
    }
    let calls = n_chunks * n_types;
    let mut warnings: Vec<String> = Vec::new();
    if per_call_max > plan.num_ctx as usize {
        warnings.push(format!(
            "Largest call ≈{per_call_max} tokens exceeds the provider context window (num_ctx={}).",
            plan.num_ctx
        ));
    }
    if plan.chunk_sampled {
        warnings.push(format!(
            "Only {n_chunks} of {} chunks are shown (evenly spaced) — rows in the hidden chunks never reach the model. Raise examples.max_chunks in config/pipeline.json to see more.",
            plan.chunks_total
        ));
    }
    let analysis = json!({
        "applicable": true,
        "mode": plan.mode,
        "calls": calls,
        "chunks": chunk_stats,
        "chunks_total": plan.chunks_total,
        "sampled": plan.chunk_sampled,
        "est_tokens_per_call_max": per_call_max,
        "est_tokens_total": est_total,
        "num_ctx": plan.num_ctx,
        "system": {
            "chars": sys_chars,
            "est_tokens": sys_est_sum,
            "est_tokens_total": sys_est_sum,
        },
        "user": {
            "chars": usr_chars,
            "est_tokens_per_call_max": usr_est_max,
            "est_tokens_total": usr_est_total,
        },
        "warnings": warnings,
    });
    Ok(Json(json!({
        "system": systems.join("\n\n"),
        "user": users.join("\n\n"),
        "analysis": analysis,
    })))
}

#[derive(Debug, Deserialize)]
pub struct GenerateExamplesRequest {
    pub provider_id: String,
    #[serde(default)]
    pub target_component: String,
    #[serde(default)]
    pub multi_label: bool,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub example_types: Vec<String>,
    /// "extract" | "generate"
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub instruction: String,
    /// Target number of examples per label/type, rendered into the prompt.
    #[serde(default)]
    pub examples_per_label: Option<u32>,
    /// Optional LLM file analysis (pre-processing) appended to the user prompt.
    #[serde(default)]
    pub file_analysis: Option<String>,
    /// Structured label vocabulary (e.g. [{"label": ..., "description": ...}, ...]).
    /// Rendered into the SYSTEM prompt as its own section — not stuffed into
    /// the user prompt as "Additional instruction" (which contradicted the
    /// system prompt's labels line).
    #[serde(default)]
    pub label_vocabulary: Option<Value>,
}

fn default_mode() -> String {
    "generate".into()
}

/// Collect row objects from any JSON shape: a flat array, `{"rows": [...]}`,
/// or a dict-of-objects (BFO-style `"entities": {"E00": {...}, ...}`) — the
/// largest sub-object whose values are all objects wins. This lets the LLM see
/// the real records instead of a tiny excerpt.
fn collect_rows(root: &Value) -> Vec<Value> {
    match root {
        Value::Array(items) => items.iter().filter(|r| r.is_object()).cloned().collect(),
        Value::Object(map) => {
            if let Some(rows) = map.get("rows").and_then(|r| r.as_array()) {
                return rows.iter().filter(|r| r.is_object()).cloned().collect();
            }
            // largest dict-of-objects below the top level
            let mut best: Vec<Value> = Vec::new();
            for v in map.values() {
                if let Value::Object(inner) = v {
                    if !inner.is_empty() && inner.values().all(|x| x.is_object()) {
                        let rows: Vec<Value> = inner.values().cloned().collect();
                        if rows.len() > best.len() {
                            best = rows;
                        }
                    }
                }
            }
            best
        }
        _ => Vec::new(),
    }
}

/// Strategic excerpt spanning the whole file: first 40%, middle 20%, last 40%
/// of the char budget — a truncated view still covers head and tail.
fn excerpt_strategic(content: &str, budget: usize) -> String {
    if content.len() <= budget {
        return content.to_string();
    }
    let first = budget * 2 / 5;
    let middle = budget / 5;
    let last = budget - first - middle;
    let tail_start = content.len().saturating_sub(last);
    let mid_start = content.len() / 2 - middle / 2;
    format!(
        "{}\n…[truncated middle]…\n{}\n…[truncated middle]…\n{}",
        &content[..first],
        &content[mid_start..mid_start + middle],
        &content[tail_start..]
    )
}

/// Per-key evidence for the LLM mapping suggestion — ONE walk over the tree
/// producing value type, distinct count, average value length and sample
/// values per key. `sample_cap` comes from pipeline_config (schema_sample_cap).
fn schema_evidence(rows: &[Value], sample_cap: usize) -> Value {
    struct Acc {
        distinct: std::collections::BTreeSet<String>,
        types: std::collections::BTreeSet<&'static str>,
        len_sum: usize,
        len_n: usize,
    }
    fn walk(v: &Value, out: &mut std::collections::HashMap<String, Acc>) {
        match v {
            Value::Object(map) => {
                for (k, val) in map {
                    let (t, s) = match val {
                        Value::String(s) => ("string", Some(s.clone())),
                        Value::Number(_) => ("number", None),
                        Value::Bool(_) => ("bool", None),
                        Value::Array(_) => ("array", None),
                        Value::Object(_) => ("object", None),
                        Value::Null => ("null", None),
                    };
                    let acc = out.entry(k.clone()).or_insert_with(|| Acc {
                        distinct: Default::default(),
                        types: Default::default(),
                        len_sum: 0,
                        len_n: 0,
                    });
                    acc.types.insert(t);
                    if let Some(s) = s {
                        let s = s.trim();
                        // URIs (ontological IRIs, links) are never label values.
                        if !s.is_empty() && s.len() <= 48 && !s.starts_with("http://") && !s.starts_with("https://") {
                            acc.len_sum += s.len();
                            acc.len_n += 1;
                            acc.distinct.insert(s.to_string());
                        }
                    }
                    walk(val, out);
                }
            }
            Value::Array(items) => {
                for v in items {
                    walk(v, out);
                }
            }
            _ => {}
        }
    }
    let mut acc: std::collections::HashMap<String, Acc> = Default::default();
    // Evidence from the ROW objects only — walking the whole root would
    // surface container keys (entity ids like "E00" of a dict-of-entities)
    // as schema keys.
    for r in rows {
        walk(r, &mut acc);
    }
    let mut keys: Vec<Value> = acc
        .into_iter()
        .map(|(k, a)| {
            let mut samples: Vec<String> = a.distinct.iter().take(sample_cap).cloned().collect();
            samples.sort();
            let avg_len = if a.len_n > 0 { a.len_sum / a.len_n } else { 0 };
            let mut types: Vec<&str> = a.types.into_iter().collect();
            types.sort_unstable();
            json!({
                "key": k,
                "type": types.join("|"),
                "distinct": a.distinct.len(),
                "avg_len": avg_len,
                "samples": samples,
            })
        })
        .collect();
    keys.sort_by(|a, b| a["key"].as_str().cmp(&b["key"].as_str()));
    json!({ "keys": keys })
}

/// Stratified row sample for the LLM prompt: ALL rows when they fit the char
/// budget, otherwise evenly spread indices (so sorted files don't hide whole
/// label regions) until the budget is full. Shared by suggest-labels and
/// generate-examples so both see the same view of the file.
fn sample_rows_for_prompt(all_rows: &[Value], include_budget: usize) -> (Vec<Value>, usize) {
    let mut rows: Vec<Value> = Vec::new();
    if all_rows.is_empty() {
        return (rows, 0);
    }
    let n = all_rows.len();
    let total_chars: usize = all_rows
        .iter()
        .map(|r| serde_json::to_string(r).map(|s| s.len()).unwrap_or(0))
        .sum();
    let idx: Vec<usize> = if total_chars <= include_budget {
        (0..n).collect()
    } else {
        // Spread as many rows as the budget affords (on average) EVENLY
        // across the whole file — first and last included. A prefix (or a
        // step of 1, which degenerates to a prefix for n <= 48) would hide
        // whole label regions in sorted files.
        let avg = (total_chars / n).max(1);
        let k = (include_budget / avg).max(1).min(n);
        if k >= n {
            (0..n).collect()
        } else if k == 1 {
            vec![0]
        } else {
            let mut idx: Vec<usize> = (0..k).map(|i| i * (n - 1) / (k - 1)).collect();
            idx.dedup();
            idx
        }
    };
    let mut used = 0usize;
    for i in idx {
        let r = &all_rows[i];
        let s = serde_json::to_string(r).unwrap_or_default();
        if !rows.is_empty() && used + s.len() > include_budget {
            // Skip rows that would overflow and keep the spread — breaking
            // here would truncate the tail of the file again.
            continue;
        }
        used += s.len();
        rows.push(r.clone());
    }
    let included = rows.len();
    (rows, included)
}

/// Cap a sequence to `max` items keeping an EVEN SPREAD across the whole
/// sequence (first and last always included) instead of a prefix — a prefix
/// cap would never show the tail of large files to the model.
/// Returns (kept, total_before_cap, sampled).
fn spread_cap<T: Clone>(items: &[T], max: usize) -> (Vec<T>, usize, bool) {
    let total = items.len();
    if total <= max {
        return (items.to_vec(), total, false);
    }
    if max == 0 {
        return (Vec::new(), total, true);
    }
    if max == 1 {
        return (vec![items[total - 1].clone()], total, true);
    }
    let mut idx: Vec<usize> = (0..max).map(|i| i * (total - 1) / (max - 1)).collect();
    idx[max - 1] = total - 1;
    idx.dedup();
    (
        idx.into_iter().map(|i| items[i].clone()).collect(),
        total,
        true,
    )
}

/// Split row objects into rendered chunks that each fit `chunk_size` chars.
/// When more than `max_chunks` chunks result, `max_chunks` evenly spaced
/// chunks are kept (first and last always included, so the view still spans
/// the whole file) and `sampled` is true.
/// Returns (chunks, total_chunks_before_cap, sampled).
fn chunk_rows(all_rows: &[Value], chunk_size: usize, max_chunks: usize) -> (Vec<(String, usize)>, usize, bool) {
    let mut chunks: Vec<(String, usize)> = Vec::new();
    let mut cur = String::new();
    let mut cur_chars = 0usize;
    let mut cur_rows = 0usize;
    for r in all_rows {
        let line = format!("- {}", serde_json::to_string(r).unwrap_or_default());
        if !cur.is_empty() && cur_chars + line.len() + 1 > chunk_size {
            chunks.push((std::mem::take(&mut cur), cur_rows));
            cur_chars = 0;
            cur_rows = 0;
        }
        cur_chars += line.len() + 1;
        cur_rows += 1;
        cur.push_str(&line);
        cur.push('\n');
    }
    if !cur.is_empty() {
        chunks.push((cur, cur_rows));
    }
    // Cap with the shared spread utility (even spread, first/last included).
    spread_cap(&chunks, max_chunks)
}

/// Append the optional LLM file analysis (Pre-Processing, card 2) to a user
/// prompt as a labeled section — one place so every pipeline prompt formats it
/// the same way.
fn append_file_analysis(prompt: String, file_analysis: &str) -> String {
    let fa = file_analysis.trim();
    if fa.is_empty() {
        return prompt;
    }
    format!("{prompt}\n\n## File analysis (LLM, pre-processing)\n{fa}")
}

/// Schema block for suggest-labels. The label field comes from the stored
/// mapping (authoritative); the heuristic guess is only a fallback and is
/// flagged. Label values are listed VERBATIM (case-sensitive) with a full
/// histogram, cap raised to 2000 so realistic vocabularies are complete.
/// Reference fields come only from the explicit mapping/context — never
/// auto-guessed.
fn build_schema_block(
    root: &Value,
    rows: &[Value],
    mapping: Option<&FieldMapping>,
    context_refs: &[String],
    num_ctx: u32,
    cfg: &crate::pipeline_config::PipelineConfig,
) -> (String, Option<String>, bool) {
    let mut schema = String::new();
    if root.is_null() {
        return (schema, None, false);
    }
    let mut keys = std::collections::BTreeSet::new();
    // Key list from the ROW objects the LLM actually sees. Collecting from
    // the whole root would surface container keys (entity ids like "E00"
    // of a dict-of-entities) which sort before the real field names and
    // crowd them out of the capped list.
    for r in rows {
        collect_object_keys(r, &mut keys);
    }
    let key_list = keys.iter().take(30).cloned().collect::<Vec<_>>().join(", ");
    schema.push_str("\n\nSource schema (object keys, exact spelling):\n");
    schema.push_str(&key_list);
    // Per-key evidence (types, distinct counts, avg length, sample values) —
    // same richness as the 4.1 mapping-suggestion prompt.
    let evidence = schema_evidence(rows, cfg.schema_sample_cap());
    if let Some(ev_keys) = evidence.get("keys").and_then(|k| k.as_array()) {
        if !ev_keys.is_empty() {
            schema.push_str("\n\nSchema evidence (per object key: type, distinct values, avg length, sample values):\n");
            schema.push_str(&serde_json::to_string_pretty(&evidence).unwrap_or_default());
        }
    }

    let mapped = mapping
        .and_then(|m| m.label.clone())
        .filter(|s| !s.is_empty());
    let (label_field, guessed) = match mapped {
        Some(f) => (Some(f), false),
        None => (guess_label_field(root), true),
    };
    if let Some(lf) = &label_field {
        let mut vals = Vec::new();
        collect_field_values(root, lf, &mut vals);
        vals.sort();
        vals.dedup();
        let total_vals = vals.len();
        let cap = cfg.label_value_cap(num_ctx).max(2000);
        let mut hist: std::collections::HashMap<String, usize> = Default::default();
        let mut all = Vec::new();
        collect_field_values(root, lf, &mut all);
        for v in &all {
            *hist.entry(v.trim().to_string()).or_insert(0) += 1;
        }
        let shown: Vec<String> = vals.iter().take(cap).cloned().collect();
        let count_note = if total_vals <= cap {
            format!("{total_vals} distinct values (ALL shown)")
        } else {
            format!("first {} of {total_vals} distinct values shown", shown.len())
        };
        schema.push_str(&format!(
            "\n\nLabel field: \"{lf}\" — {count_note}. Use these names VERBATIM (case-sensitive) — never rename, lowercase, or paraphrase:\n{}",
            shown
                .iter()
                .map(|v| format!("{}  (×{})", v, hist.get(v).copied().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    if guessed {
        schema.push_str("\n\nWARNING: the label field above was GUESSED heuristically (no mapping stored for this source). Set the field mapping explicitly to be certain.");
    }
    // Reference/context fields: explicit only (mapping.reference_fields ∪ context).
    let mut refs: Vec<String> = Vec::new();
    if let Some(m) = mapping {
        refs.extend(m.reference_fields.iter().cloned());
    }
    refs.extend(context_refs.iter().cloned());
    refs.retain(|s| !s.is_empty());
    refs.sort();
    refs.dedup();
    for rf in refs {
        let mut vals = Vec::new();
        collect_field_values(root, &rf, &mut vals);
        if vals.is_empty() {
            continue;
        }
        vals.sort();
        vals.dedup();
        let shown: Vec<String> = vals.iter().take(20).cloned().collect();
        schema.push_str(&format!(
            "\n\nReference/context field: \"{rf}\" — values: {} (context for multi-label hierarchy only; never propose these as labels unless they also occur in the label field)",
            shown.join(", ")
        ));
    }
    (schema, label_field, guessed)
}

/// Everything the suggest-labels call puts into the prompt — extracted so the
/// live preview (4.2) renders the exact same prompt without calling the model.
struct SuggestPrompt {
    system: String,
    user: String,
    /// User-prompt template with a `{rows}` placeholder where the rows
    /// section goes — rendered per chunk call in chunk mode and editable
    /// as the template in the 4.2 preview.
    user_template: String,
    /// Chars of everything except the rows section (system + prefix +
    /// suffix) — basis for the deterministic per-call token estimate.
    global_chars: usize,
    /// Chars of the system prompt alone — for the system/user token split.
    system_chars: usize,
    all_rows: Vec<Value>,
    include_budget: usize,
    sampled_rows: usize,
    total_rows: usize,
    label_field: Option<String>,
    label_guessed: bool,
}

fn build_suggest_prompt(
    state: &AppState,
    source_id: &str,
    body: &SuggestLabelsRequest,
    num_ctx: u32,
) -> Result<SuggestPrompt, ApiError> {
    let doc = state.storage.get_source_doc(source_id)?;
    // use_mapping=false (4.2 checkbox): ignore the stored field mapping — the
    // schema block falls back to the heuristic guess, no mapped fields render.
    let mapping = if body.use_mapping {
        load_mapping(state, source_id)
    } else {
        None
    };
    let cfg = crate::pipeline_config::PipelineConfig::load(&state.data_dir);
    let root: Value = serde_json::from_str(&doc.content).unwrap_or(Value::Null);
    let all_rows = collect_rows(&root);
    let total_items = all_rows.len();
    // Inclusion budget: sample budget, but at least half the context window —
    // the LLM should see as much of the file as the model can hold.
    let include_budget = body
        .sample_char_budget
        .unwrap_or_else(|| cfg.sample_char_budget())
        .max((num_ctx as f64 * crate::pipeline_config::CHARS_PER_TOKEN * cfg.preprocessing.context_safety_factor * 0.5) as usize);
    // Stratified sample across the whole file (so sorted files don't hide
    // whole label regions); ALL rows when they fit the budget.
    let (rows, included_items) = sample_rows_for_prompt(&all_rows, include_budget);

    let context_refs: Vec<String> = body
        .context
        .get("reference_fields")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let (schema, label_field, label_guessed) =
        build_schema_block(&root, &all_rows, mapping.as_ref(), &context_refs, num_ctx, &cfg);

    let source_path = state.data_dir.join("sources").join(&doc.name);
    let source_path_s = source_path.display().to_string();
    let target_mode = body
        .context
        .get("target_mode")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("single_label")
        .to_string();
    let ctx_block = label_context_block(&body.context, mapping.as_ref());
    let settings = settings_block(
        &body.context,
        mapping.as_ref(),
        &doc.name,
        &source_path_s,
        total_items,
        included_items,
    );
    let out_fmt = output_format_block(&target_mode);
    let raw_system = crate::routes::prompts::builtin_content(
        "builtin-suggest-labels",
        crate::routes::assistant::SUGGEST_LABELS_SYSTEM.to_string(),
    );
    let has_settings = raw_system.contains("{settings}");
    let has_output = raw_system.contains("{output_format}");
    let values: Vec<(&str, String)> = vec![
        ("run_id", body.context.get("run_id").and_then(|v| v.as_str()).unwrap_or("-").to_string()),
        ("rendered_at", coach_core::model::now().to_rfc3339()),
        ("source_file_name", doc.name.clone()),
        ("source_file_path", source_path_s.clone()),
        ("total_items", total_items.to_string()),
        ("included_items", included_items.to_string()),
        ("target_component", body.context.get("target_component").and_then(|v| v.as_str()).unwrap_or("").to_string()),
        ("target_mode", target_mode.clone()),
        ("example_types", body.context.get("example_types").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default()),
        ("label_field", mapping.as_ref().and_then(|m| m.label.clone()).unwrap_or_default()),
        ("text_field", mapping.as_ref().map(|m| m.text.clone()).unwrap_or_default()),
        ("spans_field", mapping.as_ref().and_then(|m| m.spans.clone()).unwrap_or_default()),
        ("reference_fields", context_refs.join(", ")),
        ("chunk_count", body.context.get("chunk_count").and_then(|v| v.as_u64()).map(|n| n.to_string()).unwrap_or_default()),
        ("chunks_dir", body.context.get("chunks_dir").and_then(|v| v.as_str()).unwrap_or("").to_string()),
        ("expertise", {
            let types: Vec<String> = body
                .context
                .get("example_types")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            expertise_block(
                body.context.get("target_component").and_then(|v| v.as_str()).unwrap_or(""),
                target_mode == "multi_label",
                &types,
            )
        }),
        ("context", ctx_block),
        ("settings", settings.clone()),
        ("output_format", out_fmt.clone()),
    ];
    let mut system = render_prompt(&raw_system, &values);
    if !has_settings {
        system.push_str("\n\n## Run settings\n");
        system.push_str(&settings);
    }
    if !has_output {
        system.push_str("\n\n## Output format\n");
        system.push_str(&out_fmt);
    }
    // Split into prefix / rows section / suffix so chunk mode can render
    // the same prompt per chunk call. The off-mode assembly
    // (prefix + rows_section + suffix) is byte-identical to the previous
    // single-prompt output.
    let (user_prefix, rows_section) = if rows.is_empty() {
        // Nested documents without flat rows: strategic excerpt spanning the
        // whole file up to the include budget (NOT a tiny fixed excerpt).
        (String::new(), format!(
            "Source file: {} ({})\nNot a flat table format. Content excerpt ({} of {} chars, spans head/middle/tail):\n{}",
            doc.name,
            source_path.display(),
            include_budget.min(doc.content.chars().count()),
            doc.content.chars().count(),
            excerpt_strategic(&doc.content, include_budget)
        ))
    } else {
        let lines: Vec<String> = rows
            .iter()
            .map(|r| {
                let raw = serde_json::to_string(r).unwrap_or_default();
                format!("- {raw}")
            })
            .collect();
        (
            format!("Source file: {} ({})\n", doc.name, source_path.display()),
            format!("{included_items} of {total_items} items included:\n{}", lines.join("\n")),
        )
    };
    let user_prompt = body.user_prompt.trim();
    let mut user_suffix = schema.clone();
    if !user_prompt.is_empty() {
        user_suffix.push_str(&format!("\n\nAdditional instruction from the user:\n{user_prompt}"));
    }
    if let Some(fa) = &body.file_analysis {
        user_suffix = append_file_analysis(user_suffix, fa);
    }
    let user = format!("{user_prefix}{rows_section}{user_suffix}");
    let user_template = format!("{user_prefix}{{rows}}{user_suffix}");
    let system_chars = system.chars().count();
    let global_chars = system_chars + user_prefix.chars().count() + user_suffix.chars().count();

    Ok(SuggestPrompt {
        system,
        user,
        user_template,
        global_chars,
        system_chars,
        all_rows,
        include_budget,
        sampled_rows: rows.len(),
        total_rows: total_items,
        label_field,
        label_guessed,
    })
}

/// One planned chunk call: which rows it carries and the deterministic
/// size estimate (chars + ≈tokens incl. the global context).
#[derive(Clone)]
struct SuggestChunk {
    row_indices: Vec<usize>,
    chars: usize,
    est_tokens: usize,
}

/// Deterministic chunk plan for the suggest-labels calls — computed WITHOUT
/// any LLM call, shared by the preview endpoint (live UI analysis) and the
/// real execution so plan and execution can never drift apart.
struct SuggestChunkPlan {
    applicable: bool,
    chunks: Vec<SuggestChunk>,
    chunks_total: usize,
    sampled: bool,
    calls: usize,
    est_tokens_per_call_max: usize,
    est_tokens_total: usize,
    /// System-prompt token split (constant per call).
    system_est_tokens: usize,
    system_est_tokens_total: usize,
    /// User-prompt token split (varies per chunk via the rows section).
    user_global_est_tokens: usize,
    user_est_tokens_per_call_max: usize,
    user_est_tokens_total: usize,
    warnings: Vec<String>,
}

impl SuggestChunkPlan {
    fn to_json(&self) -> Value {
        json!({
            "applicable": self.applicable,
            "calls": self.calls,
            "chunks": self.chunks.iter().enumerate().map(|(i, c)| json!({
                "i": i + 1,
                "rows": c.row_indices.len(),
                "chars": c.chars,
                "est_tokens": c.est_tokens,
            })).collect::<Vec<_>>(),
            "chunks_total": self.chunks_total,
            "sampled": self.sampled,
            "est_tokens_per_call_max": self.est_tokens_per_call_max,
            "est_tokens_total": self.est_tokens_total,
            "system": {
                "est_tokens": self.system_est_tokens,
                "est_tokens_total": self.system_est_tokens_total,
            },
            "user": {
                "global_est_tokens": self.user_global_est_tokens,
                "est_tokens_per_call_max": self.user_est_tokens_per_call_max,
                "est_tokens_total": self.user_est_tokens_total,
            },
            "warnings": self.warnings,
        })
    }
}

fn plan_suggest_chunks(
    all_rows: &[Value],
    global_chars: usize,
    system_chars: usize,
    chunk_tokens: usize,
    max_calls: usize,
    num_ctx: u32,
    self_consistency: bool,
) -> SuggestChunkPlan {
    let sc_mul = if self_consistency { 3 } else { 1 };
    let cpt = crate::pipeline_config::CHARS_PER_TOKEN as usize; // 4 chars/token
    if all_rows.is_empty() {
        return SuggestChunkPlan {
            applicable: false,
            chunks: Vec::new(),
            chunks_total: 0,
            sampled: false,
            calls: sc_mul,
            est_tokens_per_call_max: 0,
            est_tokens_total: 0,
            system_est_tokens: 0,
            system_est_tokens_total: 0,
            user_global_est_tokens: 0,
            user_est_tokens_per_call_max: 0,
            user_est_tokens_total: 0,
            warnings: vec![
                "No flat rows found — chunking is not applicable; a single call with a content excerpt is used.".into(),
            ],
        };
    }
    let mut warnings: Vec<String> = Vec::new();
    let system_est = system_chars / cpt + 1;
    let user_global_chars = global_chars.saturating_sub(system_chars);
    let chunk_chars = (chunk_tokens.max(1) * cpt).max(cpt);
    let rows_budget = chunk_chars.saturating_sub(global_chars).max(2000);
    if global_chars >= chunk_chars {
        warnings.push(format!(
            "Global context (≈{} tokens) exceeds the chunk budget (≈{} tokens) — rows budget clamped to a minimum.",
            global_chars / cpt + 1,
            chunk_tokens
        ));
    }
    // Build chunks sequentially over ALL rows — chunk mode covers the whole
    // file, unlike the off-mode sample.
    let mut raw: Vec<SuggestChunk> = Vec::new();
    let mut cur_indices: Vec<usize> = Vec::new();
    let mut cur_chars = 0usize;
    for (i, r) in all_rows.iter().enumerate() {
        let n = serde_json::to_string(r).map(|s| s.len()).unwrap_or(0) + 3; // "- " + "\n" + reserve
        if !cur_indices.is_empty() && cur_chars + n > rows_budget {
            raw.push(SuggestChunk {
                row_indices: std::mem::take(&mut cur_indices),
                chars: cur_chars,
                est_tokens: 0,
            });
            cur_chars = 0;
        }
        cur_chars += n;
        cur_indices.push(i);
    }
    if !cur_indices.is_empty() {
        raw.push(SuggestChunk {
            row_indices: cur_indices,
            chars: cur_chars,
            est_tokens: 0,
        });
    }
    let chunks_total = raw.len();
    let (kept, _, sampled) = spread_cap(&raw, max_calls.max(1));
    let mut chunks: Vec<SuggestChunk> = Vec::new();
    let mut est_max = 0usize;
    let mut est_total = 0usize;
    let mut user_est_max = 0usize;
    let mut user_est_total = 0usize;
    for c in &kept {
        let chars = c.chars + 64; // chunk header estimate
        let user_est = (user_global_chars + chars) / cpt + 1;
        let est_tokens = system_est + user_est;
        est_max = est_max.max(est_tokens);
        est_total += est_tokens * sc_mul;
        user_est_max = user_est_max.max(user_est);
        user_est_total += user_est * sc_mul;
        chunks.push(SuggestChunk {
            row_indices: c.row_indices.clone(),
            chars,
            est_tokens,
        });
    }
    if est_max > num_ctx as usize {
        warnings.push(format!(
            "Largest chunk call ≈{est_max} tokens exceeds the provider context window (num_ctx={num_ctx}) — reduce the chunk size."
        ));
    }
    let calls = chunks.len() * sc_mul;
    SuggestChunkPlan {
        applicable: true,
        calls,
        chunks,
        chunks_total,
        sampled,
        est_tokens_per_call_max: est_max,
        est_tokens_total: est_total,
        system_est_tokens: system_est,
        system_est_tokens_total: system_est * calls,
        user_global_est_tokens: user_global_chars / cpt + 1,
        user_est_tokens_per_call_max: user_est_max,
        user_est_tokens_total: user_est_total,
        warnings,
    }
}

/// Render the user prompt for one chunk call from the template: `{rows}` is
/// replaced with the chunk's rows section; without the placeholder the rows
/// section is appended (so rows are never lost).
fn render_chunk_user(template: &str, rows_section: &str) -> String {
    if template.contains("{rows}") {
        template.replace("{rows}", rows_section)
    } else {
        format!("{template}\n\n{rows_section}")
    }
}

/// Build the rows section for one chunk call. Single-chunk plans use the
/// standard header so they look like a normal call.
fn chunk_rows_section(all_rows: &[Value], chunk: &SuggestChunk, index: usize, total_chunks: usize) -> String {
    let lines: Vec<String> = chunk
        .row_indices
        .iter()
        .map(|&i| format!("- {}", serde_json::to_string(&all_rows[i]).unwrap_or_default()))
        .collect();
    let total = all_rows.len();
    let k = chunk.row_indices.len();
    if total_chunks <= 1 {
        format!("{k} of {total} items included:\n{}", lines.join("\n"))
    } else {
        format!(
            "Chunk {}/{} — {} rows (of {} in source, evenly spread):\n{}",
            index + 1,
            total_chunks,
            k,
            total,
            lines.join("\n")
        )
    }
}

/// Majority merge (>= half of the calls), keep first-seen description.
/// Used for the self-consistency calls of ONE prompt/chunk.
fn majority_merge(sets: &[Vec<Value>]) -> Vec<Value> {
    if sets.len() == 1 {
        return sets[0].clone();
    }
    let need = (sets.len() + 1) / 2;
    let mut counts: std::collections::HashMap<String, usize> = Default::default();
    let mut desc: std::collections::HashMap<String, String> = Default::default();
    for set in sets {
        for l in set {
            let name = l.get("label").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            *counts.entry(name.clone()).or_insert(0) += 1;
            desc.entry(name.clone()).or_insert_with(||
                l.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string());
        }
    }
    let mut out: Vec<Value> = counts
        .into_iter()
        .filter(|(_, c)| *c >= need)
        .map(|(name, _)| json!({ "label": name, "description": desc.get(&name).cloned().unwrap_or_default() }))
        .collect();
    out.sort_by(|a, b| a["label"].as_str().cmp(&b["label"].as_str()));
    out
}

/// Union merge: rare labels must survive even if a majority merge would drop
/// them. Used across chunk results and for discovery-batch labels.
fn union_merge(base: Vec<Value>, extra: Vec<Value>) -> Vec<Value> {
    let mut merged = base;
    let mut seen: std::collections::BTreeSet<String> = merged
        .iter()
        .filter_map(|l| l.get("label").and_then(|v| v.as_str()).map(String::from))
        .collect();
    for l in extra {
        let name = l.get("label").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if !name.is_empty() && seen.insert(name.clone()) {
            merged.push(l);
        }
    }
    merged.sort_by(|a, b| a["label"].as_str().cmp(&b["label"].as_str()));
    merged
}

/// `POST /api/imports/{source_id}/suggest-labels/preview` — render the exact
/// prompt the suggest-labels call would use, WITHOUT calling the model.
/// Powers the live, editable prompt preview in 4.2 Label Strategy.
pub async fn suggest_labels_preview(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<SuggestLabelsRequest>,
) -> Result<Json<Value>, ApiError> {
    let num_ctx = state
        .provider_store
        .get(&body.provider_id)
        .map(|p| p.effective_num_ctx())
        .unwrap_or(crate::providers::default_num_ctx_pub());
    let prompt = build_suggest_prompt(&state, &source_id, &body, num_ctx)?;
    let pcfg = crate::pipeline_config::PipelineConfig::load(&state.data_dir);
    let mode = body
        .chunk_mode
        .clone()
        .unwrap_or_else(|| pcfg.suggest.chunk_mode.clone());
    let chunk_tokens = body.chunk_tokens.unwrap_or(pcfg.suggest.chunk_tokens);
    let chunk_max_calls = body.chunk_max_calls.unwrap_or(pcfg.suggest.chunk_max_calls);
    let mut analysis = if mode == "off" {
        // Single-call analysis from the rendered prompt (legacy mode).
        let cpt = crate::pipeline_config::CHARS_PER_TOKEN as usize;
        let system_est = prompt.system.chars().count() / cpt + 1;
        let user_est = prompt.user.chars().count() / cpt + 1;
        let est = system_est + user_est;
        let calls = if body.self_consistency { 3 } else { 1 };
        let mut warnings = Vec::new();
        if est > num_ctx as usize {
            warnings.push(format!(
                "Prompt ≈{est} tokens exceeds the provider context window (num_ctx={num_ctx})."
            ));
        }
        json!({
            "applicable": true,
            "calls": calls,
            "chunks": [{"i": 1, "rows": prompt.sampled_rows, "chars": prompt.user.chars().count(), "est_tokens": est}],
            "chunks_total": 1,
            "sampled": prompt.sampled_rows < prompt.total_rows,
            "est_tokens_per_call_max": est,
            "est_tokens_total": est * calls,
            "system": {
                "chars": prompt.system.chars().count(),
                "est_tokens": system_est,
                "est_tokens_total": system_est * calls,
            },
            "user": {
                "chars": prompt.user.chars().count(),
                "est_tokens_per_call_max": user_est,
                "est_tokens_total": user_est * calls,
            },
            "warnings": warnings,
        })
    } else {
        plan_suggest_chunks(
            &prompt.all_rows,
            prompt.global_chars,
            prompt.system_chars,
            chunk_tokens,
            chunk_max_calls,
            num_ctx,
            body.self_consistency,
        )
        .to_json()
    };
    analysis["mode"] = json!(mode);
    analysis["num_ctx"] = json!(num_ctx);
    Ok(Json(json!({
        "system": prompt.system,
        "user": prompt.user,
        "user_template": prompt.user_template,
        "analysis": analysis,
    })))
}

/// `POST /api/imports/{source_id}/suggest-labels` — LLM proposals for the
/// label vocabulary, aware of the pipeline context (target schema, example
/// types, mapping) and an optional free user prompt.
///
/// The LLM sees the whole file when it fits the budget; otherwise the rows
/// are split into batches (chunking) and label sets are merged (map-reduce),
/// plus a complete deterministic value histogram of the label field.
pub async fn suggest_labels(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<SuggestLabelsRequest>,
) -> Result<Json<Value>, ApiError> {
    use crate::routes::api::{extract_json, truncate_text};

    fn add_usage(
        total: &mut crate::routes::assistant::ModelUsage,
        calls: &mut usize,
        u: Option<crate::routes::assistant::ModelUsage>,
    ) {
        if let Some(u) = u {
            total.prompt_tokens += u.prompt_tokens;
            total.completion_tokens += u.completion_tokens;
            total.total_tokens += u.total_tokens;
            *calls += 1;
        }
    }

    let provider = state
        .provider_store
        .get(&body.provider_id)
        .ok_or_else(|| {
            coach_core::CoreError::InvalidQuery(format!("unknown provider {}", body.provider_id))
        })?;
    let prompt = build_suggest_prompt(&state, &source_id, &body, provider.effective_num_ctx())?;
    // Edited prompts from the live preview (4.2) win over the generated ones.
    let system = body
        .system_override
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&prompt.system)
        .to_string();
    let user = body
        .user_override
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&prompt.user)
        .to_string();
    let all_rows = prompt.all_rows;
    let include_budget = prompt.include_budget;
    let sampled_rows = prompt.sampled_rows;
    let total_rows = prompt.total_rows;
    let label_field = prompt.label_field;
    let label_guessed = prompt.label_guessed;

    // Chunk settings: request wins over the pipeline config defaults.
    let pcfg = crate::pipeline_config::PipelineConfig::load(&state.data_dir);
    let mode = body
        .chunk_mode
        .clone()
        .unwrap_or_else(|| pcfg.suggest.chunk_mode.clone());
    let chunk_tokens = body.chunk_tokens.unwrap_or(pcfg.suggest.chunk_tokens);
    let chunk_max_calls = body.chunk_max_calls.unwrap_or(pcfg.suggest.chunk_max_calls);
    let chunked = mode != "off";
    // Chunk mode covers ALL rows; the legacy sample count only applies off.
    let sampled_rows = if chunked { total_rows } else { sampled_rows };

    let calls = if body.self_consistency { 3 } else { 1 };
    let mut all_labels: Vec<Vec<Value>> = Vec::new();
    let mut content = String::new();
    let mut calls_made = 0usize;
    let mut chunks_total = 0usize;
    let mut chunks_sampled = false;
    let mut chunks_failed = 0usize;
    let mut usage = crate::routes::assistant::ModelUsage::default();
    let mut usage_calls = 0usize;

    if !chunked {
        // ---- Legacy path (mode "off"): behavior identical to before
        // prompt-chunking existed — main call(s) + discovery batches. ----
        let messages = vec![
            json!({ "role": "system", "content": system }),
            json!({ "role": "user", "content": user }),
        ];
        for _ in 0..calls {
            calls_made += 1;
            let reply = crate::routes::assistant::call_model_once_full(&state, &provider, &messages).await?;
            add_usage(&mut usage, &mut usage_calls, reply.usage);
            content = reply.content;
            if let Some(parsed) = extract_json(&content) {
                all_labels.push(normalize_label_proposals(&parsed));
            }
        }
    } else {
        // ---- Chunk path (mode "auto"/"on") ----
        let plan = plan_suggest_chunks(
            &all_rows,
            prompt.global_chars,
            prompt.system_chars,
            chunk_tokens,
            chunk_max_calls,
            provider.effective_num_ctx(),
            body.self_consistency,
        );
        chunks_total = plan.chunks_total;
        chunks_sampled = plan.sampled;
        if !plan.applicable {
            // No flat rows: single call with the rendered prompt (excerpt).
            let messages = vec![
                json!({ "role": "system", "content": system }),
                json!({ "role": "user", "content": user }),
            ];
            for _ in 0..calls {
                calls_made += 1;
                let reply = crate::routes::assistant::call_model_once_full(&state, &provider, &messages).await?;
                add_usage(&mut usage, &mut usage_calls, reply.usage);
                content = reply.content;
                if let Some(parsed) = extract_json(&content) {
                    all_labels.push(normalize_label_proposals(&parsed));
                }
            }
            chunks_total = 1;
        } else {
            // Template: edited override wins; without a {rows} placeholder the
            // rows section is appended (render_chunk_user).
            let template = body
                .user_override
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&prompt.user_template);
            let n_chunks = plan.chunks.len();
            for (ci, chunk) in plan.chunks.iter().enumerate() {
                let rows_section = chunk_rows_section(&all_rows, chunk, ci, n_chunks);
                let user_text = render_chunk_user(template, &rows_section);
                let messages = vec![
                    json!({ "role": "system", "content": system }),
                    json!({ "role": "user", "content": user_text }),
                ];
                // Self-consistency applies WITHIN one chunk (majority there);
                // the union happens ACROSS chunks below.
                let mut chunk_sets: Vec<Vec<Value>> = Vec::new();
                for _ in 0..calls {
                    calls_made += 1;
                    match crate::routes::assistant::call_model_once_full(&state, &provider, &messages).await {
                        Ok(reply) => {
                            add_usage(&mut usage, &mut usage_calls, reply.usage);
                            content = reply.content;
                            match extract_json(&content) {
                                Some(parsed) => chunk_sets.push(normalize_label_proposals(&parsed)),
                                None => chunks_failed += 1,
                            }
                        }
                        Err(_) => chunks_failed += 1, // best-effort, reported below
                    }
                }
                if !chunk_sets.is_empty() {
                    all_labels.push(majority_merge(&chunk_sets));
                }
            }
            if all_labels.is_empty() && !plan.chunks.is_empty() {
                return Err(ApiError(coach_core::CoreError::InvalidQuery(
                    "all chunk calls failed — no label proposals produced".into(),
                )));
            }
        }
    }

    // Map-reduce over the rows that did NOT fit into the main prompt
    // (chunking): one call per batch, union-merged into the proposals.
    let mut batch_labels: Vec<Value> = Vec::new();
    let mut batches_called = 0usize;
    let mut batches_total = 0usize;
    let mut batches_sampled = false;
    let mut batches_failed = 0usize;
    if !chunked && !all_rows.is_empty() {
        let total_chars: usize = all_rows.iter().map(|r| serde_json::to_string(r).map(|s| s.len()).unwrap_or(0)).sum();
        if total_chars > include_budget {
            let batch_size = (include_budget / 2).max(2000);
            let mut batches: Vec<Vec<Value>> = Vec::new();
            let mut cur: Vec<Value> = Vec::new();
            let mut cur_chars = 0usize;
            for r in &all_rows {
                let n = serde_json::to_string(r).map(|s| s.len()).unwrap_or(0);
                if !cur.is_empty() && cur_chars + n > batch_size {
                    batches.push(std::mem::take(&mut cur));
                    cur_chars = 0;
                }
                cur_chars += n;
                cur.push(r.clone());
            }
            if !cur.is_empty() {
                batches.push(cur);
            }
            let batch_sys = crate::routes::prompts::builtin_content(
                "builtin-discover-labels",
                crate::routes::assistant::DISCOVER_LABELS_SYSTEM.to_string(),
            );
            // Spread the batch calls across the whole file instead of taking
            // a prefix — labels that only occur in late rows must be found.
            let (kept_batches, total, sampled) = spread_cap(&batches, 6);
            batches_total = total;
            batches_sampled = sampled;
            for batch in &kept_batches {
                batches_called += 1;
                let lines = batch.iter().map(|r| format!("- {}", serde_json::to_string(r).unwrap_or_default())).collect::<Vec<_>>().join("\n");
                let bmessages = vec![
                    json!({ "role": "system", "content": batch_sys }),
                    json!({ "role": "user", "content": format!("Rows:\n{lines}") }),
                ];
                // Best-effort: failed batches are counted and reported in the
                // response instead of being swallowed silently.
                match crate::routes::assistant::call_model_once_full(&state, &provider, &bmessages).await {
                    Ok(reply) => {
                        add_usage(&mut usage, &mut usage_calls, reply.usage);
                        match extract_json(&reply.content) {
                            Some(parsed) => batch_labels.extend(normalize_label_proposals(&parsed)),
                            None => batches_failed += 1,
                        }
                    }
                    Err(_) => batches_failed += 1,
                }
            }
        }
    }
    if all_labels.is_empty() {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(format!(
            "no JSON in model output: {}",
            truncate_text(&content, 120)
        ))));
    }
    // Merge: off mode majorities the self-consistency calls of the single
    // prompt; chunk mode unions the per-chunk results (the majority already
    // happened within each chunk). Discovery batches union in for off mode.
    let labels = if chunked {
        union_merge(Vec::new(), all_labels.concat())
    } else {
        majority_merge(&all_labels)
    };
    let batch_calls = batches_called;
    let merged = union_merge(labels, batch_labels);
    Ok(Json(json!({
        "labels": merged,
        "calls": calls,
        "calls_made": calls_made,
        "chunk_mode": mode,
        "chunks_total": chunks_total,
        "chunks_sampled": chunks_sampled,
        "chunks_failed": chunks_failed,
        "batch_calls": batch_calls,
        "batches_total": batches_total,
        "batches_sampled": batches_sampled,
        "batches_failed": batches_failed,
        "sampled_rows": sampled_rows,
        "total_rows": total_rows,
        "provider": provider.name,
        "usage": if usage_calls > 0 {
            json!({
                "calls": usage_calls,
                "prompt_tokens": usage.prompt_tokens,
                "completion_tokens": usage.completion_tokens,
                "total_tokens": usage.total_tokens,
            })
        } else {
            Value::Null
        },
        "raw": content,
        "system": system,
        "label_field": label_field,
        "label_field_guessed": label_guessed,
    })))
}

#[derive(Debug, Deserialize)]
pub struct FileStatsQuery {
    #[serde(default)]
    pub num_ctx: Option<u32>,
}

/// `GET /api/imports/{source_id}/file-stats?num_ctx=8192` — deterministic
/// file length/structure analysis for the Pre-Processing card (card 2):
/// chars/rows/label vocabulary + context-fit against the provider window.
pub async fn file_stats(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    axum::extract::Query(q): axum::extract::Query<FileStatsQuery>,
) -> Result<Json<Value>, ApiError> {
    let doc = state.storage.get_source_doc(&source_id)?;
    let root: Value = serde_json::from_str(&doc.content).unwrap_or(Value::Null);
    let rows = collect_rows(&root);
    let mapping = load_mapping(&state, &source_id);
    let mapped_label = mapping
        .as_ref()
        .and_then(|m| m.label.clone())
        .filter(|s| !s.is_empty());
    let guessed = mapped_label.is_none();
    let label_field = mapped_label.or_else(|| guess_label_field(&root));
    let mut label_stats = Value::Null;
    if let Some(lf) = &label_field {
        let mut vals = Vec::new();
        collect_field_values(&root, lf, &mut vals);
        let mut counts: std::collections::HashMap<String, usize> = Default::default();
        for v in &vals {
            *counts.entry(v.trim().to_string()).or_insert(0) += 1;
        }
        let distinct = counts.len();
        let mut top: Vec<(String, usize)> = counts.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1));
        top.truncate(10);
        label_stats = json!({
            "field": lf,
            "distinct": distinct,
            "top": top.into_iter().map(|(v, c)| json!({ "value": v, "count": c })).collect::<Vec<_>>(),
        });
    }
    let pcfg = crate::pipeline_config::PipelineConfig::load(&state.data_dir);
    let num_ctx = q.num_ctx.unwrap_or(crate::providers::default_num_ctx_pub());
    let cf = crate::pipeline_config::context_fit(&doc.content, num_ctx, &pcfg);
    Ok(Json(json!({
        "file": doc.name,
        "bytes": doc.size,
        "chars": doc.content.chars().count(),
        "rows": rows.len(),
        "label_field": label_field,
        "label_field_guessed": guessed,
        "label_stats": label_stats,
        "context_fit": cf,
        "sample_char_budget": pcfg.sample_char_budget(),
    })))
}


/// Builds the M1 mapping-suggestion prompts (system + user) from the source
/// document. Single source of truth for the real call and the preview
/// endpoint — they can never drift apart. Returns (system, user, evidence,
/// row_count).
fn build_mapping_llm_prompts(
    doc_name: &str,
    doc_content: &str,
    instruction: &str,
    data_dir: &std::path::Path,
) -> (String, String, Value, usize) {
    let root: Value = serde_json::from_str(doc_content).unwrap_or(Value::Null);
    let pcfg = crate::pipeline_config::PipelineConfig::load(data_dir);
    let rows = collect_rows(&root);
    let evidence = schema_evidence(&rows, pcfg.schema_sample_cap());
    let budget = pcfg.mapping.excerpt_budget;
    let excerpt = excerpt_strategic(doc_content, budget);
    let system = crate::routes::prompts::builtin_content("builtin-suggest-mapping", crate::routes::assistant::SUGGEST_MAPPING_SYSTEM.to_string());
    let user = format!(
        "File: {} ({} chars, {} row objects).\n\nSchema evidence (object keys with distinct counts and sample values):\n{}\n\nContent excerpt ({} of {} chars):\n{}\n\nAdditional instruction:\n{}",
        doc_name,
        doc_content.chars().count(),
        rows.len(),
        serde_json::to_string_pretty(&evidence).unwrap_or_default(),
        excerpt.chars().count(),
        doc_content.chars().count(),
        excerpt,
        instruction
    );
    (system, user, evidence, rows.len())
}

/// `POST /api/imports/{source_id}/suggest-mapping-llm` — M1: the LLM analyzes
/// the source file (full content when it fits, strategic head/middle/tail
/// excerpt plus deterministic schema evidence otherwise) and proposes a field
/// mapping with per-field evidence. The user edits and saves it via PUT mapping.
#[derive(Debug, Deserialize)]
pub struct SuggestMappingLlmRequest {
    pub provider_id: String,
    #[serde(default)]
    pub instruction: String,
    /// Optional overrides from the 4.1 prompt preview — when present they
    /// replace the rendered prompts (the user edited them before the call).
    #[serde(default)]
    pub system: Option<String>,
    #[serde(default)]
    pub user: Option<String>,
}

pub async fn suggest_mapping_llm(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<SuggestMappingLlmRequest>,
) -> Result<Json<Value>, ApiError> {
    use crate::routes::api::extract_json;
    let doc = state.storage.get_source_doc(&source_id)?;
    let provider = state
        .provider_store
        .get(&body.provider_id)
        .ok_or_else(|| {
            coach_core::CoreError::InvalidQuery(format!("unknown provider {}", body.provider_id))
        })?;
    let (built_system, built_user, evidence, row_count) =
        build_mapping_llm_prompts(&doc.name, &doc.content, &body.instruction, &state.data_dir);
    // User edits from the 4.1 prompt preview win over the rendered prompts.
    let system = body.system.clone().unwrap_or(built_system);
    let user = body.user.clone().unwrap_or(built_user);
    let messages = vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": user }),
    ];
    let content = crate::routes::assistant::call_model_once(&state, &provider, &messages).await?;
    let parsed = extract_json(&content);
    let parse_ok = parsed.is_some();
    Ok(Json(json!({
        "raw": content,
        "system": system,
        "parse_ok": parse_ok,
        "warning": if parse_ok {
            Value::Null
        } else {
            json!("LLM output was not valid JSON — no mapping was applied.")
        },
        "mapping": parsed.as_ref().and_then(|p| p.get("mapping").cloned()).unwrap_or(Value::Null),
        "notes": parsed.as_ref().and_then(|p| p.get("notes").cloned()).unwrap_or(Value::Null),
        "evidence": evidence,
        "rows": row_count,
    })))
}

/// `POST /api/imports/{source_id}/suggest-mapping-llm/preview` — renders the
/// M1 mapping-suggestion prompts WITHOUT calling the model, so 4.1 can show
/// a live, editable preview before "Suggest mapping (LLM)".
#[derive(Debug, Deserialize)]
pub struct SuggestMappingLlmPreviewRequest {
    #[serde(default)]
    pub instruction: String,
    /// Optional provider — when given, the preview warns when the rendered
    /// prompt exceeds that provider's context window (same check as 4.2).
    #[serde(default)]
    pub provider_id: Option<String>,
}

pub async fn suggest_mapping_llm_preview(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<SuggestMappingLlmPreviewRequest>,
) -> Result<Json<Value>, ApiError> {
    let doc = state.storage.get_source_doc(&source_id)?;
    let (system, user, _evidence, rows) =
        build_mapping_llm_prompts(&doc.name, &doc.content, &body.instruction, &state.data_dir);
    let num_ctx = body
        .provider_id
        .as_ref()
        .and_then(|id| state.provider_store.get(id))
        .map(|p| p.effective_num_ctx())
        .unwrap_or(crate::providers::default_num_ctx_pub());
    let cpt = crate::pipeline_config::CHARS_PER_TOKEN as usize;
    let system_est = system.chars().count() / cpt + 1;
    let user_est = user.chars().count() / cpt + 1;
    let est = system_est + user_est;
    let mut warnings = Vec::new();
    if est > num_ctx as usize {
        warnings.push(format!(
            "Prompt ≈{est} tokens exceeds the provider context window (num_ctx={num_ctx})."
        ));
    }
    Ok(Json(json!({
        "system": system,
        "user": user,
        "analysis": {
            "mode": "off",
            "applicable": true,
            "calls": 1,
            "chunks": [{"i": 1, "rows": rows, "chars": user.chars().count(), "est_tokens": system_est + user_est}],
            "chunks_total": 1,
            "sampled": false,
            "est_tokens_per_call_max": system_est + user_est,
            "est_tokens_total": system_est + user_est,
            "system": { "chars": system.chars().count(), "est_tokens": system_est, "est_tokens_total": system_est },
            "user": { "chars": user.chars().count(), "est_tokens_per_call_max": user_est, "est_tokens_total": user_est },
            "warnings": warnings,
            "num_ctx": num_ctx,
        },
    })))
}

/// `POST /api/imports/{source_id}/analyze-file` — M6: optional LLM analysis of
/// the whole file in Pre-Processing. The file is chunked (chunk size from
/// pipeline config); when more than 8 chunks result, 8 evenly spread chunks
/// (first/last included) are summarized and the response flags `sampled`.
/// Each chunk is summarized, then a reduce call produces the overall
/// analysis. Map-reduce so the LLM sees the whole file even when it exceeds
/// the context window.
#[derive(Debug, Deserialize)]
pub struct AnalyzeFileRequest {
    pub provider_id: String,
}

pub async fn analyze_file(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<AnalyzeFileRequest>,
) -> Result<Json<Value>, ApiError> {
    let doc = state.storage.get_source_doc(&source_id)?;
    let provider = state
        .provider_store
        .get(&body.provider_id)
        .ok_or_else(|| {
            coach_core::CoreError::InvalidQuery(format!("unknown provider {}", body.provider_id))
        })?;
    let pcfg = crate::pipeline_config::PipelineConfig::load(&state.data_dir);
    let rows = {
        let root: Value = serde_json::from_str(&doc.content).unwrap_or(Value::Null);
        collect_rows(&root)
    };
    // Chunk: rows when present (chunk_rows spreads evenly when capped),
    // else plain char chunks capped with the same spread utility. A prefix
    // cap would never show the tail of large files to the model.
    let max_analysis_chunks = pcfg.analysis_max_chunks();
    let (chunks, total_chunks, sampled): (Vec<String>, usize, bool) = if !rows.is_empty() {
        let (kept, total, sampled) =
            chunk_rows(&rows, pcfg.mapping.analysis_chunk_chars, max_analysis_chunks);
        (kept.into_iter().map(|(text, _)| text).collect(), total, sampled)
    } else {
        let text = &doc.content;
        let mut all: Vec<String> = Vec::new();
        let mut start = 0usize;
        while start < text.len() {
            let end = (start + pcfg.mapping.analysis_chunk_chars).min(text.len());
            all.push(text[start..end].to_string());
            start = end;
        }
        spread_cap(&all, max_analysis_chunks)
    };
    let chunk_sys = crate::routes::prompts::builtin_content("builtin-analyze-chunk", crate::routes::assistant::ANALYZE_CHUNK_SYSTEM.to_string());
    let mut summaries: Vec<String> = Vec::new();
    let mut failed_chunks = 0usize;
    for chunk in &chunks {
        let messages = vec![
            json!({ "role": "system", "content": chunk_sys }),
            json!({ "role": "user", "content": chunk.clone() }),
        ];
        // Best-effort map step: failed chunks are counted and reported in
        // the response instead of being swallowed silently.
        match crate::routes::assistant::call_model_once(&state, &provider, &messages).await {
            Ok(text) => summaries.push(text),
            Err(_) => failed_chunks += 1,
        }
    }
    if summaries.is_empty() && !chunks.is_empty() {
        return Err(ApiError(coach_core::CoreError::InvalidQuery(
            "all analysis chunks failed — no file analysis produced".into(),
        )));
    }
    let reduce_sys = crate::routes::prompts::builtin_content("builtin-analyze-reduce", crate::routes::assistant::ANALYZE_REDUCE_SYSTEM.to_string());
    let reduce_user = summaries
        .iter()
        .enumerate()
        .map(|(i, s)| format!("--- chunk {i} ---\n{s}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let messages = vec![
        json!({ "role": "system", "content": reduce_sys }),
        json!({ "role": "user", "content": reduce_user }),
    ];
    let summary = crate::routes::assistant::call_model_once(&state, &provider, &messages).await?;
    Ok(Json(json!({
        "summary": summary,
        "chunks": chunks.len(),
        "total_chunks": total_chunks,
        "sampled": sampled,
        "failed_chunks": failed_chunks,
        "chunk_summaries": summaries,
        "system": reduce_sys,
    })))
}

// --- Deterministic vocabulary checker ----------------------------------------

#[derive(Debug, Deserialize)]
pub struct CheckVocabularyRequest {
    /// Proposed labels (snake_case from the suggestions panel).
    #[serde(default)]
    pub labels: Vec<String>,
}

/// Collect the string values of `field` from EVERY object in the document
/// tree — flat rows, nested entities (BFO-style keyed maps), arrays.
fn collect_field_values(root: &Value, field: &str, out: &mut Vec<String>) {
    match root {
        Value::Object(map) => {
            for (k, v) in map {
                if k == field {
                    if let Some(s) = v.as_str() {
                        let s = s.trim();
                        if !s.is_empty() {
                            out.push(s.to_string());
                        }
                    }
                }
                collect_field_values(v, field, out);
            }
        }
        Value::Array(items) => {
            for v in items {
                collect_field_values(v, field, out);
            }
        }
        _ => {}
    }
}

/// All object keys in the document tree (schema hint for the LLM prompt).
fn collect_object_keys(root: &Value, out: &mut std::collections::BTreeSet<String>) {
    match root {
        Value::Object(map) => {
            for (k, v) in map {
                out.insert(k.clone());
                collect_object_keys(v, out);
            }
        }
        Value::Array(items) => {
            for v in items {
                collect_object_keys(v, out);
            }
        }
        _ => {}
    }
}

/// Vocabulary guess for sources without a saved mapping: the string field
/// with the most distinct short values across ALL objects in the document
/// tree (nested BFO-style maps and JSONL both work; id-links excluded).
/// Heuristic — the mapping stays authoritative when present.
fn guess_label_field(root: &Value) -> Option<String> {
    let mut counts: std::collections::HashMap<String, std::collections::BTreeSet<String>> =
        std::collections::HashMap::new();
    collect_label_candidates(root, &mut counts);
    counts
        .into_iter()
        .filter(|(k, vals)| vals.len() >= 3 && !k.to_lowercase().contains("id") && k != "examples" && k != "negative_examples" && !k.contains("description"))
        .max_by_key(|(_, vals)| vals.len())
        .map(|(k, _)| k)
}

/// Walk every object in the tree; per key, collect distinct short string values.
fn collect_label_candidates(root: &Value, counts: &mut std::collections::HashMap<String, std::collections::BTreeSet<String>>) {
    match root {
        Value::Object(map) => {
            for (k, v) in map {
                if let Some(s) = v.as_str() {
                    let s = s.trim();
                    // URIs (ontological IRIs, links) are never label values —
                    // they would outcompete every real label field as a candidate.
                    if !s.is_empty() && s.len() <= 48 && !s.starts_with("http://") && !s.starts_with("https://") {
                        counts.entry(k.clone()).or_default().insert(s.to_string());
                    }
                }
                collect_label_candidates(v, counts);
            }
        }
        Value::Array(items) => {
            for v in items {
                collect_label_candidates(v, counts);
            }
        }
        _ => {}
    }
}

/// `POST /api/sources/{source_id}/check-vocabulary` — deterministic diff
/// between the LLM suggestions and the vocabulary the source actually
/// carries (mapped label field, heuristic fallback). Pure Rust, no LLM.
pub async fn check_vocabulary(
    AxumState(state): AxumState<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<CheckVocabularyRequest>,
) -> Result<Json<Value>, ApiError> {
    let doc = state.storage.get_source_doc(&source_id)?;
    let mapping = load_mapping(&state, &source_id);
    let content = &doc.content;
    let root: Value = serde_json::from_str(content).map_err(|e| {
        ApiError(coach_core::CoreError::InvalidQuery(format!(
            "source is not JSON: {e}"
        )))
    })?;

    let field = mapping
        .as_ref()
        .and_then(|m| m.label.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| guess_label_field(&root))
        .ok_or_else(|| {
            ApiError(coach_core::CoreError::InvalidQuery(
                "no label field found (no mapping, no heuristic match)".into(),
            ))
        })?;

    let mut found = Vec::new();
    collect_field_values(&root, &field, &mut found);
    // M8: verbatim, case-sensitive comparison — case carries semantics in
    // most languages, so NO lowercasing/underscore normalization here.
    let mut seen = std::collections::BTreeSet::new();
    let mut vocabulary: Vec<String> = Vec::new();
    for v in found {
        let verbatim = v.trim().to_string();
        if verbatim.is_empty() || !seen.insert(verbatim.clone()) {
            continue;
        }
        vocabulary.push(verbatim);
    }
    vocabulary.sort();

    let model_labels: Vec<String> = body
        .labels
        .iter()
        .map(|l| l.trim().to_string())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    let matched: Vec<String> = model_labels
        .iter()
        .filter(|l| vocabulary.contains(l))
        .cloned()
        .collect();
    let missing: Vec<String> = vocabulary
        .iter()
        .filter(|l| !model_labels.contains(l))
        .cloned()
        .collect();
    let unknown: Vec<String> = model_labels
        .iter()
        .filter(|l| !vocabulary.contains(l))
        .cloned()
        .collect();

    Ok(Json(json!({
        "field": field,
        "vocabulary": vocabulary,
        "matched": matched,
        "missing_from_suggestions": missing,
        "unknown_in_suggestions": unknown,
        "sampled_rows": collect_rows(&root).len(),
    })))
}

// --- Source-format conversion: xlsx/xls/csv/tsv → JSON ----------------------

#[derive(Debug, Deserialize)]
pub struct ConvertSourceRequest {
    pub name: String,
    pub content_base64: String,
}

/// Convert one uploaded spreadsheet (xlsx/xls/csv/tsv) into a canonical JSON
/// source: first worksheet becomes rows of flat objects, header row = keys,
/// and the result is stored as a new source doc named `<input>.json`.
pub async fn convert_source_file(
    State(state): State<AppState>,
    body: axum::Json<ConvertSourceRequest>,
) -> Result<axum::Json<coach_core::model::SourceDoc>, ApiError> {
    use std::io::Cursor;

    let raw = base64::engine::general_purpose::STANDARD
        .decode(body.content_base64.trim())
        .map_err(|e| coach_core::CoreError::InvalidQuery(format!("bad base64: {e}")))?;
    let name = body.name.trim().trim_end_matches(".xlsx").to_string();
    let name = if name.is_empty() { "converted".into() } else { format!("{name}.json") };

    // Binary containers (PK zip magic) go through calamine; anything else
    // is treated as delimited text.
    let rows: Vec<Value> = if raw.starts_with(b"PK") {
        let cursor = Cursor::new(raw.to_vec());
        let mut wb = calamine::open_workbook_auto_from_rs(cursor)
            .map_err(|e| coach_core::CoreError::InvalidQuery(format!("open file: {e}")))?;
        let range = wb
            .worksheet_range_at(0)
            .ok_or_else(|| coach_core::CoreError::InvalidQuery("no worksheet in file".into()))?
            .map_err(|e| coach_core::CoreError::InvalidQuery(format!("read worksheet: {e}")))?;
        let mut header: Vec<String> = Vec::new();
        let mut out: Vec<Value> = Vec::new();
        for (idx, row) in range.rows().enumerate() {
            if idx == 0 {
                header = row
                    .iter()
                    .enumerate()
                    .map(|(_j, c)| match c {
                        calamine::Data::String(s) => s.trim().to_string(),
                        other => other.to_string(),
                    })
                    .collect();
                continue;
            }
            let mut obj = serde_json::Map::new();
            for (j, cell) in row.iter().enumerate() {
                let key = header
                    .get(j)
                    .cloned()
                    .filter(|h| !h.is_empty())
                    .unwrap_or_else(|| format!("col_{j}"));
                let value = match cell {
                    calamine::Data::Empty => Value::Null,
                    calamine::Data::Int(i) => json!(i),
                    calamine::Data::Float(f) => json!(f),
                    calamine::Data::Bool(b) => json!(b),
                    other => json!(other.to_string()),
                };
                obj.insert(key, value);
            }
            out.push(Value::Object(obj));
        }
        out
    } else {
        // Delimited text: sniff the delimiter, first line = header.
        let mut csv_out: Vec<Value> = Vec::new();
        let text = String::from_utf8_lossy(&raw);
        let delim = if text.lines()
            .next()
            .map(|l| l.contains('\t'))
            .unwrap_or(false) { '\t' } else { ',' };
        let mut lines = text.lines();
        let headers: Vec<String> = lines
            .next()
            .map(|l| l.split(delim).map(|h| h.trim().to_string()).collect())
            .unwrap_or_default();
        for line in lines {
            let fields: Vec<&str> = line.split(delim).collect();
            if fields.iter().all(|f| f.trim().is_empty()) {
                continue;
            }
            let mut obj = serde_json::Map::new();
            for (j, f) in fields.iter().enumerate() {
                let key = headers
                    .get(j)
                    .cloned()
                    .filter(|h| !h.is_empty())
                    .unwrap_or_else(|| format!("col_{j}"));
                obj.insert(key, json!(f.trim()));
            }
            csv_out.push(Value::Object(obj));
        }
        csv_out
    };

    // Store as the canonical JSON source for the pipeline.
    let content = serde_json::to_string(&rows).map_err(coach_core::CoreError::Serialization)?;
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let doc = coach_core::model::SourceDoc {
        id: coach_core::model::new_id(),
        name,
        kind: "text".into(),
        size: content.len() as i64,
        sha256: hex::encode(hasher.finalize()),
        content,
        created_at: chrono::Utc::now(),
    };
    let stored = state.storage.put_source_doc(doc)?;
    Ok(axum::Json(stored))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_prompt_removes_all_placeholders() {
        let tpl = "a {x} b {y} c {\"json\": true}";
        let out = render_prompt(tpl, &[("x", "1".into()), ("y", "2".into())]);
        assert_eq!(out, "a 1 b 2 c {\"json\": true}");
        for k in ["x", "y"] {
            assert!(!out.contains(&format!("{{{k}}}")));
        }
    }

    #[test]
    fn gen_ex_system_renders_all_placeholders_for_initial_and_retry() {
        let sys = gen_ex_system("example", "extract", "data labeling", "A, B", "", 5, false);
        let retry = gen_ex_system("negative", "generate", "data labeling", "A", "", 8, true);
        for s in [&sys, &retry] {
            for ph in ["{mode}", "{type}", "{target_count}", "{expertise}", "{mode_rule}", "{labels}", "{rule}", "{retry_note}", "{output_format}", "{rendered_at}"] {
                assert!(!s.contains(ph), "leftover placeholder {ph} in {s}");
            }
            assert!(s.contains("Respond ONLY with a JSON object"));
        }
        assert!(sys.contains("verbatim"), "extract mode rule missing");
        assert!(retry.contains("previous attempt failed"), "retry note missing");
    }

    #[test]
    fn schema_evidence_respects_sample_cap_and_adds_types() {
        let rows: Vec<Value> = (0..30)
            .map(|i| json!({ "label": format!("value-{i}"), "count": i }))
            .collect();
        let root = json!({ "rows": rows });
        let row_values = collect_rows(&root);
        let ev = schema_evidence(&row_values, 20);
        let keys = ev["keys"].as_array().unwrap();
        // "label" + "count" — container keys ("rows") no longer appear.
        assert_eq!(keys.len(), 2);
        assert!(keys.iter().all(|k| k["key"] != "rows"));
        let label = keys.iter().find(|k| k["key"] == "label").unwrap();
        assert_eq!(label["type"], "string");
        assert_eq!(label["distinct"], 30);
        assert_eq!(label["samples"].as_array().unwrap().len(), 20);
        assert!(label.get("avg_len").is_some());
        let num = keys.iter().find(|k| k["key"] == "count").unwrap();
        assert_eq!(num["type"], "number");
        assert_eq!(num["distinct"], 0);
    }

    #[test]
    fn schema_evidence_ignores_container_keys_of_dict_of_entities() {
        let root = json!({ "entities": {
            "E00": { "bfo_class": "Entity", "definition": "x" },
            "E01": { "bfo_class": "Process", "definition": "y" }
        }});
        let rows = collect_rows(&root);
        let ev = schema_evidence(&rows, 20);
        let keys = ev["keys"].as_array().unwrap();
        assert!(keys.iter().all(|k| k["key"] != "E00" && k["key"] != "E01"));
        assert!(keys.iter().any(|k| k["key"] == "bfo_class"));
    }

    #[test]
    fn chunk_plan_spreads_and_estimates_deterministically() {
        let rows: Vec<Value> = (0..36)
            .map(|i| json!({"i": i, "text": "x".repeat(2000)}))
            .collect();
        // global 4000 chars, chunk budget 2000 tokens = 8000 chars
        // -> rows budget 4000 chars -> ~2 rows/chunk -> many chunks, capped to 6 spread
        let plan = plan_suggest_chunks(&rows, 4000, 1000, 2000, 6, 8192, false);
        assert!(plan.applicable);
        assert!(plan.chunks_total > 6);
        assert!(plan.sampled);
        assert_eq!(plan.chunks.len(), 6);
        assert_eq!(plan.calls, 6);
        // first and last row covered by the spread
        assert!(plan.chunks.first().unwrap().row_indices.contains(&0));
        assert!(plan.chunks.last().unwrap().row_indices.contains(&35));
        assert!(plan.est_tokens_per_call_max > 0);
        assert!(plan.est_tokens_total >= plan.est_tokens_per_call_max);
        assert!(plan.warnings.is_empty());
        // system/user token split
        assert_eq!(plan.system_est_tokens_total, plan.system_est_tokens * plan.calls);
        assert!(plan.user_est_tokens_per_call_max > 0);
        assert!(plan.user_est_tokens_total >= plan.user_est_tokens_per_call_max);
    }

    #[test]
    fn chunk_plan_self_consistency_multiplies_calls() {
        let rows: Vec<Value> = (0..10).map(|i| json!({"i": i})).collect();
        let plan = plan_suggest_chunks(&rows, 100, 50, 8000, 6, 8192, true);
        assert_eq!(plan.calls, plan.chunks.len() * 3);
    }

    #[test]
    fn chunk_plan_warns_when_exceeding_context_window() {
        let rows: Vec<Value> = (0..10)
            .map(|i| json!({"i": i, "text": "x".repeat(2000)}))
            .collect();
        // tiny num_ctx -> the estimate must produce a warning
        let plan = plan_suggest_chunks(&rows, 1000, 500, 100_000, 6, 1000, false);
        assert!(!plan.warnings.is_empty());
    }

    #[test]
    fn chunk_plan_not_applicable_without_rows() {
        let plan = plan_suggest_chunks(&[], 1000, 500, 2000, 6, 8192, false);
        assert!(!plan.applicable);
        assert!(!plan.warnings.is_empty());
    }

    #[test]
    fn render_chunk_user_replaces_or_appends_rows() {
        assert_eq!(render_chunk_user("A {rows} B", "R"), "A R B");
        assert_eq!(render_chunk_user("A", "R"), "A\n\nR");
    }

    #[test]
    fn spread_cap_keeps_even_spread_with_first_and_last() {
        let items: Vec<usize> = (0..100).collect();
        let (kept, total, sampled) = spread_cap(&items, 8);
        assert_eq!(total, 100);
        assert!(sampled);
        assert_eq!(kept.len(), 8);
        assert_eq!(kept.first(), Some(&0));
        assert_eq!(kept.last(), Some(&99));
        // no-op when under the cap
        let (kept2, total2, sampled2) = spread_cap(&items[..5], 8);
        assert_eq!(kept2.len(), 5);
        assert_eq!(total2, 5);
        assert!(!sampled2);
    }

    #[test]
    fn chunk_rows_caps_at_max_and_spans_whole_file() {
        let rows: Vec<Value> = (0..100)
            .map(|i| json!({ "id": i, "text": format!("item-{i}-{}", "x".repeat(80)) }))
            .collect();
        // everything fits -> one chunk, not sampled
        let (ch, total, sampled) = chunk_rows(&rows, usize::MAX, 8);
        assert_eq!(ch.len(), 1);
        assert_eq!(total, 1);
        assert!(!sampled);
        // tiny budget -> more chunks than the cap -> capped at 8, evenly
        // spaced, first and last chunk kept
        let (ch, total, sampled) = chunk_rows(&rows, 500, 8);
        assert!(total > 8);
        assert_eq!(ch.len(), 8);
        assert!(sampled);
        assert!(ch[0].0.contains("item-0-"));
        assert!(ch[7].0.contains("item-99-"));
    }

    #[test]
    fn output_format_block_varies_by_mode() {
        let single = output_format_block("single_label");
        let multi = output_format_block("multi_label");
        assert!(single.contains("mutually exclusive"));
        assert!(!single.contains("top_level"));
        assert!(multi.contains("top_level"));
        assert!(multi.contains("co-occur"));
    }

    #[test]
    fn context_block_lists_only_enabled_example_types() {
        let ctx = serde_json::json!({"target_component": "textcat", "target_mode": "multi_label", "example_types": ["example", "negative"]});
        let block = label_context_block(&ctx, None);
        assert!(block.contains("TextCategorizer"));
        assert!(block.contains("example, negative"));
        assert!(!block.contains("contrastive"));
        assert!(block.contains("docs/vendor/spacy/textcategorizer.md"));
    }

    use super::{extract_generic, suggest, FieldMapping};

    fn mapping(text: &str, label: Option<&str>, passthrough: Vec<&str>) -> FieldMapping {
        FieldMapping {
            text: text.to_string(),
            label: label.map(str::to_string),
            spans: None,
            spans_key: None,
            passthrough: passthrough.iter().map(|s| s.to_string()).collect(),
            reference_fields: Vec::new(),
        }
    }

    #[test]
    fn extract_generic_handles_dict_of_objects() {
        // Registry shape ({"entities": {...}}) — previously a hard error.
        let content = r#"{"metadata": {"version": "1"}, "entities": {
            "E00": {"definition": "An entity is anything that exists", "bfo_class": "Entity"},
            "E01": {"definition": "A process unfolds in time", "bfo_class": "Process"}
        }}"#;
        let m = mapping("definition", Some("bfo_class"), vec![]);
        let out = extract_generic(content, &m, "ds-test").expect("dict-of-objects import");
        assert_eq!(out.items.len(), 2);
        let mut labels: Vec<&str> = out.items.iter().map(|i| i.label.as_str()).collect();
        labels.sort();
        assert_eq!(labels, vec!["Entity", "Process"]); // verbatim stored
        assert!(out.items.iter().all(|i| i
            .input_fields
            .text
            .as_deref()
            .map(|t| !t.is_empty())
            .unwrap_or(false)));
    }

    #[test]
    fn suggest_handles_dict_of_objects() {
        // Registry shape — previously returned silent nulls.
        let content = r#"{"entities": {
            "E00": {"definition": "An entity is anything that exists", "bfo_class": "Entity"},
            "E01": {"definition": "A process unfolds in time", "bfo_class": "Process"}
        }}"#;
        let hint = suggest(content);
        assert_eq!(hint["text"], json!("definition"));
        assert_eq!(hint["label"], json!("bfo_class"));
        assert!(hint["candidates"]
            .as_array()
            .unwrap()
            .contains(&json!("bfo_class")));
    }

    #[test]
    fn suggets_text_and_label_roles() {
        let content = r#"[
            {"sentence": "Julius Caesar hears the wind", "class": "Entity", "ecode": "E00"},
            {"sentence": "The flood unfolds", "class": "Process", "ecode": "E00"}
        ]"#;
        let hint = suggest(content);
        assert_eq!(hint["text"], "sentence");
        assert_eq!(hint["label"], "class");
    }

    #[test]
    fn salvage_examples_recovers_complete_objects_from_truncated_output() {
        let raw = r#"```json
{
  "examples": [
    {"text": "a heart", "labels": ["object"], "type": "example"},
    {"text": "a unicorn", "labels": [], "type": "negative"},
    {"text": "a flock of birds", "labels": [], "type": "neg
  ]
}
"#;
        let got = salvage_examples(raw);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["text"], "a heart");
        assert_eq!(got[1]["type"], "negative");
    }

    #[test]
    fn salvage_examples_handles_escaped_quotes_and_nested_objects() {
        let raw = r#"{"examples": [{"text": "say \"hi\" {now}", "labels": [], "type": "negative", "relation": {"subject": "a", "predicate": "b", "object": "c"}}]}"#;
        let got = salvage_examples(raw);
        // root object has no "text" -> only the nested example survives
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["text"], r#"say "hi" {now}"#);
    }

    #[test]
    fn salvage_examples_returns_empty_on_garbage() {
        assert!(salvage_examples("no json here at all").is_empty());
        assert!(salvage_examples("{\"examples\": [{\"text\": \"cut off").is_empty());
    }

    #[test]
    fn example_type_rule_covers_all_types() {
        assert!(example_type_rule("example").contains("ancestors"));
        assert!(example_type_rule("negative").contains("MUST be []"));
        assert!(example_type_rule("contrastive").contains("vs"));
        assert!(example_type_rule("relation").contains("predicate"));
    }

    #[test]
    fn collect_rows_handles_dict_of_objects() {
        let bfo = json!({"metadata": {"x": 1}, "entities": {"E00": {"bfo_class": "Entity"}, "E01": {"bfo_class": "Process"}}, "note": "text"});
        let rows = collect_rows(&bfo);
        assert_eq!(rows.len(), 2);
        let flat = json!([{"a": 1}, {"a": 2}]);
        assert_eq!(collect_rows(&flat).len(), 2);
        let wrapped = json!({"rows": [{"a": 1}]});
        assert_eq!(collect_rows(&wrapped).len(), 1);
    }

    #[test]
    fn excerpt_strategic_spans_whole_file() {
        let big = "x".repeat(100_000);
        let ex = excerpt_strategic(&big, 10_000);
        assert!(ex.len() <= 10_000 + 100);
        assert!(ex.contains("truncated middle"));
        let small = "short";
        assert_eq!(excerpt_strategic(small, 10_000), "short");
    }

    #[test]
    fn schema_block_lists_all_label_values_verbatim_with_histogram() {
        let root = json!({"entities": {
            "E00": {"bfo_class": "Entity", "category": "root"},
            "E01": {"bfo_class": "Process", "category": "occurrent"},
            "E02": {"bfo_class": "Entity", "category": "root"}
        }});
        let cfg = crate::pipeline_config::PipelineConfig::default();
        let m = mapping("text", Some("bfo_class"), vec![]);
        let rows = collect_rows(&root);
        let (schema, field, guessed) = build_schema_block(&root, &rows, Some(&m), &[], 8192, &cfg);
        assert_eq!(field.as_deref(), Some("bfo_class"));
        assert!(!guessed);
        assert!(schema.contains("Entity  (×2)"));
        assert!(schema.contains("Process  (×1)"));
        // Fix A regression: the key list shows the real field names, not
        // the container keys ("E00") of the dict-of-entities.
        assert!(schema.contains("bfo_class"));
        assert!(!schema.contains("E00"));
        // verbatim, case-sensitive instruction present
        assert!(schema.contains("VERBATIM (case-sensitive)"));
        // no auto-detected reference field (category not in mapping)
        assert!(!schema.contains("Reference/context field"));
    }

    #[test]
    fn schema_block_reference_fields_only_when_explicit() {
        let root = json!({"entities": {"E00": {"bfo_class": "Entity", "category": "root"}}});
        let cfg = crate::pipeline_config::PipelineConfig::default();
        let mut m = mapping("text", Some("bfo_class"), vec![]);
        m.reference_fields = vec!["category".into()];
        let rows = collect_rows(&root);
        let (schema, _, _) = build_schema_block(&root, &rows, Some(&m), &[], 8192, &cfg);
        assert!(schema.contains("Reference/context field: \"category\""));
        assert!(schema.contains("root"));
    }

    #[test]
    fn schema_block_flags_guessed_label_field() {
        let root = json!([{"sentence": "same text", "cls": "x"}, {"sentence": "same text", "cls": "y"}, {"sentence": "same text", "cls": "z"}]);
        let cfg = crate::pipeline_config::PipelineConfig::default();
        let rows = collect_rows(&root);
        let (schema, field, guessed) = build_schema_block(&root, &rows, None, &[], 8192, &cfg);
        assert!(guessed);
        assert_eq!(field.as_deref(), Some("cls"));
        assert!(schema.contains("GUESSED heuristically"));
    }

    #[test]
    fn row_sample_spreads_across_whole_file_when_over_budget() {
        // 36 rows of ~2000 chars each; the budget fits ~9. The sample must
        // span the whole file (first AND last row), not a prefix — the old
        // step_by((n/24).max(1)) degenerated to a prefix for n <= 48.
        let rows: Vec<Value> = (0..36)
            .map(|i| json!({"i": i, "text": "x".repeat(2000)}))
            .collect();
        let (sampled, included) = sample_rows_for_prompt(&rows, 20_000);
        assert!(included > 0 && included < 36);
        let first = sampled.first().unwrap()["i"].as_u64().unwrap();
        let last = sampled.last().unwrap()["i"].as_u64().unwrap();
        assert_eq!(first, 0);
        assert_eq!(last, 35, "sample must reach the end of the file");
    }

    #[test]
    fn generic_import_maps_rows_and_keeps_passthrough() {
        let content = r#"[
            {"sentence": "First example", "class": "drug", "row_code": "R1"},
            {"sentence": "  ", "class": "drug"},
            {"sentence": "Second example", "class": "", "row_code": "R2"}
        ]"#;
        let m = mapping("sentence", Some("class"), vec!["row_code"]);
        let out = extract_generic(content, &m, "ds-1").unwrap();
        // Row 2 skipped (whitespace text), row 3 skipped (empty label).
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].label, "drug");
        assert!(out.items[0].notes.as_deref().unwrap().contains("R1"));
        assert_eq!(out.skipped.len(), 2);
    }
}
