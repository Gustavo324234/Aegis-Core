use anyhow::{anyhow, Result};
use colored::Colorize;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use crate::service::get_backend;

pub(crate) fn parse_port_from_env_content(content: &str) -> Option<u16> {
    for line in content.lines() {
        let trim = line.trim();
        if let Some(val) = trim
            .strip_prefix("AEGIS_HTTP_PORT=")
            .or_else(|| trim.strip_prefix("ANK_HTTP_PORT="))
        {
            if let Ok(port) = val
                .trim_matches('"')
                .trim_matches('\'')
                .trim()
                .parse::<u16>()
            {
                if port > 0 {
                    return Some(port);
                }
            }
        }
    }
    None
}

pub(crate) fn get_http_port() -> u16 {
    // 1. Honor direct environment variables
    if let Ok(p_str) = std::env::var("AEGIS_HTTP_PORT") {
        if let Ok(port) = p_str.parse::<u16>() {
            if port > 0 {
                return port;
            }
        }
    }
    if let Ok(p_str) = std::env::var("ANK_HTTP_PORT") {
        if let Ok(port) = p_str.parse::<u16>() {
            if port > 0 {
                return port;
            }
        }
    }

    // 2. Discover from aegis.env
    let mut env_paths = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Ok(s) = std::env::var("AEGIS_DATA_DIR") {
            env_paths.push(PathBuf::from(s).join("aegis.env"));
        }
        env_paths.push(PathBuf::from(r"C:\ProgramData\Aegis\aegis.env"));
        if let Some(d) = dirs::data_dir() {
            env_paths.push(d.join("aegis").join("aegis.env"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(s) = std::env::var("AEGIS_DATA_DIR") {
            env_paths.push(PathBuf::from(s).join("aegis.env"));
        }
        env_paths.push(PathBuf::from("/etc/aegis/aegis.env"));
        env_paths.push(PathBuf::from("/var/lib/aegis/aegis.env"));
    }

    for path in &env_paths {
        if path.exists() {
            if let Ok(content) = std::fs::read_to_string(path) {
                if let Some(port) = parse_port_from_env_content(&content) {
                    return port;
                }
            }
        }
    }

    8000
}

pub(crate) fn get_setup_token() -> Result<()> {
    let base_dir = std::env::var("AEGIS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            #[cfg(target_os = "windows")]
            let base = dirs::data_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("aegis");
            #[cfg(not(target_os = "windows"))]
            let base = PathBuf::from("/var/lib/aegis");
            base
        });
    let logs_dir = base_dir.join("logs");
    if !logs_dir.exists() {
        return Err(anyhow!(
            "Logs directory does not exist. Aegis might not be initialized yet."
        ));
    }
    let mut entries = std::fs::read_dir(logs_dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("ank.log"))
        .collect::<Vec<_>>();

    entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());

    let port = get_http_port();
    let re = regex::Regex::new(r"setup_token=([a-f0-9]{32})")?;
    for entry in entries.iter().rev() {
        let file = File::open(entry.path())?;
        let reader = BufReader::new(file);
        let lines_vec = reader
            .lines()
            .map_while(Result::ok)
            .collect::<Vec<String>>();
        for line in lines_vec.iter().rev() {
            if let Some(caps) = re.captures(line) {
                let token = &caps[1];
                let hostname = std::env::var("COMPUTERNAME")
                    .or_else(|_| std::env::var("HOSTNAME"))
                    .unwrap_or_else(|_| "localhost".to_string());
                println!(
                    "\n{} http://{}:{}?setup_token={}",
                    "Setup URL:".green().bold(),
                    hostname,
                    port,
                    token
                );
                return Ok(());
            }
        }
    }
    println!(
        "{}",
        "No active setup token found in the logs. Aegis OS might already be initialized.".yellow()
    );
    Ok(())
}

pub(crate) fn run_diagnostic_report() -> Result<()> {
    println!("{}", "Aegis OS — Diagnostic Report".bold().cyan());
    println!("Generated: {}", chrono::Utc::now().to_rfc3339());
    println!("{}", "─────────────────────────────────────────".cyan());
    println!("SYSTEM");
    println!(
        "  OS:      {} ({})",
        std::env::consts::OS,
        std::env::consts::ARCH
    );

    println!("\nSERVICE");
    let backend = get_backend();
    let _ = backend.status();

    println!("\nRECENT ERRORS (last 20 lines)");
    let base_dir = std::env::var("AEGIS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            #[cfg(target_os = "windows")]
            let base = dirs::data_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("aegis");
            #[cfg(not(target_os = "windows"))]
            let base = PathBuf::from("/var/lib/aegis");
            base
        });
    let logs_dir = base_dir.join("logs");
    if logs_dir.exists() {
        if let Ok(entries) = std::fs::read_dir(logs_dir) {
            let mut entries = entries.filter_map(|e| e.ok()).collect::<Vec<_>>();
            entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
            if let Some(latest) = entries.last() {
                if let Ok(file) = File::open(latest.path()) {
                    let reader = BufReader::new(file);
                    let errors = reader
                        .lines()
                        .map_while(Result::ok)
                        .filter(|line| {
                            line.to_uppercase().contains("ERROR")
                                || line.to_uppercase().contains("WARN")
                        })
                        .collect::<Vec<_>>();
                    let start = errors.len().saturating_sub(20);
                    if errors.is_empty() {
                        println!("  [no errors found]");
                    } else {
                        for err in &errors[start..] {
                            println!("  {}", err);
                        }
                    }
                }
            }
        }
    } else {
        println!("  [logs directory not found]");
    }
    println!("{}", "─────────────────────────────────────────".cyan());
    Ok(())
}
