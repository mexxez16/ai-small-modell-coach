//! Chat provider configuration: which AI backends the chat dock can connect
//! to. Supports any OpenAI-compatible endpoint (Mistral API, Ollama, LM
//! Studio, llama.cpp server, vLLM, ...) and the Mistral Vibe CLI.
//!
//! Providers are stored in `<data_dir>/providers.json` so they survive
//! restarts. API keys are never returned by the REST API in cleartext — the
//! list endpoint masks them.

use serde::{Deserialize, Serialize};
use std::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// OpenAI-compatible chat API (`{base_url}/chat/completions`).
    #[serde(rename = "openai_compatible", alias = "open_ai_compatible")]
    OpenAiCompatible,
    /// Mistral Vibe CLI, spawned as a PTY scoped to the workspace dir.
    Vibe,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    /// OpenAI-compatible only: e.g. `http://localhost:11434/v1` (Ollama),
    /// `https://api.mistral.ai/v1` (Mistral), `http://localhost:1234/v1`.
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// Model context window in tokens (e.g. Ollama num_ctx). Used to derive
    /// prompt budgets (label-value cap, sample size, chunking threshold).
    #[serde(default = "default_num_ctx")]
    pub num_ctx: u32,
    /// Per-model context windows in tokens (model id → window). Wins over
    /// the provider-level num_ctx when the called model is listed — filled
    /// from the dynamic model list (GET /models, Vibe catalog) or edited
    /// manually in Settings.
    #[serde(default)]
    pub model_contexts: std::collections::BTreeMap<String, u32>,
    /// When true, the effective num_ctx is sent in the chat request
    /// (Ollama/llama.cpp `options.num_ctx`). Default false — some servers
    /// reject unknown request fields.
    #[serde(default)]
    pub send_num_ctx: bool,
    /// Sampling temperature for chat calls (0.2 was previously hardcoded).
    #[serde(default = "default_temperature")]
    pub temperature: f32,
    /// Optional max completion tokens per call.
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Optional nucleus sampling.
    #[serde(default)]
    pub top_p: Option<f32>,
    /// Vibe CLI only: approval policy passed as `--approval-policy`.
    #[serde(default)]
    pub approval_policy: Option<String>,
    /// Vibe CLI only: thinking level passed as `--thinking`.
    #[serde(default)]
    pub thinking: Option<String>,
}

fn default_temperature() -> f32 {
    0.2
}

fn default_num_ctx() -> u32 {
    8192
}

/// Public wrapper so other modules can use it as a serde default.
pub fn default_num_ctx_pub() -> u32 {
    default_num_ctx()
}

/// Public wrapper for the sampling-temperature default.
pub fn default_temperature_pub() -> f32 {
    default_temperature()
}

/// API-key protection (rule adapted from Overgraph UI): a bearer key only
/// goes to https:// or loopback hosts.
pub fn base_allows_key(base: &str) -> bool {
    let b = base.trim();
    if b.starts_with("https://") {
        return true;
    }
    let after = b.split_once("://").map(|(_, r)| r).unwrap_or(b);
    let host = if let Some(rest) = after.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        after.split(['/', ':']).next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

impl Provider {
    /// Effective context window for the configured model: the per-model
    /// entry wins, then the provider-level num_ctx (default 8192).
    pub fn effective_num_ctx(&self) -> u32 {
        self.model
            .as_deref()
            .and_then(|m| self.model_contexts.get(m))
            .copied()
            .unwrap_or(self.num_ctx)
    }

    /// Cleartext-safe view for the REST API.
    pub fn masked(&self) -> Provider {
        let mut out = self.clone();
        if let Some(key) = &out.api_key {
            let prefix: String = key.chars().take(3).collect();
            out.api_key = Some(format!("{prefix}…"));
        }
        out
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProviderFile {
    providers: Vec<Provider>,
    /// Optional designated default for the assistant (a provider id).
    #[serde(default)]
    default_assistant: Option<String>,
}

pub struct ProviderStore {
    path: std::path::PathBuf,
    inner: RwLock<ProviderFile>,
}

impl ProviderStore {
    pub fn load(data_dir: &std::path::Path) -> Self {
        let path = data_dir.join("providers.json");
        let file: ProviderFile = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<ProviderFile>(&bytes).unwrap_or_default(),
            Err(_) => ProviderFile::default(),
        };
        ProviderStore {
            path,
            inner: RwLock::new(file),
        }
    }

    /// The designated default for the assistant, if set.
    pub fn default_assistant(&self) -> Option<String> {
        self.inner.read().unwrap().default_assistant.clone()
    }

    /// Set or clear the assistant default (None clears).
    pub fn set_default_assistant(&self, provider_id: Option<String>) {
        let mut file = self.inner.write().unwrap();
        file.default_assistant = provider_id.filter(|id| !id.is_empty());
        self.persist(&file);
    }

    pub fn list(&self, mask_keys: bool) -> Vec<Provider> {
        self.inner
            .read()
            .unwrap()
            .providers
            .iter()
            .map(|p| if mask_keys { p.masked() } else { p.clone() })
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Provider> {
        self.inner
            .read()
            .unwrap()
            .providers
            .iter()
            .find(|p| p.id == id)
            .cloned()
    }

    pub fn upsert(&self, provider: Provider) -> Provider {
        let provider_id = provider.id.clone();
        let mut file = self.inner.write().unwrap();
        if let Some(existing) = file.providers.iter_mut().find(|p| p.id == provider_id) {
            // Keep the real key when the update sends a masked/empty one.
            let key = match provider.api_key.as_deref() {
                Some(k) if !k.is_empty() && k.ends_with('…') || (k.len() == 4 && k.ends_with('…')) => {
                    existing.api_key.clone()
                }
                Some(k) if !k.is_empty() => Some(k.to_string()),
                _ => existing.api_key.clone(),
            };
            *existing = provider;
            existing.api_key = key;
        } else {
            file.providers.push(provider.clone());
        }
        self.persist(&file);
        file.providers
            .iter()
            .find(|p| p.id == provider_id)
            .cloned()
            .expect("provider just inserted/updated")
    }

    pub fn delete(&self, id: &str) -> bool {
        let mut file = self.inner.write().unwrap();
        let before = file.providers.len();
        file.providers.retain(|p| p.id != id);
        let removed = file.providers.len() != before;
        if removed {
            self.persist(&file);
        }
        removed
    }

    fn persist(&self, file: &ProviderFile) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = self.path.with_extension("json.tmp");
        if serde_json::to_writer_pretty(std::fs::File::create(&tmp).expect("create tmp config"), file).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

pub fn new_provider(
    name: String,
    kind: ProviderKind,
    base_url: Option<String>,
    api_key: Option<String>,
    model: Option<String>,
) -> Provider {
    Provider {
        id: coach_core::model::new_id(),
        name,
        kind,
        num_ctx: default_num_ctx(),
        model_contexts: Default::default(),
        send_num_ctx: false,
        temperature: default_temperature(),
        max_tokens: None,
        top_p: None,
        approval_policy: None,
        thinking: None,
        base_url,
        api_key,
        model,
    }
}
