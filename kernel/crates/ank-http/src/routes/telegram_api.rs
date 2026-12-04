use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use ank_core::pcb::PCB;
use ank_core::telegram::TelegramInboundHandler;
use axum::{
    extract::State,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/status", get(get_telegram_status))
        .route("/pair-start", post(pair_start))
        .route("/unlink", post(unlink_telegram))
}

#[derive(Debug, Deserialize, Default)]
pub struct PairStartRequest {
    #[serde(default)]
    pub bot_token: Option<String>,
}

struct HttpTelegramHandler {
    state: AppState,
}

pub fn new_inbound_handler(state: AppState) -> Arc<dyn TelegramInboundHandler> {
    Arc::new(HttpTelegramHandler { state })
}

#[async_trait::async_trait]
impl TelegramInboundHandler for HttpTelegramHandler {
    async fn handle_text(
        &self,
        tenant_id: &str,
        session_key: &str,
        text: &str,
    ) -> anyhow::Result<String> {
        let mut pcb = PCB::new("TelegramChat".to_string(), 3, text.to_string());
        pcb.tenant_id = Some(tenant_id.to_string());
        pcb.session_key = Some(session_key.to_string());
        let shared_pcb = Arc::new(tokio::sync::RwLock::new(pcb));
        use tokio_stream::StreamExt;
        let mut stream = self
            .state
            .hal
            .clone()
            .route_and_execute(shared_pcb, None)
            .await?;
        let mut out = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                out.push_str(&chunk);
            }
        }
        Ok(out)
    }

    async fn handle_external_proposal(
        &self,
        tenant_id: &str,
        session_key: &str,
        proposal_id: i64,
    ) -> anyhow::Result<String> {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let proposal = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            db.claim_pending_proposal(proposal_id)
        })
        .await?;
        let Some(proposal) = proposal else {
            return Ok("La propuesta ya fue resuelta".to_string());
        };
        let auth = CitadelAuthenticated {
            tenant_id: tid.clone(),
            session_key_hash: sk.clone(),
            is_master: false,
        };
        match crate::routes::personal::execute_claimed_proposal(
            &self.state,
            &auth,
            proposal_id,
            proposal,
        )
        .await
        {
            Ok(res) => Ok(format!(
                "✅ Ejecutado: {}",
                res.get("kind").and_then(|v| v.as_str()).unwrap_or("ok")
            )),
            Err(err) => {
                let _ = TenantDB::with_async(tid, sk, move |db| {
                    let _ = db.release_processing_proposal(proposal_id)?;
                    Ok(())
                })
                .await;
                Err(anyhow::anyhow!("{}", err))
            }
        }
    }
}

async fn get_telegram_status(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let status = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        ank_core::telegram::status_json(db)
    })
    .await
    .map_err(|e| {
        AegisHttpError::Internal(anyhow::anyhow!("Failed to read Telegram status: {}", e))
    })?;

    Ok(Json(status))
}

async fn pair_start(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PairStartRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let token_opt = body.bot_token;
    let code = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| ank_core::telegram::start_pairing(db, token_opt.as_deref()),
    )
    .await
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;

    let handler = new_inbound_handler(state.clone());
    state
        .telegram
        .ensure_poller_running(auth.tenant_id, auth.session_key_hash, Some(handler))
        .await;

    Ok(Json(json!({
        "success": true,
        "pairing_code": code,
        "expires_in_secs": 600,
    })))
}

async fn unlink_telegram(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        ank_core::telegram::unlink(db)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to unlink Telegram: {}", e)))?;

    Ok(Json(json!({ "success": true })))
}
