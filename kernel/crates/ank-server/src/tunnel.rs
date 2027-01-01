use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::{watch, RwLock};
use tracing::{info, warn};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct ConnectConfig {
    token: String,
    tenant: String,
    node_id: Option<String>,
    relay_url: Option<String>,
    #[serde(default)]
    public_url: Option<String>,
}

pub(crate) fn spawn_cloudflare_tunnel_manager(
    http_port: u16,
    tunnel_url_state: Arc<RwLock<Option<String>>>,
    shutdown_tx: watch::Sender<bool>,
) {
    let cf_opt_in = std::env::var("AEGIS_ENABLE_CLOUDFLARE_TUNNEL")
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);
    if !cf_opt_in {
        info!("TunnelManager: Cloudflare quick-tunnel disabled by default (use Orion ID / Aegis Connect or a reverse proxy for HTTPS)");
        return;
    }

    let mut cf_shutdown_rx = shutdown_tx.subscribe();
    tokio::spawn(async move {
        // CORE-257: verificar que cloudflared está instalado antes de entrar al loop.
        // Si no está, logear una sola vez y salir sin reintentar.
        let cloudflared_present = std::process::Command::new("cloudflared")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

        if !cloudflared_present {
            info!("TunnelManager: cloudflared not installed — tunnel disabled");
            return;
        }

        loop {
            if *cf_shutdown_rx.borrow() {
                break;
            }
            info!("Tunnel Manager: Starting cloudflared...");
            tokio::select! {
                res = run_tunnel_and_monitor(http_port, Arc::clone(&tunnel_url_state)) => {
                    match res {
                        Ok(_) => warn!("Tunnel Manager: cloudflared exited normally."),
                        Err(e) => warn!("Tunnel Manager: cloudflared error: {}", e),
                    }
                }
                _ = cf_shutdown_rx.changed() => {
                    if *cf_shutdown_rx.borrow() {
                        break;
                    }
                }
            }

            {
                let mut lock = tunnel_url_state.write().await;
                *lock = None;
            }

            if *cf_shutdown_rx.borrow() {
                break;
            }

            info!("Tunnel Manager: Restarting in 10 seconds...");
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_secs(10)) => {}
                _ = cf_shutdown_rx.changed() => {
                    if *cf_shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}

pub(crate) fn spawn_aegis_connect_manager(
    data_dir: std::path::PathBuf,
    http_port: u16,
    tunnel_url_state: Arc<RwLock<Option<String>>>,
    shutdown_tx: watch::Sender<bool>,
) {
    let mut connect_shutdown_rx = shutdown_tx.subscribe();
    tokio::spawn(async move {
        // Sync environment variables to config file if present and file doesn't exist
        let env_token = std::env::var("ORION_ID_TOKEN")
            .or_else(|_| std::env::var("AEGIS_CONNECT_TOKEN"))
            .ok();
        let env_tenant = std::env::var("ORION_ID_TENANT")
            .or_else(|_| std::env::var("AEGIS_CONNECT_TENANT"))
            .ok();
        let config_path = data_dir.join("aegis_connect.json");

        if let (Some(tok), Some(ten)) = (env_token, env_tenant) {
            if !config_path.exists() {
                let default_relay = std::env::var("AEGIS_CONNECT_RELAY")
                    .unwrap_or_else(|_| "ws://127.0.0.1:8083/ws/connect".to_string());
                let cfg = ConnectConfig {
                    token: tok,
                    tenant: ten,
                    node_id: None,
                    relay_url: Some(default_relay),
                    public_url: std::env::var("AEGIS_CONNECT_PUBLIC_URL").ok(),
                };
                if let Ok(content) = serde_json::to_string_pretty(&cfg) {
                    let _ = ank_core::enclave::write_secret_file(&config_path, content.as_bytes());
                }
            }
        }

        let mut active_task: Option<(tokio::task::JoinHandle<()>, ConnectConfig)> = None;

        loop {
            if *connect_shutdown_rx.borrow() {
                if let Some((handle, _)) = active_task.take() {
                    handle.abort();
                }
                break;
            }

            // Read configuration
            let current_config: Option<ConnectConfig> = if config_path.exists() {
                if let Ok(content) = std::fs::read_to_string(&config_path) {
                    serde_json::from_str::<ConnectConfig>(&content).ok()
                } else {
                    None
                }
            } else {
                None
            };

            match (&active_task, &current_config) {
                (Some((_, active_cfg)), Some(curr_cfg)) if active_cfg == curr_cfg => {
                    // Already running the correct tunnel. Do nothing.
                }
                (Some(_), _) => {
                    // Configuration changed or removed, stop current tunnel
                    info!(
                        "Aegis Connect: Configuration changed or removed. Stopping active tunnel."
                    );
                    if let Some((handle, _)) = active_task.take() {
                        handle.abort();
                    }
                    let mut lock = tunnel_url_state.write().await;
                    *lock = None;
                }
                (None, Some(curr_cfg)) => {
                    if !curr_cfg.token.is_empty() && !curr_cfg.tenant.is_empty() {
                        info!(
                            "Aegis Connect: Spawning new tunnel for tenant '{}'",
                            curr_cfg.tenant
                        );
                        let relay = curr_cfg.relay_url.clone().unwrap_or_else(|| {
                            std::env::var("AEGIS_CONNECT_RELAY")
                                .unwrap_or_else(|_| "ws://127.0.0.1:8083/ws/connect".to_string())
                        });

                        let client = ank_core::tunnel::TunnelClient::new(
                            relay.clone(),
                            curr_cfg.tenant.clone(),
                            curr_cfg.token.clone(),
                            format!("http://127.0.0.1:{}", http_port),
                        )
                        .with_node_id(curr_cfg.node_id.clone());

                        let handle = tokio::spawn(async move {
                            client.run().await;
                        });
                        let env_public = std::env::var("AEGIS_CONNECT_PUBLIC_URL").ok();
                        let public_override =
                            curr_cfg.public_url.as_deref().or(env_public.as_deref());
                        let relay_identity = curr_cfg
                            .node_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        let public_url = ank_core::tunnel::derive_public_tunnel_url(
                            &relay,
                            relay_identity.unwrap_or(curr_cfg.tenant.as_str()),
                            public_override,
                        );
                        {
                            let mut lock = tunnel_url_state.write().await;
                            *lock = public_url;
                        }

                        active_task = Some((handle, curr_cfg.clone()));
                    }
                }
                (None, None) => {
                    // No config and no tunnel running.
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
                _ = connect_shutdown_rx.changed() => {
                    if *connect_shutdown_rx.borrow() {
                        if let Some((handle, _)) = active_task.take() {
                            handle.abort();
                        }
                        break;
                    }
                }
            }
        }
    });
}

async fn run_tunnel_and_monitor(
    port: u16,
    tunnel_url_state: Arc<RwLock<Option<String>>>,
) -> Result<()> {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;

    // CORE-147: Support both Linux and Windows binary paths
    let bin = if cfg!(windows) {
        "cloudflared.exe"
    } else if std::path::Path::new("/usr/bin/cloudflared").exists() {
        "/usr/bin/cloudflared"
    } else if std::path::Path::new("/usr/local/bin/cloudflared").exists() {
        "/usr/local/bin/cloudflared"
    } else {
        "cloudflared"
    };

    let mut child = Command::new(bin)
        .args(["tunnel", "--url", &format!("http://localhost:{}", port)])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| anyhow::anyhow!("Failed to spawn {}: {}. Is it installed?", bin, e))?;

    let stderr = child
        .stderr
        .take()
        .context("Failed to capture cloudflared stderr")?;

    let mut lines = BufReader::new(stderr).lines();
    let mut url_found = false;

    // Monitor stderr for the URL and keeps reading to prevent buffer fill
    while let Ok(Some(line)) = lines.next_line().await {
        if !url_found {
            if let Some(url) = extract_tunnel_url(&line) {
                info!("Cloudflare tunnel active: {}", url);
                {
                    let mut lock = tunnel_url_state.write().await;
                    *lock = Some(url);
                }
                url_found = true;
            }
        }
        // Log tunnel output for debugging (optional, keep it quiet for now)
        // tracing::debug!("cloudflared: {}", line);
    }

    let status = child.wait().await?;
    if !status.success() {
        anyhow::bail!("cloudflared exited with status: {}", status);
    }

    Ok(())
}

fn extract_tunnel_url(line: &str) -> Option<String> {
    if line.contains("trycloudflare.com") {
        line.split_whitespace()
            .find(|s| s.starts_with("https://") && s.contains("trycloudflare.com"))
            .map(|s| s.to_string())
    } else {
        None
    }
}
