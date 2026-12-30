//! Domain model for AI Small Modell Coach. See docs/DATA_MODEL.md for the
//! authoritative description of each entity and its lifecycle.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub fn now() -> DateTime<Utc> {
    Utc::now()
}

pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Active,
    Archived,
}

/// A training session groups one or more runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Session {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub status: SessionStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Completed,
    Failed,
}

/// A single training run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Run {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub session_id: Option<String>,
    pub status: RunStatus,
    /// Interpolated training config (JSON).
    #[serde(default)]
    pub config: Option<serde_json::Value>,
    #[serde(default)]
    pub hparams: serde_json::Value,
    #[serde(default)]
    pub dataset_id: Option<String>,
    /// sha256 of the dataset snapshot used by this run, if any.
    #[serde(default)]
    pub dataset_hash: Option<String>,
    /// Model (name or pipeline path) this run trains.
    #[serde(default)]
    pub model: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// One metric sample. `name` plus `context` identifies the metric series
/// (e.g. `textcat_loss` with `{"type": "loss"}` or `other_scores` entries).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MetricPoint {
    pub run_id: String,
    pub name: String,
    #[serde(default)]
    pub context: serde_json::Value,
    pub step: u64,
    #[serde(default)]
    pub epoch: Option<u64>,
    pub value: f64,
    pub timestamp: DateTime<Utc>,
}

/// An image artifact attached to a run (PNG bytes) — training-time displaCy
/// renders live here.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Image {
    pub id: String,
    pub run_id: Option<String>,
    pub session_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub step: Option<u64>,
    #[serde(default)]
    pub epoch: Option<u64>,
    /// Base64-encoded PNG bytes.
    pub png_base64: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub meta: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

/// An ad-hoc or run-attached visualization (raw SVG text from the render
/// worker).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Visualization {
    pub id: String,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    pub worker_model: String,
    /// Optional source: raw text, or a dataset item id.
    pub text: Option<String>,
    pub dataset_item_id: Option<String>,
    /// "ent" | "dep" | "span"
    pub style: String,
    #[serde(default)]
    pub options: serde_json::Value,
    pub svg: String,
    pub created_at: DateTime<Utc>,
}

/// A curated dataset with versions (hash chain).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Dataset {
    pub id: String,
    pub name: String,
    /// Provenance, e.g. "sources/entity_classification.json#sha256:…"
    pub source_ref: String,
    pub schema_version: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub versions: Vec<DatasetVersion>,
    /// Free-form grouping; the Training-Data-Sessions view uses
    /// `session:<name>` entries to group datasets.
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DatasetVersion {
    pub hash: String,
    pub created_at: DateTime<Utc>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DataItemStatus {
    Raw,
    Curated,
    Approved,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DataSplit {
    Train,
    Dev,
    Eval,
    Unassigned,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DataItemKind {
    Example,
    Negative,
    Contrastive,
    Pair,
    Other(String),
}

/// One training-data item in the curation workbench.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DataItem {
    pub id: String,
    pub dataset_id: String,
    /// Text payload — a plain text, or subject/predicate/object for triple
    /// items (serde flattens `input_fields` under DataItem).
    #[serde(flatten)]
    pub input_fields: InputFields,
    /// Canonical, kebab-case label.
    pub label: String,
    pub kind: DataItemKind,
    /// Provenance, e.g. "entity_classification.json#E27".
    pub source: String,
    pub status: DataItemStatus,
    pub split: DataSplit,
    pub assignee: Option<String>,
    pub notes: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InputFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// Span annotations as found in the source: list of [start, end, label]
    /// triplets (or {start,end,label} objects). Consumed by the spancat/ner
    /// export paths; structurally untouched otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spans: Option<serde_json::Value>,
    /// Multi-label class labels (textcat multi_label): every positive label
    /// for the item. The canonical kebab-case `label` stays authoritative for
    /// single-label pipelines and equals the first entry for multi-label ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
}

/// Audit-trail entry for a data item.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DataItemHistory {
    pub id: String,
    pub item_id: String,
    pub timestamp: DateTime<Utc>,
    pub actor: String,
    pub field: String,
    pub old_value: serde_json::Value,
    pub new_value: serde_json::Value,
}

/// Status of a render worker managed by coach-api. Workers are process-scoped
/// and respawned on demand; they are not persisted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum WorkerStatus {
    Starting,
    Ready,
    Unhealthy,
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RenderWorker {
    pub id: String,
    pub model_path: String,
    pub port: u16,
    #[serde(default)]
    pub pid: Option<u32>,
    pub status: WorkerStatus,
    pub started_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Pending,
    Running,
    Completed,
    Failed,
}

/// A curated-dataset conversion job (JSONL -> DocBin).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ConversionJob {
    pub id: String,
    pub dataset_id: String,
    pub pipeline: Vec<String>,
    pub params: serde_json::Value,
    pub status: JobStatus,
    #[serde(default)]
    pub artifacts: Vec<serde_json::Value>,
    #[serde(default)]
    pub stats: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// An uploaded source document awaiting chunking into data items.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SourceDoc {
    pub id: String,
    pub name: String,
    /// e.g. "text" | "json" | "markdown" (kept free-form).
    pub kind: String,
    pub size: i64,
    /// sha256 hex of the raw content (dedup/audit).
    pub sha256: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

/// A registered model (spaCy pipeline) — either shipped (installed package),
/// a local path added by the user, or a trained pipeline that came out of a
/// run. The registry is user-managed via Settings/Models UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
    /// Path or spaCy-hub name used to load the pipeline.
    pub path: String,
    /// "shipped" | "local" | "finetuned"
    pub kind: String,
    /// For kind=finetuned: the run that produced this pipeline.
    pub run_id: Option<String>,
    pub notes: String,
    pub created_at: DateTime<Utc>,
}

/// A saved run query ("scope") — a named, shareable Runs-dashboard filter.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Scope {
    pub id: String,
    pub name: String,
    pub query: String,
    pub created_at: DateTime<Utc>,
}

/// A training-data session groups TD-runs (curation pipelines) so their
/// outputs can be referenced together by finetuning runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DataSession {
    pub id: String,
    pub name: String,
    pub notes: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A training-data run: a fully configurable curation pipeline from sources
/// (e.g. structured JSON sources) to a curated dataset. Stages are user-defined
/// (`config.stages`); each execution records per-stage stats in `results`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DataRun {
    pub id: String,
    pub session_id: Option<String>,
    pub name: String,
    /// "draft" | "completed" | "failed"
    pub status: String,
    /// Stage list in execution order; each stage:
    /// { kind: "structured_import"|"chunk"|"ai_annotate"|"export", config: {...} }
    /// ("ssot_import" is accepted as a legacy alias on execution.)
    pub stages: serde_json::Value,
    /// Dataset holding the produced items.
    pub dataset_id: Option<String>,
    /// User-facing version of the run (export folder naming: `{slug}_v{version}_r{repeat}_{ts}`).
    #[serde(default)]
    pub version: u32,
    /// Per-stage execution results (counts, skipped, artifacts).
    pub results: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Canonical comparison key for labels — used ONLY for matching, never for
/// storage. Storage stays verbatim ("case is semantic", M8); comparisons
/// unify case and separators so "Material Entity", "material-entity" and
/// "material_entity" all match the same vocabulary entry.
pub fn label_key(label: &str) -> String {
    label
        .trim()
        .to_lowercase()
        .replace([' ', '-', '_', '.'], "_")
        .split('_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// Match model-provided labels against a vocabulary via [`label_key`].
/// Returns (matched, unknown): matched entries come back in the
/// VOCABULARY's verbatim form (deduplicated, order preserved), unknown
/// entries as the raw trimmed model strings. Callers store the verbatim
/// form so the dataset stays in one label space.
pub fn match_labels(model_labels: &[String], vocabulary: &[String]) -> (Vec<String>, Vec<String>) {
    let lookup: std::collections::HashMap<String, &String> = vocabulary
        .iter()
        .map(|v| (label_key(v), v))
        .collect();
    let mut matched: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for raw in model_labels {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        match lookup.get(&label_key(raw)) {
            Some(verbatim) => {
                if seen.insert((*verbatim).clone()) {
                    matched.push((*verbatim).clone());
                }
            }
            None => unknown.push(raw.to_string()),
        }
    }
    (matched, unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_key_unifies_case_and_separators() {
        assert_eq!(label_key("Material Entity"), "material_entity");
        assert_eq!(label_key("material-entity"), "material_entity");
        assert_eq!(label_key("material_entity"), "material_entity");
        assert_eq!(label_key("  Material   Entity "), "material_entity");
        assert_eq!(label_key("Entity"), "entity");
        assert_eq!(label_key("not-an-entity"), "not_an_entity");
    }

    #[test]
    fn match_labels_returns_verbatim_vocabulary_form() {
        let vocab = vec!["Material Entity".to_string(), "not-an-entity".to_string()];
        let model = vec![
            "material entity".to_string(),
            "MATERIAL-ENTITY".to_string(),
            "unknown thing".to_string(),
        ];
        let (matched, unknown) = match_labels(&model, &vocab);
        assert_eq!(matched, vec!["Material Entity".to_string()]);
        assert_eq!(unknown, vec!["unknown thing".to_string()]);
    }

    #[test]
    fn match_labels_kebab_model_output_matches_verbatim_vocab() {
        let vocab = vec!["Material Entity".to_string()];
        let model = vec!["material-entity".to_string()];
        let (matched, unknown) = match_labels(&model, &vocab);
        assert_eq!(matched, vec!["Material Entity".to_string()]);
        assert!(unknown.is_empty());
    }

    #[test]
    fn match_labels_empty_input() {
        let (matched, unknown) = match_labels(&[], &["Entity".to_string()]);
        assert!(matched.is_empty());
        assert!(unknown.is_empty());
    }
}
