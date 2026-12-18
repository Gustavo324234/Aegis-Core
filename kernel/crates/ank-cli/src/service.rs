use anyhow::{anyhow, Result};
use colored::Colorize;
#[cfg(target_os = "windows")]
use std::fs::File;
#[cfg(target_os = "windows")]
use std::io::{BufRead, BufReader};
#[cfg(target_os = "windows")]
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use crate::env::get_http_port;

pub(crate) trait ServiceBackend {
    fn start(&self) -> Result<()>;
    fn stop(&self) -> Result<()>;
    fn restart(&self) -> Result<()>;
    fn status(&self) -> Result<()>;
    fn logs(&self, lines: usize, follow: bool) -> Result<()>;
}

#[cfg(target_os = "windows")]
struct WindowsBackend {
    data_dir: PathBuf,
}

#[cfg(target_os = "windows")]
impl WindowsBackend {
    fn new() -> Self {
        let base = std::env::var("AEGIS_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                dirs::data_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("aegis")
            });
        Self { data_dir: base }
    }
}

#[cfg(target_os = "windows")]
impl ServiceBackend for WindowsBackend {
    fn start(&self) -> Result<()> {
        let output = Command::new("sc.exe").args(["start", "AegisOS"]).output()?;
        if output.status.success() {
            println!("{}", "Service start command issued successfully.".green());
            Ok(())
        } else {
            Err(anyhow!(
                "Failed to start service: {}",
                String::from_utf8_lossy(&output.stderr)
            ))
        }
    }

    fn stop(&self) -> Result<()> {
        let output = Command::new("sc.exe").args(["stop", "AegisOS"]).output()?;
        if output.status.success() {
            println!("{}", "Service stop command issued successfully.".green());
            Ok(())
        } else {
            Err(anyhow!(
                "Failed to stop service: {}",
                String::from_utf8_lossy(&output.stderr)
            ))
        }
    }

    fn restart(&self) -> Result<()> {
        self.stop()?;
        std::thread::sleep(Duration::from_secs(2));
        self.start()
    }

    fn status(&self) -> Result<()> {
        let output = Command::new("sc.exe").args(["query", "AegisOS"]).output()?;

        println!("{}", "Aegis OS — Status".bold().cyan());
        println!("{}", "─────────────────────────────────────────".cyan());
        let query_out = String::from_utf8_lossy(&output.stdout);
        if query_out.contains("RUNNING") {
            println!("Service:  {}  (AegisOS)", "● Running".green().bold());
        } else if query_out.contains("STOPPED") {
            println!("Service:  {}  (AegisOS)", "● Stopped".red().bold());
        } else {
            println!("Service:  {}  (AegisOS)", "● State Unknown".yellow().bold());
        }

        // Call HTTP health check
        let port = get_http_port();
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()?;
        match client
            .get(format!("http://localhost:{}/health", port))
            .send()
        {
            Ok(resp) => {
                if resp.status().is_success() {
                    println!(
                        "HTTP:     {}   http://localhost:{}",
                        "✓ Online".green(),
                        port
                    );
                    // parse connection-info for Cloudflare Tunnel
                    if let Ok(conn_resp) = client
                        .get(format!(
                            "http://localhost:{}/api/system/connection-info",
                            port
                        ))
                        .send()
                    {
                        if let Ok(json) = conn_resp.json::<serde_json::Value>() {
                            if let Some(tunnel_url) =
                                json.get("tunnel_url").and_then(|v| v.as_str())
                            {
                                println!("Remote:   {}   {}", "✓ Active".green(), tunnel_url);
                            }
                        }
                    }
                } else {
                    println!(
                        "HTTP:     {}",
                        format!("✗ Status Error ({})", resp.status()).red()
                    );
                }
            }
            Err(_) => {
                println!(
                    "HTTP:     {}   http://localhost:{}",
                    "✗ Offline".red(),
                    port
                );
            }
        }
        println!("{}", "─────────────────────────────────────────".cyan());
        Ok(())
    }

    fn logs(&self, lines: usize, follow: bool) -> Result<()> {
        let logs_dir = self.data_dir.join("logs");
        if !logs_dir.exists() {
            return Err(anyhow!(
                "Logs directory does not exist: {}",
                logs_dir.display()
            ));
        }
        // find latest daily ank.log file
        let mut entries = std::fs::read_dir(logs_dir)?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("ank.log"))
            .collect::<Vec<_>>();

        entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
        let latest = entries
            .last()
            .ok_or_else(|| anyhow!("No logs found in logs directory"))?;
        let path = latest.path();

        let file = File::open(&path)?;
        let reader = BufReader::new(file);
        let all_lines = reader.lines().map_while(Result::ok).collect::<Vec<_>>();
        let start = all_lines.len().saturating_sub(lines);
        for line in &all_lines[start..] {
            println!("{}", line);
        }

        if follow {
            use std::io::{Seek, SeekFrom};
            let mut file = File::open(&path)?;
            file.seek(SeekFrom::End(0))?;
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    Ok(_) => {
                        print!("{}", line);
                    }
                    Err(e) => {
                        eprintln!("Error reading log: {}", e);
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
struct SystemdBackend;

#[cfg(not(target_os = "windows"))]
impl SystemdBackend {
    fn new() -> Self {
        Self
    }
}

#[cfg(not(target_os = "windows"))]
impl ServiceBackend for SystemdBackend {
    fn start(&self) -> Result<()> {
        let status = Command::new("sudo")
            .args(["systemctl", "start", "aegis"])
            .status()?;
        if status.success() {
            println!("{}", "Service started successfully.".green());
            Ok(())
        } else {
            Err(anyhow!("Failed to start service via systemctl"))
        }
    }

    fn stop(&self) -> Result<()> {
        let status = Command::new("sudo")
            .args(["systemctl", "stop", "aegis"])
            .status()?;
        if status.success() {
            println!("{}", "Service stopped successfully.".green());
            Ok(())
        } else {
            Err(anyhow!("Failed to stop service via systemctl"))
        }
    }

    fn restart(&self) -> Result<()> {
        let status = Command::new("sudo")
            .args(["systemctl", "restart", "aegis"])
            .status()?;
        if status.success() {
            println!("{}", "Service restarted successfully.".green());
            Ok(())
        } else {
            Err(anyhow!("Failed to restart service via systemctl"))
        }
    }

    fn status(&self) -> Result<()> {
        println!("{}", "Aegis OS — Status".bold().cyan());
        println!("{}", "─────────────────────────────────────────".cyan());
        let output = Command::new("systemctl")
            .args(["is-active", "aegis"])
            .output()?;
        let is_active = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if is_active == "active" {
            println!("Service:  {}  (aegis)", "● Running".green().bold());
        } else {
            println!(
                "Service:  {}  (aegis)",
                format!("● Inactive ({})", is_active).red().bold()
            );
        }

        // Call HTTP health check
        let port = get_http_port();
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()?;
        match client
            .get(format!("http://localhost:{}/health", port))
            .send()
        {
            Ok(resp) => {
                if resp.status().is_success() {
                    println!(
                        "HTTP:     {}   http://localhost:{}",
                        "✓ Online".green(),
                        port
                    );
                    if let Ok(conn_resp) = client
                        .get(format!(
                            "http://localhost:{}/api/system/connection-info",
                            port
                        ))
                        .send()
                    {
                        if let Ok(json) = conn_resp.json::<serde_json::Value>() {
                            if let Some(tunnel_url) =
                                json.get("tunnel_url").and_then(|v| v.as_str())
                            {
                                println!("Remote:   {}   {}", "✓ Active".green(), tunnel_url);
                            }
                        }
                    }
                } else {
                    println!(
                        "HTTP:     {}",
                        format!("✗ Status Error ({})", resp.status()).red()
                    );
                }
            }
            Err(_) => {
                println!(
                    "HTTP:     {}   http://localhost:{}",
                    "✗ Offline".red(),
                    port
                );
            }
        }
        println!("{}", "─────────────────────────────────────────".cyan());
        Ok(())
    }

    fn logs(&self, lines: usize, follow: bool) -> Result<()> {
        let mut args = vec![
            "journalctl".to_string(),
            "-u".to_string(),
            "aegis".to_string(),
            "-n".to_string(),
            lines.to_string(),
        ];
        if follow {
            args.push("-f".to_string());
        }
        let mut child = Command::new("sudo").args(args).spawn()?;
        child.wait()?;
        Ok(())
    }
}

pub(crate) fn get_backend() -> Box<dyn ServiceBackend> {
    #[cfg(target_os = "windows")]
    return Box::new(WindowsBackend::new());
    #[cfg(not(target_os = "windows"))]
    return Box::new(SystemdBackend::new());
}
