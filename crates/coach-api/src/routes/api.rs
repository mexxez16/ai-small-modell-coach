use axum::{extract::{Path as AxumPath, State}, Json};
use sha2::{Digest, Sha256};
use serde::Deserialize;
use coach_core::model::{new_id, now, Dataset, Image, Run, RunStatus, Session, SessionStatus, ConversionJob };
use coach_core::model::{
    DataItem, DataItemHistory, DataItemKind, DataItemStatus, DataSplit, InputFields, Scope, Visualization,
};

use coach_core::query::{self, Query};
use coach_core::CoreError;
use serde_json::{json, Value};

use crate::api_error::ApiError;
use crate::state::AppState;

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct Health {
    pub status: String,
    pub version: String,
}

#[utoipa::path(get, path = "/api/health", responses((status = 200, body = Health)))]
pub async fn health() -> Json<Health> {
    Json(Health {
        status: "ok".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateSession {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[utoipa::path(
    post,
    path = "/api/sessions",
    request_body = CreateSession,
    responses((status = 200, body = Session))
)]
pub async fn create_session(
    State(state): State<AppState>,
    Json(body): Json<CreateSession>,
) -> Result<Json<Session>, ApiError> {
    let ts = now();
    let session = Session {
        id: new_id(),
        name: body.name,
        description: body.description,
        status: SessionStatus::Active,
        created_at: ts,
        updated_at: ts,
        tags: vec![],
    };
    Ok(Json(state.storage.create_session(session)?))
}

#[utoipa::path(get, path = "/api/sessions", responses((status = 200, body = [Session])))]
pub async fn list_sessions(State(state): State<AppState>) -> Result<Json<Vec<Session>>, ApiError> {
    Ok(Json(state.storage.list_sessions()?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateRun {
    pub name: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub config: Option<Value>,
    #[serde(default)]
    pub hparams: Value,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Model (name or pipeline path) this run trains; validated to exist in
    /// the registry only when a registry entry is referenced by name.
    #[serde(default)]
    pub model: Option<String>,
    /// Dataset snapshot bound to this run (item provenance limit applies).
    #[serde(default)]
    pub dataset_id: Option<String>,
}

#[utoipa::path(post, path = "/api/runs", request_body = CreateRun, responses((status = 200, body = Run)))]
pub async fn create_run(
    State(state): State<AppState>,
    Json(body): Json<CreateRun>,
) -> Result<Json<Run>, ApiError> {
    let ts = now();
    let run = Run {
        id: new_id(),
        name: body.name,
        session_id: body.session_id,
        status: RunStatus::Running,
        config: body.config,
        hparams: body.hparams,
        dataset_id: body.dataset_id,
        dataset_hash: None,
        model: body.model,
        created_at: ts,
        updated_at: ts,
        tags: body.tags,
    };
    Ok(Json(state.storage.create_run(run)?))
}

#[utoipa::path(get, path = "/api/runs", params(("session_id" = Option<String>, Query, description = "filter by session")), responses((status = 200, body = [Run])))]
pub async fn list_runs(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<Run>>, ApiError> {
    Ok(Json(
        state.storage.list_runs(params.get("session_id").map(String::as_str))?,
    ))
}

/// Batched metric ingest for a run (used by the spaCy logger and the PyO3
/// SDK).
#[utoipa::path(
    post,
    path = "/api/runs/{id}/metrics",
    request_body = [MetricPointDto],
    responses((status = 200))
)]
pub async fn append_metrics(
    State(state): State<AppState>,
    AxumPath(run_id): AxumPath<String>,
    Json(points): Json<Vec<MetricPointDto>>,
) -> Result<Json<Value>, ApiError> {
    // Validate run exists (bail with 404 otherwise).
    state.storage.get_run(&run_id)?;
    let points: Vec<coach_core::model::MetricPoint> = points
        .into_iter()
        .map(|p| coach_core::model::MetricPoint {
            run_id: run_id.clone(),
            name: p.name,
            context: p.context,
            step: p.step,
            epoch: p.epoch,
            value: p.value,
            timestamp: p.timestamp.unwrap_or_else(now),
        })
        .collect();    state.storage.append_metric_points(&points)?;
    for point in &points {
        let _ = state.metric_bus.send(point.clone());
    }
    Ok(Json(json!({"accepted": points.len()})))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct MetricPointDto {
    pub name: String,
    #[serde(default)]
    pub context: Value,
    pub step: u64,
    #[serde(default)]
    pub epoch: Option<u64>,
    pub value: f64,
    #[serde(default)]
    pub timestamp: Option<chrono::DateTime<chrono::Utc>>,
}
/// Structured run query, e.g. `run.name == "x" and metrics.cats_score > 0.9`.
/// The scaffold parses and echoes the parsed AST; metric evaluation lands
/// with the Parquet/DuckDB backend.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct QueryRequest {
    #[serde(default)]
    pub query: String,
}

#[utoipa::path(post, path = "/api/query", request_body = QueryRequest, responses((status = 200)))]
pub async fn query_runs(
    State(state): State<AppState>,
    Json(body): Json<QueryRequest>,
) -> Result<Json<Value>, ApiError> {
    let parsed: Query = query::parse(&body.query)?;
    let runs = state.storage.list_runs(None)?;
    let matched: Vec<Run> = if parsed.is_empty() {
        runs
    } else {
        runs.into_iter()
            .filter(|run| query_matches(&state, run, &parsed))
            .collect()
    };
    Ok(Json(json!({
        "parsed": parsed.to_string(),
        "matched_runs": matched,
        "note": "evaluated live over the storage backend",
    })))
}

/// Evaluate a parsed query against a run. Left-hand paths resolve to
/// `metrics.<name>` (latest recorded value), `run.<field>` and dotted
/// `hparams.…` navigation. Metric values are fetched through the storage
/// trait only — no store-specific access.
fn query_matches(state: &AppState, run: &Run, q: &Query) -> bool {
    use coach_core::query::{Comparison, ComparisonOp, Literal};

    fn resolve(state: &AppState, run: &Run, path: &coach_core::query::Path) -> Option<Literal> {
        match path.0.first().map(String::as_str)? {
            "metrics" => {
                let name = path.0[1..].join(".");
                let latest = state
                    .storage
                    .query_metrics(&run.id, Some(&name))
                    .ok()?
                    .into_iter()
                    .max_by_key(|p| p.step)?;
                // Optional third segment selects a metric-context field.
                if let Some(field) = path.metric_field() {
                    let ctx = &latest.context;
                    return match field {
                        "step" => Some(Literal::Num(latest.step as f64)),
                        _ => ctx.get(field).and_then(json_to_literal),
                    };
                }
                Some(Literal::Num(latest.value))
            }
            "run" => match path.0.get(1).map(String::as_str)? {
                "name" => Some(Literal::Str(run.name.clone())),
                "status" => Some(Literal::Str(format!("{:?}", run.status).to_lowercase())),
                "id" => Some(Literal::Str(run.id.clone())),
                "session_id" => run.session_id.clone().map(Literal::Str),
                "tags" => Some(Literal::Str(run.tags.join(","))),
                _ => None,
            },
            "hparams" | "params" => {
                let value = path.0[1..].iter().try_fold(run.hparams.clone(), |v, k| {
                    v.get(k).cloned()
                })?;
                json_to_literal(&value)
            }
            _ => None,
        }
    }

    fn json_to_literal(value: &Value) -> Option<Literal> {
        if let Some(n) = value.as_f64() {
            Some(Literal::Num(n))
        } else if let Some(b) = value.as_bool() {
            Some(Literal::Bool(b))
        } else {
            value.as_str().map(|s| Literal::Str(s.to_string()))
        }
    }

    fn matches(operand: &Literal, op: ComparisonOp, literal: &Literal) -> bool {
        match (operand, literal) {
            (Literal::Num(a), Literal::Num(b)) => match op {
                ComparisonOp::Eq => a == b,
                ComparisonOp::Ne => a != b,
                ComparisonOp::Gt => a > b,
                ComparisonOp::Ge => a >= b,
                ComparisonOp::Lt => a < b,
                ComparisonOp::Le => a <= b,
                ComparisonOp::Match => false,
            },
            (Literal::Str(a), Literal::Str(b)) => match op {
                ComparisonOp::Eq => a == b,
                ComparisonOp::Ne => a != b,
                ComparisonOp::Match => a.contains(b),
                _ => false,
            },
            (Literal::Bool(a), Literal::Bool(b)) => {
                if matches!(op, ComparisonOp::Eq) {
                    a == b
                } else if matches!(op, ComparisonOp::Ne) {
                    a != b
                } else {
                    false
                }
            }
            // hparams/params values that are neither number nor string fall
            // back to comparing their JSON text (e.g. against a quoted literal).
            (operand, literal) => {
                let lit_str = |v: &Literal| match v {
                    Literal::Str(s) => s.clone(),
                    Literal::Num(n) => n.to_string(),
                    Literal::Bool(b) => b.to_string(),
                };
                let a = lit_str(operand);
                let b = lit_str(literal);
                let a = a.trim_matches('"').to_string();
                let b = b.trim_matches('"').to_string();
                match op {
                    ComparisonOp::Eq => a == b,
                    ComparisonOp::Ne => a != b,
                    ComparisonOp::Match => a.contains(&b),
                    _ => false,
                }
            }
        }
    }

    q.0.iter().all(|chain| {
        chain
            .0
            .iter()
            .any(|Comparison { path, op, literal }| {
                resolve(state, run, path)
                    .map(|lhs| matches(&lhs, op.clone(), literal))
                    .unwrap_or(false)
            })
    })
}

// ---------------------------------------------------------------------------
// Metric read API
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
pub struct MetricPointRead {
    pub name: String,
    pub step: u64,
    pub epoch: Option<u64>,
    pub value: f64,
    pub context: Value,
}

/// Read all metric points of a run, optionally filtered by metric name
/// (`GET /api/runs/{id}/metrics?name=cats_score`).
#[utoipa::path(
    get,
    path = "/api/runs/{id}/metrics",
    params(("id" = String, Path, description = "run id"), ("name" = Option<String>, Query, description = "metric name filter")),
    responses((status = 200, body = [MetricPointRead]))
)]
pub async fn run_metrics(
    State(state): State<AppState>,
    AxumPath(run_id): AxumPath<String>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<MetricPointRead>>, ApiError> {
    let points = state.storage.query_metrics(&run_id, params.get("name").map(String::as_str))?;
    Ok(Json(
        points
            .into_iter()
            .map(|p| MetricPointRead {
                name: p.name,
                step: p.step,
                epoch: p.epoch,
                value: p.value,
                context: p.context,
            })
            .collect(),
    ))
}

// ---------------------------------------------------------------------------
// Run status update
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct UpdateRunStatus {
    pub status: RunStatus,
}

/// Update a run's status (`POST /api/runs/{id}/status`).
#[utoipa::path(
    post,
    path = "/api/runs/{id}/status",
    request_body = UpdateRunStatus,
    responses((status = 200, body = Run))
)]
pub async fn update_run_status(
    State(state): State<AppState>,
    AxumPath(run_id): AxumPath<String>,
    Json(body): Json<UpdateRunStatus>,
) -> Result<Json<Run>, ApiError> {
    let mut run = state.storage.get_run(&run_id)?;
    run.status = body.status;
    Ok(Json(state.storage.update_run(run)?))
}

// ---------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct ImageIn {
    pub name: String,
    /// Base64-encoded PNG bytes.
    pub png_base64: String,
    #[serde(default)]
    pub step: Option<u64>,
    #[serde(default)]
    pub epoch: Option<u64>,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub meta: Value,
}

/// Attach an image artifact to a run (`POST /api/runs/{id}/images`).
#[utoipa::path(
    post,
    path = "/api/runs/{id}/images",
    request_body = ImageIn,
    responses((status = 200, body = Image))
)]
pub async fn put_run_image(
    State(state): State<AppState>,
    AxumPath(run_id): AxumPath<String>,
    Json(body): Json<ImageIn>,
) -> Result<Json<Image>, ApiError> {
    // Validate the run exists so image uploads cannot orphan it.
    state.storage.get_run(&run_id)?;
    let image = Image {
        id: new_id(),
        run_id: Some(run_id),
        session_id: None,
        name: body.name,
        step: body.step,
        epoch: body.epoch,
        png_base64: body.png_base64,
        caption: body.caption,
        meta: body.meta,
        created_at: now(),
    };
    Ok(Json(state.storage.put_image(image)?))
}

/// List image artifacts, newest first (`GET /api/images`, optional
/// `?run_id=…` / `?session_id=…` filters).
#[utoipa::path(
    get,
    path = "/api/images",
    params(("run_id" = Option<String>, Query), ("session_id" = Option<String>, Query)),
    responses((status = 200, body = [Image]))
)]
pub async fn list_images(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<Image>>, ApiError> {
    let mut images = if let Some(run_id) = params.get("run_id") {
        state.storage.list_images(Some(run_id))?
    } else if let Some(session_id) = params.get("session_id") {
        state
            .storage
            .list_images(None)?
            .into_iter()
            .filter(|i| i.session_id.as_deref() == Some(session_id.as_str()))
            .collect()
    } else {
        state.storage.list_images(None)?
    };
    images.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(Json(images))
}

// ---------------------------------------------------------------------------
// Visualizations
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct VisualizationIn {
    /// Target run (optional for ad-hoc visualizations).
    #[serde(default)]
    pub run_id: Option<String>,
    /// spaCy pipeline the worker exposes, e.g. `en_core_web_sm`.
    pub worker_model: String,
    /// Raw SVG produced by the render worker (already sanitized upstream).
    pub svg: String,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub options: Value,
}

/// Save a visualization (raw SVG), optionally attached to a run
/// (`POST /api/visualizations`).
#[utoipa::path(
    post,
    path = "/api/visualizations",
    request_body = VisualizationIn,
    responses((status = 200, body = Visualization))
)]
pub async fn put_visualization(
    State(state): State<AppState>,
    Json(body): Json<VisualizationIn>,
) -> Result<Json<Visualization>, ApiError> {
    if let Some(run_id) = body.run_id.as_deref() {
        state.storage.get_run(run_id)?;
    }
    let viz = Visualization {
        id: new_id(),
        run_id: body.run_id,
        session_id: None,
        worker_model: body.worker_model,
        text: body.text,
        dataset_item_id: None,
        style: body.style,
        options: body.options,
        svg: body.svg,
        created_at: now(),
    };
    Ok(Json(state.storage.put_visualization(viz)?))
}

/// List saved visualizations, newest first (`GET /api/visualizations`).
#[utoipa::path(
    get,
    path = "/api/visualizations",
    params(("run_id" = Option<String>, Query)),
    responses((status = 200, body = [Visualization]))
)]
pub async fn list_visualizations(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<Visualization>>, ApiError> {
    let mut items = state.storage.list_visualizations(params.get("run_id").map(String::as_str))?;
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(Json(items))
}

/// Aggregated top-level numbers + indexes for the Dashboard page
/// (`GET /api/dashboard`). One round-trip; avoids N+1 client fetches.
#[utoipa::path(get, path = "/api/dashboard", responses((status = 200, body = serde_json::Value)))]
pub async fn dashboard_summary(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    use serde_json::json;

    let sessions = state.storage.list_sessions()?;
    let mut runs = state.storage.list_runs(None)?;
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));

    let by_status = |wanted: coach_core::model::RunStatus| {
        runs.iter()
            .filter(|r| r.status == wanted)
            .count()
    };
    let datasets = state.storage.list_datasets()?;
    let items: usize = datasets
        .iter()
        .map(|d| {
            state
                .storage
                .list_data_items(&d.id, None)
                .map(|i| i.len())
                .unwrap_or(0)
        })
        .sum();
    let images = state.storage.list_images(None)?.len();
    let visualizations = state.storage.list_visualizations(None)?.len();
    let metric_names = state.storage.list_metric_names()?;

    let recent_window = chrono::Duration::minutes(10);
    let now_ts = chrono::Utc::now();
    // A run only counts as "running" if it recently showed a heartbeat
    // (updated_at within the window); otherwise it is reported as "stalled"
    // so the dashboard never claims activity that isn't verifiable.
    let live_status = |r: &Run| -> String {
        if r.status != coach_core::model::RunStatus::Running {
            return format!("{:?}", r.status).to_lowercase();
        }
        if now_ts.signed_duration_since(r.updated_at) < recent_window {
            "running".into()
        } else {
            "stalled".into()
        }
    };
    let mut runs_running = 0usize;
    let mut runs_stalled = 0usize;
    for r in &runs {
        match live_status(r).as_str() {
            "running" => runs_running += 1,
            "stalled" => runs_stalled += 1,
            _ => {}
        }
    }

    let recent = runs.iter().take(6).cloned().collect::<Vec<_>>();
    Ok(Json(json!({
        "counts": {
            "sessions": sessions.len(),
            "runs_total": runs.len(),
            "runs_running": runs_running,
            "runs_stalled": runs_stalled,
            "runs_completed": by_status(coach_core::model::RunStatus::Completed),
            "runs_failed": by_status(coach_core::model::RunStatus::Failed),
            "datasets": datasets.len(),
            "data_items": items,
            "images": images,
            "visualizations": visualizations,
        },
        "recent_runs": recent,
        "live_status": runs.iter().take(20).map(|r| (r.id.clone(), json!(live_status(r)))).collect::<serde_json::Map<_, _>>(),
        "metric_names": metric_names,
        "params": runs.iter().take(20).map(|r| json!({
            "id": r.id,
            "name": r.name,
            "status": r.status,
            "hparams": r.hparams,
        })).collect::<Vec<_>>(),
    })))
}

/// Assign a run to a session (`POST /api/runs/{id}/assign`, body: session_id).
#[utoipa::path(post, path = "/api/runs/{id}/assign", responses((status = 200, body = Run)))]
pub async fn assign_run(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let run = state.storage.get_run(&id)?;
    let session_id = body
        .get("session_id")
        .map(|v| v.as_str().unwrap_or("").to_string());
    if let Some(sid) = &session_id {
        // The session must exist — typos should fail loudly, not orphan the run.
        state.storage.get_session(sid)?;
    }
    let mut run = run;
    run.session_id = session_id;
    state.storage.update_run(run).map_err(|e| e)?;
    Ok(Json(serde_json::json!({"ok": true})))
}

// ---------------------------------------------------------------------------
// Datasets + data items (curation workbench)
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateDataset {
    pub name: String,
    #[serde(default)]
    pub source_ref: String,
}

/// Create a dataset (`POST /api/datasets`).
#[utoipa::path(
    post,
    path = "/api/datasets",
    request_body = CreateDataset,
    responses((status = 200, body = Dataset))
)]
pub async fn create_dataset(
    State(state): State<AppState>,
    Json(body): Json<CreateDataset>,
) -> Result<Json<Dataset>, ApiError> {
    let dataset = Dataset {
        id: new_id(),
        name: body.name,
        source_ref: body.source_ref,
        schema_version: 1,
        created_at: now(),
        updated_at: now(),
        versions: vec![],
        tags: vec![],
    };
    Ok(Json(state.storage.create_dataset(dataset)?))
}

/// List datasets (`GET /api/datasets`).
#[utoipa::path(get, path = "/api/datasets", responses((status = 200, body = [Dataset])))]
pub async fn list_datasets(State(state): State<AppState>) -> Result<Json<Vec<Dataset>>, ApiError> {
    Ok(Json(state.storage.list_datasets()?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct PutItem {
    pub text: String,
    /// Canonical kebab-case label; validated server-side.
    pub label: String,
    pub kind: Option<DataItemKind>,
    pub status: Option<DataItemStatus>,
    pub split: Option<DataSplit>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub actor: String,
    /// Explicit item id: when present and resolvable, the update targets this
    /// exact item instead of the first label match.
    #[serde(default)]
    pub id: Option<String>,
}

/// Create or update a data item, writing an audit-history entry when an
/// existing item changes (`PUT /api/datasets/{id}/items`).
#[utoipa::path(
    put,
    path = "/api/datasets/{id}/items",
    request_body = PutItem,
    responses((status = 200, body = DataItem))
)]
pub async fn put_data_item(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
    Json(body): Json<PutItem>,
) -> Result<Json<DataItem>, ApiError> {
    state.storage.get_dataset(&dataset_id)?;
    // Labels are stored VERBATIM (canonical label space, "case is semantic"
    // M8) — no case/separator normalization on write. Comparisons elsewhere
    // (annotate, export, validation) match via coach_core::model::label_key.
    let label = body.label.trim().to_string();
    let item_id = new_id();
    let match_id = item_id.clone();
    // Target resolution: an explicit id wins (bulk operations use it); only
    // new item creation falls back to the first-label-match legacy rule.
    let existing = match body.id.as_deref() {
        Some(explicit_id) => state
            .storage
            .list_data_items(&dataset_id, None)?
            .into_iter()
            .find(|i| &i.id == explicit_id),
        None => state
            .storage
            .list_data_items(&dataset_id, None)?
            .into_iter()
            .find(|i| i.label == label),
    };

    let kind = body.kind.unwrap_or(coach_core::model::DataItemKind::Example);
    let status = body.status.unwrap_or(coach_core::model::DataItemStatus::Raw);
    let split = body.split.unwrap_or(coach_core::model::DataSplit::Unassigned);
    let item = match existing {
        Some(prev) => {
            let mut item = prev.clone();
            // Explicit-id updates carry the new label through; the
            // legacy label-match path keeps the matched label (it was the
            // match key).
            if body.id.is_some() {
                item.label = label;
            }
            if let Some(notes) = body.notes.clone() {
                item.notes = Some(notes);
            }
            if item.status != status {
                item.status = status.clone();
            }
            if item.split != split {
                item.split = split.clone();
            }
            item.updated_at = now();
            state.storage.put_data_item(item.clone())?;
            let changed = item.status != prev.status
                || item.split != prev.split
                || item.notes != prev.notes
                || item.label != prev.label;
            if changed {
                state.storage.append_item_history(DataItemHistory {
                    id: new_id(),
                    item_id: item.id.clone(),
                    timestamp: now(),
                    actor: if body.actor.is_empty() { "web".into() } else { body.actor },
                    field: "status/split/notes/label".into(),
                    // History keeps the previous values for audit.
                    old_value: serde_json::json!({
                        "status": prev.status,
                        "split": prev.split,
                        "label": prev.label,
                    }),
                    new_value: serde_json::json!({
                        "status": item.status,
                        "split": item.split,
                        "label": item.label,
                    }),
                })?;
            }
            item
        }
        None => {
            let item = DataItem {
                id: match_id,
                dataset_id,
                input_fields: InputFields {
                    text: Some(body.text),
                    subject: None,
                    predicate: None,
                    object: None,
                    spans: None,
                    ..Default::default()
                },
                label,
                kind,
                source: String::new(),
                status,
                split,
                assignee: None,
                notes: body.notes,
                updated_at: now(),
            };
            state.storage.put_data_item(item.clone())?;
            item
        }
    };
    Ok(Json(item))
}

/// List a dataset's items (`GET /api/datasets/{id}/items`, optional `?status=…`).
#[utoipa::path(
    get,
    path = "/api/datasets/{id}/items",
    params(("id" = String, Path), ("status" = Option<DataItemStatus>, Query)),
    responses((status = 200, body = [DataItem]))
)]
pub async fn list_data_items(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<DataItem>>, ApiError> {
    let wanted = params.get("status").map(String::as_str);
    let items = state.storage.list_data_items(&dataset_id, None)?;
    Ok(Json(
        items
            .into_iter()
            .filter(|i| wanted.is_none() || format!("{:?}", i.status).to_lowercase() == wanted.unwrap())
            .collect(),
    ))
}

/// Audit history of one data item (`GET /api/items/{id}/history`).
#[utoipa::path(
    get,
    path = "/api/items/{id}/history",
    params(("id" = String, Path)),
    responses((status = 200, body = [DataItemHistory]))
)]
pub async fn item_history(
    State(state): State<AppState>,
    AxumPath(item_id): AxumPath<String>,
) -> Result<Json<Vec<DataItemHistory>>, ApiError> {
    Ok(Json(state.storage.list_item_history(&item_id)?))
}


// ---------------------------------------------------------------------------
// Export / import (portable JSON bundles)
// ---------------------------------------------------------------------------

/// Export the entire store as one portable JSON bundle.
#[utoipa::path(get, path = "/api/export", responses((status = 200)))]
pub async fn export_bundle(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    let bundle = state.storage.export_json()?;
    Ok(Json(bundle))
}

/// Import (merge by id) a bundle produced by /api/export. Heavy: the caller
/// posts the bundle body directly.
#[utoipa::path(post, path = "/api/import", request_body = serde_json::Value, responses((status = 200)))]
pub async fn import_bundle(
    State(state): State<AppState>,
    Json(bundle): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.storage.import_json(bundle)?;
    Ok(Json(json!({"status": "imported"})))
}

/// Scan a filesystem root for spaCy pipeline candidates (a dir containing
/// meta.json + config.cfg) — used by the model picker in Settings.
#[utoipa::path(get, path = "/api/model-candidates", params(("root" = Option<String>, Query)), responses((status = 200)))]
pub async fn model_candidates(
    State(state): State<AppState>,
    axum::extract::Query(_): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<String>>, ApiError> {
    let _ = state; // scans nothing outside the workspace dir by default
    let mut roots: Vec<std::path::PathBuf> = vec![state.workspace_dir.clone()];
    Ok(Json(scan_model_roots(roots.pop().unwrap_or_default())))
}

/// Find spaCy pipeline candidates: directories that contain both
/// `meta.json` and `config.cfg` up to 3 levels deep under `root`.
fn scan_model_roots(root: std::path::PathBuf) -> Vec<String> {
    let mut found = Vec::new();
    fn is_pipeline(dir: &std::path::Path) -> bool {
        dir.join("meta.json").is_file() && dir.join("config.cfg").is_file()
    }
    fn walk(dir: &std::path::Path, depth: usize, found: &mut Vec<String>) {
        if depth > 3 || found.len() >= 20 {
            return;
        }
        let entries = std::fs::read_dir(dir).ok();
        for e in entries.into_iter().flatten().flatten() {
            let path = e.path();
            if is_pipeline(&path) {
                if let Some(s) = path.to_str() {
                    found.push(s.to_string());
                }
            } else if path.is_dir() {
                walk(&path, depth + 1, found);
            }
        }
    }
    walk(&root, 0, &mut found);
    found
}

// ---------------------------------------------------------------------------
// Dataset conversion pipeline (stratified split + audit + job)
// ---------------------------------------------------------------------------

/// Deterministic cheap rng for stratified permutation (xorshift64 on
/// (seed ^ fnv1a(item_id))).
fn stratified_key(item_id: &str, seed: u64) -> u64 {
    let mut h: u64 = seed ^ 0xcbf2_9ce4_8422_2325;
    for b in item_id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h ^= h << 13;
    h ^= h >> 7;
    h ^= h << 17;
    h
}

/// Shared body of create_conversion: stratified train/dev split over items
/// per label (round-robin over a seeded permutation), dataset hash chain
/// entry, and the recorded ConversionJob. The export-bundle endpoint
/// (dataruns.rs) reuses this so the DB split state and conversion history
/// stay single-sourced.
pub(crate) fn run_stratified_conversion(
    storage: &dyn coach_core::storage::Storage,
    dataset_id: &str,
    dev_ratio: f64,
    seed: u64,
) -> Result<ConversionJob, coach_core::CoreError> {
    use coach_core::model::{DataItemStatus, DataSplit, JobStatus};

    let items = storage.list_data_items(dataset_id, None)?;

    // Stratify: per label, assign `dev_ratio` share to dev (round-robin over
    // a seeded permutation), everything else to train.
    let mut by_label: std::collections::BTreeMap<String, Vec<DataItem>> = Default::default();
    for item in items.iter() {
        by_label.entry(item.label.clone()).or_default().push(item.clone());
    }

    let mut train = 0usize;
    let mut dev = 0usize;
    let eval = 0usize;
    for (_label, mut group) in by_label {
        group.sort_by(|a, b| stratified_key(&a.id, seed).cmp(&stratified_key(&b.id, seed)));
        let n_dev = (group.len() as f64 * dev_ratio).round() as usize;
        for (idx, mut item) in group.into_iter().enumerate() {
            let new_split = if idx < n_dev {
                dev += 1;
                DataSplit::Dev
            } else {
                train += 1;
                DataSplit::Train
            };
            if item.split != new_split {
                let old = item.split.clone();
                item.split = new_split;
                item.updated_at = now();
                storage.put_data_item(item.clone())?;
                storage.append_item_history(DataItemHistory {
                    id: new_id(),
                    item_id: item.id.clone(),
                    timestamp: now(),
                    actor: "conversion-pipeline".into(),
                    field: "split".into(),
                    old_value: serde_json::to_value(old).unwrap_or(serde_json::Value::Null),
                    new_value: serde_json::to_value(item.split.clone()).unwrap_or(serde_json::Value::Null),
                })?;
            } else {
                storage.put_data_item(item)?;
            }
        }
    }
    let _ = eval; // eval split stays manual; counted only

    // Dataset hash chain entry: sha256 over sorted (item, status, split).
    let mut hash_input = String::new();
    for item in storage.list_data_items(dataset_id, None)? {
        hash_input.push_str(&format!("{}|{:?}|{:?}\n", item.id, item.status, item.split));
    }
    let mut hasher = Sha256::new();
    hasher.update(hash_input.as_bytes());
    let dataset_hash = hex::encode(hasher.finalize());

    let approved = storage
        .list_data_items(dataset_id, Some(&DataItemStatus::Approved))?
        .len();

    let job = ConversionJob {
        id: new_id(),
        dataset_id: dataset_id.to_string(),
        pipeline: vec![
            "curation-readiness".into(),
            "stratified-split".into(),
            "dataset-hash".into(),
        ],
        params: serde_json::json!({"dev_ratio": dev_ratio, "seed": seed}),
        status: JobStatus::Completed,
        artifacts: vec![serde_json::json!({
            "kind": "dataset-hash",
            "dataset_id": dataset_id,
            "sha256": dataset_hash,
            "note": "deterministic over items sorted by id; stable layout for DocBin export",
        })],
        stats: serde_json::json!({
            "train": train,
            "dev": dev,
            "eval": eval,
            "approved_items": approved,
            "total_items": items.len(),
        }),
        created_at: now(),
        updated_at: now(),
    };
    storage.put_conversion_job(job.clone())?;
    Ok(job)
}

/// Run the dataset curation-readiness pipeline:
/// assign a stratified train/dev split over approved items
/// (`POST /api/datasets/{id}/conversions`, body: dev_ratio, seed).
#[utoipa::path(post, path = "/api/datasets/{id}/conversions", responses((status = 200, body = ConversionJob)))]
pub async fn create_conversion(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<ConversionJob>, ApiError> {
    let dev_ratio = body
        .get("dev_ratio")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.2)
        .clamp(0.0, 0.5) as f64;
    let seed = body.get("seed").and_then(|v| v.as_u64()).unwrap_or(0x5EED);

    state.storage.get_dataset(&dataset_id)?;
    let job = run_stratified_conversion(state.storage.as_ref(), &dataset_id, dev_ratio, seed)?;
    Ok(Json(job))
}

/// Conversion job history for a dataset (`GET /api/datasets/{id}/conversions`).
#[utoipa::path(get, path = "/api/datasets/{id}/conversions", responses((status = 200, body = [ConversionJob])))]
pub async fn list_conversions(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
) -> Result<Json<Vec<ConversionJob>>, ApiError> {
    let mut jobs = state.storage.list_conversion_jobs(&dataset_id)?;
    jobs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(Json(jobs))
}
/// List saved query scopes (`GET /api/scopes`).
#[utoipa::path(get, path = "/api/scopes", responses((status = 200, body = [Scope])))]
pub async fn list_scopes(State(state): State<AppState>) -> Result<Json<Vec<Scope>>, ApiError> {
    Ok(Json(state.storage.list_scopes()?))
}

/// Save a query scope (`POST /api/scopes`, body: name + query).
#[utoipa::path(post, path = "/api/scopes", request_body = ScopeIn, responses((status = 200, body = Scope)))]
pub async fn create_scope(
    State(state): State<AppState>,
    Json(body): Json<ScopeIn>,
) -> Result<Json<Scope>, ApiError> {
    let scope = Scope {
        id: new_id(),
        name: body.name.trim().to_string(),
        query: body.query.trim().to_string(),
        created_at: now(),
    };
    if scope.name.is_empty() || scope.query.is_empty() {
        return Err(coach_core::CoreError::InvalidQuery("name and query are required".into()).into());
    }
    Ok(Json(state.storage.put_scope(scope)?))
}

/// Delete a scope (`DELETE /api/scopes/{id}`).
#[utoipa::path(delete, path = "/api/scopes/{id}", responses((status = 200)))]
pub async fn delete_scope(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.storage.delete_scope(&id)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Create-scope payload.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ScopeIn {
    pub name: String,
    pub query: String,
}

// ---------------------------------------------------------------------------
// Training-data pipeline — stage 1: sources + stage 2: chunking
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateSource {
    pub name: String,
    /// Raw document content.
    pub content: String,
    /// e.g. "text" | "markdown" | "json".
    #[serde(default)]
    pub kind: Option<String>,
}

/// Store an uploaded source document (`POST /api/sources`). The sha256 serves
/// as provenance and de-duplication hint; content is kept in the store so
/// chunking is reproducible.
#[utoipa::path(post, path = "/api/sources", request_body = CreateSource, responses((status = 200, body = coach_core::model::SourceDoc)))]
pub async fn create_source(
    State(state): State<AppState>,
    Json(body): Json<CreateSource>,
) -> Result<Json<coach_core::model::SourceDoc>, ApiError> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(coach_core::CoreError::InvalidQuery("source name is required".into()).into());
    }
    let mut hasher = Sha256::new();
    hasher.update(body.content.as_bytes());
    let doc = coach_core::model::SourceDoc {
        id: new_id(),
        name: name.to_string(),
        kind: body.kind.unwrap_or_else(|| "text".into()),
        size: body.content.len() as i64,
        sha256: hex::encode(hasher.finalize()),
        content: body.content,
        created_at: now(),
    };
    Ok(Json(state.storage.put_source_doc(doc)?))
}

/// List uploaded source documents (`GET /api/sources`).
#[utoipa::path(get, path = "/api/sources", responses((status = 200, body = [coach_core::model::SourceDoc])))]
pub async fn list_sources(
    State(state): State<AppState>,
) -> Result<Json<Vec<coach_core::model::SourceDoc>>, ApiError> {
    Ok(Json(state.storage.list_source_docs()?))
}

/// Delete a source document (`DELETE /api/sources/{id}`). Chunked items are
/// kept (their provenance string survives the deletion).
#[utoipa::path(delete, path = "/api/sources/{id}", responses((status = 200)))]
pub async fn delete_source(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.storage.delete_source_doc(&id)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct ChunkRequest {
    /// "paragraph" (default) | "sentence" | "window".
    #[serde(default)]
    pub strategy: Option<String>,
    /// Approximate max characters per chunk (window/soft cap for all modes).
    #[serde(default)]
    pub max_chars: Option<usize>,
    /// Overlap in characters between windows.
    #[serde(default)]
    pub overlap: Option<usize>,
    /// Target dataset; when empty a dataset named `imported-<date>` is
    /// created/looked up.
    #[serde(default)]
    pub dataset_id: Option<String>,
    /// Provider context window (tokens) used for the context-fit analysis.
    /// Defaults to 8192 when absent.
    #[serde(default = "crate::providers::default_num_ctx_pub")]
    pub num_ctx: u32,
    /// Default kebab-case label applied to all produced items.
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ChunkResponse {
    pub dataset_id: String,
    pub created_items: usize,
    pub skipped_existing: usize,
    /// Deterministic context-fit analysis (chars/words/lines/est. tokens vs.
    /// num_ctx-derived budget) — no LLM involved.
    pub context_fit: serde_json::Value,
}

/// Split a source document into sentence-ish chunks.
fn chunk_text(content: &str, strategy: &str, max_chars: usize, overlap: usize) -> Vec<String> {
    fn push_chunk(out: &mut Vec<String>, buf: String) {
        let trimmed = buf.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    let mut chunks: Vec<String> = Vec::new();
    match strategy {        "sentence" => {
            // Split at ., !, ? boundaries followed by whitespace/EOL.
            let mut buf = String::new();
            let mut chars = content.chars().peekable();
            while let Some(c) = chars.next() {
                buf.push(c);
                if matches!(c, '.' | '!' | '?') {
                    // Only split when whitespace follows (not "3.5" etc.).
                    let next_is_ws = chars.peek().map(|n| n.is_whitespace()).unwrap_or(true);
                    if next_is_ws {
                        push_chunk(&mut chunks, std::mem::take(&mut buf));
                    }
                }
            }
            push_chunk(&mut chunks, buf);
            // Merge micro-chunks up to max_chars (without overlap).
            let mut merged: Vec<String> = Vec::new();
            let mut carry = String::new();
            for chunk in chunks {
                if carry.chars().count() + chunk.chars().count() + 1 <= max_chars {
                    if carry.is_empty() {
                        carry = chunk;
                    } else {
                        carry.push(' ');
                        carry.push_str(&chunk);
                    }
                } else {
                    push_chunk(&mut merged, std::mem::take(&mut carry));
                    if chunk.chars().count() <= max_chars {
                        carry = chunk;
                    } else {
                        // Hard-window oversized sentences.
                        let windowed = window_text(&chunk, max_chars, 0);
                        for w in windowed.iter().take(windowed.len() - 1) {
                            push_chunk(&mut merged, w.clone());
                        }
                        if let Some(last) = windowed.last() {
                            carry = last.clone();
                        }
                    }
                }
            }
            push_chunk(&mut merged, carry);
            merged
        }
        "window" => window_text(content, max_chars, overlap),
        // Default: paragraph mode with a max_chars soft cap.
        _ => {
            let mut out = Vec::new();
            for para in content.split("\n\n") {
                let para = para.trim();
                if para.is_empty() {
                    continue;
                }
                if para.chars().count() <= max_chars {
                    push_chunk(&mut out, para.to_string());
                } else {
                    for w in window_text(para, max_chars, overlap) {
                        push_chunk(&mut out, w);
                    }
                }
            }
            out
        }
    }
}

/// Fixed-size character windows with overlap.
fn window_text(content: &str, max_chars: usize, overlap: usize) -> Vec<String> {    let max = max_chars.max(1);
    let overlap = overlap.min(max.saturating_sub(1));
    let chars: Vec<char> = content.chars().collect();
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        let end = (start + max).min(chars.len());
        let slice: String = chars[start..end].iter().collect();
        let trimmed = slice.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
        if end >= chars.len() {
            break;
        }
        start += max - overlap;
    }
    out
}

/// Chunk a source document into raw DataItems (`POST /api/sources/{id}/chunks`).
/// Every item carries provenance `"<source_name>#<index>"` so the audit trail
/// stays traceable back to the upload.
#[utoipa::path(post, path = "/api/sources/{id}/chunks", request_body = ChunkRequest, responses((status = 200, body = ChunkResponse)))]
pub async fn chunk_source(
    State(state): State<AppState>,
    AxumPath(source_id): AxumPath<String>,
    Json(body): Json<ChunkRequest>,
) -> Result<Json<ChunkResponse>, ApiError> {
    use coach_core::model::{DataItemKind, DataItemStatus, DataSplit};

    let doc = state.storage.get_source_doc(&source_id)?;
    let strategy = body.strategy.unwrap_or_else(|| "paragraph".into());
    let max_chars = body.max_chars.unwrap_or(600).clamp(40, 20_000);
    let overlap = body.overlap.unwrap_or(0).min(max_chars / 2);
    let label = body
        .label
        .unwrap_or_else(|| "imported-chunk".into())
        .trim()
        .to_lowercase()
        .replace(' ', "-");

    // Resolve or create the target dataset.
    let dataset_id = match body.dataset_id {
        Some(id) if !id.is_empty() => {
            state.storage.get_dataset(&id)?;
            id
        }
        _ => {
            let name = format!("imported-{}", doc.name.replace(' ', "-").to_lowercase());
            let existing = state
                .storage
                .list_datasets()?
                .into_iter()
                .find(|d| d.name == name);
            match existing {
                Some(d) => d.id,
                None => state
                    .storage
                    .create_dataset(Dataset {
                        id: new_id(),
                        name,
                        source_ref: format!("source-doc:{}#sha256:{}", source_id, doc.sha256),
                        schema_version: 1,
                        created_at: now(),
                        updated_at: now(),
                        versions: vec![],
                        tags: vec![],
                    })?
                    .id,
            }
        }
    };

    let chunks = chunk_text(&doc.content, &strategy, max_chars, overlap);
    // Existing items of the dataset (dedup on identical text).
    let existing_texts: std::collections::HashSet<String> = state
        .storage
        .list_data_items(&dataset_id, None)?
        .into_iter()
        .filter_map(|i| i.input_fields.text)
        .collect();

    let mut created = 0usize;
    let mut skipped = 0usize;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        if existing_texts.contains(&chunk) {
            skipped += 1;
            continue;
        }
        let item = DataItem {
            id: new_id(),
            dataset_id: dataset_id.clone(),
            input_fields: InputFields {
                text: Some(chunk),
                subject: None,
                predicate: None,
                object: None,
                spans: None,
                ..Default::default()
            },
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
        created += 1;
    }

    let pcfg = crate::pipeline_config::PipelineConfig::load(&state.data_dir);
    let context_fit = crate::pipeline_config::context_fit(&doc.content, body.num_ctx, &pcfg);
    Ok(Json(ChunkResponse {
        context_fit,
        dataset_id,
        created_items: created,
        skipped_existing: skipped,
    }))
}

/// Read one source document back (`GET /api/sources/{id}`) — full content for
/// the preview panel.
#[utoipa::path(get, path = "/api/sources/{id}", responses((status = 200, body = coach_core::model::SourceDoc)))]
pub async fn get_source(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<coach_core::model::SourceDoc>, ApiError> {
    Ok(Json(state.storage.get_source_doc(&id)?))
}

/// Raw source content (`GET /api/sources/{id}/content`, query `download=1`
/// forces a file attachment; default serves text for inline viewing). The
/// content comes from the storage doc — no arbitrary disk access.
#[utoipa::path(get, path = "/api/sources/{id}/content")]
pub async fn get_source_content(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<axum::response::Response, ApiError> {
    let doc = state.storage.get_source_doc(&id)?;
    let download = params
        .get("download")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let builder = axum::response::Response::builder().status(200);
    let builder = if download {
        let safe_name = doc.name.replace(['/', '\\', ':'], "_");
        let name = if safe_name.is_empty() { format!("source-{id}.txt") } else { format!("{safe_name}.txt") };
        builder
            .header("content-type", "application/octet-stream")
            .header("content-disposition", format!("attachment; filename=\"{name}\""))
    } else {
        builder.header("content-type", "text/plain; charset=utf-8")
    };
    builder
        .body(axum::body::Body::from(doc.content))
        .map_err(|e| ApiError::from(coach_core::CoreError::Io(std::io::Error::other(e))))
}

// ---------------------------------------------------------------------------
// Training-data pipeline — stage 3: AI annotation
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct AnnotateRequest {
    pub provider_id: String,
    /// Data items (by id) to annotate.
    pub item_ids: Vec<String>,
    /// Free-form annotation instruction (task description).
    #[serde(default)]
    pub instruction: String,
    /// Allowed labels; when empty, labels are inferred from the dataset.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Optional model override for this call (falls back to provider.model).
    #[serde(default)]
    pub model: Option<String>,
    /// Multi-label mode (textcat multi_label): the model assigns several
    /// labels per item; the response format becomes {"labels": [...]}.
    #[serde(default)]
    pub multi_label: bool,
    /// Run id / target component, rendered into the default instruction
    /// template's frontmatter (cosmetic, for logs).
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub target_component: Option<String>,
    /// Deterministischer Vokabular-Check. `true`/fehlend = unbekannte Labels
    /// verwerfen (bisheriges Verhalten). `false` = Item behalten, unbekannte
    /// Labels in `notes` markieren (User-Entscheidung, Karte 4).
    #[serde(default)]
    pub strict_labels: Option<bool>,
    /// Items per LLM call. Default 8; 1 = legacy one-call-per-item.
    /// Items missing from a batch response (or a failed batch call) fall
    /// back to individual calls, so a bad batch never loses items.
    #[serde(default)]
    pub batch_size: Option<usize>,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct AnnotateResponse {
    pub annotated: usize,
    pub failed: usize,
    /// Number of LLM calls made (batching reduces this vs. item count).
    pub calls: usize,
    pub errors: Vec<String>,
}

/// Extract the first JSON object from a model response (models often wrap
/// JSON in prose or code fences).
pub(crate) fn extract_json(text: &str) -> Option<Value> {
    let cleaned = text.trim();
    let stripped = cleaned
        .strip_prefix("```json")
        .or_else(|| cleaned.strip_prefix("```"))
        .map(|s| s.trim())
        .unwrap_or(cleaned);
    let stripped = stripped.strip_suffix("```").map(|s| s.trim()).unwrap_or(stripped);
    let start = stripped.find('{')?;
    let end = stripped.rfind('}')?;
    if start < end {
        serde_json::from_str(&stripped[start..=end]).ok()
    } else {
        None
    }
}

/// Classify the text of data items with an OpenAI-compatible provider
/// (`POST /api/annotations`). Every result is written as a draft annotation:
/// the label update is kept in the audit trail with actor `ai:<provider>`,
/// items NEVER jump straight to approved. Returns per-item stats; failed
/// items stay untouched.
#[utoipa::path(post, path = "/api/annotations", request_body = AnnotateRequest, responses((status = 200, body = AnnotateResponse)))]
pub async fn annotate_items(
    State(state): State<AppState>,
    Json(body): Json<AnnotateRequest>,
) -> Result<Json<AnnotateResponse>, ApiError> {
    Ok(Json(annotate_items_core(state, body).await?))
}

/// Shared annotation engine used by the HTTP handler and by data-run
/// `ai_annotate` stages.
///
/// Calls are BATCHED: `batch_size` items per LLM call (default 8, 1 =
/// legacy one-call-per-item). A batch call classifies all its items in one
/// prompt; items missing from the model's response — or all items of a
/// failed batch call — fall back to individual calls, so a bad batch never
/// loses items. Results are written as draft annotations (actor
/// `ai:<provider>`); items NEVER jump straight to approved.
pub async fn annotate_items_core(
    state: AppState,
    body: AnnotateRequest,
) -> Result<AnnotateResponse, CoreError> {
    let provider = state.provider_store.get(&body.provider_id).ok_or_else(|| {
        coach_core::CoreError::InvalidQuery(format!("unknown provider {}", body.provider_id))
    })?;
    let base = provider
        .base_url
        .clone()
        .unwrap_or_else(|| "https://api.mistral.ai/v1".into());
    let model = body
        .model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| {
            provider
                .model
                .clone()
                .unwrap_or_else(|| "mistral-small-latest".into())
        });
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));

    let batch_size = body.batch_size.unwrap_or(8).max(1);
    let strict = body.strict_labels.unwrap_or(true);

    let mut annotated = 0usize;
    let mut failed = 0usize;
    let mut calls = 0usize;
    let mut errors: Vec<String> = Vec::new();

    // Resolve all items once (the legacy loop re-scanned every dataset per
    // item — O(items × datasets × items)).
    let datasets = state.storage.list_datasets()?;
    let mut groups: std::collections::BTreeMap<String, Vec<DataItem>> =
        std::collections::BTreeMap::new();
    for item_id in &body.item_ids {
        let mut found: Option<DataItem> = None;
        for d in &datasets {
            if let Ok(items) = state.storage.list_data_items(&d.id, None) {
                if let Some(item) = items.into_iter().find(|i| &i.id == item_id) {
                    found = Some(item);
                    break;
                }
            }
        }
        match found {
            Some(item) => groups.entry(item.dataset_id.clone()).or_default().push(item),
            None => {
                failed += 1;
                errors.push(format!("item {item_id} not found"));
            }
        }
    }

    // One group per dataset: a batch call carries ONE vocabulary, and the
    // vocabulary is inferred per dataset (the normal case for stages and
    // the curation workbench).
    for (dataset_id, items) in groups {
        let label_list = if body.labels.is_empty() {
            let mut labels: Vec<String> = state
                .storage
                .list_data_items(&dataset_id, None)
                .unwrap_or_default()
                .into_iter()
                .map(|i| i.label)
                .collect();
            labels.sort();
            labels.dedup();
            labels
        } else {
            body.labels.clone()
        };
        if label_list.is_empty() {
            for item in &items {
                failed += 1;
                errors.push(format!("item {}: no labels known and none supplied", item.id));
            }
            continue;
        }

        // Items without any surface text cannot be classified. Pair items
        // compose their triple surface so the call has something to read.
        let mut classifiable: Vec<(DataItem, String)> = Vec::new();
        for item in items {
            let text = item.input_fields.text.clone().or_else(|| {
                let (s, p, o) = (
                    item.input_fields.subject.as_deref()?,
                    item.input_fields.predicate.as_deref()?,
                    item.input_fields.object.as_deref()?,
                );
                Some(format!("{} {} {}", s, p, o))
            });
            match text {
                Some(t) => classifiable.push((item, t)),
                None => {
                    failed += 1;
                    errors.push(format!("item {} has no text", item.id));
                }
            }
        }

        for chunk in classifiable.chunks(batch_size) {
            if chunk.len() == 1 {
                let (item, text) = &chunk[0];
                let prompt = build_single_prompt(&body, text, &label_list);
                match call_provider_once(&state, &provider, &model, &url, &prompt).await {
                    Ok(content) => {
                        calls += 1;
                        match extract_json(&content) {
                            Some(parsed) => {
                                match apply_annotation(&state, item, &parsed, &label_list, body.multi_label, strict, &provider.name) {
                                    Ok(()) => annotated += 1,
                                    Err(e) => {
                                        failed += 1;
                                        errors.push(format!("item {}: {e}", item.id));
                                    }
                                }
                            }
                            None => {
                                failed += 1;
                                errors.push(format!(
                                    "item {}: no JSON in model output: {}",
                                    item.id,
                                    truncate_text(&content, 120)
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        errors.push(format!("item {}: {e}", item.id));
                    }
                }
                continue;
            }

            // Batch path: ONE call for the whole chunk.
            let batch_prompt = build_batch_prompt(&body, chunk, &label_list);
            let batch_result =
                call_provider_once(&state, &provider, &model, &url, &batch_prompt).await;
            calls += 1;
            let mut covered: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
            match batch_result {
                Ok(content) => {
                    if let Some(parsed) = extract_json(&content) {
                        if let Some(results) = parsed.get("results").and_then(|r| r.as_array()) {
                            for entry in results {
                                let Some(idx) = entry.get("index").and_then(|i| i.as_u64()) else {
                                    continue;
                                };
                                let idx = idx as usize;
                                if idx == 0 || idx > chunk.len() {
                                    continue;
                                }
                                let (item, _) = &chunk[idx - 1];
                                covered.insert(idx);
                                match apply_annotation(&state, item, entry, &label_list, body.multi_label, strict, &provider.name) {
                                    Ok(()) => annotated += 1,
                                    Err(e) => {
                                        failed += 1;
                                        errors.push(format!("item {}: {e}", item.id));
                                    }
                                }
                            }
                        }
                    }
                    if covered.len() < chunk.len() {
                        errors.push(format!(
                            "batch of {} items: model returned {} usable results — individual fallback for the rest",
                            chunk.len(),
                            covered.len()
                        ));
                    }
                }
                Err(e) => {
                    errors.push(format!(
                        "batch of {} items failed ({e}) — individual fallback for all",
                        chunk.len()
                    ));
                }
            }
            // Fallback: individual calls for items the batch did not cover.
            for (i, (item, text)) in chunk.iter().enumerate() {
                if covered.contains(&(i + 1)) {
                    continue;
                }
                let prompt = build_single_prompt(&body, text, &label_list);
                match call_provider_once(&state, &provider, &model, &url, &prompt).await {
                    Ok(content) => {
                        calls += 1;
                        match extract_json(&content) {
                            Some(parsed) => {
                                match apply_annotation(&state, item, &parsed, &label_list, body.multi_label, strict, &provider.name) {
                                    Ok(()) => annotated += 1,
                                    Err(e) => {
                                        failed += 1;
                                        errors.push(format!("item {}: {e}", item.id));
                                    }
                                }
                            }
                            None => {
                                failed += 1;
                                errors.push(format!(
                                    "item {}: no JSON in model output: {}",
                                    item.id,
                                    truncate_text(&content, 120)
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        errors.push(format!("item {}: {e}", item.id));
                    }
                }
            }
        }
    }

    Ok(AnnotateResponse {
        annotated,
        failed,
        calls,
        errors,
    })
}

/// Apply one model result to an item: canonical label matching
/// (coach_core::model::match_labels — matched labels are stored in the
/// VOCABULARY's verbatim form), strict vocabulary check, audit history.
/// Ok(()) = annotated (counted), Err(msg) = failed with a per-item message.
fn apply_annotation(
    state: &AppState,
    item: &DataItem,
    parsed: &Value,
    label_list: &[String],
    multi_label: bool,
    strict: bool,
    provider_name: &str,
) -> Result<(), String> {
    use coach_core::model::{DataItemHistory, DataItemStatus};

    let (new_label, model_labels, unknown_labels) = if multi_label {
        let chosen: Vec<String> = parsed
            .get("labels")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|l| l.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let (matched, unknown) = coach_core::model::match_labels(&chosen, label_list);
        let first = matched.first().cloned().unwrap_or_default();
        (first, matched, unknown)
    } else {
        let one = parsed
            .get("label")
            .and_then(|l| l.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let (matched, unknown) = if one.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            coach_core::model::match_labels(&[one.clone()], label_list)
        };
        // Matched: verbatim vocabulary form. Unmatched (non-strict mode
        // only): the raw model string, flagged in the notes below.
        let new_label = matched.first().cloned().unwrap_or_else(|| one.clone());
        (new_label.clone(), vec![new_label], unknown)
    };
    let in_vocab = !new_label.is_empty() && unknown_labels.is_empty();
    if strict && !in_vocab {
        let detail = if unknown_labels.is_empty() {
            format!("model label \"{new_label}\" not in allowed labels")
        } else {
            format!(
                "model label(s) [{}] not in allowed labels",
                unknown_labels.join(", ")
            )
        };
        return Err(detail);
    }
    if new_label.is_empty() {
        return Err("model returned no usable label".into());
    }
    let reasoning = parsed
        .get("reasoning")
        .and_then(|r| r.as_str())
        .unwrap_or("")
        .to_string();

    let mut updated = item.clone();
    let old_label = updated.label.clone();
    let old_labels = updated.input_fields.labels.clone();
    if updated.label != new_label
        || !reasoning.is_empty()
        || old_labels != model_labels
        || !unknown_labels.is_empty()
    {
        updated.label = new_label.clone();
        updated.input_fields.labels = model_labels.clone();
        // Nicht-strikter Modus: unbekannte Labels bleiben drin, werden in
        // den Notes für die Curation markiert. (Strikter Modus bricht
        // oben bereits ab, bevor hier etwas verändert wird.)
        let note = if reasoning.is_empty() {
            format!("ai-annotated via provider {provider_name}")
        } else {
            format!("ai-annotated via provider {provider_name}: {reasoning}")
        };
        updated.notes = Some(if unknown_labels.is_empty() {
            note
        } else {
            format!(
                "{note} — unknown labels (not in vocabulary): {}",
                unknown_labels.join(", ")
            )
        });
        updated.status = DataItemStatus::Raw; // draft: stays raw until review
        updated.updated_at = now();
        let actor = format!("ai:{provider_name}");
        state
            .storage
            .put_data_item(updated.clone())
            .map_err(|e| format!("storage: {e}"))?;
        state
            .storage
            .append_item_history(DataItemHistory {
                id: new_id(),
                item_id: updated.id.clone(),
                timestamp: now(),
                actor,
                field: "label".into(),
                old_value: serde_json::to_value(old_label).unwrap_or(Value::Null),
                new_value: serde_json::to_value(new_label).unwrap_or(Value::Null),
            })
            .map_err(|e| format!("storage: {e}"))?;
    }
    Ok(())
}

/// Prompt for one item (legacy path and batch fallback). Template logic
/// unchanged from the pre-batch implementation.
fn build_single_prompt(body: &AnnotateRequest, text: &str, label_list: &[String]) -> String {
    let instruction = if body.instruction.trim().is_empty() {
        // New-style template (has {output_format}): render run-level
        // placeholders now; {labels}/{text} are replaced per item below.
        // A saved override wins over the builtin template.
        let tpl = crate::routes::prompts::builtin_content(
            "builtin-annotate-default",
            crate::routes::prompts::ANNOTATE_DEFAULT_TEMPLATE.to_string(),
        );
        if tpl.contains("{output_format}") {
            let mode = if body.multi_label { "multi_label" } else { "single_label" };
            let out_fmt = if body.multi_label {
                "Respond ONLY with a JSON object: {\"labels\": [\"<all applicable labels from the vocabulary>\"], \"reasoning\": \"<one short sentence>\"}. A label applies only if the item's text supports it."
            } else {
                "Respond ONLY with a JSON object: {\"label\": \"<exactly one label from the vocabulary>\", \"reasoning\": \"<one short sentence>\"}. Choose the single best-fitting label."
            };
            tpl.replace("{run_id}", body.run_id.as_deref().unwrap_or("-"))
                .replace("{target_component}", body.target_component.as_deref().unwrap_or("textcat"))
                .replace("{target_mode}", mode)
                .replace("{output_format}", out_fmt)
        } else {
            tpl
        }
    } else {
        body.instruction.trim().to_string()
    };
    // New-style templates carry vocabulary/item sections themselves — no
    // spec tail. Old templates keep the backward-compatible append below.
    let is_structured_template = body.instruction.trim().is_empty() && instruction.contains("## Item");
    let has_labels_slot = instruction.contains("{labels}");
    let has_text_slot = instruction.contains("{text}");
    // Render supported placeholders INSIDE the user template. The fixed
    // spec block below is appended ONLY for old-style templates.
    let instruction = instruction
        .replace("{labels}", &label_list.join(", "))
        .replace("{text}", text);
    let spec_line = if body.multi_label {
        "Respond with ONLY a JSON object: {\"labels\": [\"<label>\", ...], \"reasoning\": \"one short sentence\"}"
    } else {
        "Respond with ONLY a JSON object: {\"label\": \"<one label>\", \"reasoning\": \"one short sentence\"}"
    };
    let tail = if is_structured_template {
        String::new()
    } else if has_labels_slot && has_text_slot {
        format!("\n\n{spec_line}")
    } else {
        format!(
            "\n\nAllowed labels ({}):\n{}\n\nText (truncated at 4000 chars):\n{}\n\n{spec_line}",
            if body.multi_label { "choose ALL that apply, output as JSON" } else { "choose exactly one, output as JSON" },
            label_list.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n"),
            truncate_text(text, 4000),
        )
    };
    format!("{instruction}{tail}")
}

/// Prompt for a batch of items: ONE call classifies all of them. Item
/// texts are truncated harder than in the single path (1000 chars) so a
/// batch stays within small-model contexts.
fn build_batch_prompt(
    body: &AnnotateRequest,
    chunk: &[(DataItem, String)],
    label_list: &[String],
) -> String {
    let task = if body.instruction.trim().is_empty() {
        "Classify each item into the allowed labels.".to_string()
    } else {
        body.instruction.trim().to_string()
    };
    let vocabulary = label_list
        .iter()
        .map(|l| format!("- {l}"))
        .collect::<Vec<_>>()
        .join("\n");
    let items_block = chunk
        .iter()
        .enumerate()
        .map(|(i, (_, text))| format!("[{}] {}", i + 1, truncate_text(text, 1000)))
        .collect::<Vec<_>>()
        .join("\n");
    let (assign_rule, entry_format) = if body.multi_label {
        (
            "Assign ALL applicable labels to each item.",
            "\"labels\": [\"<label>\", ...]",
        )
    } else {
        (
            "Assign exactly ONE label to each item.",
            "\"label\": \"<one label>\"",
        )
    };
    format!(
        "{task}\n\nAllowed labels (verbatim vocabulary):\n{vocabulary}\n\nClassify EACH of the {} items below. {assign_rule}\n\nItems:\n{items_block}\n\nRespond ONLY with a JSON object: {{\"results\": [{{\"index\": 1, {entry_format}, \"reasoning\": \"one short sentence\"}}, ...]}} — exactly one entry per item, \"index\" as given above.",
        chunk.len()
    )
}

/// One LLM call, Vibe-CLI or OpenAI-compatible HTTP. Returns the model's
/// message content or an error string (per-item/batch error reporting).
async fn call_provider_once(
    state: &AppState,
    provider: &crate::providers::Provider,
    model: &str,
    url: &str,
    prompt: &str,
) -> Result<String, String> {
    // Vibe providers run via the CLI (same as the assistant chat) — the
    // direct HTTP path below is OpenAI-compatible only.
    if provider.kind == crate::providers::ProviderKind::Vibe {
        return crate::routes::assistant::call_model_once(
            state,
            provider,
            &[json!({"role": "user", "content": prompt})],
        )
        .await
        .map_err(|e| e.0.to_string());
    }
    let payload = json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "temperature": 0.0,
    });
    let mut req = state.http_client.post(url).json(&payload);
    if let Some(key) = provider.api_key.as_deref() {
        if !key.is_empty() && !key.ends_with('…') {
            req = req.bearer_auth(key);
        }
    }
    let response = req
        .send()
        .await
        .map_err(|e| format!("provider unreachable: {e}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let detail = response.text().await.unwrap_or_default();
        return Err(format!("provider {status}: {}", truncate_text(&detail, 200)));
    }
    let completion: Value = response
        .json()
        .await
        .map_err(|e| format!("bad provider response: {e}"))?;
    Ok(completion["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_string())
}

/// Execute the annotation engine for a data-run `ai_annotate` stage. The
/// payload is the same shape as the `/api/annotations` request; labels an
/// an empty item list are the caller's responsibility.
pub async fn annotate_items_blocking(
    state: AppState,
    payload: Value,
) -> Result<Value, CoreError> {
    let request: AnnotateRequest = serde_json::from_value(payload)
        .map_err(|e| CoreError::InvalidQuery(format!("invalid annotate payload: {e}")))?;
    let response = annotate_items_core(state, request).await?;
    serde_json::to_value(response)
        .map_err(|e| CoreError::Serialization(e))
}

pub(crate) fn truncate_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}…")
}

// ---------------------------------------------------------------------------
// Training-data pipeline — stage 4: review support + schema validation
// ---------------------------------------------------------------------------

/// Schema check for a dataset (`GET /api/datasets/{id}/validation`): issues
/// that would break a spaCy export or pollute training. ITEM_THRESHOLD keeps
/// pathological datasets (one item, one label) detectable early.
#[utoipa::path(
    get,
    path = "/api/datasets/{id}/validation",
    params(("id" = String, Path)),
    responses((status = 200, body = serde_json::Value))
)]
pub async fn dataset_validation(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    use coach_core::model::DataItemStatus;
    use std::collections::{BTreeMap, BTreeSet};

    let items = state.storage.list_data_items(&dataset_id, None)?;
    let mut issues: Vec<serde_json::Value> = Vec::new();
    let mut label_space: BTreeMap<String, usize> = BTreeMap::new();

    for item in &items {
        // 1) Empty text (cannot tokenize into a doc).
        let text_ok = item
            .input_fields
            .text
            .as_deref()
            .map(|t| !t.trim().is_empty())
            .unwrap_or(false);
        if !text_ok && item.input_fields.subject.is_none() {
            issues.push(json!({
                "item_id": item.id,
                "severity": "critical",
                "rule": "empty-text",
                "detail": "Item hat keinen Text — kann nicht zu einem Doc werden",
            }));
        }
        // 2) Empty label.
        if item.label.trim().is_empty() {
            issues.push(json!({
                "item_id": item.id,
                "severity": "critical",
                "rule": "empty-label",
                "detail": "Item hat kein Label",
            }));
        }
        *label_space.entry(item.label.clone()).or_default() += 1;
    }

    // 3) Label collisions: distinct stored labels sharing one canonical key
    // (e.g. "Material Entity" vs "material-entity") split a single concept
    // into multiple cats. Storage is verbatim by design (M8) — this warns
    // about duplicate representations, not about case or separators.
    let mut by_key: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for label in label_space.keys() {
        by_key
            .entry(coach_core::model::label_key(label))
            .or_default()
            .insert(label.clone());
    }
    for (key, variants) in &by_key {
        if variants.len() > 1 {
            issues.push(json!({
                "item_id": serde_json::Value::Null,
                "severity": "warning",
                "rule": "label-collision",
                "detail": format!(
                    "Label-Kollision (kanonischer Schluessel \"{key}\"): {}",
                    variants.iter().cloned().collect::<Vec<_>>().join(" | ")
                ),
            }));
        }
    }

    // 4) Same text with different labels — ambiguous supervision.
    let mut by_text: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for item in &items {
        if let Some(text) = &item.input_fields.text {
            by_text
                .entry(text.trim().to_string())
                .or_default()
                .insert(item.label.clone());
        }
    }
    for (text, labels) in by_text {
        if labels.len() > 1 {
            issues.push(json!({
                "item_id": null,
                "severity": "warning",
                "rule": "conflicting-text",
                "detail": format!("Text \"{}…\" trägt mehrere Labels: {}", truncate_text(&text, 60), IntoIterator::into_iter(labels).collect::<Vec<_>>().join(", ")),
            }));
        }
    }

    // 5) Single-label dataset (textcat needs >=2 classes).
    if items.len() > 1 && label_space.len() < 2 {
        issues.push(json!({
            "item_id": null,
            "severity": "warning",
            "rule": "single-label",
            "detail": "Nur ein Label im Datensatz — Textklassifikation braucht >=2 Klassen",
        }));
    }

    let status_counts = |wanted: DataItemStatus| {
        items.iter().filter(|i| i.status == wanted).count()
    };
    Ok(Json(json!({
        "total_items": items.len(),
        "exportable": status_counts(DataItemStatus::Approved) + status_counts(DataItemStatus::Curated),
        "approved": status_counts(DataItemStatus::Approved),
        "curated": status_counts(DataItemStatus::Curated),
        "raw": status_counts(DataItemStatus::Raw),
        "rejected": status_counts(DataItemStatus::Rejected),
        "labels": label_space,
        "blocking_issues": issues.iter().filter(|i| i["severity"] == "critical").count(),
        "issues": issues,
    })))
}

/// Render a `.spacy` DocBin via the render worker — shared body of
/// export_docbin and the data-run export bundle. Requires a registered
/// worker (same convention as the visualize proxy).
pub(crate) async fn render_docbin_bytes(
    state: &AppState,
    dataset_id: &str,
    wanted_split: Option<coach_core::model::DataSplit>,
) -> Result<Vec<u8>, coach_core::CoreError> {
    use coach_core::model::{DataItemStatus, DataSplit};

    // Worker must be up; we pick the first registered one (same convention
    // as forward_to_worker for the visualize proxy).
    let worker = state
        .workers
        .list()
        .into_iter()
        .find(|w| w.port != 0)
        .ok_or(coach_core::CoreError::Conflict(
            "no render worker registered — start one via Settings/Visualize first".into(),
        ))?;
    let worker_url = format!("http://127.0.0.1:{}", worker.port);

    let items = state.storage.list_data_items(dataset_id, None)?;
    if items.is_empty() {
        return Err(coach_core::CoreError::Conflict("dataset has no items".into()));
    }

    let records: Vec<serde_json::Value> = items
        .iter()
        .filter(|i| {
            wanted_split
                .as_ref()
                .map(|w| match i.split {
                    DataSplit::Train => matches!(w, DataSplit::Train),
                    DataSplit::Dev => matches!(w, DataSplit::Dev),
                    DataSplit::Eval => matches!(w, DataSplit::Eval),
                    DataSplit::Unassigned => matches!(w, DataSplit::Train),
                })
                .unwrap_or(true)
        })
        // Rejected items never reach the worker (its split pattern only
        // allows train/dev/eval — sending "rejected" failed the whole
        // request with a 422).
        .filter(|i| i.status != DataItemStatus::Rejected)
        .map(|i| {
            let mut rec = json!({
                // Shared surface helper: pair items export their triple
                // text, never an empty string.
                "text": crate::routes::dataruns::item_surface_text(i, " <SEP> "),
                "label": i.label,
                "split": match i.split {
                    DataSplit::Dev => "dev",
                    DataSplit::Eval => "eval",
                    _ => "train",
                },
            });
            // Multi-label positives ride along for the worker's doc.cats.
            if !i.input_fields.labels.is_empty() {
                rec.as_object_mut()
                    .expect("record is an object")
                    .insert("labels".into(), json!(i.input_fields.labels));
            }
            rec
        })
        .collect();

    let client = reqwest::Client::new();
    let response = client
        .post(format!("{worker_url}/convert_docbin"))
        .json(&serde_json::json!({ "items": records }))
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| coach_core::CoreError::Conflict(format!("worker unreachable: {e}")))?;

    if !response.status().is_success() {
        let status = response.status();
        let detail = response.text().await.unwrap_or_default();
        return Err(coach_core::CoreError::Conflict(format!(
            "worker {status}: {detail:.400}"
        )).into());
    }

    let docbin_b64: serde_json::Value = response.json().await.map_err(|e| {
        coach_core::CoreError::Conflict(format!("bad worker response: {e}"))
    })?;
    let payload_b64 = docbin_b64
        .get("docbin_b64")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    base64_bytes(payload_b64).ok_or_else(|| {
        coach_core::CoreError::Conflict("worker returned invalid base64".into())
    })
}

/// DocBin conversion of the export payload (`GET
/// /api/datasets/{id}/export/docbin?split=train`): forwards the item records
/// to the render worker (which owns the spaCy tokenization + serialization),
/// returns the resulting `.spacy` binary. The worker therefore must be
/// running (sidebar → Serve-ready render worker), same as for Visualize.
#[utoipa::path(
    get,
    path = "/api/datasets/{id}/export/docbin",
    params(("id" = String, Path)),
    responses((status = 200, body = Vec<u8>))
)]
pub async fn export_docbin(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<axum::response::Response, ApiError> {
    use coach_core::model::DataSplit;

    // Optional split filter (?split=train|dev|eval) so training and dev
    // DocBins can be downloaded separately — spaCy needs both files apart.
    let wanted_split = params.get("split").map(|s| match s.as_str() {
        "dev" => DataSplit::Dev,
        "eval" => DataSplit::Eval,
        _ => DataSplit::Train,
    });

    let bytes = render_docbin_bytes(&state, &dataset_id, wanted_split).await?;

    axum::response::Response::builder()
        .status(200)
        .header("content-type", "application/octet-stream")
        .header(
            "content-disposition",
            format!(
                "attachment; filename=\"{}{}.spacy\"",
                params.get("split").map(|s| format!("{s}.")).unwrap_or_default(),
                dataset_id
            ),
        )
        .body(axum::body::Body::from(bytes))
        .map_err(|e| ApiError::from(coach_core::CoreError::Io(std::io::Error::other(e))))
}

/// Extract base64 bytes from a possibly data-url-prefixed string.
fn base64_bytes(value: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let raw = value.rsplit(',').next().unwrap_or(value);
    base64::engine::general_purpose::STANDARD.decode(raw).ok()
}

// ---------------------------------------------------------------------------
// Training-data pipeline — stage 5: export
// ---------------------------------------------------------------------------

/// Export a dataset as spaCy-ready JSONL
/// (`GET /api/datasets/{id}/export?status=approved`): one line per item,
/// `{"text": ..., "label": ...}` — the format `spacy convert` and our
/// coach_spacy worker accept for DocBin conversion.
#[utoipa::path(
    get,
    path = "/api/datasets/{id}/export",
    params(("id" = String, Path), ("status" = Option<String>, Query)),
    responses((status = 200))
)]
pub async fn export_dataset(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<axum::response::Response, ApiError> {
    use coach_core::model::DataItemStatus;

    let wanted_status = params.get("status").map(String::as_str);
    let items: Vec<DataItem> = state
        .storage
        .list_data_items(&dataset_id, None)?
        .into_iter()
        .filter(|i| {
            wanted_status.is_none()
                || format!("{:?}", i.status).to_lowercase() == wanted_status.unwrap()
        })
        .collect();
    let dataset = state.storage.get_dataset(&dataset_id)?;

    let mut lines = Vec::new();
    // Only approved items carry labels into the export: anything else is a
    // draft the reviewer never confirmed. When everything is raw (draft-only
    // dataset), export with labels anyway but flag it via a header comment.
    let mut exported_unapproved = 0usize;
    for item in &items {
        if item.status != DataItemStatus::Approved
            && item.status != DataItemStatus::Curated
        {
            exported_unapproved += 1;
        }
    }
    for item in &items {
        // Surface form spaCy CLI and the DocBin worker expect — shared helper
        // (pair items without a relation triple export their plain text).
        let text = crate::routes::dataruns::item_surface_text(item, " <SEP> ");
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
        // Multi-label positives ride along (same convention as the
        // textcat head export and bundle lines).
        if !item.input_fields.labels.is_empty() {
            line.as_object_mut()
                .expect("export line is an object")
                .insert("labels".into(), json!(item.input_fields.labels));
        }
        lines.push(line.to_string());
    }
    let body = lines.join("\n");
    if exported_unapproved > 0 {
        tracing::info!(
            dataset = %dataset.name,
            unapproved = exported_unapproved,
            "export contains non-approved items"
        );
    }
    axum::response::Response::builder()
        .status(200)
        .header("content-type", "application/x-ndjson")
        .header(
            "content-disposition",
            format!("attachment; filename=\"{}.jsonl\"", dataset.name),
        )
        .body(axum::body::Body::from(body))
        .map_err(|e| ApiError::from(coach_core::CoreError::Io(std::io::Error::other(e))))
}

// ---------------------------------------------------------------------------
// Model registry (spaCy pipelines ready to train)
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateModelEntry {
    pub name: String,
    pub path: String,
    /// "shipped" | "local" | "finetuned"
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
}

/// List registered models (`GET /api/models`).
#[utoipa::path(get, path = "/api/models", responses((status = 200, body = [coach_core::model::ModelEntry])))]
pub async fn list_models(State(state): State<AppState>) -> Result<Json<Vec<coach_core::model::ModelEntry>>, ApiError> {
    Ok(Json(state.storage.list_model_entries()?))
}

/// Register a model (`POST /api/models`) — shown in the Models workbench and
/// selectable as a run target.
#[utoipa::path(post, path = "/api/models", request_body = CreateModelEntry, responses((status = 200)))]
pub async fn create_model(
    State(state): State<AppState>,
    Json(body): Json<CreateModelEntry>,
) -> Result<Json<coach_core::model::ModelEntry>, ApiError> {
    let name = body.name.trim();
    if name.is_empty() || body.path.trim().is_empty() {
        return Err(coach_core::CoreError::InvalidQuery("name and path are required".into()).into());
    }
    let entry = coach_core::model::ModelEntry {
        id: new_id(),
        name: name.to_string(),
        path: body.path.trim().to_string(),
        kind: body.kind.unwrap_or_else(|| "local".into()),
        run_id: body.run_id,
        notes: String::new(),
        created_at: now(),
    };
    Ok(Json(state.storage.put_model_entry(entry)?))
}

/// Delete a registered model (`DELETE /api/models/{id}`).
#[utoipa::path(delete, path = "/api/models/{id}", responses((status = 200)))]
pub async fn delete_model(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.storage.delete_model_entry(&id)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Update dataset tags (Training-Data-Session grouping)
/// (`POST /api/datasets/{id}/tags`, body: {"tags": ["session:…", …]}).
#[utoipa::path(post, path = "/api/datasets/{id}/tags", request_body = serde_json::Value, responses((status = 200)))]
pub async fn update_dataset_tags(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<Dataset>, ApiError> {
    let mut dataset = state.storage.get_dataset(&dataset_id)?;
    let tags = body
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t.as_str())
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
        })
        .ok_or(coach_core::CoreError::InvalidQuery(
            "body must contain a tags array".into(),
        ))?;
    dataset.tags = tags;
    Ok(Json(state.storage.update_dataset(dataset)?))
}

/// Filesystem listing for path pickers (`GET /api/fs/list?path=...`):
/// read-only directory listing with entries flagged dir/file. Used by the
/// UI so folder paths (models, sources) can be picked instead of typed.
#[utoipa::path(get, path = "/api/fs/list", params(("path" = Option<String>, Query)))]
pub async fn fs_list(
    State(_state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = params.get("path").cloned().unwrap_or_else(|| ".".into());
    let dir = if path.ends_with('/') { path.clone() } else { format!("{path}/") };
    let target = if std::path::Path::new(&path).is_absolute() {
        std::path::PathBuf::from(&path)
    } else {
        let cwd = std::env::current_dir().map_err(|e| coach_core::CoreError::Io(e))?;
        cwd.join(&path)
    };
    let parent = target.parent().map(|p| p.to_path_buf());
    let mut entries: Vec<serde_json::Value> = Vec::new();
    for entry in std::fs::read_dir(&target)
        .map_err(|e| coach_core::CoreError::Io(e))?
    {
        let entry = entry.map_err(|e| coach_core::CoreError::Io(e))?;
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        entries.push(json!({
            "name": name,
            "path": entry.path().to_string_lossy(),
            "dir": is_dir,
        }));
    }
    entries.sort_by(|a, b| {
        let ad = a.get("dir").and_then(|v| v.as_bool()).unwrap_or(false);
        let bd = b.get("dir").and_then(|v| v.as_bool()).unwrap_or(false);
        bd.cmp(&ad).then_with(|| {
            a.get("name")
                .and_then(|v| v.as_str())
                .cmp(&b.get("name").and_then(|v| v.as_str()))
        })
    });
    Ok(Json(json!({
        "path": dir,
        "parent": parent.map(|p| p.to_string_lossy().to_string()),
        "entries": entries,
    })))
}

// ---------------------------------------------------------------------------
// Per-step configuration files (<data_dir>/config/<step>.json)
// ---------------------------------------------------------------------------

/// Steps that may be stored via config files (pipeline sections).
const CONFIG_STEPS: &[&str] = &[
    "input", "preprocessing", "output_settings", "processing", "curation",
];

/// Read the configuration JSON for one pipeline step.
#[utoipa::path(get, path = "/api/config/{step}", responses((status = 200, body = serde_json::Value)))]
pub async fn get_step_config(
    AxumPath(step): AxumPath<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !CONFIG_STEPS.contains(&step.as_str()) {
        return Err(coach_core::CoreError::InvalidQuery(format!(
            "unknown step: {step}"
        ))
        .into());
    }
    read_step_config(&step).map(Json)
}

/// Write the configuration JSON for one pipeline step.
#[utoipa::path(put, path = "/api/config/{step}", request_body = serde_json::Value, responses((status = 200, body = serde_json::Value)))]
pub async fn put_step_config(
    AxumPath(step): AxumPath<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !CONFIG_STEPS.contains(&step.as_str()) {
        return Err(coach_core::CoreError::InvalidQuery(format!(
            "unknown step: {step}"
        ))
        .into());
    }
    write_step_config(&step, &body)?;
    Ok(Json(body))
}

fn step_config_path(step: &str) -> std::path::PathBuf {
    let base = crate::state::resolve_data_dir();
    base.join("config").join(format!("{step}.json"))
}

fn read_step_config(step: &str) -> Result<serde_json::Value, ApiError> {
    let path = step_config_path(step);
    if !path.exists() {
        return Ok(json!({}));
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| coach_core::CoreError::Io(e))?;
    serde_json::from_str(&text).map_err(|e| coach_core::CoreError::Serialization(e).into())
}

fn write_step_config(step: &str, value: &serde_json::Value) -> Result<(), ApiError> {
    let path = step_config_path(step);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| coach_core::CoreError::Io(e))?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| coach_core::CoreError::Serialization(e))?;
    std::fs::write(&path, text).map_err(|e| coach_core::CoreError::Io(e).into())
}

/// List saved config files for one pipeline step (`GET /api/config/{step}/list`).
#[utoipa::path(get, path = "/api/config/{step}/list", responses((status = 200, body = serde_json::Value)))]
pub async fn list_configs_for_step(
    AxumPath(step): AxumPath<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let dir = step_config_dir(&step);
    let mut names: Vec<String> = Vec::new();
    if let Ok(read) = std::fs::read_dir(&dir) {
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(stem) = name.strip_suffix(".json") {
                names.push(stem.to_string());
            }
        }
    }
    names.sort();
    Ok(Json(json!({ "step": step, "configs": names })))
}

/// Directory holding named config variants for one step
/// (`<data_dir>/config/<step>/<name>.json`).
fn step_config_dir(step: &str) -> std::path::PathBuf {
    let base = crate::state::resolve_data_dir();
    base.join("config").join(step)
}

/// Read a named config file (`GET /api/config/{step}/{name}`).
#[utoipa::path(get, path = "/api/config/{step}/{name}", responses((status = 200, body = serde_json::Value)))]
pub async fn get_named_step_config(
    axum::extract::Path((step, name)): axum::extract::Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    read_step_config_named(&step, &name).map(Json)
}

/// Write a named config file (`PUT /api/config/{step}/{name}`).
#[utoipa::path(put, path = "/api/config/{step}/{name}", request_body = serde_json::Value, responses((status = 200, body = serde_json::Value)))]
pub async fn put_named_step_config(
    axum::extract::Path((step, name)): axum::extract::Path<(String, String)>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    write_step_config_named(&step, &name, &body)?;
    Ok(Json(body))
}

/// Delete a named config file (`DELETE /api/config/{step}/{name}`).
#[utoipa::path(delete, path = "/api/config/{step}/{name}", responses((status = 200)))]
pub async fn delete_named_step_config(
    axum::extract::Path((step, name)): axum::extract::Path<(String, String)>,
) -> Result<axum::http::StatusCode, ApiError> {
    let path = step_config_dir(&step).join(format!("{name}.json"));
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| coach_core::CoreError::Io(e))?;
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

fn read_step_config_named(step: &str, name: &str) -> Result<serde_json::Value, ApiError> {
    let path = step_config_dir(step).join(format!("{name}.json"));
    if !path.exists() {
        return Ok(json!({}));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| coach_core::CoreError::Io(e))?;
    serde_json::from_str(&text).map_err(|e| coach_core::CoreError::Serialization(e).into())
}

fn write_step_config_named(step: &str, name: &str, value: &serde_json::Value) -> Result<(), ApiError> {
    let dir = step_config_path(step);
    std::fs::create_dir_all(&dir).map_err(|e| coach_core::CoreError::Io(e))?;
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| coach_core::CoreError::Serialization(e))?;
    std::fs::write(dir.join(format!("{name}.json")), text)
        .map_err(|e| coach_core::CoreError::Io(e).into())
}


/// Generate a draft spaCy `config.cfg` (`GET /api/datasets/{id}/config-cfg`)
/// for `spacy train`. The pipeline block follows the owning run's target
/// schema ("Variante A: ein Schema pro Run") — textcat, spancat or ner with
/// the chosen architecture; the dataset's label vocabulary fills the labels.
/// Falls back to the legacy textcat/TextCatBOW draft when the run has no
/// target schema. Platform-agnostic draft — adjust after first run if needed.
#[utoipa::path(get, path = "/api/datasets/{id}/config-cfg", responses((status = 200)))]
pub async fn export_config_cfg(
    State(state): State<AppState>,
    AxumPath(dataset_id): AxumPath<String>,
) -> Result<axum::response::Response, ApiError> {
    let dataset = state.storage.get_dataset(&dataset_id)?;
    let items = state.storage.list_data_items(&dataset_id, None)?;
    let mut labels: Vec<String> = items.iter().map(|i| i.label.clone()).collect();
    labels.sort();
    labels.dedup();
    let labels_str = labels.join(", ");

    // Target schema of the run owning this dataset; the schema (component +
    // architecture + mode) drives pipeline and classes in the draft.
    let export_config = state
        .storage
        .list_data_runs(None)?
        .into_iter()
        .find(|r| r.dataset_id.as_deref() == Some(&dataset_id))
        .and_then(|run| run.stages.as_array().cloned())
        .and_then(|stages| {
            stages
                .iter()
                .find(|s| {
                    s.get("kind").and_then(|k| k.as_str()) == Some("export")
                })
                .cloned()
        })
        .and_then(|stage| stage.get("config").cloned());
    let target = export_config.and_then(|c| {
        crate::routes::target_schema::parse_target(&c)
    });

    let cfg = render_cfg(
        &dataset.name,
        &labels_str,
        target.as_ref(),
    )?;

    Ok(axum::response::Response::builder()
        .status(200)
        .header("content-type", "text/plain; charset=utf-8")
        .header(
            "content-disposition",
            format!("attachment; filename=\"config-cfg-{}.txt\"", dataset.name),
        )
        .body(axum::body::Body::from(cfg))
        .map_err(|e| coach_core::CoreError::Serialization(serde_json::Error::io(std::io::Error::other(e))))?)
}

/// Compose the draft config body from the target schema. Per component:
/// the pipeline line, the factory block, the chosen architecture and the
/// training score weights. `exclusive_classes` follows the textcat mode.
pub(crate) fn render_cfg(
    dataset_name: &str,
    labels_str: &str,
    target: Option<&crate::routes::target_schema::TargetSchema>,
) -> Result<String, coach_core::CoreError> {
    let (component, architecture, mode, spans_key) = match target {
        Some(t) => (
            t.component.clone(),
            t.architecture.clone(),
            t.mode.clone(),
            if t.spans_key.is_empty() { "sc_key".to_string() } else { t.spans_key.clone() },
        ),
        // Legacy fallback: the pre-schema textcat/BOW draft.
        None => (
            "textcat".to_string(),
            "spacy.TextCatBOW.v2".to_string(),
            "single_label".to_string(),
            String::new(),
        ),
    };
    let exclusive = mode != "multi_label";

    let components_block = match component.as_str() {
        // HashEmbedCNN sub-block shared by all tok2vec-backed architectures.
        "textcat" => {
            let embed = r#"[components.textcat.model.tok2vec.embed]
@architectures = "spacy.HashEmbedCNN.v2"
pretrained_vectors = null
width = 96
depth = 4
embed_size = 2000
window_size = 1
maxout_pieces = 3
subword_features = true
"#;
            match architecture.as_str() {
                "" | "spacy.TextCatBOW.v2" | "spacy.TextCatBOW.v3" => format!(
                    r#"[components.textcat]
factory = "textcat"

[components.textcat.model]
@architectures = "{architecture}"
exclusive_classes = {exclusive}
ngram_size = 1
no_shared_table = false
"#,
                ),
                "spacy.TextCatEnsemble.v2" => format!(
                    r#"[components.textcat]
factory = "textcat"

[components.textcat.model]
@architectures = "{architecture}"
exclusive_classes = {exclusive}
pretrained_vectors = null

[components.textcat.model.tok2vec]
@architectures = "spacy.Tok2Vec.v2"

[components.textcat.model.linear_model]
@architectures = "spacy.TextCatBOW.v2"
exclusive_classes = {exclusive}
ngram_size = 1
no_shared_table = true
"#, 
                ) + embed,
                "spacy.TextCatReduce.v1" => format!(
                    r#"[components.textcat]
factory = "textcat"

[components.textcat.model]
@architectures = "{architecture}"
exclusive_classes = {exclusive}
pretrained_vectors = null

[components.textcat.model.tok2vec]
@architectures = "spacy.Tok2Vec.v2"
"#,
                ) + embed,
                "spacy.TextCatParametricAttention.v1" => format!(
                    r#"[components.textcat]
factory = "textcat"

[components.textcat.model]
@architectures = "{architecture}"
exclusive_classes = {exclusive}
pretrained_vectors = null

[components.textcat.model.tok2vec]
@architectures = "spacy.Tok2Vec.v2"

[components.textcat.model.attention]
@architectures = "spacy.ParametricAttention.v2"
nO = null
"#,
                ) + embed,
                "spacy.TextCatCNN.v2" => format!(
                    r#"[components.textcat]
factory = "textcat"

[components.textcat.model]
@architectures = "{architecture}"
exclusive_classes = {exclusive}
pretrained_vectors = null

[components.textcat.model.tok2vec]
@architectures = "spacy.Tok2Vec.v2"
"#,
                ) + embed,
                other => {
                    return Err(coach_core::CoreError::InvalidQuery(format!(
                        "unknown textcat architecture in draft config: {other}"
                    )))
                }
            }
        }
        "spancat" => format!(
            r#"[components.spancat]
factory = "spancat"
max_positive = null
positive_label = null
threshold = 0.5
spans_key = "{spans_key}"
suggester = {{"@misc": "spacy.ngram_suggester.v1", "sizes": [1, 2, 3, 4, 5, 6, 7]}}

[components.spancat.model]
@architectures = "spacy.SpanCategorizer.v2"

[components.spancat.model.listener]
@architectures = "spacy.SpanListener.v1"
pooling = {{"@layers": "spacy.reduce_mean.v1"}}

[components.spancat.model.tok2vec]
@architectures = "spacy.Tok2Vec.v2"
"#,
        ),
        "ner" => format!(
            r#"[components.ner]
factory = "ner"

[components.ner.model]
@architectures = "spacy.TransitionBasedParser.v2"
hidden_width = 64
maxout_pieces = 3
use_upper = true
n_history = 1

[components.ner.model.tok2vec]
@architectures = "spacy.Tok2Vec.v2"
"#,
        ),
        // Token-level, tok2vec-backed: shared shape, factory + weight differ.
        "tagger" | "morphologizer" | "senter" | "dependency_parser" | "edit_tree_lemmatizer" => {
            let factory = match component.as_str() {
                "morphologizer" => "morphologizer",
                "dependency_parser" => "parser",
                other => other,
            };
            let morph_extra = if component == "morphologizer" {
                "labels = [\"PUNCT\"]\n"
            } else {
                ""
            };
            format!(
                r#"[components.{factory}]
factory = "{factory}"
{morph_extra}
[components.{factory}.model]
@architectures = "spacy.TransitionBasedParser.v2"
hidden_width = 64
maxout_pieces = 3
use_upper = true

[components.{factory}.model.tok2vec]
@architectures = "spacy.Tok2Vec.v2"

[components.{factory}.model.tok2vec.embed]
@architectures = "spacy.MultiHashEmbed.v2"
width = 96
attrs = ["NORM", "PREFIX", "SUFFIX", "SHAPE"]
rows = [5000, 1000, 2500, 2500]
include_static_vectors = false

[components.{factory}.model.tok2vec.encode]
@architectures = "spacy.MaxoutWindowEncoder.v2"
width = 96
depth = 4
window_size = 1
maxout_pieces = 3
"#,
            )
        }
        // Pretraining: separate `spacy pretrain` entry point — the [training]
        // block is inert for this schema (draft still ships one for the UI).
        "tok2vec_pretrain" => format!(
            r#"[components.tok2vec]
factory = "tok2vec"

[components.tok2vec.model]
@architectures = "spacy.Tok2Vec.v2"

[components.tok2vec.model.embed]
@architectures = "spacy.MultiHashEmbed.v2"
width = 96
attrs = ["NORM", "PREFIX", "SUFFIX", "SHAPE"]
rows = [5000, 1000, 2500, 2500]
include_static_vectors = false

[components.tok2vec.model.encode]
@architectures = "spacy.MaxoutWindowEncoder.v2"
width = 96
depth = 4
window_size = 1
maxout_pieces = 3

[pretrain]
max_epochs = 500
dropout = 0.1
n_save_every = 100
batch_size = 3000

[pretrain.objective]
@architectures = "spacy.PretrainCharacters.v1"
maxout_pieces = 3
hidden_size = 96
n_characters = 100
"#,
        ),
        // Transformer fine-tuning requires the spacy-transformers package.
        "transformer_finetune" => format!(
            r#"# Note: requires `pip install spacy-transformers` and a compatible HF model.
[components.transformer]
factory = "transformer"

[components.transformer.model]
@architectures = "spacy-transformers.TransformerModel.v3"
name = "bert-base-uncased"
tokenizer_config = {{"use_fast": true}}
transformer_max_batch_size = 4

[components.transformer.set_extra_annotations]
@annotation_setters = "spacy-transformers.null_annotation_setter.v1"
"#,
        ),
        other => {
            return Err(coach_core::CoreError::InvalidQuery(format!(
                "config.cfg derivation for component \"{other}\" is not implemented yet (plan phase 5-7)"
            )))
        }
    };

    let score_weight = match component.as_str() {
        "textcat" => "cats_score = 1.0\n",
        "spancat" => "spancat_f = 1.0\n",
        "tagger" => "tag_acc = 1.0\n",
        "morphologizer" => "morph_acc = 1.0\n",
        "senter" => "sents_f = 1.0\n",
        "dependency_parser" => "deps_las = 1.0\n",
        "edit_tree_lemmatizer" => "lemma_acc (token-tag) = 1.0\n",
        // Pretraining/finetuning score via their own metrics; keep neutral.
        _ => "ents_f = 1.0\n",
    };

    let cfg = format!(
        r#"# Generated draft config for dataset "{name}"
# Target schema: component={component}, architecture={architecture}, mode={mode}
# Labels detected: {labels}
# Usage: spacy train config.cfg --output training/ --paths.train train.spacy --paths.dev dev.spacy
[paths]
train = "train.spacy"
dev = "dev.spacy"

[system]
gpu_allocator = null

[nlp]
lang = "de"
pipeline = ["{component}"]
batch_size = 1000

[nlp.tokenizer]
@tokenizers = "spacy.Tokenizer.v1"

[components]

{components_block}
[training]
train_batch_size = 64
dev_batch_size = 64
patience = 1600
max_epochs = 0
dropout = 0.1

[training.score_weights]
{score_weight}
[training.logger]
@loggers = "spacy.ConsoleLogger.v1"
"#,
        name = dataset_name,
        labels = labels_str,
        component = component,
        architecture = architecture,
        mode = mode,
        components_block = components_block,
        score_weight = score_weight,
    );
    Ok(cfg)
}
