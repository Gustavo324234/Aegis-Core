use super::super::types::{VideoModuleConfig, VideoProject};
use crate::enclave::TenantDB;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const VIDEO_STATE_KEY: &str = "module_data:aegis.domain.video";
const VIDEO_CONFIG_KEY: &str = "module_config:aegis.domain.video";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoModuleState {
    #[serde(default)]
    pub projects: Vec<VideoProject>,
}

pub fn now_iso() -> String {
    Local::now().format("%Y-%m-%d %H:%M").to_string()
}

pub fn new_id(prefix: &str) -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!("{}-{}", prefix, &raw[..8])
}

/// Validates a path segment (tenant, project, scene or filename) preventing traversal.
pub fn validate_safe_segment(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
    {
        return Err(format!("Identificador o nombre inválido: '{}'", raw));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    {
        return Err(format!(
            "El identificador '{}' contiene caracteres no permitidos",
            raw
        ));
    }
    Ok(trimmed.to_string())
}

pub fn tenant_video_root(data_dir: &Path, tenant_id: &str) -> Result<PathBuf, String> {
    let safe_tenant = validate_safe_segment(tenant_id)?;
    Ok(data_dir
        .join("users")
        .join(safe_tenant)
        .join("video_studio"))
}

pub fn project_media_dir(
    data_dir: &Path,
    tenant_id: &str,
    project_id: &str,
) -> Result<PathBuf, String> {
    let root = tenant_video_root(data_dir, tenant_id)?;
    let safe_proj = validate_safe_segment(project_id)?;
    Ok(root.join(safe_proj))
}

pub fn load_state(db: &TenantDB) -> Result<VideoModuleState, String> {
    match db
        .get_kv(VIDEO_STATE_KEY)
        .map_err(|e| format!("DB read error: {}", e))?
    {
        Some(raw) if !raw.trim().is_empty() => Ok(serde_json::from_str(&raw).unwrap_or_default()),
        _ => Ok(VideoModuleState::default()),
    }
}

pub fn save_state(db: &TenantDB, state: &VideoModuleState) -> Result<(), String> {
    let serialized = serde_json::to_string(state).map_err(|e| format!("Serialize error: {}", e))?;
    db.set_kv(VIDEO_STATE_KEY, &serialized)
        .map_err(|e| format!("DB write error: {}", e))
}

pub fn load_config(db: &TenantDB) -> Result<VideoModuleConfig, String> {
    match db
        .get_kv(VIDEO_CONFIG_KEY)
        .map_err(|e| format!("DB read error: {}", e))?
    {
        Some(raw) if !raw.trim().is_empty() => Ok(serde_json::from_str(&raw).unwrap_or_default()),
        _ => Ok(VideoModuleConfig::default()),
    }
}

pub fn save_config(db: &TenantDB, cfg: &VideoModuleConfig) -> Result<(), String> {
    let serialized = serde_json::to_string(cfg).map_err(|e| format!("Serialize error: {}", e))?;
    db.set_kv(VIDEO_CONFIG_KEY, &serialized)
        .map_err(|e| format!("DB write error: {}", e))
}
