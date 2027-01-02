use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use ank_core::{
    enclave::TenantDB,
    workspace::config::{WorkspaceConfig, WorkspaceSettingsDto},
};
use axum::{
    extract::{Multipart, State},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::fs;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/upload", post(upload))
        .route("/config", get(get_config).post(set_config))
        .route("/scout", get(get_scout))
        .route("/backlog", post(create_backlog_item))
        .route(
            "/backlog/:task_id",
            axum::routing::patch(patch_backlog_item).delete(delete_backlog_item),
        )
        .route("/night-shift", axum::routing::put(update_night_shift))
        .route("/night-shift/run-now", post(run_night_shift_now))
        .route(
            "/skills",
            get(list_workspace_skills).post(save_workspace_skill),
        )
}

// ── GET /api/workspace/config ─────────────────────────────────────────────────

async fn get_config(
    _state: State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<WorkspaceSettingsDto>, AegisHttpError> {
    let dto = tokio::task::spawn_blocking(move || -> anyhow::Result<WorkspaceSettingsDto> {
        let db = TenantDB::open(&auth.tenant_id, &auth.session_key_hash)?;
        let settings = WorkspaceConfig::load_all_for_tenant(&db, auth.is_master)?;
        Ok(WorkspaceSettingsDto::from(settings))
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Task panicked: {}", e)))??;

    Ok(Json(dto))
}

// ── POST /api/workspace/config ────────────────────────────────────────────────

#[derive(Deserialize)]
struct SetConfigBody {
    key: String,
    value: String,
}

async fn set_config(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<SetConfigBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let allowed_keys = [
        "github_token",
        "project_root",
        "github_repo",
        "terminal_allowlist",
        "pr_merge_mode",
        "pr_auto_fix_ci",
        "orion_id_token",
    ];
    if !allowed_keys.contains(&body.key.as_str()) {
        return Err(AegisHttpError::BadRequest(format!(
            "Unknown config key: {}",
            body.key
        )));
    }

    if body.key == "project_root" && !body.value.trim().is_empty() {
        crate::routes::fs::resolve_tenant_project_root(
            &state.config.data_dir,
            &auth.tenant_id,
            auth.is_master,
            Some(&body.value),
        )
        .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    }

    if body.key == "orion_id_token" && (auth.is_master || auth.tenant_id == "root") {
        let token = body.value.clone();
        let tenant = auth.tenant_id.clone();
        let data_dir = state.config.data_dir.clone();
        tokio::spawn(async move {
            #[derive(serde::Serialize, serde::Deserialize)]
            struct ConnectConfig {
                token: String,
                tenant: String,
                #[serde(default)]
                node_id: Option<String>,
                relay_url: Option<String>,
                #[serde(default)]
                public_url: Option<String>,
            }
            let config_path = data_dir.join("aegis_connect.json");
            if token.trim().is_empty() {
                let _ = std::fs::remove_file(&config_path);
                return;
            }

            let mut relay_url = None;
            let mut node_id = None;
            let mut public_url = None;
            if config_path.exists() {
                if let Ok(content) = std::fs::read_to_string(&config_path) {
                    if let Ok(cfg) = serde_json::from_str::<ConnectConfig>(&content) {
                        relay_url = cfg.relay_url;
                        // CORE-467: conservar node_id y public_url al guardar el token.
                        node_id = cfg.node_id;
                        public_url = cfg.public_url;
                    }
                }
            }
            if relay_url.is_none() {
                relay_url = Some(
                    std::env::var("AEGIS_CONNECT_RELAY")
                        .unwrap_or_else(|_| "ws://127.0.0.1:8083/ws/connect".to_string()),
                );
            }

            // CORE-467: el token de Orion ID trae el `node_id` como prefijo
            // (`orion_id_tok_live_aegis_<node_id>_<hmac>`). Si no viene, se preserva
            // el `node_id` existente del archivo (compatibilidad con tokens legados).
            let derived_node_id = token
                .trim()
                .strip_prefix("orion_id_tok_live_aegis_")
                .and_then(|rest| rest.rsplit_once('_').map(|(id, _)| id.trim().to_string()))
                .filter(|s| !s.is_empty() && s.len() <= 64);
            let cfg = ConnectConfig {
                token,
                tenant,
                node_id: derived_node_id.or(node_id),
                relay_url,
                public_url,
            };
            if let Ok(content) = serde_json::to_string_pretty(&cfg) {
                let _ = ank_core::enclave::write_secret_file(&config_path, content.as_bytes());
            }
        });
    }

    let tenant_id = auth.tenant_id.clone();
    let session_key_hash = auth.session_key_hash.clone();
    let body_key = body.key.clone();
    let body_value = body.value.clone();

    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let db = TenantDB::open(&tenant_id, &session_key_hash)?;
        WorkspaceConfig::set(&db, &body_key, &body_value)?;
        Ok(())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Task panicked: {}", e)))??;

    Ok(Json(json!({ "status": "ok" })))
}

// ── POST /api/workspace/upload ────────────────────────────────────────────────

async fn upload(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    mut multipart: Multipart,
) -> Result<Json<Value>, AegisHttpError> {
    let mut file_data = None;
    let mut original_name = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::Error::from(e)))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            original_name = field.file_name().map(|s| s.to_string());
            file_data = Some(
                field
                    .bytes()
                    .await
                    .map_err(|e| AegisHttpError::Internal(anyhow::Error::from(e)))?,
            );
        }
    }

    const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;
    let file_data = file_data.ok_or_else(|| AegisHttpError::BadRequest("Missing file".into()))?;
    if file_data.len() > MAX_UPLOAD_BYTES {
        return Err(AegisHttpError::BadRequest(
            "File exceeds maximum upload size (20 MB)".into(),
        ));
    }
    let original_name =
        original_name.ok_or_else(|| AegisHttpError::BadRequest("Missing filename".into()))?;

    let safe_name = original_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();

    if safe_name.is_empty() || safe_name.starts_with('.') {
        return Err(AegisHttpError::BadRequest("Invalid filename format".into()));
    }

    ank_core::enclave::validate_tenant_id(&auth.tenant_id)
        .map_err(|_| AegisHttpError::BadRequest("Invalid tenant_id".into()))?;
    let base = state
        .config
        .data_dir
        .join("users")
        .join(&auth.tenant_id)
        .join("workspace");

    fs::create_dir_all(&base)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::Error::from(e)))?;

    let base_canon = fs::canonicalize(&base)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::Error::from(e)))?;
    let file_path = base_canon.join(&safe_name);

    if let Ok(meta) = fs::symlink_metadata(&file_path).await {
        if meta.file_type().is_symlink() {
            return Err(AegisHttpError::BadRequest(
                "Refusing to overwrite symlink".into(),
            ));
        }
    }

    if !file_path.starts_with(&base_canon) {
        return Err(AegisHttpError::BadRequest("Path traversal detected".into()));
    }

    let max_storage_bytes = std::env::var("AEGIS_TENANT_MAX_STORAGE_BYTES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(100 * 1024 * 1024);
    let max_files = std::env::var("AEGIS_TENANT_MAX_FILES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(200);
    check_workspace_upload_quota(
        &base_canon,
        &file_path,
        file_data.len() as u64,
        max_storage_bytes,
        max_files,
    )
    .await?;

    fs::write(&file_path, &file_data)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::Error::from(e)))?;

    let safe_name_for_extract = safe_name.clone();
    let bytes_for_extract = file_data;
    let extracted = tokio::task::spawn_blocking(move || {
        extract_uploaded_text(&safe_name_for_extract, &bytes_for_extract)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("extraction task failed: {e}")))?;

    let (extracted_text, char_count, truncated, extraction_status) = match extracted {
        Some((text, was_truncated)) if !text.is_empty() => {
            let count = text.chars().count();
            (Some(text), count, was_truncated, "extracted")
        }
        _ => (None, 0usize, false, "stored_only"),
    };

    Ok(Json(json!({
        "status": "success",
        "filename": safe_name,
        "message": "File injected successfully",
        "extracted_text": extracted_text,
        "char_count": char_count,
        "truncated": truncated,
        "extraction_status": extraction_status,
    })))
}

const MAX_EXTRACTED_CHARS: usize = 12_000;
const MAX_ZIP_XML_BYTES: u64 = 4 * 1024 * 1024;

fn cap_chars(input: &str, max_chars: usize) -> (String, bool) {
    let trimmed = input.trim();
    let mut chars = trimmed.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    let truncated = chars.next().is_some();
    (collected, truncated)
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn strip_xml_to_text(xml: &str, block_end_tags: &[&str]) -> String {
    let mut normalized = xml.to_string();
    for tag in block_end_tags {
        normalized = normalized.replace(tag, "\n");
    }
    let mut out = String::with_capacity(normalized.len() / 2);
    let mut in_tag = false;
    for ch in normalized.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = decode_xml_entities(&out);
    let mut lines = Vec::new();
    for line in decoded.lines() {
        let t = line.trim();
        if !t.is_empty() {
            lines.push(t);
        }
    }
    lines.join("\n")
}

fn read_zip_entry_string<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<String> {
    use std::io::Read as _;
    let entry = archive.by_name(name).ok()?;
    let mut buf = Vec::new();
    entry.take(MAX_ZIP_XML_BYTES).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn extract_docx_text(bytes: &[u8]) -> Option<String> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).ok()?;
    let xml = read_zip_entry_string(&mut archive, "word/document.xml")?;
    let text = strip_xml_to_text(&xml, &["</w:p>", "</w:tr>", "<w:br/>", "<w:cr/>"]);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn extract_xlsx_text(bytes: &[u8]) -> Option<String> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).ok()?;
    let mut sections = Vec::new();
    if let Some(shared) = read_zip_entry_string(&mut archive, "xl/sharedStrings.xml") {
        let text = strip_xml_to_text(&shared, &["</si>", "</t>"]);
        if !text.is_empty() {
            sections.push(format!("[Shared Strings]\n{text}"));
        }
    }
    for idx in 1..=3 {
        let sheet_name = format!("xl/worksheets/sheet{idx}.xml");
        if let Some(sheet_xml) = read_zip_entry_string(&mut archive, &sheet_name) {
            let text = strip_xml_to_text(&sheet_xml, &["</row>", "</c>"]);
            if !text.is_empty() {
                sections.push(format!("[Sheet {idx}]\n{text}"));
            }
        }
    }
    let joined = sections.join("\n\n");
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Best-effort pure-Rust literal string extractor for uncompressed PDF text blocks.
fn extract_pdf_text(bytes: &[u8]) -> Option<String> {
    let raw = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut pos = 0usize;
    let raw_bytes = raw.as_bytes();
    while pos < raw_bytes.len() && out.chars().count() < MAX_EXTRACTED_CHARS {
        let Some(bt_rel) = raw[pos..].find("BT") else {
            break;
        };
        let bt_start = pos + bt_rel + 2;
        let Some(et_rel) = raw[bt_start..].find("ET") else {
            break;
        };
        let block = &raw[bt_start..bt_start + et_rel];
        let mut chars = block.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '(' {
                let mut segment = String::new();
                let mut depth = 1usize;
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        match chars.next() {
                            Some('n') => segment.push('\n'),
                            Some('r') => segment.push('\r'),
                            Some('t') => segment.push('\t'),
                            Some('(') => segment.push('('),
                            Some(')') => segment.push(')'),
                            Some('\\') => segment.push('\\'),
                            Some(other) => segment.push(other),
                            None => break,
                        }
                    } else if c == '(' {
                        depth += 1;
                        segment.push(c);
                    } else if c == ')' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        segment.push(c);
                    } else {
                        segment.push(c);
                    }
                }
                let t = segment.trim();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(t);
                }
            }
        }
        pos = bt_start + et_rel + 2;
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub(crate) fn extract_uploaded_text(filename: &str, bytes: &[u8]) -> Option<(String, bool)> {
    if bytes.is_empty() {
        return None;
    }
    let lower = filename.to_ascii_lowercase();
    let ext = lower
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or(lower.as_str());

    let raw_text = match ext {
        "txt" | "md" | "markdown" | "csv" | "tsv" | "json" | "yaml" | "yml" | "toml" | "xml"
        | "html" | "htm" | "css" | "js" | "ts" | "tsx" | "jsx" | "rs" | "py" | "go" | "java"
        | "c" | "cpp" | "h" | "hpp" | "sh" | "bash" | "ps1" | "sql" | "log" | "ini" | "cfg"
        | "conf" | "env" | "dockerfile" => {
            if bytes.contains(&0) {
                return None;
            }
            String::from_utf8_lossy(bytes).into_owned()
        }
        "docx" => extract_docx_text(bytes)?,
        "xlsx" => extract_xlsx_text(bytes)?,
        "pdf" => extract_pdf_text(bytes)?,
        _ => return None,
    };

    let (capped, truncated) = cap_chars(&raw_text, MAX_EXTRACTED_CHARS);
    if capped.is_empty() {
        None
    } else {
        Some((capped, truncated))
    }
}

/// Computes existing workspace usage (recursive, excluding `target_file` when overwriting)
/// and enforces per-tenant total byte and file-count limits.
pub(crate) async fn check_workspace_upload_quota(
    base_canon: &std::path::Path,
    target_file: &std::path::Path,
    incoming_bytes: u64,
    max_storage_bytes: u64,
    max_files: usize,
) -> Result<(), AegisHttpError> {
    let base_owned = base_canon.to_path_buf();
    let target_owned = target_file.to_path_buf();
    let (used_bytes, file_count) = tokio::task::spawn_blocking(move || {
        let mut total_bytes = 0u64;
        let mut count = 0usize;
        let mut stack = vec![base_owned];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    stack.push(path);
                } else if meta.is_file() && path != target_owned {
                    total_bytes = total_bytes.saturating_add(meta.len());
                    count = count.saturating_add(1);
                }
            }
        }
        (total_bytes, count)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("quota scan failed: {e}")))?;

    if max_files > 0 && file_count.saturating_add(1) > max_files {
        return Err(AegisHttpError::PayloadTooLarge(format!(
            "Workspace file-count quota exceeded ({file_count}/{max_files} files). Delete old files before uploading more."
        )));
    }
    if max_storage_bytes > 0 && used_bytes.saturating_add(incoming_bytes) > max_storage_bytes {
        return Err(AegisHttpError::PayloadTooLarge(format!(
            "Workspace storage quota exceeded ({} / {} bytes). Delete old files before uploading more.",
            used_bytes.saturating_add(incoming_bytes),
            max_storage_bytes
        )));
    }
    Ok(())
}

// ── GET /api/workspace/scout ─────────────────────────────────────────────────

async fn get_scout(
    _state: State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let root_opt = ank_core::chronos::night_shift::resolve_project_root_for_tenant(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
    );
    let Some(project_root) = root_opt else {
        return Ok(Json(json!({
            "project_root": null,
            "project_id": null,
            "report": null,
            "backlog": [],
            "playbook_rules": [],
            "night_shift_config": ank_core::agents::project_ledger::NightShiftConfig::default(),
            "morning_briefings": [],
        })));
    };

    let project_id = ank_core::chronos::night_shift::project_id_for_root(&project_root);
    let tenant_id = auth.tenant_id.clone();

    let payload = tokio::task::spawn_blocking(move || {
        let persistence = ank_core::agents::persistence::AgentPersistence::from_env();
        let ledger = persistence
            .load_or_create_ledger(&tenant_id, &project_id, &project_id)
            .unwrap_or_else(|_| {
                ank_core::agents::project_ledger::ProjectLedger::new(
                    project_id.clone(),
                    project_id.clone(),
                )
            });
        let report = ank_core::workspace::scout::ProjectScout::scan(&project_root, Some(&ledger));
        json!({
            "project_root": report.project_root,
            "project_id": project_id,
            "report": report,
            "backlog": ledger.backlog,
            "playbook_rules": ledger.playbook_rules,
            "night_shift_config": ledger.night_shift_config,
            "morning_briefings": ledger.morning_briefings,
        })
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Task panicked: {}", e)))?;

    Ok(Json(payload))
}

// ── POST /api/workspace/backlog ──────────────────────────────────────────────

#[derive(Deserialize)]
struct CreateBacklogBody {
    title: String,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    done_check: Option<String>,
    #[serde(default)]
    run_now: bool,
    #[serde(default)]
    queue_for_night: bool,
}

async fn create_backlog_item(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<CreateBacklogBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let title = body.title.trim().to_string();
    if title.is_empty() {
        return Err(AegisHttpError::BadRequest("title is required".into()));
    }
    let scope = body
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&title)
        .to_string();
    let category = body.category.unwrap_or_else(|| "quality".to_string());
    let priority = match body.priority.as_deref() {
        Some("critical") => ank_core::agents::project_ledger::BacklogPriority::Critical,
        Some("high") => ank_core::agents::project_ledger::BacklogPriority::High,
        Some("low") => ank_core::agents::project_ledger::BacklogPriority::Low,
        _ => ank_core::agents::project_ledger::BacklogPriority::Medium,
    };

    let project_root = ank_core::chronos::night_shift::resolve_project_root_for_tenant(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
    )
    .ok_or_else(|| AegisHttpError::BadRequest("No active project workspace found".into()))?;
    let project_id = ank_core::chronos::night_shift::project_id_for_root(&project_root);

    let status = if body.run_now {
        ank_core::agents::project_ledger::BacklogStatus::InProgress
    } else if body.queue_for_night {
        ank_core::agents::project_ledger::BacklogStatus::QueuedForNight
    } else {
        ank_core::agents::project_ledger::BacklogStatus::Proposed
    };

    let mut task = ank_core::agents::project_ledger::BacklogTask::new(
        title.clone(),
        scope.clone(),
        category,
        priority,
        status,
        ank_core::agents::project_ledger::BacklogSource::UserRequested,
        body.run_now || body.queue_for_night,
    );
    task.done_check = body.done_check;

    let persistence = ank_core::agents::persistence::AgentPersistence::from_env();
    let mut ledger = persistence
        .load_or_create_ledger(&auth.tenant_id, &project_id, &project_id)
        .map_err(AegisHttpError::Internal)?;
    let task_id = ledger.enqueue_backlog_task(task);
    persistence
        .save_ledger(&auth.tenant_id, &project_id, &ledger)
        .map_err(AegisHttpError::Internal)?;

    let mut spawned_agent_id: Option<String> = None;
    if body.run_now {
        if let Ok(agent_id) = state
            .agent_orchestrator
            .create_project(
                project_id.clone(),
                scope.clone(),
                Some(ank_core::pcb::TaskType::Code),
                Some(auth.tenant_id.clone()),
            )
            .await
        {
            {
                let mut tree = state.agent_orchestrator.tree.write().await;
                if let Some(node) = tree.get_mut(&agent_id) {
                    node.session_key = Some(auth.session_key_hash.clone());
                }
            }
            let _ = state
                .agent_orchestrator
                .dispatch(agent_id, scope, vec![])
                .await;
            spawned_agent_id = Some(agent_id.to_string());
        }
    }

    Ok(Json(json!({
        "status": if body.run_now { "running" } else if body.queue_for_night { "queued_for_night" } else { "proposed" },
        "task_id": task_id,
        "project_id": project_id,
        "agent_id": spawned_agent_id,
    })))
}

// ── PATCH / DELETE /api/workspace/backlog/:task_id ───────────────────────────

#[derive(Deserialize)]
struct PatchBacklogBody {
    status: Option<String>,
    approved_by_user: Option<bool>,
}

async fn patch_backlog_item(
    _state: State<AppState>,
    axum::extract::Path(task_id): axum::extract::Path<uuid::Uuid>,
    auth: CitadelAuthenticated,
    Json(body): Json<PatchBacklogBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let project_root = ank_core::chronos::night_shift::resolve_project_root_for_tenant(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
    )
    .ok_or_else(|| AegisHttpError::BadRequest("No active project workspace found".into()))?;
    let project_id = ank_core::chronos::night_shift::project_id_for_root(&project_root);

    let persistence = ank_core::agents::persistence::AgentPersistence::from_env();
    let mut ledger = persistence
        .load_or_create_ledger(&auth.tenant_id, &project_id, &project_id)
        .map_err(AegisHttpError::Internal)?;

    if let Some(task) = ledger.backlog.iter_mut().find(|t| t.id == task_id) {
        if let Some(s) = body.status.as_deref() {
            task.status = match s {
                "queued_for_night" => {
                    ank_core::agents::project_ledger::BacklogStatus::QueuedForNight
                }
                "in_progress" => ank_core::agents::project_ledger::BacklogStatus::InProgress,
                "completed" => ank_core::agents::project_ledger::BacklogStatus::Completed,
                "blocked" => ank_core::agents::project_ledger::BacklogStatus::Blocked,
                "needs_human_review" => {
                    ank_core::agents::project_ledger::BacklogStatus::NeedsHumanReview
                }
                _ => ank_core::agents::project_ledger::BacklogStatus::Proposed,
            };
        }
        if let Some(ok) = body.approved_by_user {
            task.approved_by_user = ok;
        }
        task.updated_at = chrono::Utc::now();
        persistence
            .save_ledger(&auth.tenant_id, &project_id, &ledger)
            .map_err(AegisHttpError::Internal)?;
        return Ok(Json(json!({ "status": "updated", "task_id": task_id })));
    }
    Err(AegisHttpError::BadRequest("Task not found".into()))
}

async fn delete_backlog_item(
    _state: State<AppState>,
    axum::extract::Path(task_id): axum::extract::Path<uuid::Uuid>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let project_root = ank_core::chronos::night_shift::resolve_project_root_for_tenant(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
    )
    .ok_or_else(|| AegisHttpError::BadRequest("No active project workspace found".into()))?;
    let project_id = ank_core::chronos::night_shift::project_id_for_root(&project_root);

    let persistence = ank_core::agents::persistence::AgentPersistence::from_env();
    let mut ledger = persistence
        .load_or_create_ledger(&auth.tenant_id, &project_id, &project_id)
        .map_err(AegisHttpError::Internal)?;
    let before = ledger.backlog.len();
    ledger.backlog.retain(|t| t.id != task_id);
    if ledger.backlog.len() != before {
        persistence
            .save_ledger(&auth.tenant_id, &project_id, &ledger)
            .map_err(AegisHttpError::Internal)?;
    }
    Ok(Json(json!({ "status": "deleted", "task_id": task_id })))
}

// ── PUT /api/workspace/night-shift ───────────────────────────────────────────

#[derive(Deserialize)]
struct UpdateNightShiftBody {
    enabled: Option<bool>,
    start_hour_local: Option<u8>,
    end_hour_local: Option<u8>,
    max_missions_per_night: Option<u32>,
    idle_minutes_trigger: Option<u64>,
    auto_discover: Option<bool>,
    continuous_24_7: Option<bool>,
    cadence_minutes: Option<u32>,
    verification_branch: Option<String>,
    push_to_verification_branch: Option<bool>,
}

async fn update_night_shift(
    _state: State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<UpdateNightShiftBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let project_root = ank_core::chronos::night_shift::resolve_project_root_for_tenant(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
    )
    .ok_or_else(|| AegisHttpError::BadRequest("No active project workspace found".into()))?;
    let project_id = ank_core::chronos::night_shift::project_id_for_root(&project_root);

    let persistence = ank_core::agents::persistence::AgentPersistence::from_env();
    let mut ledger = persistence
        .load_or_create_ledger(&auth.tenant_id, &project_id, &project_id)
        .map_err(AegisHttpError::Internal)?;

    if let Some(v) = body.enabled {
        ledger.night_shift_config.enabled = v;
    }
    if let Some(v) = body.start_hour_local {
        ledger.night_shift_config.start_hour_local = v.min(23);
    }
    if let Some(v) = body.end_hour_local {
        ledger.night_shift_config.end_hour_local = v.min(23);
    }
    if let Some(v) = body.max_missions_per_night {
        ledger.night_shift_config.max_missions_per_night = v.clamp(1, 24);
    }
    if let Some(v) = body.idle_minutes_trigger {
        ledger.night_shift_config.idle_minutes_trigger = v.clamp(5, 240);
    }
    if let Some(v) = body.auto_discover {
        ledger.night_shift_config.auto_discover = v;
    }
    if let Some(v) = body.continuous_24_7 {
        ledger.night_shift_config.continuous_24_7 = v;
    }
    if let Some(v) = body.cadence_minutes {
        ledger.night_shift_config.cadence_minutes = v.clamp(10, 720);
    }
    if let Some(ref b) = body.verification_branch {
        let trimmed = b.trim();
        if trimmed.is_empty() || ank_core::git::bridge::GitHubBridge::is_protected_branch(trimmed) {
            return Err(AegisHttpError::BadRequest(
                "verification_branch cannot be empty or a protected branch (main/master)".into(),
            ));
        }
        ledger.night_shift_config.verification_branch = trimmed.to_string();
    }
    if let Some(v) = body.push_to_verification_branch {
        ledger.night_shift_config.push_to_verification_branch = v;
    }

    persistence
        .save_ledger(&auth.tenant_id, &project_id, &ledger)
        .map_err(AegisHttpError::Internal)?;

    Ok(Json(json!({
        "status": "updated",
        "project_id": project_id,
        "night_shift_config": ledger.night_shift_config,
    })))
}

// ── POST /api/workspace/night-shift/run-now ──────────────────────────────────

async fn run_night_shift_now(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let summary = ank_core::chronos::night_shift::run_night_shift_for_tenant(
        &auth.tenant_id,
        &auth.session_key_hash,
        &state.agent_orchestrator,
        Some(&state.outbox_router),
        true,
    )
    .await;
    Ok(Json(json!({ "summary": summary })))
}

#[derive(Deserialize)]
struct SaveSkillBody {
    slug: String,
    description: String,
    body: String,
}

fn validate_skill_slug(raw: &str) -> Result<String, &'static str> {
    let slug = raw.trim().to_ascii_lowercase();
    if slug.is_empty() || slug.len() > 48 {
        return Err("slug must be 1..=48 characters");
    }
    let bytes = slug.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err("slug must start with an ASCII letter or digit");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
    {
        return Err("slug may contain only lowercase letters, digits, '-' or '_'");
    }
    Ok(slug)
}

async fn list_workspace_skills(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let root = crate::routes::fs::resolve_tenant_project_root(
        &state.config.data_dir,
        &auth.tenant_id,
        auth.is_master,
        None,
    )
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    let skills_dir = root.join(".aegis").join("skills");
    let skills: Vec<Value> = ank_core::agents::instructions::load_readonly_skill_index(&skills_dir)
        .into_iter()
        .map(|s| json!({ "name": s.name, "description": s.description }))
        .collect();
    Ok(Json(
        json!({ "skills": skills, "can_save": auth.is_master }),
    ))
}

async fn save_workspace_skill(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<SaveSkillBody>,
) -> Result<Json<Value>, AegisHttpError> {
    if !auth.is_master {
        return Err(AegisHttpError::Forbidden(
            "Only the server owner can persist workspace skills".to_string(),
        ));
    }
    let slug = validate_skill_slug(&req.slug)
        .map_err(|msg| AegisHttpError::BadRequest(msg.to_string()))?;
    let desc = req
        .description
        .replace(['\r', '\n', '"'], " ")
        .trim()
        .to_string();
    if desc.is_empty() || desc.chars().count() > 200 {
        return Err(AegisHttpError::BadRequest(
            "description must be 1..=200 characters".to_string(),
        ));
    }
    let body = req.body.trim();
    if body.is_empty() || body.len() > 32_000 {
        return Err(AegisHttpError::BadRequest(
            "body must be 1..=32000 bytes".to_string(),
        ));
    }

    let root = crate::routes::fs::resolve_tenant_project_root(
        &state.config.data_dir,
        &auth.tenant_id,
        auth.is_master,
        None,
    )
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    let target_dir = root.join(".aegis").join("skills").join(&slug);
    fs::create_dir_all(&target_dir)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("create skill dir failed: {}", e)))?;
    let skill_path = target_dir.join("SKILL.md");
    let content = format!("---\nname: {slug}\ndescription: \"{desc}\"\n---\n\n{body}\n");
    fs::write(&skill_path, content)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("write SKILL.md failed: {}", e)))?;

    Ok(Json(json!({
        "saved": true,
        "name": slug,
        "description": desc,
    })))
}

#[cfg(test)]
mod tests {
    use super::check_workspace_upload_quota;
    use crate::error::AegisHttpError;

    #[tokio::test]
    async fn upload_quota_enforces_bytes_and_file_count() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let base = tmp.path();
        let f1 = base.join("a.txt");
        tokio::fs::write(&f1, vec![b'x'; 60]).await.expect("write");

        // Valid upload within both limits (60 + 30 <= 100 bytes, 2 <= 2 files)
        let f2 = base.join("b.txt");
        assert!(check_workspace_upload_quota(base, &f2, 30, 100, 2)
            .await
            .is_ok());

        // Overwriting existing file excludes its previous size
        assert!(check_workspace_upload_quota(base, &f1, 90, 100, 1)
            .await
            .is_ok());

        // Exceeds byte quota (60 + 50 > 100)
        let err_bytes = check_workspace_upload_quota(base, &f2, 50, 100, 10)
            .await
            .expect_err("byte quota must reject");
        assert!(matches!(err_bytes, AegisHttpError::PayloadTooLarge(_)));

        // Exceeds file-count quota (1 existing + 1 new > 1)
        let err_count = check_workspace_upload_quota(base, &f2, 10, 1000, 1)
            .await
            .expect_err("file count quota must reject");
        assert!(matches!(err_count, AegisHttpError::PayloadTooLarge(_)));
    }

    #[test]
    fn extract_uploaded_text_handles_plain_binary_and_docx() {
        use std::io::Write as _;

        // Plain CSV
        let (csv_text, truncated) =
            super::extract_uploaded_text("report.csv", b"col1,col2\n1,2\n").expect("csv extract");
        assert_eq!(csv_text, "col1,col2\n1,2");
        assert!(!truncated);

        // Truncation cap
        let big = "a".repeat(super::MAX_EXTRACTED_CHARS + 50);
        let (capped, was_truncated) =
            super::extract_uploaded_text("notes.txt", big.as_bytes()).expect("txt extract");
        assert_eq!(capped.chars().count(), super::MAX_EXTRACTED_CHARS);
        assert!(was_truncated);

        // Binary NUL rejected
        assert!(super::extract_uploaded_text("fake.txt", b"hello\0world").is_none());

        // Minimal valid .docx zip archive
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default();
            writer
                .start_file("word/document.xml", options)
                .expect("start xml");
            writer
                .write_all(br#"<w:document><w:body><w:p><w:r><w:t>Hello &amp; welcome</w:t></w:r></w:p><w:p><w:r><w:t>Second line</w:t></w:r></w:p></w:body></w:document>"#)
                .expect("write xml");
            writer.finish().expect("finish zip");
        }
        let docx_bytes = cursor.into_inner();
        let (docx_text, docx_trunc) =
            super::extract_uploaded_text("doc.docx", &docx_bytes).expect("docx extract");
        assert_eq!(docx_text, "Hello & welcome\nSecond line");
        assert!(!docx_trunc);
    }

    #[test]
    fn validate_skill_slug_rejects_traversal_and_invalid_chars() {
        assert_eq!(
            super::validate_skill_slug("Release_Notes-1").expect("valid"),
            "release_notes-1"
        );
        assert!(super::validate_skill_slug("").is_err());
        assert!(super::validate_skill_slug("../evil").is_err());
        assert!(super::validate_skill_slug("-leading-dash").is_err());
        assert!(super::validate_skill_slug("a/b").is_err());
        assert!(super::validate_skill_slug(&"a".repeat(49)).is_err());
    }
}
