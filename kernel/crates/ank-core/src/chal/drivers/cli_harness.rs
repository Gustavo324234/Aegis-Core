//! Cognitive Router v3 — Phase 5 (`CORE-518`):
//! Universal opt-in `CliHarnessDriver` invoking authenticated local CLI coding
//! harnesses (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) via their
//! documented non-interactive flags without ever touching private credentials.

use crate::chal::{
    ChatMessage, DriverStatus, ExecutionError, GenerateStreamResult, Grammar, InferenceDriver,
    SystemError,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

const BUNDLED_HARNESSES_YAML: &str = include_str!("../../../../../config/cli_harnesses.yaml");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHarnessSpec {
    pub id: String,
    pub display_name: String,
    pub binary: String,
    #[serde(default)]
    pub install_package: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHarnessStatus {
    pub id: String,
    pub display_name: String,
    pub binary: String,
    pub install_package: Option<String>,
    pub installed: bool,
    pub enabled: bool,
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHarnessInstallResult {
    pub id: String,
    pub binary: String,
    pub package: String,
    pub installed: bool,
    pub output: String,
}

/// Loads the bundled declarative CLI harness definitions cleanly (panic-free).
pub fn load_bundled_harness_specs() -> Vec<CliHarnessSpec> {
    serde_yaml::from_str(BUNDLED_HARNESSES_YAML).unwrap_or_default()
}

/// Checks whether `binary` resolves to an executable file on `PATH` without
/// spawning a shell process.
pub fn is_binary_in_path(binary: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    #[cfg(windows)]
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string())
        .split(';')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();

    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return true;
        }
        #[cfg(windows)]
        {
            if std::path::Path::new(binary).extension().is_none() {
                for ext in &exts {
                    let with_ext = dir.join(format!("{binary}{ext}"));
                    if with_ext.is_file() {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Detects installation status of all bundled CLI harnesses.
pub fn detect_installed_harnesses() -> Vec<CliHarnessStatus> {
    load_bundled_harness_specs()
        .into_iter()
        .map(|spec| CliHarnessStatus {
            installed: is_binary_in_path(&spec.binary),
            id: spec.id,
            display_name: spec.display_name,
            binary: spec.binary,
            install_package: spec.install_package,
            enabled: spec.enabled,
            tasks: spec.tasks,
        })
        .collect()
}

fn tail_chars(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.trim().to_string()
    } else {
        chars[chars.len() - max_chars..]
            .iter()
            .collect::<String>()
            .trim()
            .to_string()
    }
}

/// Installs an allow-listed bundled CLI harness globally via npm without spawning a shell.
pub async fn install_cli_harness(id: &str) -> Result<CliHarnessInstallResult, String> {
    let spec = load_bundled_harness_specs()
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("Unknown CLI harness id: {id}"))?;

    let package = spec
        .install_package
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("CLI harness '{id}' has no configured install_package"))?
        .to_string();

    #[cfg(windows)]
    let npm_bin = "npm.cmd";
    #[cfg(not(windows))]
    let npm_bin = "npm";

    let output = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        Command::new(npm_bin)
            .args(["install", "-g", &package])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output(),
    )
    .await
    .map_err(|_| format!("Timed out installing {package} after 180s"))?
    .map_err(|e| format!("Failed to spawn {npm_bin}: {e}"))?;

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let tail = tail_chars(&combined, 1000);

    if !output.status.success() {
        return Err(format!(
            "npm install -g {package} failed (exit {:?}): {tail}",
            output.status.code()
        ));
    }

    let installed = is_binary_in_path(&spec.binary);
    Ok(CliHarnessInstallResult {
        id: spec.id,
        binary: spec.binary,
        package,
        installed,
        output: tail,
    })
}

/// Opt-in `InferenceDriver` that streams stdout lines from a configured CLI harness.
#[derive(Debug, Clone)]
pub struct CliHarnessDriver {
    pub spec: CliHarnessSpec,
}

impl CliHarnessDriver {
    pub fn new(spec: CliHarnessSpec) -> Self {
        Self { spec }
    }

    fn build_prompt(messages: &[ChatMessage]) -> String {
        messages
            .iter()
            .filter_map(|m| m.content.as_deref().map(str::trim))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[async_trait]
impl InferenceDriver for CliHarnessDriver {
    async fn generate_stream(
        &self,
        messages: Vec<ChatMessage>,
        _grammar: Option<Grammar>,
        _tools: Option<Vec<serde_json::Value>>,
    ) -> GenerateStreamResult {
        let prompt = Self::build_prompt(&messages);
        let mut cmd = Command::new(&self.spec.binary);
        cmd.args(&self.spec.args)
            .arg(prompt)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let mut child = cmd.spawn().map_err(|e| {
            SystemError::HardwareFailure(format!(
                "Failed to spawn CLI harness '{}': {}",
                self.spec.binary, e
            ))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            SystemError::HardwareFailure(format!(
                "CLI harness '{}' did not expose stdout",
                self.spec.binary
            ))
        })?;

        let lines = BufReader::new(stdout).lines();
        let stream =
            futures_util::stream::unfold((lines, child), |(mut lines, mut child)| async move {
                match lines.next_line().await {
                    Ok(Some(line)) => Some((Ok(format!("{line}\n")), (lines, child))),
                    Ok(None) => {
                        let _ = child.wait().await;
                        None
                    }
                    Err(e) => {
                        let _ = child.kill().await;
                        Some((
                            Err(ExecutionError::Interrupted(format!(
                                "CLI harness stdout error: {e}"
                            ))),
                            (lines, child),
                        ))
                    }
                }
            });

        Ok(Box::pin(stream))
    }

    async fn get_health_status(&self) -> DriverStatus {
        let installed = is_binary_in_path(&self.spec.binary);
        DriverStatus {
            is_ready: installed && self.spec.enabled,
            vram_usage_bytes: 0,
            active_models: if installed {
                vec![self.spec.id.clone()]
            } else {
                Vec::new()
            },
        }
    }

    async fn load_model(&mut self, _model_id: &str) -> Result<(), SystemError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chal::ChatRole;
    use futures_util::StreamExt;

    #[test]
    fn bundled_harness_specs_load_all_five_opt_in_by_default() {
        let specs = load_bundled_harness_specs();
        assert_eq!(specs.len(), 5);
        for id in ["claude", "opencode", "freebuff", "codex", "gemini"] {
            let spec = specs.iter().find(|s| s.id == id).expect("harness present");
            assert!(!spec.enabled, "harness {id} must be opt-in by default");
            assert!(
                spec.install_package
                    .as_deref()
                    .map(|p| !p.trim().is_empty())
                    .unwrap_or(false),
                "harness {id} must define install_package"
            );
        }
    }

    #[tokio::test]
    async fn install_cli_harness_rejects_unknown_id() {
        let res = install_cli_harness("nonexistent").await;
        assert!(res.is_err());
        assert!(res
            .unwrap_err()
            .contains("Unknown CLI harness id: nonexistent"));
    }

    #[test]
    fn detect_installed_harnesses_reports_all_five_entries() {
        let statuses = detect_installed_harnesses();
        assert_eq!(statuses.len(), 5);
    }

    #[tokio::test]
    async fn cli_harness_driver_streams_subprocess_output() {
        #[cfg(windows)]
        let spec = CliHarnessSpec {
            id: "test-echo".to_string(),
            display_name: "Test Echo".to_string(),
            binary: "cmd".to_string(),
            install_package: None,
            args: vec!["/C".to_string(), "echo".to_string()],
            enabled: true,
            tasks: vec!["code".to_string()],
        };
        #[cfg(not(windows))]
        let spec = CliHarnessSpec {
            id: "test-echo".to_string(),
            display_name: "Test Echo".to_string(),
            binary: "echo".to_string(),
            install_package: None,
            args: vec![],
            enabled: true,
            tasks: vec!["code".to_string()],
        };

        let driver = CliHarnessDriver::new(spec);
        let msgs = vec![ChatMessage {
            role: ChatRole::User,
            content: Some("router-v3-ok".to_string()),
            ..Default::default()
        }];
        let mut stream = driver
            .generate_stream(msgs, None, None)
            .await
            .expect("spawn echo");
        let mut out = String::new();
        while let Some(chunk) = stream.next().await {
            out.push_str(&chunk.expect("chunk ok"));
        }
        assert!(out.contains("router-v3-ok"), "got: {out}");
    }
}
