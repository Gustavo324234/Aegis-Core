use crate::workspace::config::WorkspaceSettings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Official Git co-author name used so Aegis OS appears in GitHub Contributors
/// alongside the developer without requiring collaborator permissions.
pub const DEFAULT_AEGIS_CO_AUTHOR_NAME: &str = "Aegis OS";
/// Official Git co-author email linked to the Aegis OS GitHub account.
pub const DEFAULT_AEGIS_CO_AUTHOR_EMAIL: &str = "aegisos@orioncrea.com";

/// Appends the `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` trailer
/// (overridable via `AEGIS_CO_AUTHOR_NAME` / `AEGIS_CO_AUTHOR_EMAIL`) unless
/// the message already contains a `Co-Authored-By:` line.
pub fn format_commit_message_with_coauthor(message: &str) -> String {
    let trimmed = message.trim_end();
    if trimmed.contains("Co-Authored-By:") {
        return trimmed.to_string();
    }
    let co_name = std::env::var("AEGIS_CO_AUTHOR_NAME")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_AEGIS_CO_AUTHOR_NAME.to_string());
    let co_email = std::env::var("AEGIS_CO_AUTHOR_EMAIL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_AEGIS_CO_AUTHOR_EMAIL.to_string());
    format!("{trimmed}\n\nCo-Authored-By: {co_name} <{co_email}>")
}

pub struct GitHubBridge {
    project_root: PathBuf,
    github_token: String,
    pub repo_owner: String,
    pub repo_name: String,
    pub http: reqwest::Client,
}

impl GitHubBridge {
    pub fn new(settings: &WorkspaceSettings) -> anyhow::Result<Self> {
        let token = settings
            .github_token
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("GitHub token not configured"))?;
        let repo = settings
            .github_repo
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("GitHub repo not configured"))?;
        let (owner, name) = repo
            .split_once('/')
            .ok_or_else(|| anyhow::anyhow!("Invalid repo format, expected owner/repo"))?;
        let root = settings
            .project_root
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Project root not configured"))?;

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "Authorization",
            format!("Bearer {}", token)
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid token format"))?,
        );
        headers.insert(
            "Accept",
            "application/vnd.github+json"
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid header value"))?,
        );

        let http = reqwest::Client::builder()
            .user_agent("AegisOS/1.0")
            .default_headers(headers)
            .build()?;

        Ok(Self {
            project_root: PathBuf::from(root),
            github_token: token.clone(),
            repo_owner: owner.to_string(),
            repo_name: name.to_string(),
            http,
        })
    }

    /// Returns `true` for protected default branches (`main`, `master`).
    pub fn is_protected_branch(branch: &str) -> bool {
        matches!(
            branch.trim().to_ascii_lowercase().as_str(),
            "main" | "master"
        )
    }

    // ── Git local ─────────────────────────────────────────────────────────

    pub async fn create_branch(&self, branch_name: &str, from: &str) -> anyhow::Result<()> {
        if Self::is_protected_branch(branch_name) {
            anyhow::bail!(
                "Refusing to create or reset protected branch '{}'.",
                branch_name
            );
        }
        let _ = self.git(&["fetch", "origin", from]).await;
        let origin_ref = format!("origin/{}", from);
        if self
            .git(&["checkout", "-b", branch_name, &origin_ref])
            .await
            .is_err()
        {
            self.git(&["checkout", from]).await?;
            self.git(&["checkout", "-b", branch_name]).await?;
        }
        Ok(())
    }

    pub async fn commit(&self, files: &[&str], message: &str) -> anyhow::Result<String> {
        Self::commit_local(&self.project_root, files, message).await
    }

    /// Commits staged/selected changes on a non-protected branch using the
    /// developer's local git author (when configured) plus the official
    /// `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` trailer.
    pub async fn commit_local(
        project_root: &Path,
        files: &[&str],
        message: &str,
    ) -> anyhow::Result<String> {
        let branch = Self::git_output_in(project_root, &["rev-parse", "--abbrev-ref", "HEAD"])
            .await?
            .trim()
            .to_string();
        if Self::is_protected_branch(&branch) {
            anyhow::bail!(
                "Refusing to commit directly to protected branch '{}'. Create a feature branch first.",
                branch
            );
        }

        if files.is_empty() || files == ["."] {
            Self::git_in(project_root, &["add", "-A"]).await?;
        } else {
            let mut add_args = vec!["add"];
            add_args.extend_from_slice(files);
            Self::git_in(project_root, &add_args).await?;
        }

        let commit_message = format_commit_message_with_coauthor(message);
        let local_email = Self::git_output_in(project_root, &["config", "user.email"])
            .await
            .unwrap_or_default();
        if !local_email.trim().is_empty() {
            Self::git_in(project_root, &["commit", "-m", &commit_message]).await?;
        } else {
            let bot_name = std::env::var("AEGIS_GIT_BOT_NAME")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_AEGIS_CO_AUTHOR_NAME.to_string());
            let bot_email = std::env::var("AEGIS_GIT_BOT_EMAIL")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_AEGIS_CO_AUTHOR_EMAIL.to_string());
            let user_name_cfg = format!("user.name={bot_name}");
            let user_email_cfg = format!("user.email={bot_email}");
            Self::git_in(
                project_root,
                &[
                    "-c",
                    &user_name_cfg,
                    "-c",
                    &user_email_cfg,
                    "commit",
                    "-m",
                    &commit_message,
                ],
            )
            .await?;
        }

        let sha = Self::git_output_in(project_root, &["rev-parse", "HEAD"]).await?;
        Ok(sha.trim().to_string())
    }

    /// Pushes a feature branch to `origin` using the user's local Git
    /// credentials (Credential Manager / SSH), without requiring a PAT.
    pub async fn push_local_origin(project_root: &Path, branch_name: &str) -> anyhow::Result<()> {
        if Self::is_protected_branch(branch_name) {
            anyhow::bail!(
                "Refusing to push directly to protected branch '{}'. Push a feature branch and open a PR.",
                branch_name
            );
        }
        Self::git_in(project_root, &["push", "-u", "origin", branch_name]).await
    }

    /// Opens a Pull Request using the local authenticated GitHub CLI (`gh`).
    pub async fn create_pr_via_gh(
        project_root: &Path,
        title: &str,
        body: &str,
        head: &str,
        base: &str,
    ) -> anyhow::Result<String> {
        let output = tokio::process::Command::new("gh")
            .args([
                "pr", "create", "--title", title, "--body", body, "--head", head, "--base", base,
            ])
            .current_dir(project_root)
            .output()
            .await?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("gh pr create failed: {}", err.trim());
        }
        let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok(url)
    }

    /// Merges a Pull Request using the local authenticated GitHub CLI (`gh`).
    /// Falls back to `--auto` when required checks or branch protection block an immediate merge.
    pub async fn merge_pr_via_gh(project_root: &Path, pr_ref: &str) -> anyhow::Result<String> {
        let immediate = tokio::process::Command::new("gh")
            .args(["pr", "merge", pr_ref, "--squash", "--delete-branch"])
            .current_dir(project_root)
            .output()
            .await?;
        if immediate.status.success() {
            return Ok("merged".to_string());
        }

        let auto_out = tokio::process::Command::new("gh")
            .args([
                "pr",
                "merge",
                pr_ref,
                "--squash",
                "--delete-branch",
                "--auto",
            ])
            .current_dir(project_root)
            .output()
            .await?;
        if auto_out.status.success() {
            return Ok("auto-merge enabled".to_string());
        }

        let err_imm = String::from_utf8_lossy(&immediate.stderr)
            .trim()
            .to_string();
        let err_auto = String::from_utf8_lossy(&auto_out.stderr).trim().to_string();
        anyhow::bail!(
            "gh pr merge failed ({})",
            if !err_auto.is_empty() {
                err_auto
            } else {
                err_imm
            }
        )
    }

    /// Builds a GitHub `/compare/` URL with properly percent-encoded title and body
    /// (including `#` as `%23` so browsers never truncate the description as a fragment).
    pub fn build_compare_pr_url(
        repo_slug: &str,
        base: &str,
        branch: &str,
        title: &str,
        body: &str,
    ) -> String {
        let enc_title = percent_encode_query(title);
        let truncated_body: String = body.chars().take(1200).collect();
        let enc_body = percent_encode_query(&truncated_body);
        format!(
            "https://github.com/{repo_slug}/compare/{base}...{branch}?expand=1&title={enc_title}&body={enc_body}"
        )
    }

    async fn git_in(project_root: &Path, args: &[&str]) -> anyhow::Result<()> {
        let status = tokio::process::Command::new("git")
            .args(args)
            .current_dir(project_root)
            .status()
            .await?;
        if !status.success() {
            anyhow::bail!("git command failed with status {}", status);
        }
        Ok(())
    }

    async fn git_output_in(project_root: &Path, args: &[&str]) -> anyhow::Result<String> {
        let output = tokio::process::Command::new("git")
            .args(args)
            .current_dir(project_root)
            .output()
            .await?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("git command failed: {}", err);
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    pub async fn push(&self, branch_name: &str) -> anyhow::Result<()> {
        if Self::is_protected_branch(branch_name) {
            anyhow::bail!(
                "Refusing to push directly to protected branch '{}'. Push a feature branch and open a PR.",
                branch_name
            );
        }
        let remote_url = format!(
            "https://github.com/{}/{}.git",
            self.repo_owner, self.repo_name
        );
        tracing::debug!("Pushing to {}", remote_url);
        self.git_with_url_push(&remote_url, branch_name).await?;
        Ok(())
    }

    pub async fn status(&self) -> anyhow::Result<String> {
        self.git_output(&["status", "--short"]).await
    }

    pub async fn diff_stat(&self) -> anyhow::Result<String> {
        self.git_output(&["diff", "--stat"]).await
    }

    pub async fn diff_cached_stat(&self) -> anyhow::Result<String> {
        self.git_output(&["diff", "--cached", "--stat"]).await
    }

    pub async fn list_commits(
        &self,
        branch: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<CommitInfo>> {
        let format = "--pretty=format:%H|%s|%an|%ae|%aI";
        let limit_str = format!("-{}", limit);
        let output = self
            .git_output(&["log", branch, &limit_str, format])
            .await?;
        if output.trim().is_empty() {
            return Ok(Vec::new());
        }
        output
            .lines()
            .map(|line| {
                let parts: Vec<&str> = line.splitn(5, '|').collect();
                if parts.len() == 5 {
                    Ok(CommitInfo {
                        sha: parts[0].to_string(),
                        message: parts[1].to_string(),
                        author_name: parts[2].to_string(),
                        author_email: parts[3].to_string(),
                        date: parts[4].parse()?,
                    })
                } else {
                    anyhow::bail!("Unexpected git log format: {}", line)
                }
            })
            .collect()
    }

    pub async fn list_branches(&self) -> anyhow::Result<Vec<BranchInfo>> {
        let output = self
            .git_output(&[
                "branch",
                "-a",
                "--format=%(refname:short)|%(objectname:short)|%(committerdate:iso)",
            ])
            .await?;
        let branches = output
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|line| {
                let parts: Vec<&str> = line.splitn(3, '|').collect();
                let name = parts.first().copied().unwrap_or("").to_string();
                let short_sha = parts.get(1).copied().unwrap_or("").to_string();
                let date_str = parts.get(2).copied().unwrap_or("");
                let last_commit_date = chrono::DateTime::parse_from_rfc3339(date_str)
                    .ok()
                    .map(|d| d.with_timezone(&chrono::Utc));
                let is_remote = name.starts_with("remotes/");
                BranchInfo {
                    name,
                    short_sha,
                    last_commit_date,
                    is_remote,
                }
            })
            .collect();
        Ok(branches)
    }

    pub async fn current_branch(&self) -> anyhow::Result<String> {
        let output = self
            .git_output(&["rev-parse", "--abbrev-ref", "HEAD"])
            .await?;
        Ok(output.trim().to_string())
    }

    // ── GitHub API ────────────────────────────────────────────────────────

    pub async fn create_pr(
        &self,
        title: &str,
        body: &str,
        head: &str,
        base: &str,
    ) -> anyhow::Result<PullRequest> {
        let url = format!(
            "https://api.github.com/repos/{}/{}/pulls",
            self.repo_owner, self.repo_name
        );
        let resp = self
            .http
            .post(&url)
            .json(&serde_json::json!({
                "title": title,
                "body": body,
                "head": head,
                "base": base
            }))
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;

        Ok(PullRequest {
            number: resp["number"].as_u64().unwrap_or(0),
            title: resp["title"].as_str().unwrap_or("").to_string(),
            url: resp["html_url"].as_str().unwrap_or("").to_string(),
            head: head.to_string(),
            base: base.to_string(),
            state: resp["state"].as_str().unwrap_or("open").to_string(),
        })
    }

    pub async fn get_pr_checks(&self, pr_number: u64) -> anyhow::Result<Vec<CiCheck>> {
        let commits_url = format!(
            "https://api.github.com/repos/{}/{}/pulls/{}/commits",
            self.repo_owner, self.repo_name, pr_number
        );
        let commits = self
            .http
            .get(&commits_url)
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;

        let sha = commits
            .as_array()
            .and_then(|a| a.last())
            .and_then(|c| c["sha"].as_str())
            .ok_or_else(|| anyhow::anyhow!("No commits found for PR {}", pr_number))?
            .to_string();

        let checks_url = format!(
            "https://api.github.com/repos/{}/{}/commits/{}/check-runs",
            self.repo_owner, self.repo_name, sha
        );
        let checks = self
            .http
            .get(&checks_url)
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;

        let empty_vec = vec![];
        let runs = checks["check_runs"].as_array().unwrap_or(&empty_vec);
        Ok(runs
            .iter()
            .map(|c| {
                let output_title = c["output"]["title"].as_str().unwrap_or("").trim();
                let output_summary = c["output"]["summary"].as_str().unwrap_or("").trim();
                let summary = match (output_title.is_empty(), output_summary.is_empty()) {
                    (true, true) => String::new(),
                    (false, true) => output_title.to_string(),
                    (true, false) => output_summary.to_string(),
                    (false, false) => format!("{output_title}\n{output_summary}"),
                };
                CiCheck {
                    id: c["id"].as_u64().unwrap_or(0),
                    name: c["name"].as_str().unwrap_or("").to_string(),
                    state: classify_check_run_state(c["status"].as_str(), c["conclusion"].as_str()),
                    url: c["html_url"].as_str().unwrap_or("").to_string(),
                    summary,
                }
            })
            .collect())
    }

    pub async fn get_failed_ci_logs(&self, pr_number: u64) -> anyhow::Result<String> {
        let checks = self.get_pr_checks(pr_number).await?;
        let failed_checks: Vec<&CiCheck> = checks
            .iter()
            .filter(|c| c.state == CiState::Failure)
            .take(3)
            .collect();
        if failed_checks.is_empty() {
            anyhow::bail!("No failed check found for PR {}", pr_number);
        }

        let mut sections: Vec<String> = Vec::new();
        for failed in failed_checks {
            let mut section = format!("### Failed Check: `{}`\nURL: {}", failed.name, failed.url);
            if !failed.summary.is_empty() {
                let sum_excerpt: String = failed.summary.chars().take(800).collect();
                section.push_str(&format!("\nOutput summary:\n{sum_excerpt}"));
            }

            if failed.id > 0 {
                // Best-effort check-run annotations (exact file/line errors from clippy/tests).
                let ann_url = format!(
                    "https://api.github.com/repos/{}/{}/check-runs/{}/annotations",
                    self.repo_owner, self.repo_name, failed.id
                );
                if let Ok(resp) = self.http.get(&ann_url).send().await {
                    if resp.status().is_success() {
                        if let Ok(items) = resp.json::<Vec<serde_json::Value>>().await {
                            let ann_lines: Vec<String> = items
                                .iter()
                                .take(15)
                                .map(|a| {
                                    let path = a["path"].as_str().unwrap_or("");
                                    let line = a["start_line"].as_u64().unwrap_or(0);
                                    let level = a["annotation_level"].as_str().unwrap_or("info");
                                    let title = a["title"].as_str().unwrap_or("").trim();
                                    let msg = a["message"].as_str().unwrap_or("").trim();
                                    if title.is_empty() {
                                        format!("- {path}:{line} [{level}] {msg}")
                                    } else {
                                        format!("- {path}:{line} [{level}] {title}: {msg}")
                                    }
                                })
                                .collect();
                            if !ann_lines.is_empty() {
                                section
                                    .push_str(&format!("\nAnnotations:\n{}", ann_lines.join("\n")));
                            }
                        }
                    }
                }

                // Best-effort Actions job log tail (last ~3500 chars where failures appear).
                let log_url = format!(
                    "https://api.github.com/repos/{}/{}/actions/jobs/{}/logs",
                    self.repo_owner, self.repo_name, failed.id
                );
                if let Ok(resp) = self.http.get(&log_url).send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let tail = tail_chars(&body, 3500);
                            if !tail.trim().is_empty() {
                                section.push_str(&format!("\nLog tail:\n```text\n{tail}\n```"));
                            }
                        }
                    }
                }
            }

            sections.push(section);
        }

        let combined = sections.join("\n\n");
        Ok(tail_chars(&combined, 6000))
    }

    pub async fn is_pr_merged(&self, pr_number: u64) -> anyhow::Result<bool> {
        let url = format!(
            "https://api.github.com/repos/{}/{}/pulls/{}/merge",
            self.repo_owner, self.repo_name, pr_number
        );
        let status = self.http.get(&url).send().await?.status();
        Ok(status == 204)
    }

    pub async fn is_pr_closed(&self, pr_number: u64) -> anyhow::Result<bool> {
        let url = format!(
            "https://api.github.com/repos/{}/{}/pulls/{}",
            self.repo_owner, self.repo_name, pr_number
        );
        let resp = self
            .http
            .get(&url)
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;
        Ok(resp["state"].as_str() == Some("closed"))
    }

    /// Best-effort deletion of a remote feature branch after its PR is merged.
    pub async fn delete_remote_branch(&self, branch: &str) -> anyhow::Result<()> {
        let trimmed = branch.trim();
        if trimmed.is_empty() || Self::is_protected_branch(trimmed) {
            anyhow::bail!("Refusing to delete protected or empty branch '{}'", branch);
        }
        let url = format!(
            "https://api.github.com/repos/{}/{}/git/refs/heads/{}",
            self.repo_owner, self.repo_name, trimmed
        );
        let resp = self.http.delete(&url).send().await?;
        let status = resp.status();
        if status.is_success() || status == 204 || status == 404 || status == 422 {
            Ok(())
        } else {
            let detail = resp.text().await.unwrap_or_default();
            anyhow::bail!("GitHub delete branch '{trimmed}' failed ({status}): {detail}")
        }
    }

    pub async fn merge_pr(&self, pr_number: u64, merge_method: &str) -> anyhow::Result<()> {
        let method = if merge_method.trim().is_empty() {
            "squash"
        } else {
            merge_method.trim()
        };
        let url = format!(
            "https://api.github.com/repos/{}/{}/pulls/{}/merge",
            self.repo_owner, self.repo_name, pr_number
        );
        let resp = self
            .http
            .put(&url)
            .header("User-Agent", "Aegis-Core-Agent")
            .json(&serde_json::json!({ "merge_method": method }))
            .send()
            .await?;
        if resp.status().is_success() {
            Ok(())
        } else {
            let status = resp.status();
            let detail = resp.text().await.unwrap_or_default();
            anyhow::bail!("GitHub merge PR #{pr_number} failed ({status}): {detail}")
        }
    }

    // ── Helpers privados ──────────────────────────────────────────────────

    async fn git(&self, args: &[&str]) -> anyhow::Result<()> {
        let status = tokio::process::Command::new("git")
            .args(args)
            .current_dir(&self.project_root)
            .status()
            .await?;
        if !status.success() {
            anyhow::bail!("git command failed with status {}", status);
        }
        Ok(())
    }

    pub async fn git_output(&self, args: &[&str]) -> anyhow::Result<String> {
        let output = tokio::process::Command::new("git")
            .args(args)
            .current_dir(&self.project_root)
            .output()
            .await?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("git command failed: {}", err);
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn git_with_url_push(&self, remote_url: &str, branch: &str) -> anyhow::Result<()> {
        use base64::Engine as _;
        let basic = base64::engine::general_purpose::STANDARD
            .encode(format!("x-access-token:{}", self.github_token));
        let status = tokio::process::Command::new("git")
            .args(["push", "-u", remote_url, branch])
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraheader")
            .env(
                "GIT_CONFIG_VALUE_0",
                format!("AUTHORIZATION: basic {}", basic),
            )
            .current_dir(&self.project_root)
            .status()
            .await?;
        if !status.success() {
            anyhow::bail!("git push failed with status {}", status);
        }
        Ok(())
    }
}

// ── Data types ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub head: String,
    pub base: String,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitInfo {
    pub sha: String,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
    pub date: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchInfo {
    pub name: String,
    pub short_sha: String,
    pub last_commit_date: Option<chrono::DateTime<chrono::Utc>>,
    pub is_remote: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CiCheck {
    #[serde(default)]
    pub id: u64,
    pub name: String,
    pub state: CiState,
    pub url: String,
    #[serde(default)]
    pub summary: String,
}

/// Classifies a GitHub Actions check-run `status` + `conclusion` pair into `CiState`.
/// Non-completed runs always stay `Running`. Completed `skipped`/`neutral` runs count as
/// `Success` so optional matrix jobs never block auto-merge.
pub fn classify_check_run_state(status: Option<&str>, conclusion: Option<&str>) -> CiState {
    if let Some(st) = status {
        if !st.trim().is_empty() && !st.eq_ignore_ascii_case("completed") {
            return CiState::Running;
        }
    }
    match conclusion {
        Some("success") | Some("skipped") | Some("neutral") => CiState::Success,
        Some("failure") | Some("timed_out") | Some("action_required") | Some("startup_failure") => {
            CiState::Failure
        }
        Some("cancelled") => CiState::Cancelled,
        _ => CiState::Running,
    }
}

fn tail_chars(input: &str, max_chars: usize) -> String {
    let total = input.chars().count();
    if total <= max_chars {
        return input.to_string();
    }
    input.chars().skip(total - max_chars).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CiState {
    Running,
    Success,
    Failure,
    Cancelled,
}

fn active_worktree_slots() -> &'static std::sync::Mutex<std::collections::HashSet<(String, usize)>>
{
    static SLOTS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashSet<(String, usize)>>,
    > = std::sync::OnceLock::new();
    SLOTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

fn repo_worktree_slug(repo_root: &Path) -> String {
    let raw = repo_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo");
    let slug: String = raw
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if slug.is_empty() {
        "repo".to_string()
    } else {
        slug
    }
}

fn acquire_worktree_slot(repo_slug: &str) -> usize {
    let Ok(mut guard) = active_worktree_slots().lock() else {
        return 0;
    };
    let mut slot = 0usize;
    while !guard.insert((repo_slug.to_string(), slot)) {
        slot += 1;
    }
    slot
}

fn release_worktree_slot(repo_slug: &str, slot: usize) {
    if let Ok(mut guard) = active_worktree_slots().lock() {
        guard.remove(&(repo_slug.to_string(), slot));
    }
}

pub fn has_active_worktrees() -> bool {
    active_worktree_slots()
        .lock()
        .map(|g| !g.is_empty())
        .unwrap_or(false)
}

/// RAII handle for a reusable isolated Git worktree slot (`slot-0`, `slot-1`, ...)
/// so parallel code agents never collide in the user's primary working tree while
/// keeping Cargo's source-path fingerprints warm across runs.
pub struct WorktreeGuard {
    repo_slug: String,
    slot: usize,
    worktree_path: PathBuf,
    branch: String,
}

impl WorktreeGuard {
    pub fn path(&self) -> &Path {
        &self.worktree_path
    }

    pub fn branch(&self) -> &str {
        &self.branch
    }

    /// Acquires a fixed per-repo worktree slot branched from `origin/<base>`
    /// (falling back to `HEAD` if `origin/<base>` is unavailable). Refuses
    /// protected branch names (`main`/`master`).
    pub async fn create(repo_root: &Path, branch: &str, base: &str) -> anyhow::Result<Self> {
        if GitHubBridge::is_protected_branch(branch) {
            anyhow::bail!(
                "Refusing to create isolated worktree on protected branch '{}'.",
                branch
            );
        }
        let repo_slug = repo_worktree_slug(repo_root);
        let slot = acquire_worktree_slot(&repo_slug);
        match Self::prepare_slot(repo_root, &repo_slug, slot, branch, base).await {
            Ok(worktree_path) => Ok(Self {
                repo_slug,
                slot,
                worktree_path,
                branch: branch.to_string(),
            }),
            Err(e) => {
                release_worktree_slot(&repo_slug, slot);
                Err(e)
            }
        }
    }

    async fn prepare_slot(
        repo_root: &Path,
        repo_slug: &str,
        slot: usize,
        branch: &str,
        base: &str,
    ) -> anyhow::Result<PathBuf> {
        let base_dir = std::env::temp_dir().join("aegis-worktrees").join(repo_slug);
        let _ = std::fs::create_dir_all(&base_dir);
        let worktree_path = base_dir.join(format!("slot-{slot}"));
        let wt_str = worktree_path.to_string_lossy().to_string();

        // Best-effort refresh of origin/<base> so new tasks start up-to-date.
        let _ = tokio::process::Command::new("git")
            .args(["fetch", "origin", base])
            .current_dir(repo_root)
            .output()
            .await;

        let origin_ref = format!("origin/{base}");
        let origin_exists = tokio::process::Command::new("git")
            .args(["rev-parse", "--verify", &origin_ref])
            .current_dir(repo_root)
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false);
        let start_ref = if origin_exists {
            origin_ref.as_str()
        } else {
            "HEAD"
        };

        // Fast path: reuse existing warm slot directory without deleting it.
        if worktree_path.join(".git").exists() {
            let reset_ok = tokio::process::Command::new("git")
                .args(["reset", "--hard"])
                .current_dir(&worktree_path)
                .status()
                .await
                .map(|s| s.success())
                .unwrap_or(false);
            let clean_ok = reset_ok
                && tokio::process::Command::new("git")
                    .args(["clean", "-fd"])
                    .current_dir(&worktree_path)
                    .status()
                    .await
                    .map(|s| s.success())
                    .unwrap_or(false);
            let checkout_ok = clean_ok
                && tokio::process::Command::new("git")
                    .args(["checkout", "-B", branch, start_ref])
                    .current_dir(&worktree_path)
                    .status()
                    .await
                    .map(|s| s.success())
                    .unwrap_or(false);
            if checkout_ok {
                return Ok(worktree_path);
            }

            // Corrupted slot fallback: remove and recreate below.
            let _ = tokio::process::Command::new("git")
                .args(["worktree", "remove", "--force", &wt_str])
                .current_dir(repo_root)
                .output()
                .await;
        }

        if worktree_path.exists() {
            let _ = std::fs::remove_dir_all(&worktree_path);
        }
        let _ = tokio::process::Command::new("git")
            .args(["worktree", "prune"])
            .current_dir(repo_root)
            .output()
            .await;

        let created = tokio::process::Command::new("git")
            .args(["worktree", "add", "-B", branch, &wt_str, start_ref])
            .current_dir(repo_root)
            .output()
            .await?;
        if !created.status.success() {
            let err = String::from_utf8_lossy(&created.stderr);
            anyhow::bail!("git worktree add failed: {}", err.trim());
        }

        Ok(worktree_path)
    }
}

impl Drop for WorktreeGuard {
    fn drop(&mut self) {
        // Keep the warm slot directory on disk so Cargo's source-path cache stays hot;
        // reset to a clean detached HEAD so the feature branch is unlocked.
        let _ = std::process::Command::new("git")
            .args(["reset", "--hard"])
            .current_dir(&self.worktree_path)
            .output();
        let _ = std::process::Command::new("git")
            .args(["clean", "-fd"])
            .current_dir(&self.worktree_path)
            .output();
        let _ = std::process::Command::new("git")
            .args(["checkout", "--detach", "HEAD"])
            .current_dir(&self.worktree_path)
            .output();
        release_worktree_slot(&self.repo_slug, self.slot);
    }
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_branch_guard_blocks_main_and_master() {
        assert!(GitHubBridge::is_protected_branch("main"));
        assert!(GitHubBridge::is_protected_branch("MAIN"));
        assert!(GitHubBridge::is_protected_branch(" master "));
        assert!(!GitHubBridge::is_protected_branch(
            "feat/agent-coding-pr-workflow"
        ));
        assert!(!GitHubBridge::is_protected_branch("aegis/fix-clippy-123"));
    }

    #[test]
    fn format_commit_message_appends_official_aegis_coauthor_once() {
        let msg = format_commit_message_with_coauthor("feat: add test");
        assert!(msg.ends_with("Co-Authored-By: Aegis OS <aegisos@orioncrea.com>"));
        let already = format_commit_message_with_coauthor(
            "feat: keep custom\n\nCo-Authored-By: Other <other@example.com>",
        );
        assert_eq!(
            already.matches("Co-Authored-By:").count(),
            1,
            "must not duplicate existing Co-Authored-By trailer"
        );
    }

    #[test]
    fn build_compare_pr_url_encodes_hashes_and_newlines() {
        let url = GitHubBridge::build_compare_pr_url(
            "Gustavo324234/Aegis-Core",
            "main",
            "aegis/test-123",
            "test(git): cover branch guard",
            "## Summary\n- Add test\n\n## Verification\n- cargo test",
        );
        assert!(url.contains("compare/main...aegis/test-123?expand=1&title="));
        assert!(url.contains("%23%23%20Summary%0A"));
        let query = url.split('?').nth(1).unwrap_or("");
        assert!(
            !query.contains('#'),
            "raw '#' in query string would truncate body in browser"
        );
    }

    #[test]
    fn worktree_slot_pool_reuses_released_slot_zero() {
        let slug = "unit-test-worktree-slot-pool";
        let s0 = acquire_worktree_slot(slug);
        let s1 = acquire_worktree_slot(slug);
        assert_eq!(s0, 0);
        assert_eq!(s1, 1);
        release_worktree_slot(slug, s0);
        let reused = acquire_worktree_slot(slug);
        assert_eq!(reused, 0);
        release_worktree_slot(slug, reused);
        release_worktree_slot(slug, s1);
    }

    #[test]
    fn classify_check_run_state_handles_all_github_conclusions() {
        assert_eq!(
            classify_check_run_state(Some("in_progress"), Some("success")),
            CiState::Running
        );
        assert_eq!(
            classify_check_run_state(Some("queued"), None),
            CiState::Running
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("success")),
            CiState::Success
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("skipped")),
            CiState::Success
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("neutral")),
            CiState::Success
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("failure")),
            CiState::Failure
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("timed_out")),
            CiState::Failure
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("action_required")),
            CiState::Failure
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("startup_failure")),
            CiState::Failure
        );
        assert_eq!(
            classify_check_run_state(Some("completed"), Some("cancelled")),
            CiState::Cancelled
        );
    }
}
