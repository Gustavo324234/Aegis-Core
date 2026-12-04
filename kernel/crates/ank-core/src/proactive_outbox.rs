use crate::enclave::{MasterEnclave, TenantDB};
use crate::telegram::{self, TelegramManager};
use crate::whatsapp::WhatsAppManager;
use anyhow::Result;
use chrono::Timelike;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};
use tracing::{info, warn};

pub const KV_WA_SELF_JID: &str = "wa_self_jid";
pub const KV_WA_LAST_PROPOSAL_ID: &str = "wa_last_proactive_proposal_id";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantRealtimeEvent {
    pub tenant_id: String,
    pub event_type: String,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchPlan {
    pub emit_ws: bool,
    pub channels_to_try: Vec<String>,
}

/// Evaluates whether `now_hhmm` (`"HH:MM"`) falls inside `[start, end)`.
pub fn is_within_quiet_hours(now_hhmm: &str, start: &str, end: &str) -> bool {
    let parse_mins = |s: &str| -> Option<u32> {
        let mut parts = s.trim().split(':');
        let h = parts.next()?.parse::<u32>().ok()?;
        let m = parts.next()?.parse::<u32>().ok()?;
        if parts.next().is_some() || h >= 24 || m >= 60 {
            return None;
        }
        Some(h * 60 + m)
    };
    let (Some(now), Some(s), Some(e)) = (parse_mins(now_hhmm), parse_mins(start), parse_mins(end))
    else {
        return false;
    };
    if s == e {
        return false;
    }
    if s < e {
        now >= s && now < e
    } else {
        now >= s || now < e
    }
}

/// Pure routing decision for `ProactiveOutboxRouter`.
pub fn decide_dispatch_plan(
    has_active_ws: bool,
    in_quiet_hours: bool,
    priority: &str,
    preferred_channels: &[String],
) -> DispatchPlan {
    let emit_ws = has_active_ws;
    if in_quiet_hours && !priority.eq_ignore_ascii_case("critical") {
        return DispatchPlan {
            emit_ws,
            channels_to_try: Vec::new(),
        };
    }

    let channels_to_try = preferred_channels
        .iter()
        .map(|c| c.trim().to_lowercase())
        .filter(|c| c == "telegram" || c == "whatsapp")
        .collect();

    DispatchPlan {
        emit_ws,
        channels_to_try,
    }
}

#[derive(Debug, Clone)]
pub struct OutboxDispatchOutcome {
    pub outbox_id: i64,
    pub status: String,
    pub delivered_via: Option<String>,
}

pub struct ProactiveOutboxRouter {
    realtime_tx: broadcast::Sender<TenantRealtimeEvent>,
    active_ws_tenants: Arc<RwLock<HashMap<String, usize>>>,
    telegram: Arc<TelegramManager>,
    whatsapp: Arc<WhatsAppManager>,
    master_enclave: Arc<MasterEnclave>,
}

impl ProactiveOutboxRouter {
    pub fn new(
        realtime_tx: broadcast::Sender<TenantRealtimeEvent>,
        telegram: Arc<TelegramManager>,
        whatsapp: Arc<WhatsAppManager>,
        master_enclave: Arc<MasterEnclave>,
    ) -> Self {
        Self {
            realtime_tx,
            active_ws_tenants: Arc::new(RwLock::new(HashMap::new())),
            telegram,
            whatsapp,
            master_enclave,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<TenantRealtimeEvent> {
        self.realtime_tx.subscribe()
    }

    pub fn emit_realtime(&self, tenant_id: &str, event_type: &str, payload: Value) {
        let _ = self.realtime_tx.send(TenantRealtimeEvent {
            tenant_id: tenant_id.to_string(),
            event_type: event_type.to_string(),
            payload,
        });
    }

    pub async fn register_ws_client(&self, tenant_id: &str) {
        let mut guard = self.active_ws_tenants.write().await;
        let count = guard.entry(tenant_id.to_string()).or_insert(0);
        *count = count.saturating_add(1);
    }

    pub async fn unregister_ws_client(&self, tenant_id: &str) {
        let mut guard = self.active_ws_tenants.write().await;
        if let Some(count) = guard.get_mut(tenant_id) {
            if *count <= 1 {
                guard.remove(tenant_id);
            } else {
                *count -= 1;
            }
        }
    }

    pub async fn has_active_ws(&self, tenant_id: &str) -> bool {
        let guard = self.active_ws_tenants.read().await;
        guard.get(tenant_id).copied().unwrap_or(0) > 0
    }

    /// Enqueues a proactive item and routes it across WebSocket, Telegram, or WhatsApp
    /// respecting Quiet Hours and preferred channels. Leaves `status = 'queued'` if no
    /// channel delivered it so `context_builder` can surface it organically on next chat.
    pub async fn dispatch(
        &self,
        tenant_id: &str,
        session_key: &str,
        proposal_id: Option<i64>,
        message_text: &str,
        priority: &str,
        card_payload: Option<Value>,
    ) -> Result<OutboxDispatchOutcome> {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let msg_clone = message_text.to_string();
        let prio_clone = priority.to_string();

        let outbox_id = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            db.enqueue_proactive_outbox(proposal_id, &msg_clone, &prio_clone)
        })
        .await?;

        let has_ws = self.has_active_ws(tenant_id).await;
        if has_ws {
            let ev_payload = card_payload.unwrap_or_else(|| {
                json!({
                    "outbox_id": outbox_id,
                    "proposal_id": proposal_id,
                    "message_text": message_text,
                    "priority": priority,
                })
            });
            self.emit_realtime(tenant_id, "proactive_card", ev_payload);
        }

        let cfg = self
            .master_enclave
            .get_tenant_24_7_config(tenant_id)
            .await
            .ok()
            .flatten();

        let (in_quiet, preferred_channels) = if let Some(ref c) = cfg {
            let now = chrono::Local::now();
            let now_hhmm = format!("{:02}:{:02}", now.hour(), now.minute());
            (
                is_within_quiet_hours(&now_hhmm, &c.quiet_hours_start, &c.quiet_hours_end),
                c.preferred_channels.clone(),
            )
        } else {
            (false, Vec::new())
        };

        let plan = decide_dispatch_plan(has_ws, in_quiet, priority, &preferred_channels);
        let mut delivered_via: Option<String> = None;

        for ch in plan.channels_to_try {
            match ch.as_str() {
                "telegram" => {
                    let tg_cfg = TenantDB::with_async(tid.clone(), sk.clone(), |db| {
                        telegram::load_config(db)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(c) = tg_cfg {
                        if c.enabled && !c.bot_token.trim().is_empty() {
                            if let Some(chat_id) = c.linked_chat_id {
                                match self
                                    .telegram
                                    .send_message(&c.bot_token, chat_id, message_text, proposal_id)
                                    .await
                                {
                                    Ok(()) => {
                                        delivered_via = Some("telegram".to_string());
                                        break;
                                    }
                                    Err(e) => {
                                        warn!(tenant = %tenant_id, error = %e, "Outbox Telegram delivery failed");
                                    }
                                }
                            }
                        }
                    }
                }
                "whatsapp" => {
                    let self_jid = TenantDB::with_async(tid.clone(), sk.clone(), |db| {
                        db.get_kv(KV_WA_SELF_JID)
                    })
                    .await
                    .ok()
                    .flatten()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());

                    if let Some(jid) = self_jid {
                        let wa_text = if let Some(pid) = proposal_id {
                            format!(
                                "{}\n\nRespondé \"1\" o \"dale\" para aprobar #{}, \"2\" para descartar.",
                                message_text, pid
                            )
                        } else {
                            message_text.to_string()
                        };
                        match self
                            .whatsapp
                            .send_or_queue_message(tenant_id, session_key, &jid, &wa_text)
                            .await
                        {
                            Ok(_) => {
                                if let Some(pid) = proposal_id {
                                    let _ =
                                        TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
                                            db.set_kv(KV_WA_LAST_PROPOSAL_ID, &pid.to_string())
                                        })
                                        .await;
                                }
                                delivered_via = Some("whatsapp".to_string());
                                break;
                            }
                            Err(e) => {
                                warn!(tenant = %tenant_id, error = %e, "Outbox WhatsApp delivery failed");
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(ref via) = delivered_via {
            let via_clone = via.clone();
            let _ = TenantDB::with_async(tid, sk, move |db| {
                db.mark_outbox_delivered(&[outbox_id], &via_clone)
            })
            .await;
            info!(tenant = %tenant_id, outbox_id, via = %via, "Proactive outbox delivered");
            return Ok(OutboxDispatchOutcome {
                outbox_id,
                status: "delivered_channel".to_string(),
                delivered_via,
            });
        }

        Ok(OutboxDispatchOutcome {
            outbox_id,
            status: "queued".to_string(),
            delivered_via: None,
        })
    }
}

/// Intercepts exact WhatsApp quick-reply shortcuts (`"1"` / `"dale"` to approve,
/// `"2"` to dismiss) for the last proactive proposal sent via WhatsApp.
pub fn try_handle_whatsapp_quick_reply(db: &TenantDB, text: &str) -> Result<Option<String>> {
    let normalized = text.trim().to_lowercase();
    let is_approve = matches!(normalized.as_str(), "1" | "dale" | "aprobar");
    let is_dismiss = matches!(normalized.as_str(), "2" | "descartar");
    if !is_approve && !is_dismiss {
        return Ok(None);
    }

    let Some(raw_id) = db.get_kv(KV_WA_LAST_PROPOSAL_ID)? else {
        return Ok(None);
    };
    let Ok(prop_id) = raw_id.trim().parse::<i64>() else {
        return Ok(None);
    };

    if is_dismiss {
        let _ = db.resolve_proposal(prop_id, "dismissed", None)?;
        let _ = db.mark_outbox_delivered_for_proposal(prop_id, "whatsapp_dismiss")?;
        let _ = db.set_kv(KV_WA_LAST_PROPOSAL_ID, "");
        return Ok(Some(format!("❌ Propuesta #{} descartada.", prop_id)));
    }

    // Approve deterministic local proposals; leave external ones to UI/API if needed.
    if let Some(prop) = db.claim_pending_proposal(prop_id)? {
        let kind = prop
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let payload = prop.get("payload").cloned().unwrap_or_else(|| json!({}));
        match kind {
            "log_expense" => {
                if let Some(amount) = payload.get("amount").and_then(|v| v.as_f64()) {
                    let desc = payload
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Gasto");
                    let raw_cat = payload
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let cat = crate::enclave::normalize_expense_category(raw_cat, desc);
                    db.add_expense(amount, desc, Some(&cat))?;
                    db.resolve_proposal(prop_id, "approved", None)?;
                    db.mark_outbox_delivered_for_proposal(prop_id, "whatsapp_approve")?;
                    let _ = db.set_kv(KV_WA_LAST_PROPOSAL_ID, "");
                    return Ok(Some(format!("✅ Gasto #{} registrado.", prop_id)));
                }
            }
            "create_reminder" => {
                if let Some(remind_at) = payload.get("remind_at").and_then(|v| v.as_str()) {
                    let desc = payload
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Recordatorio");
                    db.add_reminder_with_recurrence(remind_at, desc, None)?;
                    db.resolve_proposal(prop_id, "approved", None)?;
                    db.mark_outbox_delivered_for_proposal(prop_id, "whatsapp_approve")?;
                    let _ = db.set_kv(KV_WA_LAST_PROPOSAL_ID, "");
                    return Ok(Some(format!("✅ Recordatorio #{} creado.", prop_id)));
                }
            }
            "reschedule_reminder" => {
                if let Some(rem_id) = payload.get("reminder_id").and_then(|v| v.as_i64()) {
                    let remind_at = payload.get("remind_at").and_then(|v| v.as_str());
                    let desc = payload.get("description").and_then(|v| v.as_str());
                    let updated = db.update_reminder(&rem_id.to_string(), remind_at, desc, None)?;
                    if updated > 0 {
                        db.resolve_proposal(prop_id, "approved", None)?;
                        db.mark_outbox_delivered_for_proposal(prop_id, "whatsapp_approve")?;
                        let _ = db.set_kv(KV_WA_LAST_PROPOSAL_ID, "");
                        return Ok(Some(format!("✅ Recordatorio #{} reprogramado.", prop_id)));
                    }
                }
            }
            "whatsapp_inbound" | "web_watcher_change" | "gmail_anticipation"
            | "pre_meeting_prep" | "calendar_conflict" => {
                db.resolve_proposal(prop_id, "approved", None)?;
                db.mark_outbox_delivered_for_proposal(prop_id, "whatsapp_approve")?;
                let _ = db.set_kv(KV_WA_LAST_PROPOSAL_ID, "");
                return Ok(Some(format!("✅ Aviso #{} confirmado.", prop_id)));
            }
            _ => {}
        }
        let _ = db.release_processing_proposal(prop_id);
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_quiet_hours_and_dispatch_plan() {
        assert!(is_within_quiet_hours("23:30", "23:00", "08:00"));
        assert!(is_within_quiet_hours("07:59", "23:00", "08:00"));
        assert!(!is_within_quiet_hours("08:00", "23:00", "08:00"));
        assert!(!is_within_quiet_hours("14:00", "23:00", "08:00"));
        assert!(is_within_quiet_hours("13:30", "13:00", "15:00"));

        let channels = vec![
            "web".to_string(),
            "telegram".to_string(),
            "whatsapp".to_string(),
        ];

        // Normal priority in quiet hours suppresses external channels
        let quiet_normal = decide_dispatch_plan(false, true, "normal", &channels);
        assert!(quiet_normal.channels_to_try.is_empty());

        // Critical priority bypasses quiet hours
        let quiet_critical = decide_dispatch_plan(false, true, "critical", &channels);
        assert_eq!(quiet_critical.channels_to_try, vec!["telegram", "whatsapp"]);

        // Empty preferred_channels (queue-only mode) tries no external channels
        let empty_plan = decide_dispatch_plan(true, false, "high", &[]);
        assert!(empty_plan.emit_ws);
        assert!(empty_plan.channels_to_try.is_empty());
    }
}
