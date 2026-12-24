use crate::chronos::lookahead::sha256_hex;
use crate::enclave::{compute_opportunity_score, parse_db_datetime};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// CORE-470: ventana de correlación entre señales (15 min).
pub const CORRELATION_WINDOW_SECS: i64 = 900;
/// Bucket temporal determinístico para `dedup_key` (15 min).
pub const BUCKET_SECS: i64 = 900;

/// Allowlist de señal única crítica (puede alcanzar `active_push` sin 2 sensores).
pub const CRITICAL_SINGLE_SOURCE_KINDS: &[&str] = &[
    "reminder_overdue",
    "calendar_conflict_imminent",
    "payment_anomaly",
    "critical_web_watcher",
];

const GROUPABLE_SAME_KIND: &[&str] = &[
    "reminder_overdue",
    "reminder_due",
    "calendar_conflict",
    "calendar_conflict_imminent",
    "payment_detected",
    "payment_anomaly",
    "gmail_anticipation",
    "log_expense",
];

#[derive(Debug, Clone)]
pub struct SignalRecord {
    pub id: i64,
    pub source_sensor: String,
    pub signal_kind: String,
    pub signal_ref: String,
    pub entities: Value,
    pub summary_sandboxed: String,
    pub urgency_hint: String,
    pub trusted_level0: bool,
    pub observed_at: Option<DateTime<Utc>>,
}

impl SignalRecord {
    pub fn from_value(value: &Value) -> Option<Self> {
        let id = value.get("id").and_then(|v| v.as_i64())?;
        let observed_raw = value
            .get("observed_at")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        Some(Self {
            id,
            source_sensor: value
                .get("source_sensor")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
            signal_kind: value
                .get("signal_kind")
                .and_then(|v| v.as_str())
                .unwrap_or("generic")
                .to_string(),
            signal_ref: value
                .get("signal_ref")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            entities: value.get("entities").cloned().unwrap_or_else(|| json!({})),
            summary_sandboxed: value
                .get("summary_sandboxed")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            urgency_hint: value
                .get("urgency_hint")
                .and_then(|v| v.as_str())
                .unwrap_or("normal")
                .to_string(),
            trusted_level0: value
                .get("trusted_level0")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            observed_at: parse_db_datetime(observed_raw),
        })
    }
}

#[derive(Debug, Clone)]
pub struct CorrelatedOpportunity {
    pub kind: String,
    pub title: String,
    pub rationale: String,
    pub payload: Value,
    pub confidence: f64,
    pub urgency: f64,
    pub impact: f64,
    pub relevance: f64,
    pub fatigue_cost: f64,
    pub score: f64,
    pub delivery_tier: String,
    pub dedup_key: String,
    pub correlation_id: String,
    pub signal_ids: Vec<i64>,
    pub single_critical: bool,
}

fn urgency_from_hint(hint: &str) -> f64 {
    match hint.trim().to_ascii_lowercase().as_str() {
        "critical" => 1.0,
        "high" => 0.8,
        "low" => 0.25,
        _ => 0.5,
    }
}

fn entity_keys(signal: &SignalRecord) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let entities = &signal.entities;
    if let Some(ids) = entities.get("person_ids").and_then(|v| v.as_array()) {
        for id in ids {
            if let Some(n) = id.as_i64() {
                keys.insert(format!("person:{}", n));
            } else if let Some(s) = id.as_str() {
                let s = s.trim().to_lowercase();
                if !s.is_empty() {
                    keys.insert(format!("person:{}", s));
                }
            }
        }
    }
    for field in ["person_id", "person_hint", "person", "sender_name"] {
        if let Some(s) = entities.get(field).and_then(|v| v.as_str()) {
            let s = s.trim().to_lowercase();
            if !s.is_empty() {
                keys.insert(format!("person:{}", s));
            }
        }
    }
    for field in [
        "project_id",
        "project",
        "topic",
        "merchant",
        "comercio",
        "category",
    ] {
        if let Some(s) = entities.get(field).and_then(|v| v.as_str()) {
            let s = s.trim().to_lowercase();
            if !s.is_empty() {
                keys.insert(format!("tag:{}:{}", field, s));
            }
        }
    }
    for field in [
        "event_id",
        "chat_jid",
        "sender_phone",
        "phone",
        "gmail_id",
        "watcher_id",
    ] {
        if let Some(s) = entities.get(field).and_then(|v| v.as_str()) {
            let s = s.trim().to_lowercase();
            if !s.is_empty() {
                keys.insert(format!("ref:{}:{}", field, s));
            }
        }
    }
    if let Some(amount) = entities.get("amount").and_then(|v| v.as_f64()) {
        keys.insert(format!("amount:{:.2}", (amount * 100.0).round() / 100.0));
    }
    if let Some(keywords) = entities.get("keywords").and_then(|v| v.as_array()) {
        for kw in keywords {
            if let Some(s) = kw.as_str() {
                let s = s.trim().to_lowercase();
                if s.len() >= 3 {
                    keys.insert(format!("kw:{}", s));
                }
            }
        }
    }
    keys
}

fn amounts_similar(a: &SignalRecord, b: &SignalRecord) -> bool {
    let amount = |s: &SignalRecord| s.entities.get("amount").and_then(|v| v.as_f64());
    match (amount(a), amount(b)) {
        (Some(x), Some(y)) if x > 0.0 && y > 0.0 => ((x - y).abs() / x.max(y)) <= 0.05,
        _ => false,
    }
}

fn is_whatsapp_signal(s: &SignalRecord) -> bool {
    s.source_sensor.starts_with("whatsapp")
}

fn is_local_reminder_signal(s: &SignalRecord) -> bool {
    s.source_sensor == "chronos_local_reminders" || s.signal_kind.starts_with("reminder_")
}

fn signals_should_group(a: &SignalRecord, b: &SignalRecord) -> bool {
    let time_close = match (a.observed_at, b.observed_at) {
        (Some(x), Some(y)) => (x - y).num_seconds().abs() <= CORRELATION_WINDOW_SECS,
        _ => true,
    };
    if !time_close {
        return false;
    }
    // Never merge external WhatsApp signals with local reminders.
    if (is_whatsapp_signal(a) && is_local_reminder_signal(b))
        || (is_local_reminder_signal(a) && is_whatsapp_signal(b))
    {
        return false;
    }
    let keys_a = entity_keys(a);
    let keys_b = entity_keys(b);
    let entity_overlap = keys_a.iter().any(|k| keys_b.contains(k));
    let same_kind =
        a.signal_kind == b.signal_kind && GROUPABLE_SAME_KIND.contains(&a.signal_kind.as_str());
    entity_overlap || amounts_similar(a, b) || same_kind
}

fn consolidated_kind(signals: &[&SignalRecord]) -> String {
    let kinds: Vec<&str> = signals.iter().map(|s| s.signal_kind.as_str()).collect();
    let has_any = |needles: &[&str]| kinds.iter().any(|k| needles.contains(k));

    if has_any(&["open_loop_due", "open_loop_waiting", "open_loop_followup"]) {
        return "open_loop_followup".to_string();
    }
    if has_any(&[
        "calendar_conflict",
        "calendar_conflict_imminent",
        "calendar_rearrange",
    ]) {
        return "calendar_rearrange".to_string();
    }
    if has_any(&[
        "payment_detected",
        "payment_anomaly",
        "gmail_anticipation",
        "log_expense",
        "invoice",
    ]) {
        return "payment_reconciliation".to_string();
    }
    if has_any(&[
        "reminder_overdue",
        "reminder_due",
        "reminder_upcoming",
        "reminder_reschedule",
    ]) {
        return "reminder_reschedule".to_string();
    }
    kinds
        .first()
        .map(|k| (*k).to_string())
        .unwrap_or_else(|| "generic".to_string())
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "calendar_rearrange" => "Reacomodo de agenda",
        "payment_reconciliation" => "Conciliación de pago",
        "reminder_reschedule" => "Reprogramar recordatorios",
        "create_reminder" => "Nuevo recordatorio sugerido",
        "whatsapp_inbound" => "Mensaje de WhatsApp",
        "open_loop_followup" => "Seguimiento de compromiso",
        _ => "Oportunidad anticipatoria",
    }
}

fn composite_plan_steps(
    kind: &str,
    signals: &[&SignalRecord],
    now: DateTime<Utc>,
) -> (Value, String) {
    let first = signals.first().copied();
    let person = first
        .and_then(|s| {
            s.entities
                .get("person_hint")
                .or_else(|| s.entities.get("sender_name"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .trim()
        .to_string();
    let amount = first.and_then(|s| s.entities.get("amount").and_then(|v| v.as_f64()));
    let event_ids: Vec<Value> = signals
        .iter()
        .filter_map(|s| s.entities.get("event_id").cloned())
        .collect();
    let remind_at = (now + chrono::Duration::hours(2))
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let followup_at = (now + chrono::Duration::days(1) + chrono::Duration::hours(9))
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let topic = first
        .map(|s| s.summary_sandboxed.clone())
        .unwrap_or_default();

    let (steps, draft) = match kind {
        "calendar_rearrange" => (
            vec![
                json!({
                    "action": "reschedule_calendar_event",
                    "event_ids": event_ids,
                    "to_slot": "próximo hueco libre",
                }),
                json!({
                    "action": "send_whatsapp",
                    "to": person,
                    "text": format!(
                        "Hola{}, tengo un choque de agenda. ¿Te sirve movermos un rato?",
                        if person.is_empty() { "" } else { " " }
                    ),
                }),
            ],
            "Reacomodar evento(s) superpuesto(s) y avisar al contacto".to_string(),
        ),
        "payment_reconciliation" => {
            let mut steps = vec![json!({
                "action": "create_reminder",
                "remind_at": remind_at,
                "description": format!("Revisar pago/factura{}", if topic.is_empty() { String::new() } else { format!(": {}", topic) }),
            })];
            if let Some(amt) = amount {
                let category = first
                    .and_then(|s| s.entities.get("category").and_then(|v| v.as_str()))
                    .unwrap_or("general");
                steps.push(json!({
                    "action": "log_expense",
                    "amount": amt,
                    "description": if topic.is_empty() { "Pago detectado".to_string() } else { topic.clone() },
                    "category": category,
                }));
            }
            (
                steps,
                "Conciliar mail de factura con el débito detectado".to_string(),
            )
        }
        "reminder_reschedule" => {
            let steps = signals
                .iter()
                .filter_map(|s| s.entities.get("reminder_id").and_then(|v| v.as_i64()))
                .map(|id| {
                    json!({
                        "action": "reschedule_reminder",
                        "reminder_id": id,
                        "remind_at": remind_at,
                        "description": s_first_desc(signals),
                    })
                })
                .collect::<Vec<Value>>();
            let steps = if steps.is_empty() {
                vec![json!({
                    "action": "create_reminder",
                    "remind_at": remind_at,
                    "description": "Reprogramar recordatorios vencidos",
                })]
            } else {
                steps
            };
            (
                steps,
                "Consolidar recordatorios vencidos en un único plan".to_string(),
            )
        }
        "open_loop_followup" => (
            vec![
                json!({
                    "action": "create_reminder",
                    "remind_at": followup_at,
                    "description": format!("Seguimiento: {}", topic),
                }),
                json!({
                    "action": "send_whatsapp",
                    "to": person,
                    "text": format!(
                        "Hola{}, ¿cómo viene lo de {}?",
                        if person.is_empty() { "" } else { " " },
                        topic
                    ),
                }),
            ],
            "Preparar seguimiento del compromiso abierto".to_string(),
        ),
        _ => (
            vec![json!({
                "action": "create_reminder",
                "remind_at": remind_at,
                "description": format!("Atender: {}", topic),
            })],
            "Preparar recordatorio accionable para la señal detectada".to_string(),
        ),
    };

    (json!({ "steps": steps }), draft)
}

fn s_first_desc(signals: &[&SignalRecord]) -> String {
    signals
        .first()
        .map(|s| s.summary_sandboxed.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Recordatorio reprogramado".to_string())
}

fn build_opportunity(
    tenant_id: &str,
    group: &[&SignalRecord],
    now: DateTime<Utc>,
) -> CorrelatedOpportunity {
    let kind = consolidated_kind(group);
    let single_critical =
        group.len() == 1 && CRITICAL_SINGLE_SOURCE_KINDS.contains(&group[0].signal_kind.as_str());

    let trusted_count = group.iter().filter(|s| s.trusted_level0).count();
    let multi_signal = group.len() > 1;
    let relevance = if multi_signal { 0.9 } else { 0.8 };
    let confidence = if trusted_count == group.len() {
        0.88
    } else if trusted_count > 0 {
        0.8
    } else {
        0.72
    };
    let confirmations_bonus = ((group.len().saturating_sub(1)) as f64 * 0.04).min(0.12);
    let confidence = (confidence + confirmations_bonus).min(0.98);
    let urgency = group
        .iter()
        .map(|s| urgency_from_hint(&s.urgency_hint))
        .fold(0.0_f64, f64::max);
    let impact = if multi_signal || single_critical {
        0.85
    } else {
        0.6
    };
    let fatigue_cost = (0.10 + 0.05 * (group.len().saturating_sub(1) as f64)).min(0.6);

    let score = compute_opportunity_score(relevance, confidence, urgency, impact, fatigue_cost);
    let delivery_tier = if single_critical {
        if score >= 0.80 && confidence >= 0.85 {
            "active_push"
        } else if score >= 0.65 {
            "contextual_chat"
        } else if score >= 0.45 {
            "ambient_radar"
        } else {
            "observing"
        }
    } else if score >= 0.80 {
        "active_push"
    } else if score >= 0.65 {
        "contextual_chat"
    } else if score >= 0.45 {
        "ambient_radar"
    } else {
        "observing"
    };

    let earliest = group.first().and_then(|s| s.observed_at).unwrap_or(now);
    let bucket = earliest.timestamp().div_euclid(BUCKET_SECS);
    let mut all_keys = BTreeSet::new();
    for sig in group {
        all_keys.extend(entity_keys(sig));
    }
    let entities_norm = if all_keys.is_empty() {
        let mut kinds: Vec<&str> = group.iter().map(|s| s.signal_kind.as_str()).collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds.join(",")
    } else {
        all_keys.into_iter().collect::<Vec<String>>().join(",")
    };
    let dedup_key = sha256_hex(&format!(
        "{}|{}|{}|{}",
        tenant_id, kind, entities_norm, bucket
    ));
    let correlation_id = format!("corr:{}", &dedup_key[..16.min(dedup_key.len())]);

    let (composite_plan, plan_note) = composite_plan_steps(&kind, group, now);
    let first_summary = group
        .first()
        .map(|s| s.summary_sandboxed.trim().to_string())
        .unwrap_or_default();
    let short_summary: String = first_summary.chars().take(80).collect();
    let title = if short_summary.is_empty() {
        kind_label(&kind).to_string()
    } else {
        format!("{}: {}", kind_label(&kind), short_summary)
    };
    let mut rationale_parts: Vec<String> = group
        .iter()
        .map(|s| s.summary_sandboxed.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    rationale_parts.sort();
    rationale_parts.dedup();
    let rationale = if rationale_parts.is_empty() {
        plan_note
    } else {
        format!("{}: {}", plan_note, rationale_parts.join(" | "))
    };
    let signals_json: Vec<Value> = group
        .iter()
        .map(|s| {
            json!({
                "signal_id": s.id,
                "source_sensor": s.source_sensor,
                "signal_kind": s.signal_kind,
                "signal_ref": s.signal_ref,
                // CORE-471: la inmunidad anti-prompt-injection necesita saber
                // si TODAS las señales del grupo provienen de extractor Nivel 0.
                "trusted_level0": s.trusted_level0,
            })
        })
        .collect();
    let all_trusted = !group.is_empty() && group.iter().all(|s| s.trusted_level0);
    let payload = json!({
        "composite_plan": composite_plan,
        "signal_ids": group.iter().map(|s| s.id).collect::<Vec<i64>>(),
        "signals": signals_json,
        "correlation_id": correlation_id,
        "kind": kind,
        "single_critical": single_critical,
        "trusted_level0": all_trusted,
    });

    CorrelatedOpportunity {
        kind,
        title,
        rationale,
        payload,
        confidence,
        urgency,
        impact,
        relevance,
        fatigue_cost,
        score,
        delivery_tier: delivery_tier.to_string(),
        dedup_key,
        correlation_id,
        signal_ids: group.iter().map(|s| s.id).collect(),
        single_critical,
    }
}

/// Correlación determinística Nivel 0 (`0` tokens): agrupa señales por ventana
/// temporal y coincidencia de entidades/importe/tipo y produce una sola
/// oportunidad consolidada por grupo.
pub fn correlate(
    tenant_id: &str,
    signals: &[SignalRecord],
    now: DateTime<Utc>,
) -> Vec<CorrelatedOpportunity> {
    let mut sorted: Vec<&SignalRecord> = signals.iter().collect();
    sorted.sort_by_key(|s| (s.observed_at.unwrap_or(now), s.id));

    let mut groups: Vec<Vec<&SignalRecord>> = Vec::new();
    for sig in sorted {
        let mut placed = false;
        for group in groups.iter_mut() {
            let last = match group.last() {
                Some(prev) => *prev,
                None => continue,
            };
            if signals_should_group(last, sig) {
                group.push(sig);
                placed = true;
                break;
            }
        }
        if !placed {
            groups.push(vec![sig]);
        }
    }

    groups
        .into_iter()
        .map(|group| build_opportunity(tenant_id, &group, now))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_signal(
        id: i64,
        source_sensor: &str,
        signal_kind: &str,
        summary: &str,
        now: DateTime<Utc>,
    ) -> SignalRecord {
        SignalRecord {
            id,
            source_sensor: source_sensor.to_string(),
            signal_kind: signal_kind.to_string(),
            signal_ref: format!("ref-{id}"),
            entities: json!({"keywords": ["reunion"]}),
            summary_sandboxed: summary.to_string(),
            urgency_hint: "normal".to_string(),
            trusted_level0: false,
            observed_at: Some(now),
        }
    }

    #[test]
    fn whatsapp_and_local_reminder_signals_do_not_group() {
        let now = Utc::now();
        let wa = make_signal(
            1,
            "whatsapp_inbound",
            "create_reminder",
            "WhatsApp de Juan: reunion hoy",
            now,
        );
        let rem = make_signal(
            2,
            "chronos_local_reminders",
            "reminder_upcoming",
            "Recordatorio: reunion",
            now,
        );
        assert!(!signals_should_group(&wa, &rem));

        let opps = correlate("tenant-a", &[wa, rem], now);
        assert_eq!(opps.len(), 2);
        let wa_opp = opps
            .iter()
            .find(|o| o.signal_ids.contains(&1))
            .expect("wa opportunity");
        assert_eq!(wa_opp.kind, "create_reminder");
    }
}
