use anyhow::{anyhow, Result};
use colored::Colorize;
use std::process::Command;
use std::time::Duration;

const FALLBACK_STABLE_TAG: &str = "v0.2.0";

pub(crate) fn is_safe_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 64
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

pub(crate) fn select_stable_release_tag(releases: &serde_json::Value) -> Option<String> {
    let arr = releases.as_array()?;
    for item in arr {
        let is_prerelease = item
            .get("prerelease")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let is_draft = item.get("draft").and_then(|v| v.as_bool()).unwrap_or(false);
        if is_prerelease || is_draft {
            continue;
        }
        if let Some(tag) = item.get("tag_name").and_then(|v| v.as_str()) {
            if tag.starts_with('v') && is_safe_release_tag(tag) {
                return Some(tag.to_string());
            }
        }
    }
    None
}

fn resolve_release_tag(beta: bool) -> String {
    if beta {
        return "nightly".to_string();
    }

    if let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .user_agent("aegis-cli")
        .build()
    {
        if let Ok(resp) = client
            .get("https://api.github.com/repos/Gustavo324234/Aegis-Core/releases")
            .send()
        {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<serde_json::Value>() {
                    if let Some(tag) = select_stable_release_tag(&json) {
                        return tag;
                    }
                }
            }
        }
    }

    eprintln!(
        "{}",
        format!(
            "Could not resolve latest stable tag from GitHub API; falling back to {}",
            FALLBACK_STABLE_TAG
        )
        .yellow()
    );
    FALLBACK_STABLE_TAG.to_string()
}

pub(crate) fn run_update(beta: bool) -> Result<()> {
    let tag = resolve_release_tag(beta);
    if !is_safe_release_tag(&tag) {
        return Err(anyhow!("Unsafe release tag rejected: {}", tag));
    }

    #[cfg(target_os = "windows")]
    {
        println!("Starting Aegis OS Update on Windows (tag: {})...", tag);
        let ps_cmd = format!(
            "& ([scriptblock]::Create((irm 'https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1'))) -ReleaseTag '{}'",
            tag
        );
        let status = Command::new("powershell")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &ps_cmd,
            ])
            .status()?;
        if status.success() {
            println!("{}", "Aegis OS updated successfully.".green());
            Ok(())
        } else {
            Err(anyhow!("PowerShell installer update failed"))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        println!("Starting Aegis OS Update on Linux (tag: {})...", tag);
        let cmd = format!(
            "curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash -s -- --tag {}",
            tag
        );
        let status = Command::new("bash").args(["-c", &cmd]).status()?;
        if status.success() {
            println!("{}", "Aegis OS updated successfully.".green());
            Ok(())
        } else {
            Err(anyhow!("Linux installer update failed"))
        }
    }
}
