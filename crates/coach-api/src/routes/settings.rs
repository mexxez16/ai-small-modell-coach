//! Settings REST routes: chat provider management (persisted in
//! `<data_dir>/providers.json`).

use crate::api_error::ApiError;
use crate::providers::{new_provider, ProviderKind};
use crate::state::AppState;
use axum::{extract::Path as AxumPath, extract::State, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::json;

use serde::Serialize;

/// Deserialize helper for patch semantics: distinguishes "absent" (keep the
/// stored value) from "null" (clear it) — absent → None, null → Some(None),
/// value → Some(Some(v)).
fn de_double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Ok(Some(<Option<T> as serde::Deserialize>::deserialize(d)?))
}

#[derive(Debug, Deserialize)]
pub struct UpsertProvider {
    /// Present for updates; absent creates a new provider.
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// Optional context window in tokens; defaults to 8192 when absent.
    #[serde(default)]
    pub num_ctx: Option<u32>,
    /// Per-model context windows (model id → tokens).
    #[serde(default)]
    pub model_contexts: Option<std::collections::BTreeMap<String, u32>>,
    /// Send the effective num_ctx in the chat request (Ollama options.num_ctx).
    #[serde(default)]
    pub send_num_ctx: Option<bool>,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default, deserialize_with = "de_double_option")]
    pub max_tokens: Option<Option<u32>>,
    #[serde(default, deserialize_with = "de_double_option")]
    pub top_p: Option<Option<f32>>,
    /// Vibe CLI: --approval-policy (absent keeps, null/empty clears).
    #[serde(default, deserialize_with = "de_double_option")]
    pub approval_policy: Option<Option<String>>,
    /// Vibe CLI: --thinking (absent keeps, null/empty clears).
    #[serde(default, deserialize_with = "de_double_option")]
    pub thinking: Option<Option<String>>,
}

pub async fn list_providers(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({
        "providers": state.provider_store.list(true),
        "defaults": {
            "num_ctx": crate::providers::default_num_ctx_pub(),
            "temperature": ((crate::providers::default_temperature_pub() as f64 * 100.0).round() / 100.0),
        },
    }))
}

pub async fn upsert_provider(
    State(state): State<AppState>,
    Json(body): Json<UpsertProvider>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let kind = match body.kind.as_str() {
        "openai_compatible" | "openai-compatible" | "openai" => ProviderKind::OpenAiCompatible,
        "vibe" => ProviderKind::Vibe,
        other => {
            return Err(coach_core::CoreError::InvalidQuery(format!(
                "unknown provider kind {other:?} (use openai_compatible or vibe)"
            ))
            .into())
        }
    };
    let mut provider = match body.id.as_deref() {
        Some(existing_id) if !existing_id.is_empty() => {
            let mut existing = state
                .provider_store
                .get(existing_id)
                .ok_or(coach_core::CoreError::NotFound(format!("provider {existing_id}")))?;
            existing.name = body.name;
            existing.kind = kind;
            existing.base_url = body.base_url.filter(|u| !u.is_empty());
            existing.model = body.model.filter(|m| !m.is_empty());
            existing.api_key = body.api_key.filter(|k| !k.is_empty() && !k.ends_with('…'));
            if let Some(n) = body.num_ctx {
                // 0 is never a meaningful window; clamp to keep divisors safe.
                existing.num_ctx = n.max(1);
            }
            if let Some(mut mc) = body.model_contexts {
                for v in mc.values_mut() {
                    *v = (*v).max(1);
                }
                existing.model_contexts = mc;
            }
            if let Some(f) = body.send_num_ctx {
                existing.send_num_ctx = f;
            }
            if let Some(t) = body.temperature {
                existing.temperature = t;
            }
            if let Some(v) = body.max_tokens {
                existing.max_tokens = v;
            }
            if let Some(v) = body.top_p {
                existing.top_p = v;
            }
            if let Some(v) = &body.approval_policy {
                existing.approval_policy = v.clone().filter(|s| !s.is_empty());
            }
            if let Some(v) = &body.thinking {
                existing.thinking = v.clone().filter(|s| !s.is_empty());
            }
            existing
        }
        _ => {
            let mut p = new_provider(body.name, kind, body.base_url, body.api_key, body.model);
            if let Some(n) = body.num_ctx {
                p.num_ctx = n.max(1);
            }
            if let Some(mut mc) = body.model_contexts {
                for v in mc.values_mut() {
                    *v = (*v).max(1);
                }
                p.model_contexts = mc;
            }
            if let Some(f) = body.send_num_ctx {
                p.send_num_ctx = f;
            }
            if let Some(t) = body.temperature {
                p.temperature = t;
            }
            if let Some(v) = body.max_tokens {
                p.max_tokens = v;
            }
            if let Some(v) = body.top_p {
                p.top_p = v;
            }
            if let Some(v) = &body.approval_policy {
                p.approval_policy = v.clone().filter(|s| !s.is_empty());
            }
            if let Some(v) = &body.thinking {
                p.thinking = v.clone().filter(|s| !s.is_empty());
            }
            p
        }
    };
    if provider.kind == ProviderKind::OpenAiCompatible && provider.base_url.is_none() {
        provider.base_url = Some("https://api.mistral.ai/v1".into());
    }
    let saved = state.provider_store.upsert(provider);
    Ok(Json(json!({"provider": saved.masked()})))
}

pub async fn delete_provider(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<StatusCode, ApiError> {
    if state.provider_store.delete(&id) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(coach_core::CoreError::NotFound(format!("provider {id}")).into())
    }
}

/// Connectivity test: OpenAI-compatible → GET {base}/models with the key;
/// vibe → binary present on PATH.
pub async fn test_provider(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let provider = state
        .provider_store
        .get(&id)
        .ok_or(coach_core::CoreError::NotFound(format!("provider {id}")))?;
    match &provider.kind {
        ProviderKind::Vibe => {
            let available = std::env::var("PATH")
                .map(|path| {
                    std::env::split_paths(&path)
                        .map(|dir| dir.join("vibe"))
                        .find(|candidate| candidate.is_file())
                        .is_some()
                })
                .unwrap_or(false)
                || std::env::var("COACH_VIBE_BIN")
                    .map(|bin| std::path::Path::new(&bin).exists())
                    .unwrap_or(false);
            Ok(Json(json!({
                "ok": available,
                "detail": if available { "vibe binary found" } else { "vibe binary not on PATH (or set COACH_VIBE_BIN)" },
            })))
        }
        ProviderKind::OpenAiCompatible => {
            let base = provider
                .base_url
                .clone()
                .unwrap_or_else(|| "https://api.mistral.ai/v1".into());
            if let Some(key) = provider.api_key.as_deref() {
                if !key.is_empty() && !key.ends_with('…') && !crate::providers::base_allows_key(&base) {
                    return Ok(Json(json!({
                        "ok": false,
                        "detail": format!("refusing to send the API key to a non-https, non-localhost base_url: {base}"),
                    })));
                }
            }
            let url = format!("{}/models", base.trim_end_matches('/'));
            let mut request = state.http_client.get(&url);
            if let Some(key) = provider.api_key.as_deref() {
                if !key.is_empty() && !key.ends_with('…') {
                    request = request.bearer_auth(key);
                }
            }
            let result = tokio::time::timeout(std::time::Duration::from_secs(10), request.send()).await;
            match result {
                Ok(Ok(response)) => {
                    let status = response.status();
                    Ok(Json(json!({
                        "ok": status.is_success(),
                        "detail": format!("GET {url} -> {status}"),
                    })))
                }
                Ok(Err(err)) => Ok(Json(json!({
                    "ok": false,
                    "detail": format!("connection failed: {err}"),
                }))),
                Err(_) => Ok(Json(json!({
                    "ok": false,
                    "detail": "timeout after 10s",
                }))),
            }
        }
    }
}

/// `GET /api/settings/providers/{id}/models` — dynamic model list.
///
/// OpenAI-compatible: `GET {base_url}/models` (OpenAI `data[].id` and Ollama
/// `models[].name` shapes); Ollama context windows best-effort via the native
/// `POST /api/show` (`parameters` string contains `num_ctx N`).
/// Vibe: `$VIBE_HOME/model_catalog_cache.json` — catalog format adapted from
/// Overgraph UI `src/assistant.rs::parse_catalog`; `max_context_length` per
/// model becomes the dynamic context window when present, and
/// `parameters.reasoning` becomes the model's thinking levels. The response
/// also carries the global thinking levels from `vibe config schema`.
pub async fn list_provider_models(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let provider = state
        .provider_store
        .get(&id)
        .ok_or(coach_core::CoreError::NotFound(format!("provider {id}")))?;
    match &provider.kind {
        ProviderKind::Vibe => {
            let home = std::env::var("VIBE_HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|_| {
                    std::env::var("HOME")
                        .map(|h| std::path::PathBuf::from(h).join(".vibe"))
                        .unwrap_or_else(|_| std::path::PathBuf::from(".vibe"))
                });
            let catalog_path = home.join("model_catalog_cache.json");
            let text = std::fs::read_to_string(&catalog_path).map_err(|_| {
                ApiError(coach_core::CoreError::NotFound(format!(
                    "vibe model catalog not found: {} (run vibe once to create it)",
                    catalog_path.display()
                )))
            })?;
            let mut models: Vec<serde_json::Value> = Vec::new();
            if let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(entries) = root.as_object() {
                    for (_, entry) in entries {
                        let Some(list) = entry
                            .get("payload")
                            .and_then(|p| p.get("models"))
                            .and_then(|m| m.as_array())
                        else {
                            continue;
                        };
                        for m in list {
                            let Some(mid) = m.get("id").and_then(|v| v.as_str()) else {
                                continue;
                            };
                            if mid.is_empty() {
                                continue;
                            }
                            let label = m.get("label").and_then(|v| v.as_str()).unwrap_or(mid);
                            let num_ctx = m
                                .get("max_context_length")
                                .and_then(|v| v.as_u64())
                                .map(|n| n as u32);
                            // Thinking levels the model lists (catalog
                            // parameters.reasoning) — passed to --thinking
                            // verbatim, as `vibe --help` documents.
                            let thinking_levels: Vec<String> = m
                                .get("parameters")
                                .and_then(|p| p.get("reasoning"))
                                .and_then(|r| r.as_array())
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x.as_str().map(String::from))
                                        .collect()
                                })
                                .unwrap_or_default();
                            models.push(serde_json::json!({
                                "id": mid,
                                "label": label,
                                "num_ctx": num_ctx,
                                "thinking_levels": thinking_levels,
                            }));
                        }
                    }
                }
            }
            models.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
            models.dedup_by(|a, b| a["id"].as_str() == b["id"].as_str());
            let active = vibe_config_path().as_ref().and_then(|p| read_vibe_active_model(p));
            Ok(Json(serde_json::json!({
                "models": models,
                "source": "vibe_catalog",
                "active_model": active,
                "thinking_levels": vibe_thinking_levels(),
            })))
        }
        ProviderKind::OpenAiCompatible => {
            let base = provider
                .base_url
                .clone()
                .unwrap_or_else(|| "https://api.mistral.ai/v1".into());
            if let Some(key) = provider.api_key.as_deref() {
                if !key.is_empty() && !key.ends_with('…') && !crate::providers::base_allows_key(&base) {
                    return Err(ApiError(coach_core::CoreError::InvalidQuery(format!(
                        "refusing to send the API key to a non-https, non-localhost base_url: {base}"
                    ))));
                }
            }
            let url = format!("{}/models", base.trim_end_matches('/'));
            let mut request = state.http_client.get(&url);
            if let Some(key) = provider.api_key.as_deref() {
                if !key.is_empty() && !key.ends_with('…') {
                    request = request.bearer_auth(key);
                }
            }
            let response = tokio::time::timeout(std::time::Duration::from_secs(15), request.send()).await;
            let response = match response {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => {
                    return Err(coach_core::CoreError::InvalidQuery(format!("GET {url} failed: {e}")).into())
                }
                Err(_) => {
                    return Err(coach_core::CoreError::InvalidQuery(format!("GET {url} timed out after 15s")).into())
                }
            };
            if !response.status().is_success() {
                let status = response.status();
                return Err(coach_core::CoreError::InvalidQuery(format!("GET {url} -> {status}")).into());
            }
            let value: serde_json::Value = response.json().await.map_err(|e| {
                coach_core::CoreError::InvalidQuery(format!("invalid JSON from {url}: {e}"))
            })?;
            // OpenAI shape: {"data": [{"id": ...}]}; Ollama shape: {"models": [{"name": ...}]}.
            let mut ids: Vec<String> = Vec::new();
            if let Some(data) = value.get("data").and_then(|d| d.as_array()) {
                for m in data {
                    if let Some(mid) = m.get("id").and_then(|v| v.as_str()) {
                        ids.push(mid.to_string());
                    }
                }
            } else if let Some(list) = value.get("models").and_then(|d| d.as_array()) {
                for m in list {
                    if let Some(mid) = m
                        .get("name")
                        .or_else(|| m.get("model"))
                        .and_then(|v| v.as_str())
                    {
                        ids.push(mid.to_string());
                    }
                }
            }
            ids.sort();
            ids.dedup();
            // Ollama best-effort context windows via the native /api/show.
            let is_ollama = base.contains(":11434");
            let native = base.trim_end_matches('/').trim_end_matches("/v1").to_string();
            let capped: Vec<String> = ids.iter().take(25).cloned().collect();
            // Query context windows in parallel — sequential calls could take
            // up to 25 × 4s worst case.
            let mut contexts: Vec<Option<u32>> = vec![None; capped.len()];
            if is_ollama {
                let shows = capped.iter().map(|mid| {
                    let client = state.http_client.clone();
                    let url = format!("{native}/api/show");
                    let body = serde_json::json!({"name": mid});
                    async move {
                        tokio::time::timeout(
                            std::time::Duration::from_secs(4),
                            client.post(url).json(&body).send(),
                        )
                        .await
                    }
                });
                let results = futures_util::future::join_all(shows).await;
                for (i, res) in results.into_iter().enumerate() {
                    if let Ok(Ok(resp)) = res {
                        if let Ok(v) = resp.json::<serde_json::Value>().await {
                            if let Some(params) = v.get("parameters").and_then(|p| p.as_str()) {
                                for line in params.lines() {
                                    let mut it = line.split_whitespace();
                                    if it.next() == Some("num_ctx") {
                                        contexts[i] = it.next().and_then(|n| n.parse::<u32>().ok());
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let models: Vec<serde_json::Value> = capped
                .iter()
                .zip(contexts.iter())
                .map(|(mid, num_ctx)| serde_json::json!({
                    "id": mid,
                    "label": mid,
                    "num_ctx": num_ctx,
                    "thinking_levels": [],
                }))
                .collect();
            Ok(Json(serde_json::json!({
                "models": models,
                "source": if is_ollama { "ollama_models+show" } else { "openai_models" },
                "thinking_levels": [],
            })))
        }
    }
}

/// Global vibe thinking levels, parsed once from `vibe config schema`
/// (`$defs.ThinkingLevel.examples`). Cached — the schema does not change at
/// runtime. Empty when the CLI is unavailable or the schema unparseable.
fn vibe_thinking_levels() -> Vec<String> {
    static CACHE: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let bin = std::env::var("COACH_VIBE_BIN").unwrap_or_else(|_| "vibe".into());
            let Ok(out) = std::process::Command::new(bin).args(["config", "schema"]).output() else {
                return Vec::new();
            };
            if !out.status.success() {
                return Vec::new();
            }
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
                return Vec::new();
            };
            v.get("$defs")
                .and_then(|d| d.get("ThinkingLevel"))
                .and_then(|t| t.get("examples"))
                .and_then(|e| e.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        })
        .clone()
}

/// Path of the Vibe CLI user config (`~/.vibe/config.toml`).
fn vibe_config_path() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|home| {
        std::path::PathBuf::from(home).join(".vibe").join("config.toml")
    })
}

/// Read the `active_model` line out of the Vibe CLI config, if present.
fn read_vibe_active_model(path: &std::path::Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("active_model") {
            let value = trimmed
                .split_once('=')
                .and_then(|(_, rhs)| rhs.trim().trim_matches('"').to_string().into());
            return value;
        }
    }
    None
}

#[derive(Debug, Serialize)]
pub struct VibeSettings {
    pub config_path: String,
    pub config_exists: bool,
    pub active_model: Option<String>,
}

pub async fn get_vibe_settings() -> Json<VibeSettings> {
    let path = vibe_config_path();
    let config_path = path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "~/.vibe/config.toml".into());
    let active_model = path.as_ref().and_then(|p| read_vibe_active_model(p));
    Json(VibeSettings {
        config_path,
        config_exists: path.as_ref().map(|p| p.exists()).unwrap_or(false),
        active_model,
    })
}

#[derive(Debug, Deserialize)]
pub struct VibeModelBody {
    pub active_model: String,
}

/// Write `active_model` into the Vibe CLI config (create the file with just
/// this key when it does not exist yet; otherwise replace the existing line
/// in place so all other settings are preserved).
pub async fn set_vibe_model(
    Json(body): Json<VibeModelBody>,
) -> Result<Json<VibeSettings>, ApiError> {
    let model = body.active_model.trim().to_string();
    if model.is_empty() {
        return Err(coach_core::CoreError::InvalidQuery(
            "active_model must not be empty".into(),
        )
        .into());
    }
    let Some(path) = vibe_config_path() else {
        return Err(coach_core::CoreError::InvalidQuery(
            "cannot resolve $HOME — no Vibe config location".into(),
        )
        .into());
    };
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    let mut replaced = false;
    let mut lines: Vec<String> = Vec::new();
    for line in content.lines() {
        if !replaced && line.trim_start().starts_with("active_model") {
            lines.push(format!("active_model = \"{}\"", model.replace('"', "")));
            replaced = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if !replaced {
        lines.insert(0, format!("active_model = \"{}\"", model.replace('"', "")));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| coach_core::CoreError::Io(e))?;
    }
    std::fs::write(&path, lines.join("\n") + "\n")
        .map_err(|e| coach_core::CoreError::Io(e))?;
    Ok(Json(VibeSettings {
        config_path: path.display().to_string(),
        config_exists: true,
        active_model: Some(model),
    }))
}

/// Default assistant provider — surfaced/edited in Settings; stored in
/// `providers.json` next to the providers themselves (single source of truth).
#[derive(Debug, Serialize)]
pub struct AssistantDefault {
    pub default_assistant: Option<String>,
    /// OpenAI-compatible providers available to pick from.
    pub providers: Vec<serde_json::Value>,
}

pub async fn get_assistant_default(State(state): State<AppState>) -> Json<AssistantDefault> {
    let providers = state
        .provider_store
        .list(true)
        .into_iter()
        .filter(|p| p.kind == crate::providers::ProviderKind::OpenAiCompatible)
        .map(|p| serde_json::json!({"id": p.id, "name": p.name, "model": p.model}))
        .collect();
    Json(AssistantDefault {
        default_assistant: state.provider_store.default_assistant(),
        providers,
    })
}

#[derive(Debug, Deserialize)]
pub struct AssistantDefaultBody {
    #[serde(default)]
    pub provider_id: Option<String>,
}

pub async fn set_assistant_default(
    State(state): State<AppState>,
    Json(body): Json<AssistantDefaultBody>,
) -> Result<Json<AssistantDefault>, ApiError> {
    // Only accept a provider id that actually exists and is usable.
    if let Some(id) = &body.provider_id {
        let exists = state
            .provider_store
            .get(id)
            .map(|p| p.kind == crate::providers::ProviderKind::OpenAiCompatible)
            .unwrap_or(false);
        if !exists {
            return Err(coach_core::CoreError::NotFound(format!(
                "provider {id}"
            ))
            .into());
        }
    }
    state.provider_store.set_default_assistant(body.provider_id.clone());
    Ok(Json(AssistantDefault {
        default_assistant: state.provider_store.default_assistant(),
        providers: state
            .provider_store
            .list(true)
            .into_iter()
            .filter(|p| p.kind == crate::providers::ProviderKind::OpenAiCompatible)
            .map(|p| serde_json::json!({"id": p.id, "name": p.name, "model": p.model}))
            .collect(),
    }))
}
