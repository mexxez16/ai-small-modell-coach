//! Pipeline tunables (label-suggest budgets, chunking threshold), persisted in
//! `<data_dir>/config/pipeline.json`. Defaults are derived from the provider's
//! context window (num_ctx) so prompts never silently exceed it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestCfg {
    /// Hard cap for distinct label-field values shown in the schema block.
    /// None = derive from the provider context window.
    pub label_value_cap: Option<usize>,
    /// Character budget for the item sample sent to the model. Default
    /// 60_000 aligns with the 4.1 mapping excerpt budget so 4.2 sees the
    /// same data volume by default.
    pub sample_char_budget: usize,
    /// Max sample values shown per key in the schema-evidence block.
    pub schema_sample_cap: usize,
    /// Prompt-chunking mode for suggest-labels: "off" (legacy: sample +
    /// discovery batches), "auto" (single call when all rows fit the chunk
    /// budget, else chunk calls), "on" (always chunk at the chunk size).
    pub chunk_mode: String,
    /// Chunk size in tokens for chunked suggestion calls (converted to
    /// chars via CHARS_PER_TOKEN). Large values allowed — the ceiling is
    /// the provider context window, checked deterministically.
    pub chunk_tokens: usize,
    /// Max chunk calls per suggestion run (even-spread cap).
    pub chunk_max_calls: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PreprocCfg {
    /// Fraction of the context window usable for the source text
    /// (num_ctx * 4 chars/token * factor). Above it, chunking is recommended.
    pub context_safety_factor: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MappingCfg {
    /// Character budget for the content excerpt in the 4.1 mapping-suggestion
    /// prompt (suggest-mapping-llm).
    pub excerpt_budget: usize,
    /// Character chunk size for the whole-file LLM analysis (analyze-file).
    pub analysis_chunk_chars: usize,
    /// Max chunks for the whole-file LLM analysis (analyze-file, even-spread
    /// cap). Higher values let the model see more of large files at the cost
    /// of more LLM calls.
    pub max_analysis_chunks: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExamplesCfg {
    /// Max row-chunks per generate-examples run (even-spread cap). Higher
    /// values let the model see more of large files at the cost of more
    /// LLM calls (chunks x example types).
    pub max_chunks: usize,
    /// Default target examples per label when the request does not send
    /// examples_per_label (API-direct calls; the UI always sends its input
    /// value). Keep in sync with the UI default in DataRuns.tsx.
    pub default_per_label: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PipelineConfig {
    pub suggest: SuggestCfg,
    pub preprocessing: PreprocCfg,
    pub mapping: MappingCfg,
    pub examples: ExamplesCfg,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            suggest: SuggestCfg {
                label_value_cap: None,
                sample_char_budget: 60_000,
                schema_sample_cap: 20,
                chunk_mode: "off".into(),
                chunk_tokens: 8_000,
                chunk_max_calls: 6,
            },
            preprocessing: PreprocCfg {
                context_safety_factor: 0.6,
            },
            mapping: MappingCfg {
                excerpt_budget: 60_000,
                analysis_chunk_chars: 8_000,
                max_analysis_chunks: 8,
            },
            examples: ExamplesCfg {
                max_chunks: 8,
                default_per_label: 8,
            },
        }
    }
}

impl Default for SuggestCfg {
    fn default() -> Self {
        PipelineConfig::default().suggest
    }
}

impl Default for PreprocCfg {
    fn default() -> Self {
        PipelineConfig::default().preprocessing
    }
}

impl Default for MappingCfg {
    fn default() -> Self {
        PipelineConfig::default().mapping
    }
}

impl Default for ExamplesCfg {
    fn default() -> Self {
        PipelineConfig::default().examples
    }
}

/// Rough chars-per-token estimate for prompt budgeting.
pub const CHARS_PER_TOKEN: f64 = 4.0;
/// Average label length used when deriving the label-value cap.
pub const AVG_LABEL_CHARS: usize = 20;
/// Share of the prompt budget reserved for the label-value list.
pub const LABEL_LIST_BUDGET_SHARE: f64 = 0.5;

impl PipelineConfig {
    pub fn load(data_dir: &std::path::Path) -> Self {
        let path = data_dir.join("config").join("pipeline.json");
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Effective cap for label values shown to the model: explicit config wins,
    /// otherwise derived from the provider context window.
    pub fn label_value_cap(&self, num_ctx: u32) -> usize {
        if let Some(cap) = self.suggest.label_value_cap {
            return cap;
        }
        let budget_chars = num_ctx as f64 * CHARS_PER_TOKEN * self.preprocessing.context_safety_factor;
        let label_budget = budget_chars * LABEL_LIST_BUDGET_SHARE;
        (label_budget / AVG_LABEL_CHARS as f64).floor().max(500.0) as usize
    }

    pub fn sample_char_budget(&self) -> usize {
        self.suggest.sample_char_budget
    }

    /// Max sample values shown per key in the schema-evidence block.
    pub fn schema_sample_cap(&self) -> usize {
        self.suggest.schema_sample_cap.max(1)
    }

    /// Max row-chunks per generate-examples run (even-spread cap).
    pub fn examples_max_chunks(&self) -> usize {
        self.examples.max_chunks.max(1)
    }

    /// Default target examples per label for generate-examples.
    pub fn examples_default_per_label(&self) -> u32 {
        self.examples.default_per_label.max(1)
    }

    /// Max chunks for the whole-file LLM analysis (analyze-file).
    pub fn analysis_max_chunks(&self) -> usize {
        self.mapping.max_analysis_chunks.max(1)
    }

    /// Char budget for the source text before chunking is recommended.
    pub fn source_char_budget(&self, num_ctx: u32) -> usize {
        (num_ctx as f64 * CHARS_PER_TOKEN * self.preprocessing.context_safety_factor) as usize
    }
}

/// Deterministic context-fit analysis of a source text (no LLM involved).
pub fn context_fit(content: &str, num_ctx: u32, cfg: &PipelineConfig) -> serde_json::Value {
    let chars = content.chars().count();
    let words = content.split_whitespace().count();
    let lines = content.lines().count();
    let est_tokens = (chars as f64 / CHARS_PER_TOKEN).ceil() as u64;
    let budget = cfg.source_char_budget(num_ctx) as u64;
    serde_json::json!({
        "chars": chars,
        "words": words,
        "lines": lines,
        "est_tokens": est_tokens,
        "num_ctx": num_ctx,
        "budget_chars": budget,
        "fits": chars as u64 <= budget,
        "recommend_chunking": chars as u64 > budget,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_cap_derives_from_num_ctx() {
        let cfg = PipelineConfig::default();
        let cap_8k = cfg.label_value_cap(8192);
        let cap_32k = cfg.label_value_cap(32768);
        assert!(cap_8k >= 50);
        assert!(cap_32k > cap_8k, "larger context window must allow more label values");
    }

    #[test]
    fn context_fit_flags_oversized_sources() {
        let cfg = PipelineConfig::default();
        let small = context_fit("hello world", 8192, &cfg);
        assert_eq!(small["fits"], true);
        assert_eq!(small["recommend_chunking"], false);
        let big = context_fit(&"x".repeat(100_000), 8192, &cfg);
        assert_eq!(big["fits"], false);
        assert_eq!(big["recommend_chunking"], true);
        assert_eq!(big["num_ctx"], 8192);
    }
}
