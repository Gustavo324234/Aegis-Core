use crate::enclave::{MasterEnclave, TenantDB};
use crate::telegram::{self, TelegramManager};
use crate::whatsapp::WhatsAppManager;
use anyhow::Result;
use chrono::{DateTime, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};
use tracing::{error, info, warn};

pub const KV_WA_SELF_JID: &str = "wa_self_jid";
pub const KV_WA_LAST_PROPOSAL_ID: &str = "wa_last_proactive_proposal_id";

/// CORE-468: tope acotado de intentos de entrega antes de devolver el ítem al
/// chat para que el usuario lo vea orgánicamente en el próximo turno.
pub const MAX_OUTBOX_ATTEMPTS: u32 = 4;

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

/// CORE-468: resultado tipado de un intento de entrega por canal. `Delivered`
/// sólo se emite tras confirmación real del canal; `QueuedForConfirmation`
/// (p. ej. WhatsApp a terceros) nunca debe interpretarse como entregado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelOutcome {
    Delivered { channel: String },
    QueuedForConfirmation { pending_id: String },
    NotConfigured,
    Failed { retryable: bool, reason: String },
}

/// CORE-468: decisión fail-safe de quiet hours.
/// - `Inactive`: sin quiet hours configuradas o fuera de la ventana.
/// - `Active`: dentro de `[start, end)`.
/// - `Invalid`: configuración corrupta ⇒ se suprimen los canales externos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuietHoursDecision {
    Inactive,
    Active,
    Invalid,
}

fn parse_hhmm(value: &str) -> Option<u32> {
    let mut parts = value.trim().split(':');
    let h = parts.next()?.parse::<u32>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || h >= 24 || m >= 60 {
        return None;
    }
    Some(h * 60 + m)
}

/// Evalúa quiet hours con semántica fail-safe. Valores ausentes/vacíos son
/// `Inactive`; formatos corruptos son `Invalid` (equivalente a "suprimir").
pub fn evaluate_quiet_hours(
    now_hhmm: &str,
    start: Option<&str>,
    end: Option<&str>,
) -> QuietHoursDecision {
    let start = start.map(str::trim).filter(|s| !s.is_empty());
    let end = end.map(str::trim).filter(|s| !s.is_empty());
    let (Some(start), Some(end)) = (start, end) else {
        return QuietHoursDecision::Inactive;
    };
    let (Some(now), Some(s), Some(e)) = (parse_hhmm(now_hhmm), parse_hhmm(start), parse_hhmm(end))
    else {
        return QuietHoursDecision::Invalid;
    };
    if s == e {
        return QuietHoursDecision::Inactive;
    }
    let inside = if s < e {
        now >= s && now < e
    } else {
        now >= s || now < e
    };
    if inside {
        QuietHoursDecision::Active
    } else {
        QuietHoursDecision::Inactive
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
        .filter(|c| c == "telegram" || c == "whatsapp" || c == "mobile_push")
        .collect();

    DispatchPlan {
        emit_ws,
        channels_to_try,
    }
}

/// Builds a strictly zero-knowledge push wake-up payload.
/// NEVER includes chat text, proposal title, rationale, or PII.
pub fn build_zero_knowledge_wake_payload(
    device_tokens: &[String],
    proposal_id: Option<i64>,
    priority: &str,
) -> Value {
    json!({
        "device_tokens": device_tokens,
        "event": "proactive_sync",
        "proposal_id": proposal_id,
        "priority": priority,
    })
}

/// True sólo para loopback, `localhost` y rangos privados/link-local RFC1918.
/// Se usa para permitir `http://`/`ws://` únicamente en entornos locales.
fn is_private_or_loopback_host(host: &str) -> bool {
    let normalized = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if normalized == "localhost"
        || normalized.ends_with(".localhost")
        || normalized == "::1"
        || normalized == "0.0.0.0"
    {
        return true;
    }
    if let Ok(addr) = normalized.parse::<std::net::IpAddr>() {
        return match addr {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => v6.is_loopback(),
        };
    }
    false
}

fn derive_relay_push_wake_url(relay_url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(relay_url.trim()).ok()?;
    let host = parsed.host_str()?;
    let http_scheme = match parsed.scheme() {
        "wss" | "https" => "https",
        "ws" | "http" => {
            // CORE-468: nunca degradar a claro hacia hosts públicos.
            if !is_private_or_loopback_host(host) {
                return None;
            }
            "http"
        }
        _ => return None,
    };
    let formatted_host = if host.contains(':') && !host.starts_with('[') {
        format!("[{}]", host)
    } else {
        host.to_string()
    };
    let authority = match parsed.port() {
        Some(port) => format!("{}:{}", formatted_host, port),
        None => formatted_host,
    };
    Some(format!("{}://{}/push/wake", http_scheme, authority))
}

#[derive(Deserialize)]
struct ConnectFileConfig {
    token: String,
    tenant: String,
    relay_url: Option<String>,
}

fn load_relay_wake_credentials() -> Option<(String, String, String)> {
    let data_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| "./data".to_string());
    let cfg_path = std::path::Path::new(&data_dir).join("aegis_connect.json");
    if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
        if let Ok(cfg) = serde_json::from_str::<ConnectFileConfig>(&raw) {
            let relay = cfg
                .relay_url
                .or_else(|| std::env::var("AEGIS_CONNECT_RELAY").ok())?;
            let tenant = cfg.tenant.trim();
            let token = cfg.token.trim();
            if !token.is_empty() && !tenant.is_empty() {
                let wake_url = derive_relay_push_wake_url(&relay)?;
                return Some((wake_url, tenant.to_string(), token.to_string()));
            }
        }
    }

    let relay = std::env::var("AEGIS_CONNECT_RELAY").ok()?;
    let token = std::env::var("ORION_ID_TOKEN")
        .or_else(|_| std::env::var("AEGIS_CONNECT_TOKEN"))
        .ok()?
        .trim()
        .to_string();
    let tenant = std::env::var("ORION_ID_TENANT")
        .or_else(|_| std::env::var("AEGIS_CONNECT_TENANT"))
        .ok()?
        .trim()
        .to_string();
    if token.is_empty() || tenant.is_empty() {
        return None;
    }
    let wake_url = derive_relay_push_wake_url(&relay)?;
    Some((wake_url, tenant, token))
}

#[derive(Debug, Clone)]
pub struct OutboxDispatchOutcome {
    pub outbox_id: i64,
    pub status: String,
    pub delivered_via: Option<String>,
}

fn status_for_via(via: &str) -> &'static str {
    match via {
        "ws_live" => "delivered_ui",
        "chat_turn" => "delivered_chat",
        _ => "delivered_channel",
    }
}

/// Backoff exponencial acotado + jitter determinista por `outbox_id`.
fn next_retry_at(now: DateTime<Utc>, attempt: u32, outbox_id: i64) -> String {
    let exponent = attempt.saturating_sub(1).min(6);
    let base = 60_u64.saturating_mul(1_u64 << exponent).min(3_600);
    let jitter = (outbox_id.max(0) as u64) % 30;
    (now + chrono::Duration::seconds((base + jitter) as i64)).to_rfc3339()
}

pub struct ProactiveOutboxRouter {
    realtime_tx: broadcast::Sender<TenantRealtimeEvent>,
    active_ws_tenants: Arc<RwLock<HashMap<String, usize>>>,
    telegram: Arc<TelegramManager>,
    whatsapp: Arc<WhatsAppManager>,
    master_enclave: Arc<MasterEnclave>,
    /// CORE-468: circuit breaker en memoria por `(tenant_id, channel)`.
    channel_circuits: Arc<RwLock<HashMap<(String, String), CircuitState>>>,
}

#[derive(Debug, Clone)]
struct CircuitState {
    consecutive_failures: u32,
    open_until: Option<DateTime<Utc>>,
}

const CIRCUIT_FAILURE_THRESHOLD: u32 = 3;
const CIRCUIT_COOLDOWN_MINUTES: i64 = 5;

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
            channel_circuits: Arc::new(RwLock::new(HashMap::new())),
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
        self.dispatch_at(
            tenant_id,
            session_key,
            proposal_id,
            message_text,
            priority,
            card_payload,
            Local::now(),
        )
        .await
    }

    /// CORE-468: variante con reloj inyectable para tests deterministas de quiet hours.
    #[allow(clippy::too_many_arguments)]
    pub async fn dispatch_at(
        &self,
        tenant_id: &str,
        session_key: &str,
        proposal_id: Option<i64>,
        message_text: &str,
        priority: &str,
        card_payload: Option<Value>,
        now_local: DateTime<Local>,
    ) -> Result<OutboxDispatchOutcome> {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let msg_clone = message_text.to_string();
        let prio_clone = priority.to_string();

        let outbox_id = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            db.enqueue_proactive_outbox(proposal_id, &msg_clone, &prio_clone)
        })
        .await?;

        if let Some(payload) = card_payload.as_ref() {
            let payload_json = payload.to_string();
            let _ = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
                db.set_outbox_card_payload(outbox_id, &payload_json)
            })
            .await;
        }

        let has_ws = self.has_active_ws(tenant_id).await;
        let ws_emitted = if has_ws {
            let ev_payload = card_payload.clone().unwrap_or_else(|| {
                json!({
                    "outbox_id": outbox_id,
                    "proposal_id": proposal_id,
                    "message_text": message_text,
                    "priority": priority,
                })
            });
            self.emit_realtime(tenant_id, "proactive_card", ev_payload);
            true
        } else {
            false
        };

        let cfg = self
            .master_enclave
            .get_tenant_24_7_config(tenant_id)
            .await
            .ok()
            .flatten();

        let (quiet_decision, preferred_channels) = if let Some(ref c) = cfg {
            let now_hhmm = format!("{:02}:{:02}", now_local.hour(), now_local.minute());
            (
                evaluate_quiet_hours(
                    &now_hhmm,
                    Some(&c.quiet_hours_start),
                    Some(&c.quiet_hours_end),
                ),
                c.preferred_channels.clone(),
            )
        } else {
            (QuietHoursDecision::Inactive, Vec::new())
        };

        let suppress_external = matches!(
            quiet_decision,
            QuietHoursDecision::Active | QuietHoursDecision::Invalid
        );
        if matches!(quiet_decision, QuietHoursDecision::Invalid) {
            warn!(
                tenant = %tenant_id,
                "Invalid quiet hours config; suppressing external channels (fail-safe)"
            );
        }

        let plan = decide_dispatch_plan(has_ws, suppress_external, priority, &preferred_channels);

        let mut delivered_via: Option<String> = None;
        let mut retryable_error: Option<String> = None;
        let mut queued_confirmation = false;

        for ch in plan.channels_to_try {
            match self
                .try_channel(
                    &ch,
                    tenant_id,
                    session_key,
                    proposal_id,
                    message_text,
                    priority,
                )
                .await
            {
                ChannelOutcome::Delivered { channel } => {
                    delivered_via = Some(channel);
                    break;
                }
                ChannelOutcome::QueuedForConfirmation { pending_id } => {
                    queued_confirmation = true;
                    warn!(
                        tenant = %tenant_id,
                        outbox_id,
                        pending_id = %pending_id,
                        "Outbox channel requires confirmation; item stays queued"
                    );
                    break;
                }
                ChannelOutcome::Failed {
                    retryable: true,
                    reason,
                } => {
                    retryable_error = Some(reason);
                }
                ChannelOutcome::Failed {
                    retryable: false,
                    reason,
                } => {
                    warn!(
                        tenant = %tenant_id,
                        channel = %ch,
                        reason = %reason,
                        "Outbox channel failed permanently"
                    );
                }
                ChannelOutcome::NotConfigured => {}
            }
        }

        if let Some(via) = delivered_via {
            return Ok(self
                .persist_outbox_delivery(tenant_id, session_key, outbox_id, &via)
                .await);
        }

        if ws_emitted {
            return Ok(self
                .persist_outbox_delivery(tenant_id, session_key, outbox_id, "ws_live")
                .await);
        }

        if queued_confirmation {
            return Ok(OutboxDispatchOutcome {
                outbox_id,
                status: "queued".to_string(),
                delivered_via: None,
            });
        }

        if let Some(reason) = retryable_error {
            let attempt = 1;
            let next_iso = next_retry_at(now_local.with_timezone(&Utc), attempt, outbox_id);
            let reason_clone = reason.clone();
            let _ = TenantDB::with_async(tid, sk, move |db| {
                db.mark_outbox_failed(outbox_id, &reason_clone, Some(&next_iso))
            })
            .await;
            warn!(
                tenant = %tenant_id,
                outbox_id,
                reason = %reason,
                "Outbox delivery failed (retryable); scheduled backoff retry"
            );
            return Ok(OutboxDispatchOutcome {
                outbox_id,
                status: "failed".to_string(),
                delivered_via: None,
            });
        }

        Ok(OutboxDispatchOutcome {
            outbox_id,
            status: "queued".to_string(),
            delivered_via: None,
        })
    }

    /// CORE-468: drena reintentos vencidos para un tenant. Devuelve cuántos ítems
    /// se entregaron efectivamente en esta pasada.
    pub async fn drain_due_retries(
        &self,
        tenant_id: &str,
        session_key: &str,
        now: DateTime<Utc>,
    ) -> Result<usize> {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let now_iso = now.to_rfc3339();
        let items = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            db.list_due_outbox_retries(&now_iso, MAX_OUTBOX_ATTEMPTS, 20)
        })
        .await?;
        if items.is_empty() {
            return Ok(0);
        }

        let cfg = self
            .master_enclave
            .get_tenant_24_7_config(tenant_id)
            .await
            .ok()
            .flatten();
        let now_local = Local::now();
        let now_hhmm = format!("{:02}:{:02}", now_local.hour(), now_local.minute());
        let (suppress_external, preferred_channels) = if let Some(ref c) = cfg {
            let decision = evaluate_quiet_hours(
                &now_hhmm,
                Some(&c.quiet_hours_start),
                Some(&c.quiet_hours_end),
            );
            (
                matches!(
                    decision,
                    QuietHoursDecision::Active | QuietHoursDecision::Invalid
                ),
                c.preferred_channels.clone(),
            )
        } else {
            (false, Vec::new())
        };

        let mut delivered_count = 0usize;
        for item in items {
            let Some(outbox_id) = item.get("id").and_then(|v| v.as_i64()) else {
                continue;
            };
            let proposal_id = item.get("proposal_id").and_then(|v| v.as_i64());
            let message_text = item
                .get("message_text")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let priority = item
                .get("priority")
                .and_then(|v| v.as_str())
                .unwrap_or("normal")
                .to_string();
            let attempts = item.get("attempts").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

            let has_ws = self.has_active_ws(tenant_id).await;
            if has_ws {
                let payload = item
                    .get("card_payload")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or_else(|| {
                        json!({
                            "outbox_id": outbox_id,
                            "proposal_id": proposal_id,
                            "message_text": message_text,
                            "priority": priority,
                        })
                    });
                self.emit_realtime(tenant_id, "proactive_card", payload);
            }

            let plan =
                decide_dispatch_plan(has_ws, suppress_external, &priority, &preferred_channels);
            let mut delivered_via: Option<String> = None;
            let mut retryable_error: Option<String> = None;

            for ch in plan.channels_to_try {
                match self
                    .try_channel(
                        &ch,
                        tenant_id,
                        session_key,
                        proposal_id,
                        &message_text,
                        &priority,
                    )
                    .await
                {
                    ChannelOutcome::Delivered { channel } => {
                        delivered_via = Some(channel);
                        break;
                    }
                    ChannelOutcome::QueuedForConfirmation { .. } => break,
                    ChannelOutcome::Failed {
                        retryable: true,
                        reason,
                    } => {
                        retryable_error = Some(reason);
                    }
                    ChannelOutcome::Failed {
                        retryable: false,
                        reason,
                    } => {
                        warn!(
                            tenant = %tenant_id,
                            channel = %ch,
                            reason = %reason,
                            "Outbox retry channel failed permanently"
                        );
                    }
                    ChannelOutcome::NotConfigured => {}
                }
            }

            if let Some(via) = delivered_via {
                if let Ok(rows) = TenantDB::with_async(tid.clone(), sk.clone(), {
                    let via_clone = via.clone();
                    move |db| db.mark_outbox_delivered(&[outbox_id], &via_clone)
                })
                .await
                {
                    if rows > 0 {
                        delivered_count += 1;
                        info!(tenant = %tenant_id, outbox_id, via = %via, "Outbox retry delivered");
                    } else {
                        error!(
                            tenant = %tenant_id,
                            outbox_id,
                            via = %via,
                            "Outbox retry delivered but persisted 0 rows"
                        );
                    }
                }
                continue;
            }

            if has_ws {
                let _ = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
                    db.mark_outbox_delivered(&[outbox_id], "ws_live")
                })
                .await;
                continue;
            }

            let next_attempt = attempts.saturating_add(1);
            let next_iso = if next_attempt >= MAX_OUTBOX_ATTEMPTS {
                None
            } else {
                Some(next_retry_at(now, next_attempt, outbox_id))
            };
            let reason = retryable_error.unwrap_or_else(|| "retry_channel_unavailable".to_string());
            let _ = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
                db.mark_outbox_failed(outbox_id, &reason, next_iso.as_deref())
            })
            .await;
        }

        Ok(delivered_count)
    }

    async fn try_channel(
        &self,
        channel: &str,
        tenant_id: &str,
        session_key: &str,
        proposal_id: Option<i64>,
        message_text: &str,
        priority: &str,
    ) -> ChannelOutcome {
        let now = Utc::now();
        if !self.circuit_allows(tenant_id, channel, now).await {
            return ChannelOutcome::Failed {
                retryable: true,
                reason: "circuit_open".to_string(),
            };
        }

        let outcome = match channel {
            "telegram" => {
                self.try_telegram(tenant_id, session_key, proposal_id, message_text)
                    .await
            }
            "whatsapp" => {
                self.try_whatsapp(tenant_id, session_key, proposal_id, message_text)
                    .await
            }
            "mobile_push" => {
                self.try_mobile_push(tenant_id, session_key, proposal_id, priority)
                    .await
            }
            _ => ChannelOutcome::NotConfigured,
        };

        match &outcome {
            ChannelOutcome::Delivered { .. } => {
                self.record_channel_success(tenant_id, channel).await;
            }
            ChannelOutcome::Failed {
                retryable: true, ..
            } => {
                self.record_channel_failure(tenant_id, channel, now).await;
            }
            _ => {}
        }
        outcome
    }

    async fn circuit_allows(&self, tenant_id: &str, channel: &str, now: DateTime<Utc>) -> bool {
        let guard = self.channel_circuits.read().await;
        match guard.get(&(tenant_id.to_string(), channel.to_string())) {
            Some(state) => state.open_until.is_none_or(|until| now >= until),
            None => true,
        }
    }

    async fn record_channel_success(&self, tenant_id: &str, channel: &str) {
        let mut guard = self.channel_circuits.write().await;
        guard.remove(&(tenant_id.to_string(), channel.to_string()));
    }

    async fn record_channel_failure(&self, tenant_id: &str, channel: &str, now: DateTime<Utc>) {
        let mut guard = self.channel_circuits.write().await;
        let state = guard
            .entry((tenant_id.to_string(), channel.to_string()))
            .or_insert(CircuitState {
                consecutive_failures: 0,
                open_until: None,
            });
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        if state.consecutive_failures >= CIRCUIT_FAILURE_THRESHOLD {
            state.open_until = Some(now + chrono::Duration::minutes(CIRCUIT_COOLDOWN_MINUTES));
        }
    }

    async fn try_telegram(
        &self,
        tenant_id: &str,
        session_key: &str,
        proposal_id: Option<i64>,
        message_text: &str,
    ) -> ChannelOutcome {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let tg_cfg = TenantDB::with_async(tid, sk, telegram::load_config)
            .await
            .ok()
            .flatten();
        let Some(c) = tg_cfg else {
            return ChannelOutcome::NotConfigured;
        };
        if !c.enabled || c.bot_token.trim().is_empty() {
            return ChannelOutcome::NotConfigured;
        }
        let Some(chat_id) = c.linked_chat_id else {
            return ChannelOutcome::NotConfigured;
        };
        match self
            .telegram
            .send_message(&c.bot_token, chat_id, message_text, proposal_id)
            .await
        {
            Ok(()) => ChannelOutcome::Delivered {
                channel: "telegram".to_string(),
            },
            Err(e) => ChannelOutcome::Failed {
                retryable: true,
                reason: e.to_string(),
            },
        }
    }

    async fn try_whatsapp(
        &self,
        tenant_id: &str,
        session_key: &str,
        proposal_id: Option<i64>,
        message_text: &str,
    ) -> ChannelOutcome {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let self_jid =
            TenantDB::with_async(tid.clone(), sk.clone(), |db| db.get_kv(KV_WA_SELF_JID))
                .await
                .ok()
                .flatten()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());

        let Some(jid) = self_jid else {
            return ChannelOutcome::NotConfigured;
        };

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
            .deliver_self_notification(tenant_id, session_key, &jid, &wa_text)
            .await
        {
            Ok(ChannelOutcome::Delivered { .. }) => {
                if let Some(pid) = proposal_id {
                    let value = pid.to_string();
                    let _ = TenantDB::with_async(tid, sk, move |db| {
                        db.set_kv(KV_WA_LAST_PROPOSAL_ID, &value)
                    })
                    .await;
                }
                ChannelOutcome::Delivered {
                    channel: "whatsapp".to_string(),
                }
            }
            Ok(outcome) => outcome,
            Err(e) => ChannelOutcome::Failed {
                retryable: true,
                reason: e.to_string(),
            },
        }
    }

    async fn try_mobile_push(
        &self,
        tenant_id: &str,
        session_key: &str,
        proposal_id: Option<i64>,
        priority: &str,
    ) -> ChannelOutcome {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let devices = TenantDB::with_async(tid.clone(), sk.clone(), |db| {
            db.list_active_mobile_push_tokens()
        })
        .await
        .unwrap_or_default();

        if devices.is_empty() {
            return ChannelOutcome::NotConfigured;
        }

        let Some((wake_url, relay_tenant, relay_token)) = load_relay_wake_credentials() else {
            return ChannelOutcome::NotConfigured;
        };

        let tokens: Vec<String> = devices.into_iter().map(|(_, tok)| tok).collect();
        let wake_payload = build_zero_knowledge_wake_payload(&tokens, proposal_id, priority);
        let client = match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .build()
        {
            Ok(client) => client,
            Err(e) => {
                return ChannelOutcome::Failed {
                    retryable: false,
                    reason: e.to_string(),
                }
            }
        };

        match client
            .post(&wake_url)
            .header("Authorization", format!("Bearer {}", relay_token))
            .header("x-citadel-tenant", &relay_tenant)
            .json(&wake_payload)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(body) = resp.json::<Value>().await {
                    if let Some(unreg) = body.get("unregistered_tokens").and_then(|v| v.as_array())
                    {
                        let stale: Vec<String> = unreg
                            .iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect();
                        if !stale.is_empty() {
                            let _ = TenantDB::with_async(tid, sk, move |db| {
                                for t in stale {
                                    let _ = db.revoke_mobile_push_token(&t);
                                }
                                Ok(())
                            })
                            .await;
                        }
                    }
                }
                ChannelOutcome::Delivered {
                    channel: "mobile_push".to_string(),
                }
            }
            Ok(resp) => ChannelOutcome::Failed {
                retryable: resp.status().is_server_error(),
                reason: format!("relay_status_{}", resp.status()),
            },
            Err(e) => ChannelOutcome::Failed {
                retryable: true,
                reason: e.to_string(),
            },
        }
    }

    /// CORE-468: persiste la entrega y sólo reporta éxito si la escritura afectó
    /// filas reales. Un fallo de persistencia nunca devuelve `delivered_*` ficticio.
    async fn persist_outbox_delivery(
        &self,
        tenant_id: &str,
        session_key: &str,
        outbox_id: i64,
        via: &str,
    ) -> OutboxDispatchOutcome {
        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let via_owned = via.to_string();
        let marked = TenantDB::with_async(tid, sk, move |db| {
            db.mark_outbox_delivered(&[outbox_id], &via_owned)
        })
        .await;

        match marked {
            Ok(rows) if rows > 0 => {
                info!(tenant = %tenant_id, outbox_id, via = %via, "Proactive outbox delivered");
                OutboxDispatchOutcome {
                    outbox_id,
                    status: status_for_via(via).to_string(),
                    delivered_via: Some(via.to_string()),
                }
            }
            Ok(_) => {
                error!(
                    tenant = %tenant_id,
                    outbox_id,
                    via = %via,
                    "Outbox delivery persisted 0 rows; not reporting delivery"
                );
                OutboxDispatchOutcome {
                    outbox_id,
                    status: "failed".to_string(),
                    delivered_via: None,
                }
            }
            Err(e) => {
                error!(
                    tenant = %tenant_id,
                    outbox_id,
                    via = %via,
                    error = %e,
                    "Outbox delivery persistence failed"
                );
                OutboxDispatchOutcome {
                    outbox_id,
                    status: "failed".to_string(),
                    delivered_via: None,
                }
            }
        }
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
mod tests;
