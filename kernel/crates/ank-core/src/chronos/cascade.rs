use crate::chal::CognitiveHAL;
use crate::chronos::lookahead::CandidateSignal;
use crate::enclave::{AnticipatoryMode, AnticipatoryThresholds, TenantDB};
use crate::pcb::PCB;
use crate::proactive_outbox::ProactiveOutboxRouter;
use crate::scheduler::ModelPreference;
use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_stream::StreamExt;
use tracing::info;

#[derive(Debug, Deserialize)]
pub struct TriageDecision {
    pub action: String, // "ignore" | "simple_card" | "deep_prep"
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub summary: String,
}

pub fn daily_budget_kv_key() -> String {
    format!(
        "chronos_llm_calls_{}",
        chrono::Local::now().format("%Y-%m-%d")
    )
}

/// Checks if `calls_today < daily_budget` and increments the counter atomically.
pub fn try_consume_daily_llm_budget(db: &TenantDB, daily_budget: u32) -> Result<bool> {
    if daily_budget == 0 {
        return Ok(false);
    }
    let key = daily_budget_kv_key();
    let current = db
        .get_kv(&key)?
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    if current >= daily_budget {
        return Ok(false);
    }
    db.set_kv(&key, &(current + 1).to_string())?;
    Ok(true)
}

/// Computes the confidence threshold for a `(kind, source_sensor)` pair.
pub fn confidence_threshold_for_feedback(approved_count: i64, dismissed_count: i64) -> f64 {
    if dismissed_count >= 5 && approved_count == 0 {
        0.95
    } else {
        0.70
    }
}

/// CORE-471: umbrales configurables por tenant con pisos de seguridad.
pub fn confidence_threshold_with_config(
    approved_count: i64,
    dismissed_count: i64,
    thresholds: &AnticipatoryThresholds,
) -> f64 {
    let safe = thresholds.with_safety_floors();
    if dismissed_count >= 5 && approved_count == 0 {
        safe.min_push_score
    } else {
        safe.min_contextual_score
    }
}

pub fn parse_triage_json(raw: &str) -> Option<TriageDecision> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if start >= end {
        return None;
    }
    serde_json::from_str::<TriageDecision>(&raw[start..=end]).ok()
}

/// Runs Level 1 (economic triage) and optionally Level 2 (deep prep, priority 1)
/// for a candidate signal, strictly respecting `daily_llm_budget`.
pub async fn evaluate_signal_cascade(
    tenant_id: &str,
    session_key: &str,
    daily_budget: u32,
    signal: CandidateSignal,
    hal: &Arc<CognitiveHAL>,
    outbox: &Arc<ProactiveOutboxRouter>,
) -> Result<()> {
    let tid = tenant_id.to_string();
    let sk = session_key.to_string();
    let kind_clone = signal.kind.clone();
    let sensor_clone = signal.source_sensor.clone();

    let (mode, threshold, allowed) = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
        let settings = db.get_anticipatory_settings()?;
        let (approved, dismissed) = db.get_proactive_feedback(&kind_clone, &sensor_clone)?;
        let threshold = confidence_threshold_with_config(approved, dismissed, &settings.thresholds);
        let allowed = settings.mode != AnticipatoryMode::Off
            && try_consume_daily_llm_budget(db, daily_budget)?;
        Ok((settings.mode, threshold, allowed))
    })
    .await?;

    if !allowed {
        info!(
            tenant = %tenant_id,
            daily_budget,
            "Chronos daily_llm_budget exhausted; skipping Level 1/2 cascade until tomorrow"
        );
        return Ok(());
    }

    let triage_prompt = format!(
        "Evaluá esta señal proactiva para el usuario y respondé SOLO con JSON válido:\n\
         {{\"action\": \"ignore\" | \"simple_card\" | \"deep_prep\", \"confidence\": 0.0..1.0, \"summary\": \"...\"}}\n\n\
         SEÑAL ({}): {}\n{}",
        signal.source_sensor, signal.title, signal.summary
    );
    let mut pcb = PCB::new("ChronosTriage".to_string(), 1, triage_prompt);
    pcb.tenant_id = Some(tenant_id.to_string());
    pcb.session_key = Some(session_key.to_string());
    pcb.model_pref = ModelPreference::LocalOnly;

    let shared_pcb = Arc::new(RwLock::new(pcb));
    let mut stream = hal.clone().route_and_execute(shared_pcb, None).await?;
    let mut raw_resp = String::new();
    while let Some(chunk) = stream.next().await {
        if let Ok(text) = chunk {
            raw_resp.push_str(&text);
        }
    }

    let Some(decision) = parse_triage_json(&raw_resp) else {
        return Ok(());
    };
    if decision.action == "ignore" || decision.confidence < threshold {
        return Ok(());
    }

    let mut final_summary = if decision.summary.trim().is_empty() {
        signal.title.clone()
    } else {
        decision.summary.trim().to_string()
    };

    if decision.action == "deep_prep" {
        let can_deep = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            try_consume_daily_llm_budget(db, daily_budget)
        })
        .await?;
        if can_deep {
            let prep_prompt = format!(
                "Prepará un borrador breve, claro y accionable para el usuario sobre:\n{}\n{}\n\
                 Devolvé texto conciso listo para mostrar en una tarjeta proactiva.",
                signal.title, signal.summary
            );
            let mut deep_pcb = PCB::new("ChronosDeepPrep".to_string(), 1, prep_prompt);
            deep_pcb.tenant_id = Some(tenant_id.to_string());
            deep_pcb.session_key = Some(session_key.to_string());
            deep_pcb.model_pref = ModelPreference::HybridSmart;
            let shared_deep = Arc::new(RwLock::new(deep_pcb));
            if let Ok(mut deep_stream) = hal.clone().route_and_execute(shared_deep, None).await {
                let mut deep_out = String::new();
                while let Some(chunk) = deep_stream.next().await {
                    if let Ok(text) = chunk {
                        deep_out.push_str(&text);
                    }
                }
                if !deep_out.trim().is_empty() {
                    final_summary = deep_out.trim().to_string();
                }
            }
        } else {
            info!(
                tenant = %tenant_id,
                daily_budget,
                "Chronos daily_llm_budget exhausted before Level 2 deep_prep"
            );
        }
    }

    let title_clone = signal.title.clone();
    let summary_clone = final_summary.clone();
    let payload_clone = signal.payload.clone();
    let kind_clone = signal.kind.clone();
    let sensor_clone = signal.source_sensor.clone();
    let conf = decision.confidence;

    let prop_id = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
        db.create_proactive_proposal(
            &kind_clone,
            &title_clone,
            &summary_clone,
            &payload_clone.to_string(),
            conf,
            &sensor_clone,
        )
    })
    .await?;

    // CORE-471: en modo shadow se registra la propuesta pero no se despacha.
    if mode == AnticipatoryMode::Active {
        let msg = format!("{}: {}", signal.title, final_summary);
        let _ = outbox
            .dispatch(
                tenant_id,
                session_key,
                Some(prop_id),
                &msg,
                "normal",
                Some(json!({
                    "id": prop_id,
                    "kind": signal.kind,
                    "title": signal.title,
                    "rationale": final_summary,
                })),
            )
            .await;
    }

    Ok(())
}

/// Persists extracted JSON facts from `ChronosConsolidator` output into `TenantDB`.
pub fn persist_consolidated_facts(db: &TenantDB, raw_llm_output: &str) -> Result<usize> {
    let Some(start) = raw_llm_output.find('{') else {
        return Ok(0);
    };
    let Some(end) = raw_llm_output.rfind('}') else {
        return Ok(0);
    };
    if start >= end {
        return Ok(0);
    }
    let Ok(parsed) = serde_json::from_str::<Value>(&raw_llm_output[start..=end]) else {
        return Ok(0);
    };
    let mut saved = 0usize;
    if let Some(facts) = parsed.get("facts").and_then(|v| v.as_array()) {
        for item in facts {
            let cat = item
                .get("category")
                .and_then(|v| v.as_str())
                .unwrap_or("general")
                .trim();
            let fact = item
                .get("fact")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !fact.is_empty() && db.add_personal_fact(cat, fact, "chronos")? {
                saved += 1;
            }
        }
    }
    // CORE-470: Open Loops en la misma pasada IDLE (0 llamadas LLM extra).
    if let Some(loops) = parsed.get("open_loops").and_then(|v| v.as_array()) {
        let now = chrono::Utc::now();
        for item in loops {
            let kind = item
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("user_promised");
            let person = item
                .get("person_hint")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let topic = item.get("topic").and_then(|v| v.as_str()).unwrap_or("");
            let due_at = item.get("due_at").and_then(|v| v.as_str());
            let _ = db.upsert_open_loop(kind, person, topic, due_at, now);
        }
    }
    Ok(saved)
}
