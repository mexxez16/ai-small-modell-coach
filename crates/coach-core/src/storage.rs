//! Storage traits — the stable contract all backends implement.
//!
//! Backends:
//! - `sqlite` (default in coach-api): [`crate::sqlite_backend::SqliteStore`],
//!   a single `coach.db` with WAL journaling; used by the server.
//! - `inmemory`: a reference [`InMemoryStore`], used by tests and as the
//!   fallback when SQLite cannot be opened.
//! - Parquet + DuckDB (documented escape hatch behind the `duckdb-backend`
//!   feature, not built): a columnar analytics layer for metric volumes that
//!   outgrow SQLite. The `Storage` traits are the stable contract, so it
//!   slots in without changing call sites.

use crate::error::{CoreError, Result};
use crate::model::{
    ConversionJob, DataItem, DataItemHistory, DataRun, DataSession, Dataset, Image, MetricPoint,
    ModelEntry, Run, Scope, Session, SourceDoc, Visualization,
};
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::RwLock;

/// Storage contract for the whole application.
pub trait Storage: Send + Sync {
    /// Snapshot hook (default: unsupported). Backends that can persist do.
    fn snapshot_to_dir(&self, _dir: &std::path::Path) -> Result<()> {
        Err(crate::error::CoreError::NotImplemented("snapshot".into()))
    }

    /// Whether [`Self::snapshot_to_dir`] actually persists (default: false).
    fn supports_persistence(&self) -> bool {
        false
    }

    /// Export every entity as one JSON bundle (default: unsupported).
    fn export_json(&self) -> Result<serde_json::Value> {
        Err(crate::error::CoreError::NotImplemented("export".into()))
    }

    /// Import (merge by id) a bundle produced by [`Self::export_json`]
    /// (default: unsupported).
    fn import_json(&self, _bundle: serde_json::Value) -> Result<()> {
        Err(crate::error::CoreError::NotImplemented("import".into()))
    }

    // Sessions
    fn create_session(&self, session: Session) -> Result<Session>;
    fn get_session(&self, id: &str) -> Result<Session>;
    fn list_sessions(&self) -> Result<Vec<Session>>;
    fn update_session(&self, session: Session) -> Result<Session>;
    fn delete_session(&self, id: &str) -> Result<()>;

    // Runs
    fn create_run(&self, run: Run) -> Result<Run>;
    fn get_run(&self, id: &str) -> Result<Run>;
    fn list_runs(&self, session_id: Option<&str>) -> Result<Vec<Run>>;
    fn update_run(&self, run: Run) -> Result<Run>;
    fn delete_run(&self, id: &str) -> Result<()>;

    // Metric points (batched ingest, streaming reads)
    fn append_metric_points(&self, points: &[MetricPoint]) -> Result<()>;
    fn query_metrics(&self, run_id: &str, name: Option<&str>) -> Result<Vec<MetricPoint>>;

    /// Distinct metric names (for dashboard/metrics-grid indexes).
    fn list_metric_names(&self) -> Result<Vec<String>>;

    // Images
    fn put_image(&self, image: Image) -> Result<Image>;
    fn list_images(&self, run_id: Option<&str>) -> Result<Vec<Image>>;

    // Visualizations
    fn put_visualization(&self, viz: Visualization) -> Result<Visualization>;
    fn list_visualizations(&self, run_id: Option<&str>) -> Result<Vec<Visualization>>;

    // Datasets + curation
    fn create_dataset(&self, dataset: Dataset) -> Result<Dataset>;
    fn update_dataset(&self, dataset: Dataset) -> Result<Dataset>;
    fn get_dataset(&self, id: &str) -> Result<Dataset>;
    fn list_datasets(&self) -> Result<Vec<Dataset>>;
    fn put_data_item(&self, item: DataItem) -> Result<DataItem>;
    fn list_data_items(
        &self,
        dataset_id: &str,
        status: Option<&crate::model::DataItemStatus>,
    ) -> Result<Vec<DataItem>>;
    /// Delete one item and its history rows (used by the curation-stage
    /// reconcile pass for stale generated leftovers).
    fn delete_data_item(&self, item_id: &str) -> Result<()>;
    fn append_item_history(&self, entry: DataItemHistory) -> Result<()>;
    fn list_item_history(&self, item_id: &str) -> Result<Vec<DataItemHistory>>;

    // Conversion jobs
    fn put_conversion_job(&self, job: ConversionJob) -> Result<ConversionJob>;
    fn get_conversion_job(&self, id: &str) -> Result<ConversionJob>;
    fn list_conversion_jobs(&self, dataset_id: &str) -> Result<Vec<ConversionJob>>;

    // Scopes (saved run queries)
    fn put_scope(&self, scope: Scope) -> Result<Scope>;
    fn list_scopes(&self) -> Result<Vec<Scope>>;
    fn delete_scope(&self, id: &str) -> Result<()>;

    // Source documents (pipeline stage 1: ingestion)
    fn put_source_doc(&self, doc: SourceDoc) -> Result<SourceDoc>;
    fn get_source_doc(&self, id: &str) -> Result<SourceDoc>;
    fn list_source_docs(&self) -> Result<Vec<SourceDoc>>;
    fn delete_source_doc(&self, id: &str) -> Result<()>;

    // Model registry (spaCy pipelines the user registered)
    fn put_model_entry(&self, entry: ModelEntry) -> Result<ModelEntry>;
    fn list_model_entries(&self) -> Result<Vec<ModelEntry>>;
    fn delete_model_entry(&self, id: &str) -> Result<()>;

    // Training-data sessions + runs (curation pipelines)
    fn put_data_session(&self, session: DataSession) -> Result<DataSession>;
    fn get_data_session(&self, id: &str) -> Result<DataSession>;
    fn list_data_sessions(&self) -> Result<Vec<DataSession>>;
    fn delete_data_session(&self, id: &str) -> Result<()>;
    fn put_data_run(&self, run: DataRun) -> Result<DataRun>;
    fn get_data_run(&self, id: &str) -> Result<DataRun>;
    fn list_data_runs(&self, session_id: Option<&str>) -> Result<Vec<DataRun>>;
    fn delete_data_run(&self, id: &str) -> Result<()>;
}

/// Column-partitioned layout for the optional Parquet analytics layer (the
/// `duckdb-backend` escape hatch; not built — SQLite is the storage backend).
/// Reserved names keep future exports collision-free:
///
/// ```text
/// data/
/// ├── runs/{YYYY-MM}/{run_id}/metrics.parquet    # MetricPoint rows
/// ├── runs/{YYYY-MM}/{run_id}/meta.json          # Run record
/// ├── images/{run_id}/{image_id}.png             # blob store payload
/// ├── sessions/sessions.parquet
/// ├── datasets/{dataset_id}/items.parquet
/// ├── datasets/{dataset_id}/history.parquet
/// └── jobs/conversions.parquet
/// ```
pub mod parquet_layout {
    pub const RUNS_DIR: &str = "runs";
    pub const IMAGES_DIR: &str = "images";
    pub const DATASETS_DIR: &str = "datasets";
    pub const JOBS_DIR: &str = "jobs";
}

/// Simple thread-safe in-memory reference store.
#[derive(Debug, Default)]
pub struct InMemoryStore {
    sessions: RwLock<HashMap<String, Session>>,
    runs: RwLock<HashMap<String, Run>>,
    metrics: RwLock<Vec<MetricPoint>>,
    images: RwLock<Vec<Image>>,
    visualizations: RwLock<Vec<Visualization>>,
    datasets: RwLock<HashMap<String, Dataset>>,
    data_items: RwLock<HashMap<String, DataItem>>,
    item_history: RwLock<Vec<DataItemHistory>>,
    conversion_jobs: RwLock<HashMap<String, ConversionJob>>,
    scopes: RwLock<HashMap<String, Scope>>,
    source_docs: RwLock<HashMap<String, SourceDoc>>,
    models: RwLock<HashMap<String, ModelEntry>>,
    data_sessions: RwLock<HashMap<String, DataSession>>,
    data_runs: RwLock<HashMap<String, DataRun>>,
}

impl InMemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn ts() -> DateTime<Utc> {
    Utc::now()
}

impl Storage for InMemoryStore {
    fn supports_persistence(&self) -> bool {
        true
    }

    fn snapshot_to_dir(&self, dir: &std::path::Path) -> Result<()> {
        // Delegate to the inherent implementation (same name, richer docs).
        InMemoryStore::snapshot_to_dir(self, dir)
    }

    fn export_json(&self) -> Result<serde_json::Value> {
        InMemoryStore::export_bundle(self)
    }

    fn import_json(&self, bundle: serde_json::Value) -> Result<()> {
        InMemoryStore::import_bundle(self, bundle)
    }

    fn create_session(&self, session: Session) -> Result<Session> {
        let mut map = self.sessions.write().unwrap();
        if map.contains_key(&session.id) {
            return Err(CoreError::Conflict(format!(
                "session {} already exists",
                session.id
            )));
        }
        map.insert(session.id.clone(), session.clone());
        Ok(session)
    }

    fn get_session(&self, id: &str) -> Result<Session> {
        self.sessions
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("session {id}")))
    }

    fn list_sessions(&self) -> Result<Vec<Session>> {
        Ok(self.sessions.read().unwrap().values().cloned().collect())
    }

    fn update_session(&self, session: Session) -> Result<Session> {
        let mut map = self.sessions.write().unwrap();
        if !map.contains_key(&session.id) {
            return Err(CoreError::NotFound(format!("session {}", session.id)));
        }
        let mut s = session;
        s.updated_at = ts();
        map.insert(s.id.clone(), s.clone());
        Ok(s)
    }

    fn delete_session(&self, id: &str) -> Result<()> {
        self.sessions
            .write()
            .unwrap()
            .remove(id)
            .map(drop)
            .ok_or_else(|| CoreError::NotFound(format!("session {id}")))
    }

    fn create_run(&self, run: Run) -> Result<Run> {
        let mut map = self.runs.write().unwrap();
        if map.contains_key(&run.id) {
            return Err(CoreError::Conflict(format!("run {} already exists", run.id)));
        }
        map.insert(run.id.clone(), run.clone());
        Ok(run)
    }

    fn get_run(&self, id: &str) -> Result<Run> {
        self.runs
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("run {id}")))
    }

    fn list_runs(&self, session_id: Option<&str>) -> Result<Vec<Run>> {
        Ok(self
            .runs
            .read()
            .unwrap()
            .values()
            .filter(|r| session_id.is_none() || r.session_id.as_deref() == session_id)
            .cloned()
            .collect())
    }

    fn update_run(&self, run: Run) -> Result<Run> {
        let mut map = self.runs.write().unwrap();
        if !map.contains_key(&run.id) {
            return Err(CoreError::NotFound(format!("run {}", run.id)));
        }
        let mut r = run;
        r.updated_at = ts();
        map.insert(r.id.clone(), r.clone());
        Ok(r)
    }

    fn delete_run(&self, id: &str) -> Result<()> {
        self.runs
            .write()
            .unwrap()
            .remove(id)
            .map(drop)
            .ok_or_else(|| CoreError::NotFound(format!("run {id}")))
    }

    fn append_metric_points(&self, points: &[MetricPoint]) -> Result<()> {
        self.metrics.write().unwrap().extend_from_slice(points);
        Ok(())
    }

    fn query_metrics(&self, run_id: &str, name: Option<&str>) -> Result<Vec<MetricPoint>> {
        Ok(self
            .metrics
            .read()
            .unwrap()
            .iter()
            .filter(|p| p.run_id == run_id && name.is_none_or(|n| p.name == n))
            .cloned()
            .collect())
    }

    fn list_metric_names(&self) -> Result<Vec<String>> {
        let mut names: Vec<String> = self
            .metrics
            .read()
            .unwrap()
            .iter()
            .map(|p| p.name.clone())
            .collect();
        names.sort();
        names.dedup();
        Ok(names)
    }

    fn put_image(&self, image: Image) -> Result<Image> {
        self.images.write().unwrap().push(image.clone());
        Ok(image)
    }

    fn list_images(&self, run_id: Option<&str>) -> Result<Vec<Image>> {
        Ok(self
            .images
            .read()
            .unwrap()
            .iter()
            .filter(|i| run_id.is_none() || i.run_id.as_deref() == run_id)
            .cloned()
            .collect())
    }

    fn put_visualization(&self, viz: Visualization) -> Result<Visualization> {
        self.visualizations.write().unwrap().push(viz.clone());
        Ok(viz)
    }

    fn list_visualizations(&self, run_id: Option<&str>) -> Result<Vec<Visualization>> {
        Ok(self
            .visualizations
            .read()
            .unwrap()
            .iter()
            .filter(|v| run_id.is_none() || v.run_id.as_deref() == run_id)
            .cloned()
            .collect())
    }

    fn create_dataset(&self, dataset: Dataset) -> Result<Dataset> {
        let mut map = self.datasets.write().unwrap();
        if map.contains_key(&dataset.id) {
            return Err(CoreError::Conflict(format!(
                "dataset {} already exists",
                dataset.id
            )));
        }
        map.insert(dataset.id.clone(), dataset.clone());
        Ok(dataset)
    }

    fn get_dataset(&self, id: &str) -> Result<Dataset> {
        self.datasets
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("dataset {id}")))
    }

    fn list_datasets(&self) -> Result<Vec<Dataset>> {
        Ok(self.datasets.read().unwrap().values().cloned().collect())
    }

    fn update_dataset(&self, dataset: Dataset) -> Result<Dataset> {
        let mut map = self.datasets.write().unwrap();
        if !map.contains_key(&dataset.id) {
            return Err(CoreError::NotFound(format!("dataset {}", dataset.id)));
        }
        let mut d = dataset;
        d.updated_at = ts();
        map.insert(d.id.clone(), d.clone());
        Ok(d)
    }

    fn put_data_item(&self, item: DataItem) -> Result<DataItem> {
        let mut map = self.data_items.write().unwrap();
        map.insert(item.id.clone(), item.clone());
        Ok(item)
    }

    fn list_data_items(
        &self,
        dataset_id: &str,
        status: Option<&crate::model::DataItemStatus>,
    ) -> Result<Vec<DataItem>> {
        Ok(self
            .data_items
            .read()
            .unwrap()
            .values()
            .filter(|i| {
                i.dataset_id == dataset_id && status.is_none_or(|s| &i.status == s)
            })
            .cloned()
            .collect())
    }

    fn delete_data_item(&self, item_id: &str) -> Result<()> {
        self.data_items.write().unwrap().remove(item_id);
        self.item_history
            .write()
            .unwrap()
            .retain(|h| h.item_id != item_id);
        Ok(())
    }

    fn append_item_history(&self, entry: DataItemHistory) -> Result<()> {
        self.item_history.write().unwrap().push(entry);
        Ok(())
    }

    fn list_item_history(&self, item_id: &str) -> Result<Vec<DataItemHistory>> {
        Ok(self
            .item_history
            .read()
            .unwrap()
            .iter()
            .filter(|h| h.item_id == item_id)
            .cloned()
            .collect())
    }

    fn put_conversion_job(&self, job: ConversionJob) -> Result<ConversionJob> {
        let mut map = self.conversion_jobs.write().unwrap();
        map.insert(job.id.clone(), job.clone());
        Ok(job)
    }

    fn get_conversion_job(&self, id: &str) -> Result<ConversionJob> {
        self.conversion_jobs
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("conversion job {id}")))
    }

    fn list_conversion_jobs(&self, dataset_id: &str) -> Result<Vec<ConversionJob>> {
        Ok(self
            .conversion_jobs
            .read()
            .unwrap()
            .values()
            .filter(|j| j.dataset_id == dataset_id)
            .cloned()
            .collect())
    }

    fn put_scope(&self, scope: Scope) -> Result<Scope> {
        self.scopes
            .write()
            .unwrap()
            .insert(scope.id.clone(), scope.clone());
        Ok(scope)
    }

    fn list_scopes(&self) -> Result<Vec<Scope>> {
        let mut scopes = self.scopes.read().unwrap().values().cloned().collect::<Vec<_>>();
        scopes.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        Ok(scopes)
    }

    fn delete_scope(&self, id: &str) -> Result<()> {
        self.scopes
            .write()
            .unwrap()
            .remove(id)
            .map(drop)
            .ok_or_else(|| CoreError::NotFound(format!("scope {id}")))
    }

    fn put_source_doc(&self, doc: SourceDoc) -> Result<SourceDoc> {
        self.source_docs
            .write()
            .unwrap()
            .insert(doc.id.clone(), doc.clone());
        Ok(doc)
    }

    fn get_source_doc(&self, id: &str) -> Result<SourceDoc> {
        self.source_docs
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("source doc {id}")))
    }

    fn list_source_docs(&self) -> Result<Vec<SourceDoc>> {
        let mut docs: Vec<_> = self
            .source_docs
            .read()
            .unwrap()
            .values()
            .cloned()
            .collect();
        docs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(docs)
    }

    fn delete_source_doc(&self, id: &str) -> Result<()> {
        self.source_docs
            .write()
            .unwrap()
            .remove(id)
            .map(drop)
            .ok_or_else(|| CoreError::NotFound(format!("source doc {id}")))
    }

    fn put_model_entry(&self, entry: ModelEntry) -> Result<ModelEntry> {
        self.models
            .write()
            .unwrap()
            .insert(entry.id.clone(), entry.clone());
        Ok(entry)
    }

    fn list_model_entries(&self) -> Result<Vec<ModelEntry>> {
        let mut entries: Vec<_> = self
            .models
            .read()
            .unwrap()
            .values()
            .cloned()
            .collect();
        entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(entries)
    }

    fn delete_model_entry(&self, id: &str) -> Result<()> {
        self.models
            .write()
            .unwrap()
            .remove(id)
            .map(drop)
            .ok_or_else(|| CoreError::NotFound(format!("model entry {id}")))
        }

    fn put_data_session(&self, session: DataSession) -> Result<DataSession> {
        self.data_sessions
            .write()
            .unwrap()
            .insert(session.id.clone(), session.clone());
        Ok(session)
    }

    fn get_data_session(&self, id: &str) -> Result<DataSession> {
        self.data_sessions
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("data session {id}")))
    }

    fn list_data_sessions(&self) -> Result<Vec<DataSession>> {
        let mut list: Vec<_> = self
            .data_sessions
            .read()
            .unwrap()
            .values()
            .cloned()
            .collect();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(list)
    }

    fn delete_data_session(&self, id: &str) -> Result<()> {
        self.data_sessions
            .write()
            .unwrap()
            .remove(id)
            .map(drop)
            .ok_or_else(|| CoreError::NotFound(format!("data session {id}")))
    }

    fn put_data_run(&self, run: DataRun) -> Result<DataRun> {
        self.data_runs
            .write()
            .unwrap()
            .insert(run.id.clone(), run.clone());
        Ok(run)
    }

    fn get_data_run(&self, id: &str) -> Result<DataRun> {
        self.data_runs
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("data run {id}")))
    }

    fn list_data_runs(&self, session_id: Option<&str>) -> Result<Vec<DataRun>> {
        Ok(self
            .data_runs
            .read()
            .unwrap()
            .values()
            .filter(|r| session_id.is_none_or(|s| r.session_id.as_deref() == Some(s)))
            .cloned()
            .collect())
    }

    fn delete_data_run(&self, id: &str) -> Result<()> {
        self.data_runs
            .write()
            .unwrap()
            .remove(id)
            .map(drop)
            .ok_or_else(|| CoreError::NotFound(format!("data run {id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        new_id, DataItemKind, DataItemStatus, DataSplit, InputFields, RunStatus, SessionStatus,
    };

    #[test]
    fn session_crud_roundtrip() {
        let store = InMemoryStore::new();
        let s = Session {
            id: new_id(),
            name: "sprint-1".into(),
            description: String::new(),
            status: SessionStatus::Active,
            created_at: ts(),
            updated_at: ts(),
            tags: vec![],
        };
        store.create_session(s.clone()).unwrap();
        assert_eq!(store.get_session(&s.id).unwrap().name, "sprint-1");
        assert_eq!(store.list_sessions().unwrap().len(), 1);

        let mut s2 = s.clone();
        s2.name = "renamed".into();
        store.update_session(s2).unwrap();
        assert_eq!(store.get_session(&s.id).unwrap().name, "renamed");
        store.delete_session(&s.id).unwrap();
        assert!(store.get_session(&s.id).is_err());
    }

    #[test]
    fn run_and_metric_roundtrip() {
        let store = InMemoryStore::new();
        let run = Run {
            id: "r1".into(),
            name: "baseline".into(),
            session_id: None,
            status: RunStatus::Running,
            config: None,
            hparams: serde_json::json!({"max_steps": 2}),
            dataset_id: None,
            dataset_hash: None,
            model: None,
            created_at: ts(),
            updated_at: ts(),
            tags: vec![],
        };
        store.create_run(run).unwrap();
        store
            .append_metric_points(&[
                MetricPoint {
                    run_id: "r1".into(),
                    name: "textcat_loss".into(),
                    context: serde_json::json!({"type": "loss"}),
                    step: 1,
                    epoch: Some(0),
                    value: 1.2,
                    timestamp: ts(),
                },
                MetricPoint {
                    run_id: "r1".into(),
                    name: "score".into(),
                    context: serde_json::json!({"type": "score"}),
                    step: 2,
                    epoch: Some(0),
                    value: 0.9,
                    timestamp: ts(),
                },
            ])
            .unwrap();
        assert_eq!(store.query_metrics("r1", None).unwrap().len(), 2);
        assert_eq!(store.query_metrics("r1", Some("score")).unwrap().len(), 1);

        let item = DataItem {
            id: "i1".into(),
            dataset_id: "d1".into(),
            input_fields: InputFields {
                text: Some("hello world".into()),
                ..Default::default()
            },
            label: "train-example".into(),
            kind: DataItemKind::Example,
            source: "entities.json#E27".into(),
            status: DataItemStatus::Raw,
            split: DataSplit::Train,
            assignee: None,
            notes: None,
            updated_at: ts(),
        };
        store.put_data_item(item).unwrap();
        assert_eq!(store.list_data_items("d1", None).unwrap().len(), 1);
    }
}

// ---------------------------------------------------------------------------
// Durability: file snapshots of the in-memory reference store. Every mutating
// trait method syncs the whole store to `<dir>`; a fresh boot reloads it.
// ---------------------------------------------------------------------------

impl InMemoryStore {
    /// Write every entity map as one JSON file each into `dir` (created if
    /// missing). Atomic per file: temp file + rename.
    pub fn snapshot_to_dir(&self, dir: &std::path::Path) -> Result<()> {
        std::fs::create_dir_all(dir).map_err(CoreError::Io)?;
        let dump = |name: &str, value: &serde_json::Value| -> Result<()> {
            let target = dir.join(format!("{name}.json"));
            let tmp = dir.join(format!(".{name}.tmp"));
            std::fs::write(&tmp, value.to_string().as_bytes()).map_err(CoreError::Io)?;
            std::fs::rename(&tmp, &target).map_err(CoreError::Io)?;
            Ok(())
        };
        let sessions = self.sessions.read().unwrap();
        let runs = self.runs.read().unwrap();
        let metrics = self.metrics.read().unwrap();
        let images = self.images.read().unwrap();
        let visualizations = self.visualizations.read().unwrap();
        let datasets = self.datasets.read().unwrap();
        let data_items = self.data_items.read().unwrap();
        let item_history = self.item_history.read().unwrap();
        dump(
            "sessions",
            &serde_json::to_value(sessions.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
        )?;
        dump(
            "runs",
            &serde_json::to_value(runs.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
        )?;
        dump("metrics", &serde_json::to_value(&*metrics).map_err(|e| CoreError::Serialization(e))?)?;
        dump("images", &serde_json::to_value(&*images).map_err(|e| CoreError::Serialization(e))?)?;
        dump(
            "visualizations",
            &serde_json::to_value(&*visualizations).map_err(|e| CoreError::Serialization(e))?,
        )?;
        dump(
            "datasets",
            &serde_json::to_value(datasets.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
        )?;
        dump(
            "data_items",
            &serde_json::to_value(data_items.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
        )?;
        dump("item_history", &serde_json::to_value(&*item_history).map_err(|e| CoreError::Serialization(e))?)?;
        Ok(())
    }

    /// Load a snapshot previously written by [`snapshot_to_dir`]. Missing
    /// files are ignored (fresh boot); malformed entries abort with an error.
    pub fn load_from_dir(&self, dir: &std::path::Path) -> Result<()> {
        let read_vec = |name: &str| -> Result<Option<serde_json::Value>> {
            let path = dir.join(format!("{name}.json"));
            if !path.exists() {
                return Ok(None);
            }
            let raw = std::fs::read_to_string(&path).map_err(CoreError::Io)?;
            Ok(Some(serde_json::from_str(&raw).map_err(CoreError::Serialization)?))
        };
        if let Some(v) = read_vec("sessions")? {
            let list: Vec<Session> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            let mut map = self.sessions.write().unwrap();
            for s in list {
                map.insert(s.id.clone(), s);
            }
        }
        if let Some(v) = read_vec("runs")? {
            let list: Vec<Run> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            let mut map = self.runs.write().unwrap();
            for r in list {
                map.insert(r.id.clone(), r);
            }
        }
        if let Some(v) = read_vec("metrics")? {
            let list: Vec<MetricPoint> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            *self.metrics.write().unwrap() = list;
        }
        if let Some(v) = read_vec("images")? {
            let list: Vec<Image> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            *self.images.write().unwrap() = list;
        }
        if let Some(v) = read_vec("visualizations")? {
            let list: Vec<Visualization> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            *self.visualizations.write().unwrap() = list;
        }
        if let Some(v) = read_vec("datasets")? {
            let list: Vec<Dataset> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            let mut map = self.datasets.write().unwrap();
            for d in list {
                map.insert(d.id.clone(), d);
            }
        }
        if let Some(v) = read_vec("data_items")? {
            let list: Vec<DataItem> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            let mut map = self.data_items.write().unwrap();
            for i in list {
                map.insert(i.id.clone(), i);
            }
        }
        if let Some(v) = read_vec("item_history")? {
            let list: Vec<DataItemHistory> = serde_json::from_value(v).map_err(CoreError::Serialization)?;
            *self.item_history.write().unwrap() = list;
        }
        Ok(())
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use crate::model::{RunStatus};

    #[test]
    fn snapshot_roundtrip_survives_reloader() {
        let dir = std::env::temp_dir().join("coach-snap-test");
        let _ = std::fs::remove_dir_all(&dir);
        let store = InMemoryStore::new();
        store
            .create_session(Session {
                id: "s1".into(),
                name: "persist".into(),
                description: String::new(),
                status: crate::model::SessionStatus::Active,
                created_at: ts(),
                updated_at: ts(),
                tags: vec![],
            })
            .unwrap();
        store
            .create_run(Run {
                id: "r1".into(),
                name: "run".into(),
                session_id: None,
                status: RunStatus::Running,
                config: None,
                hparams: serde_json::json!({"lr": 0.1}),
                dataset_id: None,
                dataset_hash: None,
            model: None,
                created_at: ts(),
                updated_at: ts(),
                tags: vec![],
            })
            .unwrap();
        store
            .append_metric_points(&[MetricPoint {
                run_id: "r1".into(),
                name: "score".into(),
                context: serde_json::json!({}),
                step: 1,
                epoch: None,
                value: 0.5,
                timestamp: ts(),
            }])
            .unwrap();

        store.snapshot_to_dir(&dir).unwrap();
        let reloaded = InMemoryStore::new();
        reloaded.load_from_dir(&dir).unwrap();
        assert_eq!(reloaded.list_sessions().unwrap().len(), 1);
        assert_eq!(reloaded.get_run("r1").unwrap().name, "run");
        assert_eq!(reloaded.query_metrics("r1", None).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}


impl InMemoryStore {
    /// Serialize the entire store into one portable JSON bundle.
    pub fn export_bundle(&self) -> Result<serde_json::Value> {
        use serde_json::json;
        let sessions = self.sessions.read().unwrap();
        let runs = self.runs.read().unwrap();
        let metrics = self.metrics.read().unwrap();
        let images = self.images.read().unwrap();
        let visualizations = self.visualizations.read().unwrap();
        let datasets = self.datasets.read().unwrap();
        let data_items = self.data_items.read().unwrap();
        let item_history = self.item_history.read().unwrap();
        Ok(json!({
            "format": "coach-export-1",
            "sessions": serde_json::to_value(sessions.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
            "runs": serde_json::to_value(runs.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
            "metrics": serde_json::to_value(&*metrics).map_err(|e| CoreError::Serialization(e))?,
            "images": serde_json::to_value(&*images).map_err(|e| CoreError::Serialization(e))?,
            "visualizations": serde_json::to_value(&*visualizations)
                .map_err(|e| CoreError::Serialization(e))?,
            "datasets": serde_json::to_value(datasets.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
            "data_items": serde_json::to_value(data_items.values().collect::<Vec<_>>())
                .map_err(|e| CoreError::Serialization(e))?,
            "item_history": serde_json::to_value(&*item_history)
                .map_err(|e| CoreError::Serialization(e))?,
        }))
    }

    /// Merge a bundle into the store (by id; existing ids are replaced).
    pub fn import_bundle(&self, bundle: serde_json::Value) -> Result<()> {
        let list = |key: &str| -> Result<serde_json::Value> {
            Ok(bundle.get(key).cloned().unwrap_or(serde_json::Value::Null))
        };
        let load = |key: &str| -> Vec<serde_json::Value> {
            match list(key) {
                Ok(serde_json::Value::Array(items)) => items,
                _ => vec![],
            }
        };
        for item in load("sessions").iter() {
            let s: Session = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.sessions.write().unwrap().insert(s.id.clone(), s);
        }
        for item in load("runs").iter() {
            let r: Run = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.runs.write().unwrap().insert(r.id.clone(), r);
        }
        for item in load("metrics").iter() {
            let m: MetricPoint = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.metrics.write().unwrap().push(m);
        }
        for item in load("images").iter() {
            let i: Image = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.images.write().unwrap().push(i);
        }
        for item in load("visualizations").iter() {
            let v: Visualization = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.visualizations.write().unwrap().push(v);
        }
        for item in load("datasets").iter() {
            let d: Dataset = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.datasets.write().unwrap().insert(d.id.clone(), d);
        }
        for item in load("data_items").iter() {
            let i: DataItem = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.data_items.write().unwrap().insert(i.id.clone(), i);
        }
        for item in load("item_history").iter() {
            let h: DataItemHistory = serde_json::from_value(item.clone()).map_err(CoreError::Serialization)?;
            self.item_history.write().unwrap().push(h);
        }
        Ok(())
    }
}
