use ank_proto::v1::Empty;
use ank_proto::v1::Priority;
use ank_proto::v1::TaskRequest;
use ank_proto::v1::TaskSubscription;
use ank_proto::v1::TenantCreateRequest;
use anyhow::{anyhow, Context, Result};
use clap::Parser;
use colored::Colorize;
use std::io::Write;
use std::path::Path;
use std::process;
use std::time::Duration;
use tokio_stream::StreamExt;
use tonic::Request;

mod cli;
mod env;
mod grpc;
mod plugins;
mod service;
mod stdio_rpc;
mod update;

use cli::{AdminCommands, Cli, Commands};
use env::{get_http_port, get_setup_token, run_diagnostic_report};
use grpc::{create_client, handle_grpc_err};
use plugins::write_keypair_files;
use service::get_backend;
use update::run_update;

#[tokio::main]
async fn main() -> Result<()> {
    // Zero-Panic SRE policy
    tracing_subscriber::fmt::init();

    let cli = Cli::parse();

    // Comprobar si el comando es una operación de servicio local (no requiere conexión gRPC)
    match &cli.command {
        Commands::Start => {
            let backend = get_backend();
            backend.start()?;
            return Ok(());
        }
        Commands::Stop => {
            let backend = get_backend();
            backend.stop()?;
            return Ok(());
        }
        Commands::Restart => {
            let backend = get_backend();
            backend.restart()?;
            return Ok(());
        }
        Commands::Status => {
            let backend = get_backend();
            backend.status()?;
            return Ok(());
        }
        Commands::Logs { lines, follow } => {
            let backend = get_backend();
            backend.logs(*lines, *follow)?;
            return Ok(());
        }
        Commands::Token => {
            get_setup_token()?;
            return Ok(());
        }
        Commands::Diag => {
            run_diagnostic_report()?;
            return Ok(());
        }
        Commands::StdioRpc {
            base_url,
            virtual_key,
        } => {
            let resolved_base = base_url
                .clone()
                .unwrap_or_else(|| format!("http://127.0.0.1:{}", get_http_port()));
            stdio_rpc::run_stdio_rpc(&resolved_base, virtual_key.as_deref())?;
            return Ok(());
        }
        Commands::Update { beta, stable } => {
            let use_beta = *beta && !*stable;
            run_update(use_beta)?;
            return Ok(());
        }
        Commands::Keygen {
            secret,
            public,
            force,
        } => {
            use ed25519_dalek::SigningKey;
            use rand::RngCore;

            let mut secret_bytes = [0u8; 32];
            rand::rngs::OsRng.fill_bytes(&mut secret_bytes);
            let signing_key = SigningKey::from_bytes(&secret_bytes);
            secret_bytes.fill(0);
            let verifying_key = signing_key.verifying_key();

            let secret_hex = hex::encode(signing_key.to_bytes());
            let public_hex = hex::encode(verifying_key.to_bytes());

            write_keypair_files(
                Path::new(secret),
                Path::new(public),
                &secret_hex,
                &public_hex,
                *force,
            )?;

            println!(
                "{}",
                "✔ Ed25519 Keypair generated successfully!".green().bold()
            );
            println!("  Private Key saved to: {}", secret.cyan());
            println!("  Public Key saved to : {}", public.cyan());
            println!(
                "\nTo secure Citadel plugins, set this environment variable in your aegis.env:"
            );
            println!(
                "  {}",
                format!("AEGIS_PLUGIN_ROOT_KEY={}", public_hex)
                    .bold()
                    .yellow()
            );
            return Ok(());
        }
        Commands::Sign { plugin, secret } => {
            use ed25519_dalek::{Signer, SigningKey};

            let secret_hex = std::fs::read_to_string(secret)
                .context(format!("Failed to read private key file: {}", secret))?;
            let secret_bytes = hex::decode(secret_hex.trim())
                .context("Private key file must contain valid hex bytes")?;

            if secret_bytes.len() != 32 {
                return Err(anyhow!(
                    "Private key must be exactly 32 bytes (64 hex characters)"
                ));
            }

            let mut key_arr = [0u8; 32];
            key_arr.copy_from_slice(&secret_bytes);
            let signing_key = SigningKey::from_bytes(&key_arr);
            key_arr.fill(0);

            let wasm_path = Path::new(plugin);
            if !wasm_path.exists() {
                return Err(anyhow!("WASM plugin file does not exist: {:?}", wasm_path));
            }

            let wasm_bytes = std::fs::read(wasm_path)?;
            let signature = signing_key.sign(&wasm_bytes);

            let sig_path = wasm_path.with_extension("wasm.sig");
            std::fs::write(&sig_path, signature.to_bytes())?;

            println!("{}", "✔ Plugin signed successfully!".green().bold());
            println!(
                "  Signature saved to: {}",
                sig_path.display().to_string().cyan()
            );
            return Ok(());
        }
        Commands::Version => {
            println!("Aegis OS Admin CLI v{}", env!("CARGO_PKG_VERSION"));
            let port = get_http_port();
            // CORE-368: Query /api/system/sync_version (which exposes the kernel version)
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()?;
            if let Ok(resp) = client
                .get(format!("http://localhost:{}/api/system/sync_version", port))
                .send()
            {
                if let Ok(json) = resp.json::<serde_json::Value>() {
                    if let Some(srv_ver) = json.get("version").and_then(|v| v.as_str()) {
                        println!("Aegis OS Kernel v{}", srv_ver);
                    }
                }
            }
            return Ok(());
        }
        _ => {}
    }

    // Comandos gRPC legados
    let mut client = match create_client(&cli.server, cli.tenant.clone(), cli.key.clone()).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error connecting to server: {}", e);
            process::exit(1);
        }
    };

    match cli.command {
        Commands::GrpcStatus => match client.get_system_status(Request::new(Empty {})).await {
            Ok(resp) => {
                let status = resp.into_inner();
                println!("========== AEGIS SYSTEM STATUS ==========");
                let state_str = if status.state == 0 {
                    "INITIALIZING"
                } else {
                    "OPERATIONAL"
                };
                println!("State          : {}", state_str);
                println!("CPU Load       : {:.2}%", status.cpu_load * 100.0);
                println!("VRAM Allocated : {:.2} MB", status.vram_allocated_mb);
                println!("VRAM Total     : {:.2} MB", status.vram_total_mb);
                println!("Processes      : {}", status.total_processes);
                println!("Workers        : {}", status.active_workers);
                println!("Uptime         : {}", status.uptime);
                println!("Loaded Models  : {:?}", status.loaded_models);
                println!("=========================================");
            }
            Err(e) => handle_grpc_err(e),
        },
        Commands::Ps => match client.list_processes(Request::new(Empty {})).await {
            Ok(resp) => {
                let list = resp.into_inner();
                if list.processes.is_empty() {
                    println!("No active processes.");
                } else {
                    println!(
                        "{:<15} | {:<15} | {:<20} | {:<10}",
                        "PID", "STATE", "NAME", "PRIO"
                    );
                    println!("{:-<15}-+-{:-<15}-+-{:-<20}-+-{:-<10}", "", "", "", "");
                    for pcb in list.processes {
                        let state_name = match pcb.state {
                            0 => "PENDING",
                            1 => "RUNNING",
                            2 => "BLOCKED",
                            3 => "SUSPENDED",
                            4 => "COMPLETED",
                            5 => "TERMINATED",
                            _ => "UNKNOWN",
                        };
                        println!(
                            "{:<15} | {:<15} | {:<20} | {:<10}",
                            pcb.pid, state_name, pcb.process_name, pcb.priority
                        );
                    }
                }
            }
            Err(e) => handle_grpc_err(e),
        },
        Commands::Run { prompt } => {
            let task_req = TaskRequest {
                prompt,
                priority: Priority::Normal as i32,
                policy: None,
                initial_context: None,
                tenant_id: cli.tenant.clone(),
                task_type: "chat".to_string(),
            };

            let pid = match client.submit_task(Request::new(task_req)).await {
                Ok(resp) => resp.into_inner().pid,
                Err(e) => {
                    handle_grpc_err(e);
                    return Ok(());
                }
            };
            println!("Task submitted. PID: {}", pid);

            let watch_req = TaskSubscription {
                pid: pid.clone(),
                tenant_id: cli.tenant,
            };

            let mut stream = match client.watch_task(Request::new(watch_req)).await {
                Ok(resp) => resp.into_inner(),
                Err(e) => {
                    handle_grpc_err(e);
                    return Ok(());
                }
            };

            tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    println!("\n[SRE Guard] Stream cancelled by user (Ctrl+C). Exiting cleanly.");
                    process::exit(0);
                }
            });

            while let Some(message) = stream.next().await {
                match message {
                    Ok(event) => {
                        if let Some(payload) = event.payload {
                            match payload {
                                ank_proto::v1::task_event::Payload::Thought(t) => {
                                    print!("{}", t);
                                    let _ = std::io::stdout().flush();
                                }
                                ank_proto::v1::task_event::Payload::Syscall(s) => {
                                    println!("\n[SYSCALL] {} ({:?})", s.name, s.arguments);
                                }
                                ank_proto::v1::task_event::Payload::Output(o) => {
                                    println!("\n[RESULT] {}", o);
                                    break;
                                }
                                ank_proto::v1::task_event::Payload::Error(err) => {
                                    eprintln!("\n[ERROR] {}", err);
                                    break;
                                }
                                ank_proto::v1::task_event::Payload::StatusUpdate(pcb) => {
                                    if pcb.state == 4 || pcb.state == 5 {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        handle_grpc_err(e);
                        break;
                    }
                }
            }
            println!("\nStream completed.");
        }
        Commands::Admin { admin_command } => match admin_command {
            AdminCommands::CreateTenant { name } => {
                let req = TenantCreateRequest { username: name };
                match client.create_tenant(Request::new(req)).await {
                    Ok(resp) => {
                        let result = resp.into_inner();
                        println!("========== TENANT CREATED ==========");
                        println!("Tenant ID  : {}", result.tenant_id);
                        println!("Port       : {}", result.network_port);
                        println!("Passphrase : {}", result.temporary_passphrase);
                        println!("Message    : {}", result.message);
                        println!("====================================");
                    }
                    Err(e) => handle_grpc_err(e),
                }
            }
        },
        _ => {}
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::env::parse_port_from_env_content;
    use crate::grpc::CitadelInterceptor;
    use crate::update::{is_safe_release_tag, select_stable_release_tag};
    use tonic::service::Interceptor;

    #[test]
    fn citadel_interceptor_injects_server_expected_headers() {
        let mut interceptor = CitadelInterceptor {
            tenant_id: Some("tenant_alpha".to_string()),
            session_key: Some("secret_key_123".to_string()),
        };
        let req = interceptor.call(Request::new(())).expect("valid metadata");
        assert_eq!(
            req.metadata()
                .get("x-citadel-tenant")
                .and_then(|v| v.to_str().ok()),
            Some("tenant_alpha")
        );
        assert_eq!(
            req.metadata()
                .get("x-citadel-key")
                .and_then(|v| v.to_str().ok()),
            Some("secret_key_123")
        );
        assert!(req.metadata().get("x-aegis-tenant-id").is_none());
    }

    #[test]
    fn parse_port_from_env_handles_quotes_and_comments() {
        let env_content =
            "# Config\nAEGIS_DATA_DIR=\"C:/ProgramData/Aegis\"\nAEGIS_HTTP_PORT=\"8088\"\n";
        assert_eq!(parse_port_from_env_content(env_content), Some(8088));
        assert_eq!(
            parse_port_from_env_content("ANK_HTTP_PORT=9090"),
            Some(9090)
        );
        assert_eq!(parse_port_from_env_content("AEGIS_HTTP_PORT=0"), None);
    }

    #[test]
    fn select_stable_release_tag_skips_crate_tags_and_prereleases() {
        let payload = serde_json::json!([
            { "tag_name": "nightly", "prerelease": true, "draft": false },
            { "tag_name": "ank-server-v0.1.94", "prerelease": false, "draft": false },
            { "tag_name": "v0.2.3", "prerelease": false, "draft": false },
            { "tag_name": "v0.2.0", "prerelease": false, "draft": false }
        ]);
        assert_eq!(
            select_stable_release_tag(&payload).as_deref(),
            Some("v0.2.3")
        );
        assert!(!is_safe_release_tag("v0.2.0; rm -rf /"));
    }

    #[test]
    fn keygen_refuses_overwrite_without_force() {
        let tmp = std::env::temp_dir().join(format!("aegis_cli_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let sec = tmp.join("signer.key");
        let pubk = tmp.join("signer.pub");

        write_keypair_files(&sec, &pubk, "aa", "bb", false).expect("initial write");
        assert!(write_keypair_files(&sec, &pubk, "cc", "dd", false).is_err());
        write_keypair_files(&sec, &pubk, "cc", "dd", true).expect("forced overwrite");
        assert_eq!(std::fs::read_to_string(&sec).expect("read sec"), "cc");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
