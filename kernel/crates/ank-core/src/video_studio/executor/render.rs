use crate::enclave::TenantDB;
use crate::video_studio::providers::{probe_provider_readiness, resolve_elevenlabs_key};
use crate::video_studio::renderer::render_project_mp4;
use crate::video_studio::runtime_deps::{
    build_capability_advisor, ensure_runtime_installed, resolve_ffmpeg_path,
};
use crate::video_studio::store::{
    load_config, load_state, now_iso, project_media_dir, save_state, validate_safe_segment,
};
use crate::video_studio::types::{VideoModuleConfig, VideoProgressEvent, VideoProject};
use std::sync::{Arc, LazyLock};
use tokio::sync::Semaphore;

use super::VideoExecContext;

const DEFAULT_MAX_CONCURRENT_RENDERS: usize = 2;

static FFMPEG_RENDER_SEMAPHORE: LazyLock<Arc<Semaphore>> = LazyLock::new(|| {
    let permits = std::env::var("AEGIS_MAX_CONCURRENT_RENDERS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|n| n.clamp(1, 8))
        .unwrap_or(DEFAULT_MAX_CONCURRENT_RENDERS);
    Arc::new(Semaphore::new(permits))
});

pub async fn render_project_by_id(
    tenant_id: &str,
    session_key: &str,
    project_id: &str,
    auto_generate_missing: bool,
    ctx: &VideoExecContext,
) -> Result<VideoProject, String> {
    let safe_pid = validate_safe_segment(project_id)?;

    // Seamless auto-install if FFmpeg is missing so the user doesn't struggle
    if resolve_ffmpeg_path(&ctx.data_dir).await.is_none() {
        ensure_runtime_installed(&ctx.data_dir, false, ctx.progress_cb.clone()).await?;
    }

    if auto_generate_missing {
        let needs_gen = {
            let db =
                TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
            let st = load_state(&db)?;
            let proj = st
                .projects
                .iter()
                .find(|p| p.id == safe_pid)
                .ok_or_else(|| format!("Proyecto '{}' no encontrado.", safe_pid))?;
            proj.scenes
                .iter()
                .any(|s| s.status != "ready" || s.visual_file.is_none())
        };
        if needs_gen {
            let updated =
                super::generate_assets_for_project(tenant_id, session_key, &safe_pid, None, ctx)
                    .await?;
            if let Some(err) = updated.last_error {
                return Err(err);
            }
        }
    }

    let mut project = {
        let db = TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
        let state = load_state(&db)?;
        state
            .projects
            .into_iter()
            .find(|p| p.id == safe_pid)
            .ok_or_else(|| format!("Proyecto '{}' no encontrado.", safe_pid))?
    };

    if FFMPEG_RENDER_SEMAPHORE.available_permits() == 0 {
        if let Some(ref cb) = ctx.progress_cb {
            cb(VideoProgressEvent {
                project_id: project.id.clone(),
                stage: "render_mp4".to_string(),
                progress: 0.05,
                message: "En cola esperando turno de render FFmpeg...".to_string(),
                scene_id: None,
                done: false,
                error: None,
            });
        }
    }
    let _render_permit = FFMPEG_RENDER_SEMAPHORE
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| "Semáforo de render FFmpeg cerrado".to_string())?;

    let media_dir = project_media_dir(&ctx.data_dir, tenant_id, &project.id)?;
    if let Err(err) = render_project_mp4(
        &mut project,
        &media_dir,
        &ctx.data_dir,
        tenant_id,
        ctx.key_pool.as_ref(),
        ctx.progress_cb.clone(),
    )
    .await
    {
        project.status = "error".to_string();
        project.last_error = Some(err.clone());
        project.updated_at = now_iso();
        if let Ok(db) = TenantDB::open(tenant_id, session_key) {
            if let Ok(mut st) = load_state(&db) {
                if let Some(pos) = st.projects.iter().position(|p| p.id == project.id) {
                    st.projects[pos] = project.clone();
                    let _ = save_state(&db, &st);
                }
            }
        }
        if let Some(ref cb) = ctx.progress_cb {
            cb(VideoProgressEvent {
                project_id: project.id.clone(),
                stage: "render_mp4".to_string(),
                progress: 0.0,
                message: "Error durante la exportación MP4".to_string(),
                scene_id: None,
                done: true,
                error: Some(err.clone()),
            });
        }
        return Err(err);
    }

    project.updated_at = now_iso();
    let db = TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
    let mut state = load_state(&db)?;
    if let Some(pos) = state.projects.iter().position(|p| p.id == project.id) {
        state.projects[pos] = project.clone();
    }
    save_state(&db, &state)?;

    Ok(project)
}

pub async fn build_advisor_for_tenant(
    tenant_id: &str,
    session_key: &str,
    ctx: &VideoExecContext,
) -> crate::video_studio::types::VideoCapabilityAdvisor {
    let (cfg, has_elevenlabs_key) = match TenantDB::open(tenant_id, session_key) {
        Ok(db) => {
            let cfg = load_config(&db).unwrap_or_default();
            let has_el = resolve_elevenlabs_key(&db).is_some();
            (cfg, has_el)
        }
        Err(_) => (VideoModuleConfig::default(), false),
    };
    let providers = probe_provider_readiness(
        has_elevenlabs_key,
        &cfg,
        tenant_id,
        &ctx.data_dir,
        ctx.key_pool.as_ref(),
    )
    .await;
    build_capability_advisor(&ctx.data_dir, &providers).await
}
