pub mod api;
pub mod import_mapping;
pub mod assistant;
pub mod dataruns;
pub mod target_schema;
pub mod settings;
pub mod vibe;
pub mod workers;
pub mod prompts;
pub mod run_artifacts;
pub mod ws;

/// Stage-config key under which a saved user prompt reaches Stage 4 annotation.
/// Shared contract between `dataruns.rs` (writes it into run config) and
/// `prompts.rs` (scans run configs for `used_in_runs`).
pub const LABEL_ANALYSIS_PROMPT_KEY: &str = "label_analysis_prompt";
/// Run-config key carrying the LLM file analysis (Pre-Processing) text.
pub const FILE_ANALYSIS_KEY: &str = "file_analysis";
/// Run-config flag: when true, the file analysis is appended to pipeline prompts.
pub const USE_FILE_ANALYSIS_KEY: &str = "use_file_analysis";
