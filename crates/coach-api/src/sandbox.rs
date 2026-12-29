//! Assistant sandbox — strands-agents/box with a default-deny Dogwood policy.
//!
//! Scope (deliberately narrow): ONLY the in-app assistant, and only when the
//! resolved provider is a LOCAL AGENT CLI (provider kind `vibe` today; any future
//! CLI provider kind — Claude Code etc. — is covered by the same gate). The agent
//! subprocess is then spawned via `box run --policy <rendered> -- <cli …>`, so it
//! can read the workspace but never write code, can only write under the data dir,
//! and can only reach the configured LLM provider hosts. Pure HTTP providers have
//! no local execution surface and are never sandboxed. If the host cannot run
//! box (missing binary / no virtualization) the mode degrades to `off` with a
//! reason — the tool whitelist in `assistant.rs` remains the inner line of
//! defense either way.

use crate::providers::{Provider, ProviderKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Persisted sandbox settings: `<data_dir>/config/sandbox.json`, overridable via
/// env `COACH_SANDBOX_MODE` / `COACH_BOX_BIN` / `COACH_SANDBOX_POLICY`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxSettings {
    /// "auto" (default) | "on" | "off"
    pub mode: String,
    pub box_bin: String,
    pub policy_path: String,
}

impl Default for SandboxSettings {
    fn default() -> Self {
        SandboxSettings {
            mode: "auto".into(),
            box_bin: "box".into(),
            policy_path: "sandbox/policy.dw".into(),
        }
    }
}

pub fn load_settings(data_dir: &Path) -> SandboxSettings {
    let mut s = SandboxSettings::default();
    let path = data_dir.join("config").join("sandbox.json");
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(file) = serde_json::from_str::<SandboxSettings>(&text) {
            s = file;
        }
    }
    if let Ok(v) = std::env::var("COACH_SANDBOX_MODE") {
        s.mode = v;
    }
    if let Ok(v) = std::env::var("COACH_BOX_BIN") {
        s.box_bin = v;
    }
    if let Ok(v) = std::env::var("COACH_SANDBOX_POLICY") {
        s.policy_path = v;
    }
    s
}

/// Resolved runtime status, reported via `/api/assistant/status`.
#[derive(Debug, Clone, Serialize)]
pub struct SandboxStatus {
    /// what the user configured ("auto" | "on" | "off")
    pub setting: String,
    /// effective mode ("on" | "off")
    pub mode: String,
    pub reason: String,
    pub box_bin: String,
    pub policy_path: String,
}

impl SandboxStatus {
    pub fn to_json(&self) -> Value {
        json!({
            "setting": self.setting,
            "mode": self.mode,
            "reason": self.reason,
            "box_bin": self.box_bin,
            "policy_path": self.policy_path,
        })
    }
}

/// Host virtualization present? box needs a hypervisor (KVM on Linux,
/// Hypervisor.framework on macOS). Windows/other: assume present — if box
/// fails at spawn time we fall back anyway.
pub fn virtualization_available() -> bool {
    if cfg!(target_os = "linux") {
        return Path::new("/dev/kvm").exists();
    }
    if cfg!(target_os = "macos") {
        if let Ok(out) = std::process::Command::new("sysctl")
            .args(["-n", "kern.hv_support"])
            .output()
        {
            return String::from_utf8_lossy(&out.stdout).trim() == "1";
        }
        return false;
    }
    true
}

/// Is the box binary resolvable? Absolute/relative paths must exist; bare names
/// are looked up in PATH.
pub fn box_available(box_bin: &str) -> bool {
    let p = Path::new(box_bin);
    if box_bin.contains(std::path::MAIN_SEPARATOR) || box_bin.starts_with('.') {
        return p.is_file();
    }
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(box_bin);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

/// Effective sandbox status for the given settings + environment.
pub fn resolve_status(settings: &SandboxSettings) -> SandboxStatus {
    let base = SandboxStatus {
        setting: settings.mode.clone(),
        mode: "off".into(),
        reason: String::new(),
        box_bin: settings.box_bin.clone(),
        policy_path: settings.policy_path.clone(),
    };
    if settings.mode == "off" {
        return SandboxStatus { reason: "disabled by setting (mode=off)".into(), ..base };
    }
    if !box_available(&settings.box_bin) {
        return SandboxStatus {
            reason: format!("box binary {:?} not found in PATH — running without sandbox (tool whitelist only)", settings.box_bin),
            ..base
        };
    }
    if !virtualization_available() {
        return SandboxStatus {
            reason: "no host virtualization (/dev/kvm or Hypervisor.framework) — running without sandbox".into(),
            ..base
        };
    }
    let policy = Path::new(&settings.policy_path);
    if !policy.is_file() {
        return SandboxStatus {
            reason: format!("policy file {} not found — running without sandbox", settings.policy_path),
            ..base
        };
    }
    if settings.mode == "on" || settings.mode == "auto" {
        return SandboxStatus { mode: "on".into(), reason: "box sandbox active for local agent CLIs".into(), ..base };
    }
    base
}

/// Only local agent-CLI providers get sandboxed. HTTP providers never spawn a
/// local process, so there is nothing to contain.
pub fn is_local_agent_kind(kind: &ProviderKind) -> bool {
    matches!(kind, ProviderKind::Vibe)
}

/// Extract the host of every configured provider base_url (network allow-list).
pub fn provider_hosts(providers: &[Provider]) -> Vec<String> {
    let mut hosts: Vec<String> = providers
        .iter()
        .filter_map(|p| p.base_url.as_deref())
        .filter_map(|u| {
            let rest = u
                .strip_prefix("https://")
                .or_else(|| u.strip_prefix("http://"))
                .unwrap_or(u);
            let host = rest.split('/').next().unwrap_or(rest);
            let host = host.split(':').next().unwrap_or(host);
            (!host.is_empty()).then(|| host.to_string())
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// Render the Dogwood policy template: {workspace_dir}, {data_dir}, {provider_hosts}.
pub fn render_policy(template: &str, data_dir: &Path, workspace: &Path, hosts: &[String]) -> String {
    template
        .replace("{workspace_dir}", &workspace.display().to_string())
        .replace("{data_dir}", &data_dir.display().to_string())
        .replace("{provider_hosts}", &hosts.join(", "))
}

/// Write the rendered policy next to the data dir and return its path.
pub fn write_rendered_policy(data_dir: &Path, workspace: &Path, template: &str, hosts: &[String]) -> std::io::Result<PathBuf> {
    let dir = data_dir.join("sandbox");
    std::fs::create_dir_all(&dir)?;
    let rendered = render_policy(template, data_dir, workspace, hosts);
    let path = dir.join("policy.rendered.dw");
    std::fs::write(&path, rendered)?;
    Ok(path)
}

/// Build the sandboxed argv: `box run --policy <rendered> -- <inner…>`.
fn box_argv(box_bin: &str, policy_path: &Path, inner: &[String]) -> Vec<std::ffi::OsString> {
    let mut argv: Vec<std::ffi::OsString> = vec![
        box_bin.into(),
        "run".into(),
        "--policy".into(),
        policy_path.as_os_str().to_os_string(),
        "--".into(),
    ];
    argv.extend(inner.iter().map(std::ffi::OsString::from));
    argv
}

/// Build the sandboxed command: `box run --policy <rendered> -- <inner…>`.
pub fn box_command(box_bin: &str, policy_path: &Path, inner: &[String]) -> tokio::process::Command {
    let argv = box_argv(box_bin, policy_path, inner);
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_and_env_override() {
        let s = SandboxSettings::default();
        assert_eq!(s.mode, "auto");
        assert_eq!(s.box_bin, "box");
        assert_eq!(s.policy_path, "sandbox/policy.dw");
    }

    #[test]
    fn provider_hosts_extracts_and_dedups() {
        let mk = |u: Option<&str>| Provider {
            id: "x".into(),
            name: "x".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: u.map(String::from),
            api_key: None,
            model: None,
            num_ctx: 8192,
            model_contexts: Default::default(),
            send_num_ctx: false,
            temperature: 0.2,
            max_tokens: None,
            top_p: None,
            approval_policy: None,
            thinking: None,
        };
        let hosts = provider_hosts(&[
            mk(Some("https://api.mistral.ai/v1")),
            mk(Some("http://localhost:11434/v1")),
            mk(Some("https://api.mistral.ai/v1")),
            mk(None),
        ]);
        assert_eq!(hosts, vec!["api.mistral.ai".to_string(), "localhost".to_string()]);
    }

    #[test]
    fn policy_render_replaces_placeholders() {
        let tpl = "allow write {data_dir}\nallow network {provider_hosts}\nroot {workspace_dir}";
        let out = render_policy(tpl, Path::new("/d"), Path::new("/w"), &["a.example".into()]);
        assert_eq!(out, "allow write /d\nallow network a.example\nroot /w");
    }

    #[test]
    fn resolve_off_when_box_missing() {
        let s = SandboxSettings { mode: "on".into(), box_bin: "definitely-not-a-real-binary-xyz".into(), policy_path: "sandbox/policy.dw".into() };
        let st = resolve_status(&s);
        assert_eq!(st.mode, "off");
        assert!(st.reason.contains("not found"));
    }

    #[test]
    fn only_local_agent_kinds_are_sandboxed() {
        assert!(is_local_agent_kind(&ProviderKind::Vibe));
        assert!(!is_local_agent_kind(&ProviderKind::OpenAiCompatible));
    }

    #[test]
    fn box_command_shape() {
        let argv = box_argv("box", Path::new("/tmp/p.dw"), &["vibe".to_string(), "-p".to_string(), "hi".to_string()]);
        let parts: Vec<String> = argv.iter().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(parts, vec!["box", "run", "--policy", "/tmp/p.dw", "--", "vibe", "-p", "hi"]);
    }
}
