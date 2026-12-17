use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
pub struct MobileNotificationRequest {
    pub package_name: String,
    #[serde(default)]
    pub app_label: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub posted_at_ms: i64,
    pub dedup_key: String,
}

fn extract_amount_from_text(text: &str) -> Option<f64> {
    for token in text.split_whitespace() {
        let cleaned = token
            .trim_start_matches('$')
            .trim_start_matches("ARS")
            .trim_start_matches("USD")
            .trim_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != ',');
        if cleaned.is_empty() || !cleaned.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        // Normalize Argentine/comma decimal or thousands separator heuristically
        let normalized = if cleaned.contains('.') && cleaned.contains(',') {
            cleaned.replace('.', "").replace(',', ".")
        } else if cleaned.contains(',') && !cleaned.contains('.') {
            cleaned.replace(',', ".")
        } else {
            cleaned.to_string()
        };
        if let Ok(val) = normalized.parse::<f64>() {
            if val > 0.0 {
                return Some(val);
            }
        }
    }
    None
}

pub(super) fn process_mobile_notification_db(
    db: &TenantDB,
    req: &MobileNotificationRequest,
    now_secs: i64,
) -> anyhow::Result<Option<(i64, String)>> {
    let dedup_hash = ank_core::chronos::lookahead::sha256_hex(req.dedup_key.trim());
    let kv_key = format!("mobile_notif_dedup_{}", dedup_hash);
    if let Some(prev_str) = db.get_kv(&kv_key)? {
        if let Ok(prev_secs) = prev_str.trim().parse::<i64>() {
            if now_secs.saturating_sub(prev_secs) < 86_400 {
                return Ok(None);
            }
        }
    }
    db.set_kv(&kv_key, &now_secs.to_string())?;

    let combined = format!("{} {}", req.title, req.body);
    let lower = combined.to_lowercase();
    let is_payment = [
        "$",
        "pagaste",
        "transferiste",
        "compra aprobada",
        "pago",
        "débito",
        "debito",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    if !is_payment {
        return Ok(None);
    }

    let Some(amount) = extract_amount_from_text(&combined) else {
        return Ok(None);
    };
    let app = if req.app_label.trim().is_empty() {
        req.package_name.trim()
    } else {
        req.app_label.trim()
    };
    let description = format!("{} ({})", req.title.trim(), app);
    let category = ank_core::enclave::normalize_expense_category("", &combined);
    let title = format!("Registrar gasto ${:.2} ({})", amount, app);
    let prop_id = db.create_proactive_proposal(
        "log_expense",
        &title,
        &format!("Detectado en notificación de {}", app),
        &json!({
            "amount": amount,
            "description": description,
            "category": category,
            "package_name": req.package_name,
        })
        .to_string(),
        0.88,
        "android_notification",
    )?;
    // CORE-470: señal estructurada + wake reactivo del motor anticipatorio.
    let _ = db.enrich_proactive_signal_entities(
        prop_id,
        json!({"amount": amount, "category": category, "package_name": req.package_name}),
        "high",
        true,
    );
    ank_core::chronos::anticipatory::notify_signal(db.tenant_id());
    Ok(Some((prop_id, title)))
}

pub(super) async fn ingest_mobile_notification(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<MobileNotificationRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    if body.dedup_key.trim().is_empty() || body.package_name.trim().is_empty() {
        return Err(AegisHttpError::BadRequest(
            "package_name y dedup_key son obligatorios".to_string(),
        ));
    }

    let now_secs = chrono::Utc::now().timestamp();
    let req_clone = MobileNotificationRequest {
        package_name: body.package_name.clone(),
        app_label: body.app_label.clone(),
        title: body.title.clone(),
        body: body.body.clone(),
        posted_at_ms: body.posted_at_ms,
        dedup_key: body.dedup_key.clone(),
    };

    let created = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| process_mobile_notification_db(db, &req_clone, now_secs),
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    if let Some((prop_id, title)) = created {
        let _ = state
            .outbox_router
            .dispatch(
                &auth.tenant_id,
                &auth.session_key_hash,
                Some(prop_id),
                &title,
                "normal",
                Some(json!({
                    "id": prop_id,
                    "kind": "log_expense",
                    "title": title,
                })),
            )
            .await;
        return Ok(Json(
            json!({ "status": "proposal_created", "proposal_id": prop_id }),
        ));
    }

    Ok(Json(json!({ "status": "ignored_or_deduplicated" })))
}
