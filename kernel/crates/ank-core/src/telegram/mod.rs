use crate::enclave::TenantDB;
use anyhow::{anyhow, Result};
use argon2::password_hash::rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;
use tracing::{info, warn};

pub const KV_TELEGRAM_CONFIG: &str = "telegram_bot_config";
const PAIRING_TTL_SECS: u64 = 600; // 10 minutes

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TelegramBotConfig {
    pub bot_token: String,
    #[serde(default)]
    pub linked_chat_id: Option<i64>,
    #[serde(default)]
    pub pairing_code: Option<String>,
    #[serde(default)]
    pub pairing_expires_at_epoch: Option<u64>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub last_update_id: i64,
}

#[async_trait::async_trait]
pub trait TelegramInboundHandler: Send + Sync {
    async fn handle_text(&self, tenant_id: &str, session_key: &str, text: &str) -> Result<String>;
    async fn handle_external_proposal(
        &self,
        tenant_id: &str,
        session_key: &str,
        proposal_id: i64,
    ) -> Result<String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramUpdateOutcome {
    Ignored,
    Paired {
        chat_id: i64,
    },
    InboundText {
        chat_id: i64,
        text: String,
    },
    CallbackHandled {
        callback_id: String,
        chat_id: i64,
        message_id: i64,
        summary: String,
    },
    CallbackNeedsExternal {
        callback_id: String,
        chat_id: i64,
        message_id: i64,
        proposal_id: i64,
    },
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Constant-time string comparison to avoid timing side-channels on pairing codes.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn load_config(db: &TenantDB) -> Result<Option<TelegramBotConfig>> {
    let Some(raw) = db.get_kv(KV_TELEGRAM_CONFIG)? else {
        return Ok(None);
    };
    let cfg: TelegramBotConfig = serde_json::from_str(&raw)
        .map_err(|e| anyhow!("Invalid telegram_bot_config JSON: {}", e))?;
    Ok(Some(cfg))
}

pub fn save_config(db: &TenantDB, cfg: &TelegramBotConfig) -> Result<()> {
    let raw = serde_json::to_string(cfg)?;
    db.set_kv(KV_TELEGRAM_CONFIG, &raw)
}

pub fn start_pairing(db: &TenantDB, bot_token: Option<&str>) -> Result<String> {
    let mut cfg = load_config(db)?.unwrap_or_default();
    if let Some(tok) = bot_token.map(str::trim).filter(|s| !s.is_empty()) {
        cfg.bot_token = tok.to_string();
    }
    if cfg.bot_token.trim().is_empty() {
        return Err(anyhow!("Se requiere un bot_token de Telegram válido"));
    }

    let code = format!("{:06}", OsRng.next_u32() % 1_000_000);
    cfg.pairing_code = Some(code.clone());
    cfg.pairing_expires_at_epoch = Some(now_epoch().saturating_add(PAIRING_TTL_SECS));
    cfg.enabled = true;
    save_config(db, &cfg)?;
    Ok(code)
}

pub fn unlink(db: &TenantDB) -> Result<()> {
    if let Some(mut cfg) = load_config(db)? {
        cfg.linked_chat_id = None;
        cfg.pairing_code = None;
        cfg.pairing_expires_at_epoch = None;
        cfg.enabled = false;
        save_config(db, &cfg)?;
    }
    Ok(())
}

pub fn status_json(db: &TenantDB) -> Result<Value> {
    let cfg = load_config(db)?;
    Ok(match cfg {
        Some(c) => {
            let pairing_active = c.pairing_code.is_some()
                && c.pairing_expires_at_epoch
                    .map(|exp| exp > now_epoch())
                    .unwrap_or(false);
            json!({
                "configured": !c.bot_token.is_empty(),
                "enabled": c.enabled,
                "linked": c.linked_chat_id.is_some(),
                "linked_chat_id": c.linked_chat_id,
                "pairing_active": pairing_active,
            })
        }
        None => json!({
            "configured": false,
            "enabled": false,
            "linked": false,
            "linked_chat_id": null,
            "pairing_active": false,
        }),
    })
}

/// Processes a single Telegram `Update` JSON against `TenantDB`, enforcing strict
/// `linked_chat_id` isolation and deterministic 0-token proposal callbacks.
pub fn process_update_for_tenant(db: &TenantDB, update: &Value) -> Result<TelegramUpdateOutcome> {
    let Some(mut cfg) = load_config(db)? else {
        return Ok(TelegramUpdateOutcome::Ignored);
    };

    if let Some(update_id) = update.get("update_id").and_then(|v| v.as_i64()) {
        if update_id > cfg.last_update_id {
            cfg.last_update_id = update_id;
            save_config(db, &cfg)?;
        }
    }

    if let Some(cb) = update.get("callback_query") {
        let callback_id = cb
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let data = cb
            .get("data")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        let msg = cb.get("message");
        let chat_id = msg
            .and_then(|m| m.get("chat"))
            .and_then(|c| c.get("id"))
            .and_then(|v| v.as_i64())
            .or_else(|| {
                cb.get("from")
                    .and_then(|f| f.get("id"))
                    .and_then(|v| v.as_i64())
            });
        let message_id = msg
            .and_then(|m| m.get("message_id"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);

        let (Some(chat_id), Some(linked)) = (chat_id, cfg.linked_chat_id) else {
            return Ok(TelegramUpdateOutcome::Ignored);
        };
        if chat_id != linked {
            return Ok(TelegramUpdateOutcome::Ignored);
        }

        if let Some(raw_id) = data.strip_prefix("prop_approve:") {
            let Ok(prop_id) = raw_id.parse::<i64>() else {
                return Ok(TelegramUpdateOutcome::Ignored);
            };
            let summary = execute_local_proposal_approve(db, prop_id)?;
            if let Some(text) = summary {
                return Ok(TelegramUpdateOutcome::CallbackHandled {
                    callback_id,
                    chat_id,
                    message_id,
                    summary: text,
                });
            }
            return Ok(TelegramUpdateOutcome::CallbackNeedsExternal {
                callback_id,
                chat_id,
                message_id,
                proposal_id: prop_id,
            });
        }
        if let Some(raw_id) = data.strip_prefix("prop_snooze:") {
            if let Ok(prop_id) = raw_id.parse::<i64>() {
                let until = (chrono::Utc::now() + chrono::Duration::minutes(60))
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string();
                let _ = db.resolve_proposal(prop_id, "pending", Some(&until))?;
                return Ok(TelegramUpdateOutcome::CallbackHandled {
                    callback_id,
                    chat_id,
                    message_id,
                    summary: "⏰ Pospuesto 1 hora".to_string(),
                });
            }
        }
        if let Some(raw_id) = data.strip_prefix("prop_dismiss:") {
            if let Ok(prop_id) = raw_id.parse::<i64>() {
                let _ = db.resolve_proposal(prop_id, "dismissed", None)?;
                let _ = db.mark_outbox_delivered_for_proposal(prop_id, "telegram_dismiss")?;
                return Ok(TelegramUpdateOutcome::CallbackHandled {
                    callback_id,
                    chat_id,
                    message_id,
                    summary: "❌ Descartado".to_string(),
                });
            }
        }
        return Ok(TelegramUpdateOutcome::Ignored);
    }

    let Some(message) = update.get("message") else {
        return Ok(TelegramUpdateOutcome::Ignored);
    };
    let Some(chat_id) = message
        .get("chat")
        .and_then(|c| c.get("id"))
        .and_then(|v| v.as_i64())
    else {
        return Ok(TelegramUpdateOutcome::Ignored);
    };
    let text = message
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim();
    if text.is_empty() {
        return Ok(TelegramUpdateOutcome::Ignored);
    }

    // Pairing command: `/start <6-digit-code>`
    if let Some(candidate_code) = text.strip_prefix("/start").map(str::trim) {
        if !candidate_code.is_empty() {
            let valid_window = cfg
                .pairing_expires_at_epoch
                .map(|exp| exp >= now_epoch())
                .unwrap_or(false);
            if valid_window {
                if let Some(expected) = cfg.pairing_code.as_deref() {
                    if constant_time_eq(expected, candidate_code) {
                        cfg.linked_chat_id = Some(chat_id);
                        cfg.pairing_code = None;
                        cfg.pairing_expires_at_epoch = None;
                        cfg.enabled = true;
                        save_config(db, &cfg)?;
                        return Ok(TelegramUpdateOutcome::Paired { chat_id });
                    }
                }
            }
        }
        return Ok(TelegramUpdateOutcome::Ignored);
    }

    // Strict isolation: ignore any chat_id other than linked_chat_id.
    if cfg.linked_chat_id != Some(chat_id) || !cfg.enabled {
        return Ok(TelegramUpdateOutcome::Ignored);
    }

    Ok(TelegramUpdateOutcome::InboundText {
        chat_id,
        text: text.to_string(),
    })
}

/// Executes deterministic local proposal kinds (`log_expense`, `create_reminder`,
/// `reschedule_reminder`) in 0 LLM tokens. Returns `Ok(None)` when the proposal
/// requires an external service (e.g. `send_whatsapp`, `create_calendar_event`).
fn execute_local_proposal_approve(db: &TenantDB, proposal_id: i64) -> Result<Option<String>> {
    let Some(proposal) = db.claim_pending_proposal(proposal_id)? else {
        return Ok(Some("La propuesta ya fue resuelta".to_string()));
    };
    let kind = proposal
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let title = proposal
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let payload = proposal
        .get("payload")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let res: Result<Option<String>> = match kind {
        "log_expense" => {
            let amount = payload.get("amount").and_then(|v| v.as_f64()).or_else(|| {
                payload
                    .get("amount")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse().ok())
            });
            let Some(amount) = amount else {
                let _ = db.release_processing_proposal(proposal_id);
                return Err(anyhow!("Falta 'amount' en la propuesta"));
            };
            let description = payload
                .get("description")
                .or_else(|| payload.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or(title);
            let raw_cat = payload
                .get("category")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let cat = crate::enclave::normalize_expense_category(raw_cat, description);
            db.add_expense(amount, description, Some(&cat))?;
            db.resolve_proposal(proposal_id, "approved", None)?;
            db.mark_outbox_delivered_for_proposal(proposal_id, "telegram_approve")?;
            Ok(Some(format!(
                "✅ Gasto registrado: {} ({})",
                description, amount
            )))
        }
        "create_reminder" => {
            let remind_at = payload
                .get("remind_at")
                .or_else(|| payload.get("when"))
                .or_else(|| payload.get("datetime"))
                .and_then(|v| v.as_str());
            let Some(remind_at) = remind_at else {
                let _ = db.release_processing_proposal(proposal_id);
                return Err(anyhow!("Falta 'remind_at' en la propuesta"));
            };
            let description = payload
                .get("description")
                .or_else(|| payload.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or(title);
            let recurrence = payload.get("recurrence").and_then(|v| v.as_str());
            db.add_reminder_with_recurrence(remind_at, description, recurrence)?;
            db.resolve_proposal(proposal_id, "approved", None)?;
            db.mark_outbox_delivered_for_proposal(proposal_id, "telegram_approve")?;
            Ok(Some(format!("✅ Recordatorio creado: {}", description)))
        }
        "reschedule_reminder" => {
            let reminder_id = payload
                .get("reminder_id")
                .or_else(|| payload.get("id"))
                .and_then(|v| v.as_i64());
            let Some(reminder_id) = reminder_id else {
                let _ = db.release_processing_proposal(proposal_id);
                return Err(anyhow!("Falta 'reminder_id' en la propuesta"));
            };
            let remind_at = payload.get("remind_at").and_then(|v| v.as_str());
            let description = payload.get("description").and_then(|v| v.as_str());
            let recurrence = payload.get("recurrence").and_then(|v| v.as_str());
            let updated =
                db.update_reminder(&reminder_id.to_string(), remind_at, description, recurrence)?;
            if updated == 0 {
                let _ = db.release_processing_proposal(proposal_id);
                return Err(anyhow!("Recordatorio #{} no encontrado", reminder_id));
            }
            db.resolve_proposal(proposal_id, "approved", None)?;
            db.mark_outbox_delivered_for_proposal(proposal_id, "telegram_approve")?;
            Ok(Some("✅ Recordatorio reprogramado".to_string()))
        }
        "web_watcher_change" | "gmail_anticipation" | "pre_meeting_prep" | "calendar_conflict" => {
            db.resolve_proposal(proposal_id, "approved", None)?;
            db.mark_outbox_delivered_for_proposal(proposal_id, "telegram_approve")?;
            Ok(Some("✅ Aviso confirmado".to_string()))
        }
        _ => {
            // Release back to pending so the external handler can claim and execute it.
            let _ = db.release_processing_proposal(proposal_id);
            Ok(None)
        }
    };

    if res.is_err() {
        let _ = db.release_processing_proposal(proposal_id);
    }
    res
}

pub struct TelegramManager {
    http_client: Arc<reqwest::Client>,
    pollers: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    handlers: Mutex<HashMap<String, Arc<dyn TelegramInboundHandler>>>,
}

impl TelegramManager {
    pub fn new(http_client: Arc<reqwest::Client>) -> Self {
        Self {
            http_client,
            pollers: Mutex::new(HashMap::new()),
            handlers: Mutex::new(HashMap::new()),
        }
    }

    pub async fn send_message(
        &self,
        bot_token: &str,
        chat_id: i64,
        text: &str,
        proposal_id: Option<i64>,
    ) -> Result<()> {
        let url = format!(
            "https://api.telegram.org/bot{}/sendMessage",
            bot_token.trim()
        );
        let mut body = json!({
            "chat_id": chat_id,
            "text": text,
        });
        if let Some(pid) = proposal_id {
            body["reply_markup"] = json!({
                "inline_keyboard": [[
                    { "text": "✅ Aprobar", "callback_data": format!("prop_approve:{}", pid) },
                    { "text": "⏰ +1h", "callback_data": format!("prop_snooze:{}", pid) },
                    { "text": "❌ Descartar", "callback_data": format!("prop_dismiss:{}", pid) }
                ]]
            });
        }
        let resp = self
            .http_client
            .post(&url)
            .timeout(Duration::from_secs(15))
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow!("Telegram sendMessage failed: {}", e.without_url()))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Telegram sendMessage HTTP {}: {}",
                status,
                err_body
            ));
        }
        Ok(())
    }

    pub async fn answer_callback_query(
        &self,
        bot_token: &str,
        callback_query_id: &str,
        text: &str,
    ) -> Result<()> {
        let url = format!(
            "https://api.telegram.org/bot{}/answerCallbackQuery",
            bot_token.trim()
        );
        let _ = self
            .http_client
            .post(&url)
            .timeout(Duration::from_secs(10))
            .json(&json!({
                "callback_query_id": callback_query_id,
                "text": text,
            }))
            .send()
            .await;
        Ok(())
    }

    pub async fn edit_message_text(
        &self,
        bot_token: &str,
        chat_id: i64,
        message_id: i64,
        text: &str,
    ) -> Result<()> {
        if message_id <= 0 {
            return Ok(());
        }
        let url = format!(
            "https://api.telegram.org/bot{}/editMessageText",
            bot_token.trim()
        );
        let _ = self
            .http_client
            .post(&url)
            .timeout(Duration::from_secs(10))
            .json(&json!({
                "chat_id": chat_id,
                "message_id": message_id,
                "text": text,
            }))
            .send()
            .await;
        Ok(())
    }

    pub async fn ensure_poller_running(
        self: &Arc<Self>,
        tenant_id: String,
        session_key: String,
        handler: Option<Arc<dyn TelegramInboundHandler>>,
    ) {
        if let Some(h) = handler {
            self.handlers.lock().await.insert(tenant_id.clone(), h);
        }
        let mut guard = self.pollers.lock().await;
        if let Some(existing) = guard.get(&tenant_id) {
            if !existing.is_finished() {
                return;
            }
        }
        let mgr = Arc::clone(self);
        let tid = tenant_id.clone();
        let handle = tokio::spawn(async move {
            mgr.run_poller_loop(tid, session_key).await;
        });
        guard.insert(tenant_id, handle);
    }

    async fn run_poller_loop(self: Arc<Self>, tenant_id: String, session_key: String) {
        let mut backoff_secs = 2u64;
        loop {
            let cfg_res =
                TenantDB::with_async(tenant_id.clone(), session_key.clone(), load_config).await;

            let cfg = match cfg_res {
                Ok(Some(c)) if c.enabled && !c.bot_token.trim().is_empty() => c,
                _ => {
                    info!(tenant = %tenant_id, "Telegram poller stopping (disabled or unconfigured)");
                    break;
                }
            };

            let url = format!(
                "https://api.telegram.org/bot{}/getUpdates",
                cfg.bot_token.trim()
            );
            let resp = self
                .http_client
                .post(&url)
                .timeout(Duration::from_secs(32))
                .json(&json!({
                    "offset": cfg.last_update_id + 1,
                    "timeout": 25,
                    "allowed_updates": ["message", "callback_query"]
                }))
                .send()
                .await;

            let updates = match resp {
                Ok(r) if r.status().is_success() => {
                    backoff_secs = 2;
                    let body: Value = r.json().await.unwrap_or_else(|_| json!({}));
                    body.get("result")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default()
                }
                Ok(r) => {
                    warn!(tenant = %tenant_id, status = %r.status(), "Telegram getUpdates error");
                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                    backoff_secs = (backoff_secs * 2).min(60);
                    continue;
                }
                Err(e) => {
                    warn!(tenant = %tenant_id, error = %e.without_url(), "Telegram getUpdates network error");
                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                    backoff_secs = (backoff_secs * 2).min(60);
                    continue;
                }
            };

            for update in updates {
                let u_clone = update.clone();
                let outcome =
                    TenantDB::with_async(tenant_id.clone(), session_key.clone(), move |db| {
                        process_update_for_tenant(db, &u_clone)
                    })
                    .await;

                match outcome {
                    Ok(TelegramUpdateOutcome::Paired { chat_id }) => {
                        info!(tenant = %tenant_id, chat_id, "Telegram chat linked successfully");
                        let _ = self
                            .send_message(
                                &cfg.bot_token,
                                chat_id,
                                "✅ Aegis vinculado correctamente. Ya podés hablarme por acá.",
                                None,
                            )
                            .await;
                    }
                    Ok(TelegramUpdateOutcome::CallbackHandled {
                        callback_id,
                        chat_id,
                        message_id,
                        summary,
                    }) => {
                        let _ = self
                            .answer_callback_query(&cfg.bot_token, &callback_id, &summary)
                            .await;
                        let _ = self
                            .edit_message_text(&cfg.bot_token, chat_id, message_id, &summary)
                            .await;
                    }
                    Ok(TelegramUpdateOutcome::CallbackNeedsExternal {
                        callback_id,
                        chat_id,
                        message_id,
                        proposal_id,
                    }) => {
                        let active_handler = self.handlers.lock().await.get(&tenant_id).cloned();
                        let reply = if let Some(ref h) = active_handler {
                            match h
                                .handle_external_proposal(&tenant_id, &session_key, proposal_id)
                                .await
                            {
                                Ok(msg) => msg,
                                Err(e) => format!("❌ Error: {}", e),
                            }
                        } else {
                            "⏳ Requiere confirmación desde la UI de Aegis".to_string()
                        };
                        let _ = self
                            .answer_callback_query(&cfg.bot_token, &callback_id, &reply)
                            .await;
                        let _ = self
                            .edit_message_text(&cfg.bot_token, chat_id, message_id, &reply)
                            .await;
                    }
                    Ok(TelegramUpdateOutcome::InboundText { chat_id, text }) => {
                        let active_handler = self.handlers.lock().await.get(&tenant_id).cloned();
                        if let Some(ref h) = active_handler {
                            match h.handle_text(&tenant_id, &session_key, &text).await {
                                Ok(reply) if !reply.trim().is_empty() => {
                                    let _ = self
                                        .send_message(&cfg.bot_token, chat_id, &reply, None)
                                        .await;
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    let _ = self
                                        .send_message(
                                            &cfg.bot_token,
                                            chat_id,
                                            &format!("⚠️ Error procesando tu mensaje: {}", e),
                                            None,
                                        )
                                        .await;
                                }
                            }
                        }
                    }
                    Ok(TelegramUpdateOutcome::Ignored) => {}
                    Err(e) => {
                        warn!(tenant = %tenant_id, error = %e, "Failed processing Telegram update");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db(tag: &str) -> Result<(TenantDB, std::path::PathBuf)> {
        let dir =
            std::env::temp_dir().join(format!("aegis_tg_test_{}_{}", tag, std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("AEGIS_DATA_DIR", &dir);
        let db = TenantDB::open(&format!("test_{}", tag), "test_key_tg")?;
        Ok((db, dir))
    }

    #[test]
    fn test_telegram_pairing_isolation_and_callback() -> Result<()> {
        let (db, dir) = test_db("pair_cb")?;
        let code = start_pairing(&db, Some("123456:TEST_TOKEN"))?;
        assert_eq!(code.len(), 6);

        // Foreign user before pairing is ignored
        let foreign_msg = json!({
            "update_id": 1,
            "message": { "chat": { "id": 999 }, "text": "hola" }
        });
        assert_eq!(
            process_update_for_tenant(&db, &foreign_msg)?,
            TelegramUpdateOutcome::Ignored
        );

        // Wrong pairing code is ignored
        let bad_pair = json!({
            "update_id": 2,
            "message": { "chat": { "id": 4242 }, "text": "/start 000000" }
        });
        assert_eq!(
            process_update_for_tenant(&db, &bad_pair)?,
            TelegramUpdateOutcome::Ignored
        );

        // Valid pairing code links chat_id 4242
        let good_pair = json!({
            "update_id": 3,
            "message": { "chat": { "id": 4242 }, "text": format!("/start {}", code) }
        });
        assert_eq!(
            process_update_for_tenant(&db, &good_pair)?,
            TelegramUpdateOutcome::Paired { chat_id: 4242 }
        );

        // Foreign chat_id after pairing is still ignored
        let foreign_after = json!({
            "update_id": 4,
            "message": { "chat": { "id": 999 }, "text": "dame mis claves" }
        });
        assert_eq!(
            process_update_for_tenant(&db, &foreign_after)?,
            TelegramUpdateOutcome::Ignored
        );

        // Callback query prop_approve:<id> executes log_expense in 0 tokens
        let prop_id = db.create_proactive_proposal(
            "log_expense",
            "Café",
            "Detectado",
            &json!({ "amount": 2500.0, "description": "Café con medialunas", "category": "otros" })
                .to_string(),
            0.9,
            "chronos",
        )?;
        let cb_update = json!({
            "update_id": 5,
            "callback_query": {
                "id": "cb_1",
                "from": { "id": 4242 },
                "data": format!("prop_approve:{}", prop_id),
                "message": { "message_id": 77, "chat": { "id": 4242 } }
            }
        });
        match process_update_for_tenant(&db, &cb_update)? {
            TelegramUpdateOutcome::CallbackHandled {
                callback_id,
                chat_id,
                message_id,
                summary,
            } => {
                assert_eq!(callback_id, "cb_1");
                assert_eq!(chat_id, 4242);
                assert_eq!(message_id, 77);
                assert!(summary.contains("Gasto registrado"));
            }
            other => anyhow::bail!("Unexpected outcome: {:?}", other),
        }

        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
