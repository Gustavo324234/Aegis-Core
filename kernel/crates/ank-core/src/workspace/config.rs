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

    /// Carga toda la configuración del workspace como struct tipado.
    /// Los campos faltantes retornan sus valores por defecto.
    pub fn load_all(db: &TenantDB) -> anyhow::Result<WorkspaceSettings> {
        let env_non_empty = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let github_token = db
            .workspace_config_get("github_token")?
            .filter(|v| !v.trim().is_empty())
            .or_else(|| env_non_empty("AEGIS_GITHUB_TOKEN"));
        let project_root = db
            .workspace_config_get("project_root")?
            .filter(|v| !v.trim().is_empty())
            .or_else(|| env_non_empty("AEGIS_PROJECT_ROOT"))
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|d| detect_git_repo_root(&d))
                    .map(|p| p.to_string_lossy().to_string())
            });
        let github_repo = db
            .workspace_config_get("github_repo")?
            .filter(|v| !v.trim().is_empty())
            .or_else(|| env_non_empty("AEGIS_GITHUB_REPO"))
            .or_else(|| {
                project_root
                    .as_deref()
                    .and_then(|r| detect_github_repo_from_git_config(Path::new(r)))
            });
        let orion_id_token = db.workspace_config_get("orion_id_token")?;

        let terminal_allowlist = db
            .workspace_config_get("terminal_allowlist")?
            .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
            .unwrap_or_else(default_allowlist);

        let pr_merge_mode = db
            .workspace_config_get("pr_merge_mode")?
            .map(|v| match v.as_str() {
                "automatic" => MergeMode::Automatic,
                _ => MergeMode::Manual,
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
            orion_id_token_status: if s.orion_id_token.is_some() {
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
    Automatic,
    #[default]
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
}
