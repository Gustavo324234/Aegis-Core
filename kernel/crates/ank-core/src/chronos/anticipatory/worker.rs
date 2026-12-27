use crate::chal::CognitiveHAL;
use crate::chronos::anticipatory::readonly_tools::{tool_definitions, ReadOnlyToolSet};
use crate::enclave::TenantDB;
use crate::pcb::PCB;
use crate::scheduler::ModelPreference;
use anyhow::Result;
use chrono::{DateTime, Local};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_stream::StreamExt;
use tracing::info;

/// CORE-470: resultado validado del worker preparatorio Nivel 2.
#[derive(Debug, Clone)]
pub struct PrepPlan {
    pub summary: String,
    pub composite_plan: Value,
    pub tools_used: Vec<String>,
    pub used_llm: bool,
}

/// CORE-470: worker Nivel 2 *Read-Only* (Prioridad 1, máx. 3 herramientas,
/// bajo `daily_llm_budget`). Produce siempre un `composite_plan` ejecutable.
pub struct AnticipatoryPrepWorker;

impl AnticipatoryPrepWorker {
    /// Registro de herramientas del worker: SOLO el `ReadOnlyToolSet`.
    pub fn registered_tools() -> Vec<crate::pcb::ToolDefinition> {
        tool_definitions()
    }

    pub fn registered_tool_names() -> Vec<String> {
        tool_definitions().into_iter().map(|d| d.name).collect()
    }

    /// Investigación determinística con herramientas read-only locales (0 tokens).
    pub fn plan_deterministic(
        db: &TenantDB,
        kind: &str,
        payload: &Value,
        now_local: DateTime<Local>,
    ) -> Result<PrepPlan> {
        let mut tools = ReadOnlyToolSet::new();
        let mut tools_used: Vec<String> = Vec::new();
        let person = payload
            .get("person_hint")
            .or_else(|| payload.get("person"))
            .or_else(|| {
                payload
                    .get("signals")
                    .and_then(|s| s.as_array())
                    .and_then(|a| a.first())
                    .and_then(|s| s.get("sender_name"))
            })
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();

        let mut findings = json!({});
        let mut steps: Vec<Value> = Vec::new();

        let summary = match kind {
            "calendar_rearrange"
            | "calendar_conflict"
            | "calendar_conflict_imminent"
            | "pre_meeting_prep" => {
                let slots = tools.execute_blocking(
                    db,
                    "calendar_free_slots",
                    &json!({ "hours": 48 }),
                    now_local,
                )?;
                tools_used.push("calendar_free_slots".to_string());
                let first_slot = slots
                    .get("free_slots")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str())
                    .unwrap_or("próximo hueco libre")
                    .to_string();
                findings["calendar_free_slots"] = slots;
                if !person.is_empty() && tools.remaining() > 0 {
                    if let Ok(ctx) = tools.execute_blocking(
                        db,
                        "person_context_lookup",
                        &json!({ "person": person }),
                        now_local,
                    ) {
                        tools_used.push("person_context_lookup".to_string());
                        findings["person_context"] = ctx;
                    }
                }
                let event_ids: Vec<Value> = payload
                    .get("event_ids")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                steps.push(json!({
                    "action": "reschedule_calendar_event",
                    "event_ids": event_ids,
                    "to_slot": first_slot,
                }));
                steps.push(json!({
                    "action": "send_whatsapp",
                    "to": person,
                    "text": format!(
                        "Hola{}, tengo un choque de agenda. ¿Te sirve movermos la reunión a {}?",
                        if person.is_empty() { "" } else { " " },
                        first_slot
                    ),
                }));
                format!(
                    "Hueco libre real {}; borrador de aviso listo para aprobar en 1 clic",
                    first_slot
                )
            }
            "payment_reconciliation" | "payment_anomaly" | "gmail_anticipation" | "log_expense" => {
                let amount = payload.get("amount").and_then(|v| v.as_f64()).or_else(|| {
                    payload
                        .get("signals")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.first())
                        .and_then(|s| s.get("amount"))
                        .and_then(|v| v.as_f64())
                });
                let category = payload
                    .get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                let summary_exp = tools.execute_blocking(
                    db,
                    "recent_expenses_summary",
                    &json!({ "amount": amount, "category": category }),
                    now_local,
                )?;
                tools_used.push("recent_expenses_summary".to_string());
                findings["recent_expenses_summary"] = summary_exp;
                let remind_at = (now_local + chrono::Duration::days(1))
                    .format("%Y-%m-%d 09:00")
                    .to_string();
                steps.push(json!({
                    "action": "create_reminder",
                    "remind_at": remind_at,
                    "description": format!("Revisar pago/factura ({})", category),
                }));
                if let Some(amt) = amount {
                    steps.push(json!({
                        "action": "log_expense",
                        "amount": amt,
                        "description": "Pago detectado",
                        "category": category,
                    }));
                }
                match amount {
                    Some(a) => format!(
                        "Pago de ${:.2} comparado contra últimos 30/60 días; plan listo para aprobar",
                        a
                    ),
                    None => "Factura lista para conciliar con recordatorio previo".to_string(),
                }
            }
            _ => {
                if !person.is_empty() && tools.remaining() > 0 {
                    if let Ok(ctx) = tools.execute_blocking(
                        db,
                        "person_context_lookup",
                        &json!({ "person": person }),
                        now_local,
                    ) {
                        tools_used.push("person_context_lookup".to_string());
                        findings["person_context"] = ctx;
                    }
                }
                if tools.remaining() > 0 {
                    let query = payload
                        .get("summary")
                        .and_then(|v| v.as_str())
                        .unwrap_or(kind);
                    if let Ok(mem) = tools.execute_blocking(
                        db,
                        "memory_l3_search",
                        &json!({ "query": query }),
                        now_local,
                    ) {
                        tools_used.push("memory_l3_search".to_string());
                        findings["memory_l3_search"] = mem;
                    }
                }
                let remind_at = (now_local + chrono::Duration::hours(2))
                    .format("%Y-%m-%d %H:%M")
                    .to_string();
                let raw_desc = payload
                    .get("summary")
                    .or_else(|| payload.get("title"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let description = match raw_desc {
                    Some(text) => text.chars().take(120).collect::<String>(),
                    None => human_kind_label(kind).to_string(),
                };
                steps.push(json!({
                    "action": "create_reminder",
                    "remind_at": remind_at,
                    "description": description,
                }));
                if !person.is_empty() {
                    steps.push(json!({
                        "action": "send_whatsapp",
                        "to": person,
                        "text": format!(
                            "Hola{}, ¿cómo viene lo que quedamos en ver?",
                            if person.is_empty() { "" } else { " " }
                        ),
                    }));
                }
                "Plan de seguimiento listo para aprobar en 1 clic".to_string()
            }
        };

        Ok(PrepPlan {
            summary,
            composite_plan: json!({
                "steps": steps,
                "findings": findings,
            }),
            tools_used,
            used_llm: false,
        })
    }

    /// Ejecuta la preparación acotada. Respeta `daily_llm_budget`: si el
    /// presupuesto es 0 o está agotado, devuelve igual el plan determinístico
    /// (Nivel 0) sin consumir ni fallar.
    pub async fn prepare(
        tenant_id: &str,
        session_key: &str,
        daily_budget: u32,
        opportunity: &Value,
        hal: Option<Arc<CognitiveHAL>>,
    ) -> Result<Option<PrepPlan>> {
        let kind = opportunity
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = opportunity
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let payload = opportunity
            .get("payload")
            .cloned()
            .unwrap_or_else(|| json!({}));

        let tid = tenant_id.to_string();
        let sk = session_key.to_string();
        let kind_for_db = kind.clone();
        let payload_for_db = payload.clone();
        let mut plan = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            AnticipatoryPrepWorker::plan_deterministic(
                db,
                &kind_for_db,
                &payload_for_db,
                Local::now(),
            )
        })
        .await?;

        let Some(hal) = hal else {
            return Ok(Some(plan));
        };

        let budget_key = crate::chronos::cascade::daily_budget_kv_key();
        let allowed = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            let consumed = crate::chronos::cascade::try_consume_daily_llm_budget(db, daily_budget)?;
            let _ = db.get_kv(&budget_key)?;
            Ok(consumed)
        })
        .await
        .unwrap_or(false);
        if !allowed {
            info!(
                tenant = %tenant_id,
                daily_budget,
                "AnticipatoryPrepWorker: daily_llm_budget exhausted; returning deterministic Level 0 plan"
            );
            return Ok(Some(plan));
        }

        let prompt = format!(
            "Sos un asistente anticipatorio. Con estos hallazgos de solo lectura, respondé SOLO JSON válido:\n\
             {{\"summary\": \"resumen accionable breve\", \"draft\": \"texto de borrador de WhatsApp si aplica\"}}\n\n\
             OPORTUNIDAD ({}): {}\nHALLAZGOS: {}",
            kind,
            title,
            json!({
                "findings": plan.composite_plan.get("findings").cloned().unwrap_or_else(|| json!({})),
                "tools_used": plan.tools_used,
            })
        );
        let mut pcb = PCB::new("AnticipatoryPrepWorker".to_string(), 1, prompt);
        pcb.tenant_id = Some(tenant_id.to_string());
        pcb.session_key = Some(session_key.to_string());
        pcb.model_pref = ModelPreference::HybridSmart;
        let shared_pcb = Arc::new(RwLock::new(pcb));
        if let Ok(mut stream) = hal.clone().route_and_execute(shared_pcb, None).await {
            let mut raw = String::new();
            while let Some(chunk) = stream.next().await {
                if let Ok(text) = chunk {
                    raw.push_str(&text);
                }
            }
            if let Some((start, end)) = json_bounds(&raw) {
                if let Ok(parsed) = serde_json::from_str::<Value>(&raw[start..=end]) {
                    if let Some(summary) = parsed
                        .get("summary")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        plan.summary = summary.to_string();
                    }
                    if let Some(draft) = parsed
                        .get("draft")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if let Some(steps) = plan
                            .composite_plan
                            .get_mut("steps")
                            .and_then(|v| v.as_array_mut())
                        {
                            for step in steps {
                                if step.get("action").and_then(|v| v.as_str())
                                    == Some("send_whatsapp")
                                {
                                    if let Some(obj) = step.as_object_mut() {
                                        obj.insert(
                                            "text".to_string(),
                                            Value::String(draft.to_string()),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    plan.used_llm = true;
                }
            }
        }

        Ok(Some(plan))
    }
}

fn human_kind_label(kind: &str) -> &'static str {
    match kind {
        "reminder_reschedule" => "Reprogramar recordatorios pendientes",
        "create_reminder" => "Crear recordatorio sugerido",
        "whatsapp_inbound" => "Revisar mensaje de WhatsApp",
        "open_loop_followup" => "Dar seguimiento a compromiso pendiente",
        "calendar_rearrange" => "Reacomodar evento de agenda",
        "payment_reconciliation" => "Conciliar pago o factura",
        _ => "Recordatorio de seguimiento",
    }
}

fn json_bounds(raw: &str) -> Option<(usize, usize)> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if start < end {
        Some((start, end))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_deterministic_uses_human_spanish_label_instead_of_raw_kind() {
        let _env = crate::enclave::ScopedTestDataDir::new().expect("scoped test dir");
        let db = TenantDB::open("t_worker_human_label", "key_worker_human_label_123")
            .expect("open test db");
        let plan = AnticipatoryPrepWorker::plan_deterministic(
            &db,
            "reminder_reschedule",
            &json!({}),
            Local::now(),
        )
        .expect("plan ok");
        let desc = plan.composite_plan["steps"][0]["description"]
            .as_str()
            .unwrap_or("");
        assert!(
            !desc.contains("reminder_reschedule"),
            "description must not expose raw kind: {desc}"
        );
        assert_eq!(desc, "Reprogramar recordatorios pendientes");
    }
}
