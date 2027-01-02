use crate::enclave::TenantDB;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Walks upward from `start` through parent directories and returns the first
/// directory that contains a `.git` entry (directory or worktree file).
pub fn detect_git_repo_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Parses a GitHub `owner/repo` slug from an HTTPS or SSH remote URL.
pub fn parse_github_remote_url(raw_url: &str) -> Option<String> {
    let url = raw_url.trim();
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    if owner.is_empty() || repo.is_empty() {
        None
    } else {
        Some(format!("{owner}/{repo}"))
    }
}

/// Reads `<project_root>/.git/config` and extracts the GitHub `owner/repo`
/// slug from `[remote "origin"]`.
pub fn detect_github_repo_from_git_config(project_root: &Path) -> Option<String> {
    let config_path = project_root.join(".git").join("config");
    let content = std::fs::read_to_string(config_path).ok()?;
    let mut in_origin = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_origin = trimmed.eq_ignore_ascii_case("[remote \"origin\"]");
            continue;
        }
        if in_origin {
            if let Some(rest) = trimmed.strip_prefix("url") {
                let rest = rest.trim_start();
                if let Some(raw_url) = rest.strip_prefix('=') {
                    if let Some(slug) = parse_github_remote_url(raw_url) {
                        return Some(slug);
                    }
                }
            }
        }
    }
    None
}

/// Resolves a GitHub token from the local authenticated `gh` CLI (`gh auth token`),
/// cached for 60 seconds so repeated calls are fast and a fresh `gh auth login`
/// is picked up automatically without restarting Aegis.
pub fn resolve_gh_cli_token() -> Option<String> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    type CachedToken = Option<(Instant, Option<String>)>;
    static CACHE: OnceLock<Mutex<CachedToken>> = OnceLock::new();
    const TTL: Duration = Duration::from_secs(60);

    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((fetched_at, ref token)) = *guard {
            if fetched_at.elapsed() < TTL {
                return token.clone();
            }
        }
    }

    let resolved = std::process::Command::new("gh")
        .args(["auth", "token"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), resolved.clone()));
    }

    resolved
}

/// Extracts the `password=` field from `git credential fill` stdout without
/// logging or exposing any credential values.
fn parse_git_credential_password(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("password="))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Resolves a GitHub token from the system Git credential helper (e.g. Windows
/// Git Credential Manager, macOS Keychain, Linux libsecret) in non-interactive
/// mode, cached for 60 seconds. Never logs the credential value.
pub fn resolve_git_credential_github_token() -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    type CachedToken = Option<(Instant, Option<String>)>;
    static CACHE: OnceLock<Mutex<CachedToken>> = OnceLock::new();
    const TTL: Duration = Duration::from_secs(60);

    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((fetched_at, ref token)) = *guard {
            if fetched_at.elapsed() < TTL {
                return token.clone();
            }
        }
    }

    let resolved = Command::new("git")
        .args(["credential", "fill"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
        .and_then(|mut child| {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(b"protocol=https\nhost=github.com\n\n");
            }
            let out = child.wait_with_output().ok()?;
            if !out.status.success() {
                return None;
            }
            let stdout = String::from_utf8(out.stdout).ok()?;
            parse_git_credential_password(&stdout)
        });

    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), resolved.clone()));
    }

    resolved
}

/// Resolves a fallback GitHub token when none is saved in the tenant DB:
/// 1. `AEGIS_GITHUB_TOKEN` env var
/// 2. `GITHUB_TOKEN` env var
/// 3. Local authenticated `gh auth token` CLI session
/// 4. Non-interactive `git credential fill` (Git Credential Manager / Keychain)
pub fn resolve_github_token_fallback() -> Option<String> {
    let env_non_empty = |name: &str| {
        std::env::var(name)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    env_non_empty("AEGIS_GITHUB_TOKEN")
        .or_else(|| env_non_empty("GITHUB_TOKEN"))
        .or_else(resolve_gh_cli_token)
        .or_else(resolve_git_credential_github_token)
}

/// Helpers de configuración del workspace. Todos los métodos son sincrónicos
/// y operan sobre una TenantDB ya abierta.
pub struct WorkspaceConfig;

impl WorkspaceConfig {
    pub fn get(db: &TenantDB, key: &str) -> anyhow::Result<Option<String>> {
        db.workspace_config_get(key)
    }

    pub fn set(db: &TenantDB, key: &str, value: &str) -> anyhow::Result<()> {
        db.workspace_config_set(key, value)
    }

    /// Carga toda la configuración del workspace como struct tipado en modo
    /// fail-closed (`is_master = false`: sin fallbacks de host/entorno).
    pub fn load_all(db: &TenantDB) -> anyhow::Result<WorkspaceSettings> {
        Self::load_all_for_tenant(db, false)
    }

    /// Carga toda la configuración del workspace respetando el privilegio del
    /// principal. Los tenants `!is_master` nunca heredan `GITHUB_TOKEN`,
    /// `AEGIS_GITHUB_TOKEN`, `AEGIS_PROJECT_ROOT`, `AEGIS_GITHUB_REPO` ni el
    /// `current_dir()` del proceso host.
    pub fn load_all_for_tenant(
        db: &TenantDB,
        is_master: bool,
    ) -> anyhow::Result<WorkspaceSettings> {
        let env_non_empty = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let github_token = db
            .workspace_config_get("github_token")?
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                if is_master {
                    resolve_github_token_fallback()
                } else {
                    None
                }
            });
        let project_root = db
            .workspace_config_get("project_root")?
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                if is_master {
                    env_non_empty("AEGIS_PROJECT_ROOT").or_else(|| {
                        std::env::current_dir()
                            .ok()
                            .and_then(|d| detect_git_repo_root(&d))
                            .map(|p| p.to_string_lossy().to_string())
                    })
                } else {
                    None
                }
            });
        let github_repo = db
            .workspace_config_get("github_repo")?
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                if is_master {
                    env_non_empty("AEGIS_GITHUB_REPO").or_else(|| {
                        project_root
                            .as_deref()
                            .and_then(|r| detect_github_repo_from_git_config(Path::new(r)))
                    })
                } else {
                    None
                }
            });
        let orion_id_token = db
            .workspace_config_get("orion_id_token")?
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let terminal_allowlist = db
            .workspace_config_get("terminal_allowlist")?
            .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
            .unwrap_or_else(default_allowlist);

        let pr_merge_mode = db
            .workspace_config_get("pr_merge_mode")?
            .map(|v| match v.as_str() {
                "manual" => MergeMode::Manual,
                "automatic" => MergeMode::Automatic,
                _ => MergeMode::default(),
            })
            .unwrap_or_default();

        let pr_auto_fix_ci = db
            .workspace_config_get("pr_auto_fix_ci")?
            .map(|v| v == "true")
            .unwrap_or(true);

        Ok(WorkspaceSettings {
            github_token,
            project_root,
            github_repo,
            terminal_allowlist,
            pr_merge_mode,
            pr_auto_fix_ci,
            orion_id_token,
        })
    }
}

fn default_allowlist() -> Vec<String> {
    vec![
        "cargo".to_string(),
        "npm".to_string(),
        "git".to_string(),
        "python".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WorkspaceSettings {
    /// None si no está configurado. NUNCA se expone en APIs — ver WorkspaceSettingsDto.
    #[serde(skip_serializing)]
    pub github_token: Option<String>,
    pub project_root: Option<String>,
    pub github_repo: Option<String>,
    pub terminal_allowlist: Vec<String>,
    pub pr_merge_mode: MergeMode,
    pub pr_auto_fix_ci: bool,
    #[serde(skip_serializing)]
    pub orion_id_token: Option<String>,
}

/// DTO para serializar al frontend: el token nunca aparece — solo "configured" o null.
#[derive(Debug, Serialize)]
pub struct WorkspaceSettingsDto {
    pub github_token_status: Option<&'static str>,
    pub project_root: Option<String>,
    pub github_repo: Option<String>,
    pub terminal_allowlist: Vec<String>,
    pub pr_merge_mode: String,
    pub pr_auto_fix_ci: bool,
    pub orion_id_token_status: Option<&'static str>,
}

impl From<WorkspaceSettings> for WorkspaceSettingsDto {
    fn from(s: WorkspaceSettings) -> Self {
        Self {
            github_token_status: if s.github_token.is_some() {
                Some("configured")
            } else {
                None
            },
            project_root: s.project_root,
            github_repo: s.github_repo,
            terminal_allowlist: s.terminal_allowlist,
            pr_merge_mode: match s.pr_merge_mode {
                MergeMode::Automatic => "automatic".to_string(),
                MergeMode::Manual => "manual".to_string(),
            },
            pr_auto_fix_ci: s.pr_auto_fix_ci,
            orion_id_token_status: if s
                .orion_id_token
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
            {
                Some("configured")
            } else {
                None
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum MergeMode {
    #[default]
    Automatic,
    Manual,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_github_remote_url_handles_https_and_ssh() {
        assert_eq!(
            parse_github_remote_url("https://github.com/Gustavo324234/Aegis-Core.git"),
            Some("Gustavo324234/Aegis-Core".to_string())
        );
        assert_eq!(
            parse_github_remote_url("https://github.com/Gustavo324234/Aegis-Core/"),
            Some("Gustavo324234/Aegis-Core".to_string())
        );
        assert_eq!(
            parse_github_remote_url("git@github.com:Gustavo324234/Aegis-Core.git"),
            Some("Gustavo324234/Aegis-Core".to_string())
        );
        assert_eq!(
            parse_github_remote_url("ssh://git@github.com/Gustavo324234/Aegis-Core.git"),
            Some("Gustavo324234/Aegis-Core".to_string())
        );
        assert_eq!(
            parse_github_remote_url("https://gitlab.com/org/repo.git"),
            None
        );
    }

    #[test]
    fn parse_github_remote_url_rejects_empty_and_missing_repository() {
        assert_eq!(parse_github_remote_url(""), None);
        assert_eq!(parse_github_remote_url("https://github.com/owner"), None);
        assert_eq!(parse_github_remote_url("git@github.com:owner.git"), None);
    }

    #[test]
    fn detect_git_repo_root_finds_current_workspace_repo() {
        let cwd = std::env::current_dir().expect("cwd");
        let root = detect_git_repo_root(&cwd).expect("git root must exist for repo tests");
        assert!(root.join(".git").exists());
    }

    #[test]
    fn merge_mode_defaults_to_automatic() {
        assert_eq!(MergeMode::default(), MergeMode::Automatic);
    }

    #[test]
    fn parse_git_credential_password_extracts_token_only() {
        let sample = "protocol=https\nhost=github.com\nusername=user\npassword=gho_example123\n";
        assert_eq!(
            parse_git_credential_password(sample),
            Some("gho_example123".to_string())
        );
        assert_eq!(
            parse_git_credential_password("protocol=https\nhost=github.com\npassword=\n"),
            None
        );
        assert_eq!(
            parse_git_credential_password("protocol=https\nhost=github.com\n"),
            None
        );
    }

    #[test]
    fn empty_orion_id_token_reports_not_configured() {
        let dto = WorkspaceSettingsDto::from(WorkspaceSettings {
            orion_id_token: Some("   ".to_string()),
            ..Default::default()
        });
        assert_eq!(dto.orion_id_token_status, None);

        let dto_active = WorkspaceSettingsDto::from(WorkspaceSettings {
            orion_id_token: Some("orion_id_tok_live_aegis_demo_1234".to_string()),
            ..Default::default()
        });
        assert_eq!(dto_active.orion_id_token_status, Some("configured"));
    }
}
