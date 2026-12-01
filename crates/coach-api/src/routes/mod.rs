pub mod api;
pub mod import_mapping;
pub mod assistant;
pub mod dataruns;
pub mod target_schema;
pub mod settings;
pub mod vibe;
pub mod workers;
pub mod prompts;
pub mod ws;

/// Stage-config key under which a saved user prompt reaches Stage 4 annotation.
/// Shared contract between `dataruns.rs` (writes it into run config) and
/// `prompts.rs` (scans run configs for `used_in_runs`).
pub const LABEL_ANALYSIS_PROMPT_KEY: &str = "label_analysis_prompt";
