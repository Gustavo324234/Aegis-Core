use crate::enclave::TenantDB;
use crate::video_studio::providers::{probe_provider_readiness, resolve_elevenlabs_key};
use crate::video_studio::runtime_deps::{
    build_capability_advisor, current_install_progress, inspect_runtime_status,
};
use crate::video_studio::store::{list_creator_scripts, load_config};
use crate::video_studio::types::{
    voice_catalog, RedactedVideoModuleConfig, VideoStudioStatusResponse,
};

use super::VideoExecContext;

pub async fn build_status_response(
    tenant_id: &str,
    session_key: &str,
    ctx: &VideoExecContext,
) -> Result<VideoStudioStatusResponse, String> {
    let (cfg, has_elevenlabs_key, creator_scripts) = {
        let db = TenantDB::open(tenant_id, session_key)
            .map_err(|e| format!("Failed opening TenantDB: {}", e))?;
        let cfg = load_config(&db)?;
        let has_el = resolve_elevenlabs_key(&db).is_some();
        let scripts = list_creator_scripts(&db);
        (cfg, has_el, scripts)
    };
    let runtime = inspect_runtime_status(&ctx.data_dir).await;
    let providers = probe_provider_readiness(
        has_elevenlabs_key,
        &cfg,
        tenant_id,
        &ctx.data_dir,
        ctx.key_pool.as_ref(),
    )
    .await;
    let active_install = current_install_progress().await;
    let advisor = build_capability_advisor(&ctx.data_dir, &providers).await;

    Ok(VideoStudioStatusResponse {
        runtime,
        providers,
        config: RedactedVideoModuleConfig::from(&cfg),
        voices: voice_catalog(),
        creator_scripts,
        active_install,
        advisor: Some(advisor),
    })
}
