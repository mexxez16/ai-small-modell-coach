//! coach-api: axum HTTP + WebSocket server for AI Small Modell Coach.



mod api_error;


mod pipeline_config;
mod providers;

mod pty;

mod state;

mod terminal;

mod routes;

mod sandbox;



use axum::{routing::{delete, get, post, put}, Router};

use state::{AppConfig, DEFAULT_PORT, PORT_SCAN_TRIES, AppState};

use tower_http::services::ServeDir;

use tower_http::trace::TraceLayer;

use utoipa::OpenApi;



#[derive(OpenApi)]

#[openapi(

    info(title = "AI Small Modell Coach API", version = env!("CARGO_PKG_VERSION")),

    paths(

        routes::api::health,
        routes::api::dashboard_summary,

        routes::api::create_session,

        routes::api::list_sessions,

        routes::api::create_run,

        routes::api::list_runs,

        routes::api::append_metrics,

        routes::api::run_metrics,

        routes::api::update_run_status,

        routes::api::put_run_image,

        routes::api::list_images,

        routes::api::put_visualization,

        routes::api::list_visualizations,

        routes::api::create_dataset,

        routes::api::list_datasets,

        routes::api::put_data_item,

        routes::api::list_data_items,

        routes::api::item_history,

        routes::api::query_runs,
        routes::api::list_scopes,
        routes::api::create_scope,
        routes::api::delete_scope,

        routes::api::create_source,
        routes::api::list_sources,
        routes::api::get_source,
        routes::api::get_source_content,
        routes::api::delete_source,
        routes::api::chunk_source,
        routes::api::annotate_items,
        routes::api::export_dataset,
        routes::api::dataset_validation,
        routes::api::export_docbin,
        routes::api::list_models,
        routes::api::update_dataset_tags,
        routes::api::create_model,
        routes::api::delete_model,

        routes::dataruns::create_data_session,
        routes::dataruns::list_data_sessions,
        routes::dataruns::get_data_session,
        routes::dataruns::delete_data_session,
        routes::dataruns::list_data_session_runs,
        routes::dataruns::create_data_run,
        routes::dataruns::list_data_runs,
        routes::dataruns::get_data_run,
        routes::dataruns::update_data_run,
        routes::dataruns::delete_data_run,
        routes::dataruns::execute_data_run,
        routes::dataruns::create_export_bundle,
        routes::api::fs_list,
        routes::api::export_config_cfg,
        routes::dataruns::get_export_artifact,
        routes::api::get_step_config,
        routes::api::put_step_config,
        routes::api::list_configs_for_step,
        routes::api::get_named_step_config,
        routes::api::put_named_step_config,
        routes::api::delete_named_step_config,

        routes::workers::spawn_worker,

        routes::workers::list_workers,

        routes::workers::worker_health,

        routes::workers::stop_worker,

        routes::workers::visualize_proxy,
        routes::workers::visualize_png_proxy,

    ),

    components(schemas(

        routes::api::Health,

        routes::api::CreateSession,

        routes::api::CreateRun,

        routes::api::QueryRequest,

        routes::api::MetricPointDto,

        routes::workers::SpawnWorkerRequest,

        routes::workers::SpawnWorkerResponse,

        coach_core::model::Session,
        coach_core::model::Scope,

        coach_core::model::Run,

        coach_core::model::RunStatus,

        coach_core::model::SessionStatus,

        coach_core::model::RenderWorker,

        coach_core::model::WorkerStatus,

    ))

)]

struct ApiDoc;



/// Token gate: when `COACH_TOKEN` is configured, every `/api/*` and `/ws/*`
/// request must present the token via `Authorization: Bearer …`,
/// `X-Coach-Token: …` or `?token=…`. `/api/health` and static assets stay
/// open so the SPA can boot.
async fn require_token(
    axum::extract::State(state): axum::extract::State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if let Some(expected) = state.config.token.as_deref() {
        let path = req.uri().path();
        let open = path == "/api/health" || !path.starts_with("/api") && !path.starts_with("/ws");
        if !open {
            let presented = req
                .headers()
                .get("X-Coach-Token")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
                .or_else(|| {
                    req.headers()
                        .get("Authorization")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.strip_prefix("Bearer ").map(|s| s.to_string()))
                })
                .or_else(|| {
                    let query = req.uri().query()?;
                    let token_part = query
                        .split('&')
                        .map(|kv| {
                            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                            (k, v)
                        })
                        .find(|(k, _)| *k == "token")
                        .map(|(_, v)| v.to_string());
                    token_part
                });
            let ok = presented.as_deref() == Some(expected);
            if !ok {
                return axum::response::Response::builder()
                    .status(axum::http::StatusCode::UNAUTHORIZED)
                    .body(axum::body::Body::from("unauthorized"))
                    .expect("unauthorized response is buildable");
            }
        }
    }
    next.run(req).await
}

fn build_router(state: AppState) -> Router {

    let mut app = Router::new()

        .route("/api/health", get(routes::api::health))
        .route("/api/dashboard", get(routes::api::dashboard_summary))

        .route("/api/sessions", get(routes::api::list_sessions).post(routes::api::create_session))

        .route("/api/runs", get(routes::api::list_runs).post(routes::api::create_run))

        .route(

            "/api/runs/{id}/metrics",

            get(routes::api::run_metrics).post(routes::api::append_metrics),

        )

        .route("/api/runs/{id}/status", post(routes::api::update_run_status))

        .route("/api/runs/{id}/images", get(routes::api::list_images).post(routes::api::put_run_image))

        .route("/api/images", get(routes::api::list_images))

        .route(

            "/api/visualizations",

            get(routes::api::list_visualizations).post(routes::api::put_visualization),

        )

        .route("/api/datasets", get(routes::api::list_datasets).post(routes::api::create_dataset))

        .route(

            "/api/datasets/{id}/items",

            get(routes::api::list_data_items).put(routes::api::put_data_item),

        )

        .route("/api/items/{id}/history", get(routes::api::item_history))
        .route("/api/export", get(routes::api::export_bundle))
        .route("/api/import", post(routes::api::import_bundle))
        .route("/api/model-candidates", get(routes::api::model_candidates))

        .route("/api/visualize", post(routes::workers::visualize_proxy))
        .route("/api/visualize_png", post(routes::workers::visualize_png_proxy))

        .route("/api/query", post(routes::api::query_runs))
        .route(
            "/api/scopes",
            get(routes::api::list_scopes).post(routes::api::create_scope),
        )
        .route("/api/scopes/{id}", delete(routes::api::delete_scope))
        .route(
            "/api/datasets/{id}/conversions",
            get(routes::api::list_conversions).post(routes::api::create_conversion),
        )
        .route("/api/runs/{id}/assign", post(routes::api::assign_run))

        .route(
            "/api/sources",
            get(routes::api::list_sources).post(routes::api::create_source),
        )
        .route(
            "/api/sources/{id}",
            get(routes::api::get_source).delete(routes::api::delete_source),
        )
        .route("/api/sources/{id}/content", get(routes::api::get_source_content))
        .route("/api/sources/{id}/chunks", post(routes::api::chunk_source))
        .route("/api/annotations", post(routes::api::annotate_items))
        .route("/api/datasets/{id}/export", get(routes::api::export_dataset))
        .route(
            "/api/datasets/{id}/validation",
            get(routes::api::dataset_validation),
        )
        .route(
            "/api/datasets/{id}/export/docbin",
            get(routes::api::export_docbin),
        )
        .route(
            "/api/models",
            get(routes::api::list_models).post(routes::api::create_model),
        )
        .route("/api/models/{id}", delete(routes::api::delete_model))
        .route(
            "/api/datasets/{id}/tags",
            post(routes::api::update_dataset_tags),
        )

        .route("/api/data-sessions", get(routes::dataruns::list_data_sessions).post(routes::dataruns::create_data_session))
        .route(
            "/api/data-sessions/{id}",
            get(routes::dataruns::get_data_session).delete(routes::dataruns::delete_data_session),
        )
        .route("/api/data-sessions/{id}/runs", get(routes::dataruns::list_data_session_runs))
        .route("/api/data-runs", get(routes::dataruns::list_data_runs).post(routes::dataruns::create_data_run))
        .route(
            "/api/data-runs/{id}",
            get(routes::dataruns::get_data_run)
                .put(routes::dataruns::update_data_run)
                .delete(routes::dataruns::delete_data_run),
        )
        .route("/api/data-runs/{id}/execute", post(routes::dataruns::execute_data_run))
        .route("/api/data-runs/{id}/field-maps", get(routes::run_artifacts::list_field_maps))
        .route(
            "/api/data-runs/{id}/field-maps/{name}",
            put(routes::run_artifacts::put_field_map).delete(routes::run_artifacts::delete_field_map),
        )
        .route("/api/data-runs/{id}/label-suggestions", get(routes::run_artifacts::list_label_suggestions))
        .route(
            "/api/data-runs/{id}/label-suggestions/{name}",
            put(routes::run_artifacts::put_label_suggestion).delete(routes::run_artifacts::delete_label_suggestion),
        )
        .route("/api/datasets/{id}/export/{head}", get(routes::dataruns::get_export_artifact))
        .route("/api/datasets/{id}/export/{head}/path", get(routes::dataruns::get_export_artifact_path))
        .route("/api/data-runs/{id}/log-file", get(routes::dataruns::get_run_log_file))
        .route("/api/data-runs/{id}/export-bundle", post(routes::dataruns::create_export_bundle))
        .route("/api/system/reveal", post(routes::dataruns::reveal_path))
        .route(
            "/api/imports/{source_id}/mapping",
            get(routes::import_mapping::get_mapping).put(routes::import_mapping::put_mapping),
        )
        .route("/api/imports/{source_id}/suggest", get(routes::import_mapping::suggest_mapping))
        .route("/api/imports/{source_id}/suggest-labels", post(routes::import_mapping::suggest_labels))
        .route("/api/imports/{source_id}/suggest-labels/preview", post(routes::import_mapping::suggest_labels_preview))
        .route("/api/imports/{source_id}/suggest-mapping-llm", post(routes::import_mapping::suggest_mapping_llm))
        .route("/api/imports/{source_id}/suggest-mapping-llm/preview", post(routes::import_mapping::suggest_mapping_llm_preview))
        .route("/api/imports/{source_id}/file-stats", get(routes::import_mapping::file_stats))
        .route("/api/imports/{source_id}/analyze-file", post(routes::import_mapping::analyze_file))
        .route("/api/sources/{source_id}/check-vocabulary", post(routes::import_mapping::check_vocabulary))
        .route("/api/imports/{source_id}/map-labels", post(routes::import_mapping::map_labels))
        .route("/api/imports/{source_id}/update-proposals", post(routes::import_mapping::update_proposals))
        .route("/api/imports/{source_id}/generate-examples", post(routes::import_mapping::generate_examples))
        .route("/api/imports/{source_id}/generate-examples/preview", post(routes::import_mapping::generate_examples_preview))
        .route("/api/sources/convert", post(routes::import_mapping::convert_source_file))
        .route(
            "/api/prompts",
            get(routes::prompts::list_prompts).post(routes::prompts::save_prompt),
        )
        .route("/api/prompts/{id}", delete(routes::prompts::delete_prompt))
        .route("/api/spacy-schemas", get(routes::target_schema::spacy_schemas))
        .route("/api/datasets/{id}/config-cfg", get(routes::api::export_config_cfg))
        .route("/api/fs/list", get(routes::api::fs_list))
        .route("/api/config/{step}", get(routes::api::get_step_config).put(routes::api::put_step_config))
        .route("/api/config/{step}/list", get(routes::api::list_configs_for_step))
        .route(
            "/api/config/{step}/{name}",
            get(routes::api::get_named_step_config)
                .put(routes::api::put_named_step_config)
                .delete(routes::api::delete_named_step_config),
        )

        .route("/api/vibe/capabilities", get(routes::vibe::capabilities))

        .route(

            "/api/workers",

            get(routes::workers::list_workers).post(routes::workers::spawn_worker),

        )

        .route("/api/workers/{id}", delete(routes::workers::stop_worker))

        .route("/api/workers/{id}/health", get(routes::workers::worker_health))

        .route("/ws/metrics", get(routes::ws::metrics_ws))

        .route("/ws/terminal", get(terminal::terminal_ws))

        .route("/ws/jobs", get(routes::ws::jobs_ws))

        .route("/api/settings/providers", get(routes::settings::list_providers).post(routes::settings::upsert_provider))

        .route("/api/settings/providers/{id}", delete(routes::settings::delete_provider))

        .route("/api/settings/providers/{id}/test", post(routes::settings::test_provider))
        .route(
            "/api/settings/providers/{id}/models",
            get(routes::settings::list_provider_models),
        )

        .route("/api/settings/vibe", get(routes::settings::get_vibe_settings).put(routes::settings::set_vibe_model))

        .route("/api/settings/assistant-default", get(routes::settings::get_assistant_default).put(routes::settings::set_assistant_default))

        .route("/api/assistant/status", get(routes::assistant::assistant_status))
        .route("/api/assistant/profiles", get(routes::assistant::list_profiles))
        .route("/api/assistant/profiles/{id}", put(routes::assistant::upsert_profile))
        .route("/api/assistant/spacy-status", get(routes::assistant::spacy_status))
        .route("/api/assistant/data-profile", get(routes::assistant::data_profile))
        .route("/api/assistant/turn", post(routes::assistant::assistant_turn))
        .route("/api/assistant/proposals", get(routes::assistant::list_proposals))
        .route("/api/assistant/proposals/accept", post(routes::assistant::accept_proposal))
        .route("/api/assistant/proposals/reject", post(routes::assistant::reject_proposal))
        .route("/api/assistant/docs/pull", post(routes::assistant::docs_pull))
        .route("/api/assistant/docs/search", get(routes::assistant::docs_search))

        .route("/api/openapi.json", get(openapi_json))

        .with_state(state.clone()).layer(axum::middleware::from_fn_with_state(state.clone(), require_token));



    if let Some(dist) = state.config.web_dist.clone() {

        // Static assets from the built frontend; every unknown path (deep

        // links like /runs) falls back to index.html so the SPA router takes

        // over.

        let index_path = dist.join("index.html");

        let spa_fallback = tower::service_fn(move |_req: axum::extract::Request| {

            let index_path = index_path.clone();

            async move {

                let body = match tokio::fs::read(&index_path).await {

                    Ok(body) => (

                        axum::http::StatusCode::OK,

                        "text/html; charset=utf-8",

                        body,

                    ),

                    Err(_) => (

                        axum::http::StatusCode::NOT_FOUND,

                        "text/plain; charset=utf-8",

                        b"index.html not found in COACH_WEB_DIST".to_vec(),

                    ),

                };

                let (status, content_type, payload) = body;

                let response = axum::response::Response::builder()

                    .status(status)

                    .header("content-type", content_type)

                    .body(axum::body::Body::from(payload))

                    .expect("static fallback response is buildable");

                Ok::<_, std::convert::Infallible>(response)

            }

        });

        let serve = ServeDir::new(dist).fallback(spa_fallback);

            app = app.fallback_service(serve);

    }

    app

}



async fn openapi_json() -> axum::Json<utoipa::openapi::OpenApi> {

    axum::Json(ApiDoc::openapi())

}



#[tokio::main]

async fn main() -> anyhow::Result<()> {

    tracing_subscriber::fmt()

        .with_env_filter(

            tracing_subscriber::EnvFilter::try_from_default_env()

                .unwrap_or_else(|_| "info,tower_http=info".into()),

        )

        .init();



    let config = AppConfig::from_env();

    let app_state = AppState::new(config.clone());

    let app = build_router(app_state.clone()).layer(TraceLayer::new_for_http());



    let (listener, port) = bind_listener(config.port, DEFAULT_PORT).await?;

    tracing::info!("coach-api listening on http://127.0.0.1:{port}");

    axum::serve(listener, app).await?;

    Ok(())

}



/// Bind to the explicit `COACH_PORT` when set; otherwise scan upward from

/// `base` (the default is `DEFAULT_PORT`, 8901) to avoid conflicts with other

/// local services.

async fn bind_listener(

    explicit_port: Option<u16>,

    base: u16,

) -> anyhow::Result<(tokio::net::TcpListener, u16)> {

    if let Some(port) = explicit_port {

        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));

        let listener = tokio::net::TcpListener::bind(addr)

            .await

            .map_err(|e| anyhow::anyhow!("COACH_PORT {port} requested but not bindable: {e}"))?;

        return Ok((listener, port));

    }

    for offset in 0..PORT_SCAN_TRIES {

        let port = base + offset;

        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));

        match tokio::net::TcpListener::bind(addr).await {

            Ok(listener) => return Ok((listener, port)),

            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {

                tracing::debug!(port, "port in use, trying next");

            }

            Err(e) => return Err(e.into()),

        }

    }

    Err(anyhow::anyhow!(

        "no free port found in {base}..{}",

        base + PORT_SCAN_TRIES

    ))

}



#[cfg(test)]

mod port_tests {

    use super::*;



    #[tokio::test]

    async fn explicit_port_binds_exactly() {

        // Off the scan range so tests never fight over ports.

        let explicit = 45100;

        let (listener, port) =

            bind_listener(Some(explicit), DEFAULT_PORT).await.unwrap();

        assert_eq!(port, explicit);

        drop(listener);

    }



    #[tokio::test]

    async fn scan_skips_occupied_base_port() {

        // Ephemeral base, so the test stays independent of what runs on 8901

        // in a developer environment (e.g. a live coach-api).

        let holder = tokio::net::TcpListener::bind(

            std::net::SocketAddr::from(([127, 0, 0, 1], 0)),

        )

        .await

        .unwrap();

        let base = holder.local_addr().unwrap().port();

        let (_listener, port) = bind_listener(None, base).await.unwrap();

        // The holder occupies the base port; the scan must land strictly

        // above it (rare external grabs in the ephemeral range can only push

        // it further up, never below).

        assert!(port > base);

        drop(holder);

    }

}



#[cfg(test)]

mod tests {

    use super::*;

    use axum::body::Body;

    use axum::http::Request;

    use tower::ServiceExt;

    /// Isolated temp data dir per test (SQLite would otherwise fight over
    /// `./data/coach.db` when tests run in parallel).
    fn test_data_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "coach-api-test-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }



    #[tokio::test]

    async fn health_endpoint_responds() {

        let app = build_router(AppState::new(AppConfig {

            port: None,

            token: None,

            web_dist: None,

            data_dir: Some(test_data_dir("health")),


        }));        let res = app

            .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())

            .await

            .unwrap();

        assert!(res.status().is_success());

        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();

        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(json["status"], "ok");

    }



    #[tokio::test]

    async fn session_roundtrip_over_http() {

        let app = build_router(AppState::new(AppConfig {

            port: None,

            token: None,

            web_dist: None,

            data_dir: Some(test_data_dir("sessions")),


        }));

        let res = app

            .oneshot(

                Request::post("/api/sessions")

                    .header("content-type", "application/json")

                    .body(Body::from(r#"{"name": "sprint-1"}"#))

                    .unwrap(),

            )

            .await

            .unwrap();

        assert!(res.status().is_success());

    }



    #[tokio::test]
    async fn curation_stage_imports_generated_examples() {
        let app = build_router(AppState::new(AppConfig {
            port: None,
            token: None,
            web_dist: None,
            data_dir: Some(test_data_dir("curation")),
        }));
        let stages = serde_json::json!([{
            "kind": "curation",
            "config": {
                "generated_examples": serde_json::json!({
                    "examples": [
                        {"text": "a laptop", "labels": ["Object", "Entity"], "type": "example"},
                        {"text": "part_of (relation, not entity)", "labels": [], "type": "negative"},
                        {"text": "A vs B", "labels": ["Object"], "type": "pair"}
                    ]
                }).to_string(),
            }
        }]);
        let create = serde_json::json!({ "name": "curation-test", "stages": stages });
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/data-runs")
                    .header("content-type", "application/json")
                    .body(Body::from(create.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let run: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let run_id = run["id"].as_str().unwrap().to_string();

        // Execute twice — the second pass must not duplicate anything.
        for _ in 0..2 {
            let res = app
                .clone()
                .oneshot(
                    Request::post(format!("/api/data-runs/{run_id}/execute"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert!(res.status().is_success());
        }

        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/api/data-runs/{run_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let run: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let dataset_id = run["dataset_id"].as_str().unwrap().to_string();

        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/api/datasets/{dataset_id}/items"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let items: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let arr = items.as_array().unwrap();
        // Multi-label example -> one item per label (2), negative -> default
        // label (1), pair -> 1 = 4 items, all raw, no duplicates after re-run.
        assert_eq!(arr.len(), 4, "items: {arr:?}");
        assert!(arr.iter().all(|i| i["status"].as_str() == Some("raw")));
        let mut labels: Vec<&str> = arr
            .iter()
            .map(|i| i["label"].as_str().unwrap())
            .collect();
        labels.sort_unstable();
        assert_eq!(labels, vec!["Entity", "Object", "Object", "negative"]);
        let kinds: Vec<&str> = arr.iter().map(|i| i["kind"].as_str().unwrap()).collect();
        assert!(kinds.contains(&"negative"));
        assert!(kinds.contains(&"pair"));
    }

    #[tokio::test]
    async fn curation_stage_reconcile_removes_orphans() {
        let app = build_router(AppState::new(AppConfig {
            port: None,
            token: None,
            web_dist: None,
            data_dir: Some(test_data_dir("curation-reconcile")),
        }));
        let doc_v1 = serde_json::json!({"examples": [
            {"text": "a laptop", "labels": ["object"], "type": "example"},
            {"text": "old leftover", "labels": ["object"], "type": "example"},
            {"text": "keep decided", "labels": ["object"], "type": "example"}
        ]});
        let create = serde_json::json!({
            "name": "reconcile-test",
            "stages": [{"kind": "curation", "config": {"generated_examples": doc_v1.to_string()}}]
        });
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/data-runs")
                    .header("content-type", "application/json")
                    .body(Body::from(create.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let run: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let run_id = run["id"].as_str().unwrap().to_string();

        let res = app
            .clone()
            .oneshot(
                Request::post(format!("/api/data-runs/{run_id}/execute"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());

        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/api/data-runs/{run_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let run: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let dataset_id = run["dataset_id"].as_str().unwrap().to_string();

        // Approve "keep decided" — a user decision must survive any re-import.
        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/api/datasets/{dataset_id}/items"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let items: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let decided = items
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["text"].as_str() == Some("keep decided"))
            .unwrap()
            .clone();
        let approve = serde_json::json!({
            "id": decided["id"].as_str().unwrap(),
            "text": "keep decided",
            "label": "object",
            "status": "approved"
        });
        let res = app
            .clone()
            .oneshot(
                Request::put(format!("/api/datasets/{dataset_id}/items"))
                    .header("content-type", "application/json")
                    .body(Body::from(approve.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());

        // Re-import with a changed document: "old leftover" and "keep decided"
        // are gone from the document, "a phone" is new.
        let doc_v2 = serde_json::json!({"examples": [
            {"text": "a laptop", "labels": ["object"], "type": "example"},
            {"text": "a phone", "labels": ["object"], "type": "example"}
        ]});
        let update = serde_json::json!({
            "stages": [{"kind": "curation", "config": {"generated_examples": doc_v2.to_string()}}]
        });
        let res = app
            .clone()
            .oneshot(
                Request::put(format!("/api/data-runs/{run_id}"))
                    .header("content-type", "application/json")
                    .body(Body::from(update.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());
        let res = app
            .clone()
            .oneshot(
                Request::post(format!("/api/data-runs/{run_id}/execute"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let run: serde_json::Value = serde_json::from_slice(&body).unwrap();
        // Exactly one raw orphan ("old leftover") removed; the approved item
        // is never touched even though its text left the document.
        assert_eq!(
            run["results"]["stage_0_curation"]["removed_orphans"].as_u64(),
            Some(1),
            "results: {}",
            run["results"]
        );

        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/api/datasets/{dataset_id}/items"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let items: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let arr = items.as_array().unwrap();
        assert_eq!(arr.len(), 3, "items: {arr:?}");
        let texts: Vec<&str> = arr
            .iter()
            .map(|i| i["text"].as_str().unwrap())
            .collect();
        assert!(!texts.contains(&"old leftover"), "orphan was not removed");
        let decided = arr
            .iter()
            .find(|i| i["text"].as_str() == Some("keep decided"))
            .expect("approved item must survive the reconcile");
        assert_eq!(decided["status"].as_str(), Some("approved"));
        assert!(texts.contains(&"a phone"), "new example was not imported");
    }

    #[tokio::test]
    async fn curation_stage_multi_label_import() {
        let app = build_router(AppState::new(AppConfig {
            port: None,
            token: None,
            web_dist: None,
            data_dir: Some(test_data_dir("curation-multilabel")),
        }));
        let doc = serde_json::json!({"examples": [
            {"text": "a laptop", "labels": ["entity", "continuant", "object"], "type": "example"},
            {"text": "part_of (relation)", "labels": [], "type": "negative"}
        ]});
        let create = serde_json::json!({
            "name": "multilabel-test",
            "stages": [{"kind": "curation", "config": {
                "generated_examples": doc.to_string(),
                "multi_label": true
            }}]
        });
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/data-runs")
                    .header("content-type", "application/json")
                    .body(Body::from(create.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let run: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let run_id = run["id"].as_str().unwrap().to_string();

        let res = app
            .clone()
            .oneshot(
                Request::post(format!("/api/data-runs/{run_id}/execute"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_success());
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let run: serde_json::Value = serde_json::from_slice(&body).unwrap();
        // One item per example (2, not 4), mode reported.
        assert_eq!(run["results"]["stage_0_curation"]["added"].as_u64(), Some(2));
        assert_eq!(
            run["results"]["stage_0_curation"]["mode"].as_str(),
            Some("multi_label")
        );
        let dataset_id = run["dataset_id"].as_str().unwrap().to_string();

        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/api/datasets/{dataset_id}/items"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let items: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let arr = items.as_array().unwrap();
        assert_eq!(arr.len(), 2, "items: {arr:?}");
        let laptop = arr
            .iter()
            .find(|i| i["text"].as_str() == Some("a laptop"))
            .expect("laptop item missing");
        // Canonical label = most specific (last) entry; full path in labels.
        assert_eq!(laptop["label"].as_str(), Some("object"));
        assert_eq!(
            laptop["labels"].as_array().unwrap().len(),
            3,
            "labels array: {laptop}"
        );
        assert_eq!(laptop["labels"][0].as_str(), Some("entity"));
        assert_eq!(laptop["labels"][2].as_str(), Some("object"));
        let negative = arr
            .iter()
            .find(|i| i["text"].as_str() == Some("part_of (relation)"))
            .expect("negative item missing");
        assert_eq!(negative["label"].as_str(), Some("negative"));
        assert_eq!(negative["labels"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]

    async fn query_parses() {

        let app = build_router(AppState::new(AppConfig {

            port: None,

            token: None,

            web_dist: None,

            data_dir: Some(test_data_dir("query")),


        }));

        let res = app

            .oneshot(

                Request::post("/api/query")

                    .header("content-type", "application/json")

                    .body(Body::from(

                        r#"{"query": "run.name == \"x\" and metrics.cats_score > 0.9"}"#,

                    ))

                    .unwrap(),

            )

            .await

            .unwrap();

        assert!(res.status().is_success());

        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();

        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(

            json["parsed"],

            "run.name == \"x\" and metrics.cats_score > 0.9"

        );

    }

}
