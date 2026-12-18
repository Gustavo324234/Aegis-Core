use super::*;
use crate::chronos::anticipatory::readonly_tools::{
    is_readonly_tool, ReadOnlyToolSet, FORBIDDEN_MUTATING_TOOLS, READONLY_TOOL_NAMES,
};
use crate::enclave::ScopedTestDataDir;
use chrono::Duration as ChronoDuration;

fn signal(
    id: i64,
    kind: &str,
    sensor: &str,
    entities: Value,
    summary: &str,
    now: DateTime<Utc>,
) -> SignalRecord {
    SignalRecord {
        id,
        source_sensor: sensor.to_string(),
        signal_kind: kind.to_string(),
        signal_ref: format!("ref:{}", id),
        entities,
        summary_sandboxed: summary.to_string(),
        urgency_hint: "high".to_string(),
        trusted_level0: true,
        observed_at: Some(now),
    }
}

fn test_signal_input(
    dedup: &str,
    kind: &str,
    entities: Value,
    now: DateTime<Utc>,
) -> NewProactiveSignal {
    NewProactiveSignal {
        source_sensor: "whatsapp_inbound".to_string(),
        signal_kind: kind.to_string(),
        signal_ref: format!("ref:{}", dedup),
        entities,
        summary_sandboxed: "¿Podés mañana a las 10?".to_string(),
        urgency_hint: "high".to_string(),
        trusted_level0: false,
        dedup_key: dedup.to_string(),
        observed_at: Some(format_db_datetime(now)),
    }
}

#[test]
fn test_chronos_anticipatory_reactive_debounce_and_wake_coalesces() {
    let cfg = AnticipatoryConfig::default();
    assert_eq!(cfg.debounce, Duration::from_secs(25));
    assert!(cfg.sweep_interval >= Duration::from_secs(600));
    assert!(cfg.sweep_interval <= Duration::from_secs(900));

    let wake = AnticipatoryWakeHandle::new();
    wake.notify_signal("tenant_a");
    wake.notify_signal("tenant_a");
    wake.notify_signal("tenant_b");
    wake.notify_signal("   ");
    let mut pending = wake.take_pending();
    pending.sort();
    assert_eq!(
        pending,
        vec!["tenant_a".to_string(), "tenant_b".to_string()]
    );
    assert!(wake.take_pending().is_empty());
}

#[test]
fn test_proactive_single_flight_prevents_concurrent_tenant_cycles() {
    let inflight = SingleFlight::default();
    let guard = inflight.try_acquire("tenant_a").expect("first acquire");
    assert!(inflight.is_inflight("tenant_a"));
    assert!(inflight.try_acquire("tenant_a").is_none());
    assert!(inflight.try_acquire("tenant_b").is_some());
    drop(guard);
    assert!(!inflight.is_inflight("tenant_a"));
    assert!(inflight.try_acquire("tenant_a").is_some());
}

#[test]
fn test_chronos_anticipatory_correlation_consolidates_bursts() {
    let now = chrono::Utc::now();
    // Ráfaga de la misma persona -> una sola oportunidad con composite_plan.
    let burst = vec![
        signal(
            1,
            "whatsapp_inbound",
            "whatsapp_inbound",
            json!({"person_ids":[7], "sender_name":"Juan"}),
            "¿Podés mañana a las 10?",
            now,
        ),
        signal(
            2,
            "whatsapp_inbound",
            "whatsapp_inbound",
            json!({"person_ids":[7]}),
            "Te confirmo el horario",
            now + ChronoDuration::seconds(30),
        ),
        signal(
            3,
            "payment_detected",
            "android_notification",
            json!({"amount": 4500.0, "merchant":"Cafe"}),
            "Pago 4500",
            now + ChronoDuration::seconds(60),
        ),
        signal(
            4,
            "gmail_anticipation",
            "gmail",
            json!({"amount": 4520.0}),
            "Factura",
            now + ChronoDuration::seconds(90),
        ),
    ];
    let opps = correlate("tenant_a", &burst, now);
    assert_eq!(opps.len(), 2, "burst per person + payment pair");
    let burst_opp = opps
        .iter()
        .find(|o| o.signal_ids.len() == 2 && o.signal_ids.contains(&1))
        .expect("person burst opportunity");
    assert_eq!(burst_opp.signal_ids.len(), 2);
    assert!(burst_opp
        .payload
        .get("composite_plan")
        .and_then(|p| p.get("steps"))
        .and_then(|s| s.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false));

    let payment_opp = opps
        .iter()
        .find(|o| o.kind == "payment_reconciliation")
        .expect("payment reconciliation consolidated");
    assert_eq!(payment_opp.signal_ids.len(), 2);

    // Dedup determinístico: mismo grupo + mismo reloj -> mismo dedup_key.
    let again = correlate("tenant_a", &burst, now);
    let dedup_a: Vec<String> = opps.iter().map(|o| o.dedup_key.clone()).collect();
    let dedup_b: Vec<String> = again.iter().map(|o| o.dedup_key.clone()).collect();
    assert_eq!(dedup_a, dedup_b);
    // Aislamiento de tenant en el dedup_key.
    let other_tenant = correlate("tenant_b", &burst, now);
    assert_ne!(opps[0].dedup_key, other_tenant[0].dedup_key);

    // Cascada de recordatorios vencidos -> un único plan de reprogramación.
    let reminders = vec![
        signal(
            10,
            "reminder_overdue",
            "chronos",
            json!({"reminder_id": 1}),
            "Recordatorio A",
            now,
        ),
        signal(
            11,
            "reminder_overdue",
            "chronos",
            json!({"reminder_id": 2}),
            "Recordatorio B",
            now + ChronoDuration::seconds(10),
        ),
    ];
    let consolidated = correlate("tenant_a", &reminders, now);
    assert_eq!(consolidated.len(), 1);
    assert_eq!(consolidated[0].kind, "reminder_reschedule");
    assert_eq!(consolidated[0].signal_ids.len(), 2);
}

#[test]
fn test_proactive_prep_worker_registry_is_strictly_readonly() {
    let names = worker::AnticipatoryPrepWorker::registered_tool_names();
    assert_eq!(names.len(), READONLY_TOOL_NAMES.len());
    for name in &names {
        assert!(is_readonly_tool(name), "{} must be read-only", name);
    }
    for forbidden in FORBIDDEN_MUTATING_TOOLS {
        assert!(
            !names.iter().any(|n| n == forbidden),
            "forbidden mutating tool '{}' present in worker registry",
            forbidden
        );
    }
    let set = worker::AnticipatoryPrepWorker::registered_tools();
    assert_eq!(set.len(), READONLY_TOOL_NAMES.len());
}

#[test]
fn test_chronos_proactive_worker_plans_composite_and_rejects_write_tools() -> anyhow::Result<()> {
    let _env = ScopedTestDataDir::new()?;
    let db = TenantDB::open("t_worker_plan", "key_worker_plan_123")?;
    let now_local = chrono::Local::now();
    let payload = json!({"person_hint": "Juan", "event_ids": ["evt-1"]});
    let plan = worker::AnticipatoryPrepWorker::plan_deterministic(
        &db,
        "calendar_conflict_imminent",
        &payload,
        now_local,
    )?;
    let steps = plan
        .composite_plan
        .get("steps")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    assert!(steps.len() >= 2);
    assert!(steps
        .iter()
        .any(|s| s.get("action").and_then(|v| v.as_str()) == Some("reschedule_calendar_event")));
    assert!(steps
        .iter()
        .any(|s| s.get("action").and_then(|v| v.as_str()) == Some("send_whatsapp")));
    assert!(plan.tools_used.len() <= 3);
    assert!(!plan.used_llm);

    let mut tools = ReadOnlyToolSet::new();
    let err = tools
        .execute_blocking(&db, "log_expense", &json!({}), now_local)
        .expect_err("write tool must be rejected");
    assert!(err.to_string().contains("allowlist"));
    let err2 = tools
        .execute_blocking(&db, "send_whatsapp", &json!({}), now_local)
        .expect_err("send tool must be rejected");
    assert!(err2.to_string().contains("allowlist"));
    Ok(())
}

#[tokio::test]
async fn test_proactive_worker_zero_budget_returns_deterministic_plan() -> anyhow::Result<()> {
    let _env = ScopedTestDataDir::new()?;
    let opp = json!({
        "kind": "open_loop_followup",
        "title": "Seguimiento",
        "payload": {"person_hint": "Ana", "summary": "Pasar presupuesto"}
    });
    let plan = worker::AnticipatoryPrepWorker::prepare(
        "t_worker_zero",
        "key_worker_zero_123",
        0,
        &opp,
        None,
    )
    .await?
    .ok_or_else(|| anyhow::anyhow!("deterministic plan expected"))?;
    assert!(!plan.used_llm);
    let steps = plan
        .composite_plan
        .get("steps")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    assert!(!steps.is_empty());
    Ok(())
}

#[test]
fn test_chronos_open_loops_extracted_and_due_signal_emitted_once() -> anyhow::Result<()> {
    let _env = ScopedTestDataDir::new()?;
    let db = TenantDB::open("t_open_loops_core", "key_open_loops_core")?;
    // IDLE consolidation extrae hechos + open_loops en la misma pasada JSON.
    let saved = crate::chronos::cascade::persist_consolidated_facts(
        &db,
        r#"{"summary":"ok","facts":[{"category":"rutina","fact":"Toma café a las 8am"}],"open_loops":[{"kind":"user_promised","person_hint":"Martín","topic":"Pasar presupuesto","due_at":"2099-12-10 18:00"},{"kind":"waiting_on_person","person_hint":"Ana","topic":"Confirmar reunión","due_at":"2099-12-11 10:00"}]}"#,
    )?;
    assert_eq!(saved, 1);
    let loops = db.list_open_loops(10)?;
    assert_eq!(loops.len(), 2);

    let now = chrono::Utc::now();
    let near_due = format_db_datetime(now + ChronoDuration::hours(1));
    db.upsert_open_loop(
        "user_promised",
        "Ana",
        "Enviar propuesta",
        Some(&near_due),
        now,
    )?;
    // Also test idempotent upsert of same loop.
    let (_id2, created_again) = db.upsert_open_loop(
        "user_promised",
        "Ana",
        "Enviar propuesta",
        Some(&near_due),
        now,
    )?;
    assert!(!created_again);

    let emitted = open_loops::scan_due_open_loops(&db, now)?;
    assert_eq!(emitted, 1);
    assert_eq!(open_loops::scan_due_open_loops(&db, now)?, 0);
    let pending = db.list_unprocessed_signals(10)?;
    assert!(pending
        .iter()
        .any(|s| s.get("signal_kind").and_then(|v| v.as_str()) == Some("open_loop_due")));
    Ok(())
}

#[tokio::test]
async fn test_chronos_anticipatory_multi_tenant_isolation_and_idempotency() -> anyhow::Result<()> {
    let _env = ScopedTestDataDir::new()?;
    let now = chrono::Utc::now();
    let tenant_a = "t_iso_tenant_a";
    let tenant_b = "t_iso_tenant_b";
    let key_a = "key_iso_a_123";
    let key_b = "key_iso_b_123";

    let db_a = TenantDB::open(tenant_a, key_a)?;
    db_a.record_proactive_signal(&test_signal_input(
        "iso:a:1",
        "whatsapp_inbound",
        json!({"person_ids": [9], "sender_name": "Juan"}),
        now,
    ))?;
    let db_b = TenantDB::open(tenant_b, key_b)?;
    drop(db_a);

    let cfg = AnticipatoryConfig::default();
    let inflight = SingleFlight::default();
    let first =
        run_anticipatory_cycle(tenant_a, key_a, 0, now, &cfg, &inflight, None, None).await?;
    assert!(!first.skipped_single_flight);
    assert!(first.opportunities_created >= 1);

    // Idempotencia: mismo ciclo con mismo reloj no duplica oportunidades.
    let second =
        run_anticipatory_cycle(tenant_a, key_a, 0, now, &cfg, &inflight, None, None).await?;
    assert_eq!(second.opportunities_created, 0);

    let db_a = TenantDB::open(tenant_a, key_a)?;
    let count_a: i64 = db_a.connection().query_row(
        "SELECT COUNT(*) FROM proactive_opportunities WHERE tenant_id = ?1",
        [tenant_a],
        |row| row.get(0),
    )?;
    assert_eq!(count_a, 1, "dedup_key prevents duplicates");
    let pending_a = db_a.list_unprocessed_signals(10)?;
    assert!(
        pending_a.is_empty(),
        "all signals processed including bridge"
    );

    // Aislamiento: Tenant B no tiene oportunidades ni señales del Tenant A.
    let count_b: i64 =
        db_b.connection()
            .query_row("SELECT COUNT(*) FROM proactive_opportunities", [], |row| {
                row.get(0)
            })?;
    assert_eq!(count_b, 0);
    assert!(db_b.list_unprocessed_signals(10)?.is_empty());
    Ok(())
}

#[test]
fn test_standing_orders_hard_boundary_and_prompt_injection_guard() {
    use crate::chronos::anticipatory::standing_orders::{
        evaluate_auto_execution, AutoExecDecision, REVERSIBLE_LOCAL_ACTIONS,
    };
    assert_eq!(REVERSIBLE_LOCAL_ACTIONS.len(), 5);
    for forbidden in [
        "send_whatsapp",
        "send_telegram",
        "create_calendar_event",
        "reschedule_calendar_event",
        "web_action",
        "delete_expense",
    ] {
        assert!(
            crate::chronos::anticipatory::standing_orders::ReversibleLocalAction::from_kind(
                forbidden
            )
            .is_none(),
            "{} must never be Level 3",
            forbidden
        );
    }

    let order = json!({
        "id": 7,
        "name": "Gastos chicos",
        "trigger_kind": "log_expense",
        "mode": "auto_execute_with_undo",
        "enabled": true,
        "conditions": { "max_amount": 50000.0 }
    });
    let payload = json!({ "amount": 4500.0, "category": "comida" });
    let params = json!({ "amount": 4500.0 });

    assert!(matches!(
        evaluate_auto_execution(Some(&order), "log_expense", true, &payload, &params),
        AutoExecDecision::AutoExecute { order_id: 7, .. }
    ));
    // Acción externa/irreversible rechazada aunque exista orden y señal confiable.
    assert_eq!(
        evaluate_auto_execution(Some(&order), "send_whatsapp", true, &payload, &params),
        AutoExecDecision::DegradeToPrepared {
            reason: "irreversible_or_unknown_action"
        }
    );
    // Texto externo no confiable (prompt injection) jamás auto-ejecuta.
    assert_eq!(
        evaluate_auto_execution(Some(&order), "log_expense", false, &payload, &params),
        AutoExecDecision::DegradeToPrepared {
            reason: "untrusted_external_signal"
        }
    );
    // Condición de monto excedida -> confirmación manual.
    let big = json!({ "amount": 90000.0 });
    assert_eq!(
        evaluate_auto_execution(Some(&order), "log_expense", true, &payload, &big),
        AutoExecDecision::DegradeToPrepared {
            reason: "conditions_not_met"
        }
    );
    // Orden en modo always_prepare no auto-ejecuta.
    let mut prepare_only = order.clone();
    prepare_only["mode"] = json!("always_prepare");
    assert_eq!(
        evaluate_auto_execution(Some(&prepare_only), "log_expense", true, &payload, &params),
        AutoExecDecision::DegradeToPrepared {
            reason: "standing_order_requires_confirmation"
        }
    );
    // Sin orden explícita -> prepared.
    assert_eq!(
        evaluate_auto_execution(None, "log_expense", true, &payload, &params),
        AutoExecDecision::DegradeToPrepared {
            reason: "no_standing_order"
        }
    );
}

#[test]
fn test_thresholds_with_safety_floors_and_guardrail_raise() {
    let raw = AnticipatoryThresholds {
        min_ambient_score: 0.0,
        min_contextual_score: 0.0,
        min_push_score: 0.0,
    };
    let safe = raw.with_safety_floors();
    assert!((safe.min_ambient_score - crate::enclave::MIN_AMBIENT_FLOOR).abs() < 1e-9);
    assert!((safe.min_contextual_score - crate::enclave::MIN_CONTEXTUAL_FLOOR).abs() < 1e-9);
    assert!((safe.min_push_score - crate::enclave::MIN_PUSH_FLOOR).abs() < 1e-9);

    let defaults = AnticipatoryThresholds::default().with_safety_floors();
    let raised = defaults.raised_for_guardrail();
    assert!(raised.min_contextual_score >= defaults.min_push_score);
    assert!(raised.min_ambient_score > defaults.min_ambient_score);
    assert!(raised.min_push_score >= defaults.min_push_score);
}

#[tokio::test]
async fn test_standing_order_auto_executes_reversible_with_undo_and_pauses() -> anyhow::Result<()> {
    let _env = ScopedTestDataDir::new()?;
    let tenant = "t_standing_active";
    let key = "key_standing_active_123";
    let now = chrono::Utc::now();
    {
        let db = TenantDB::open(tenant, key)?;
        db.create_standing_order(
            "Gastos chicos",
            "log_expense",
            &json!({ "max_amount": 50000.0 }),
            "auto_execute_with_undo",
            true,
            now,
        )?;
        let mut sig = test_signal_input(
            "standing:a:1",
            "payment_detected",
            json!({ "amount": 4500.0, "person_ids": [7], "category": "comida" }),
            now,
        );
        sig.source_sensor = "android_notification".to_string();
        sig.trusted_level0 = true;
        db.record_proactive_signal(&sig)?;
    }
    let cfg = AnticipatoryConfig::default();
    let inflight = SingleFlight::default();
    let summary = run_anticipatory_cycle(tenant, key, 0, now, &cfg, &inflight, None, None).await?;
    assert_eq!(summary.auto_executed, 1);

    let db = TenantDB::open(tenant, key)?;
    let expense_count: i64 =
        db.connection()
            .query_row("SELECT COUNT(*) FROM expenses", [], |row| row.get(0))?;
    assert_eq!(expense_count, 1, "reversible action executed in TenantDB");
    let undo_count: i64 = db.connection().query_row(
        "SELECT COUNT(*) FROM proactive_undo_log WHERE action_kind = 'log_expense'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(undo_count, 1, "undo entry is mandatory");

    let opp = db
        .list_opportunities_since(0, 10)?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("opportunity expected"))?;
    assert_eq!(
        opp.get("status").and_then(|v| v.as_str()),
        Some("auto_executed")
    );
    let opp_id = opp
        .get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow::anyhow!("opportunity id"))?;

    // Dos undo consecutivos pausan automáticamente la Standing Order.
    assert!(db
        .record_standing_order_undo_for_opportunity(opp_id, now)?
        .is_none());
    let paused = db.record_standing_order_undo_for_opportunity(opp_id, now)?;
    assert!(paused.is_some(), "second undo must pause the order");
    let orders = db.list_standing_orders(true)?;
    assert_eq!(
        orders[0].get("enabled").and_then(|v| v.as_bool()),
        Some(false)
    );
    assert_eq!(
        orders[0].get("paused_reason").and_then(|v| v.as_str()),
        Some("consecutive_undos")
    );
    Ok(())
}

#[tokio::test]
async fn test_anticipatory_mode_shadow_and_off_do_not_execute() -> anyhow::Result<()> {
    let _env = ScopedTestDataDir::new()?;
    let now = chrono::Utc::now();
    let cfg = AnticipatoryConfig::default();
    let inflight = SingleFlight::default();

    // Shadow: correlaciona y registra, pero no auto-ejecuta ni despacha.
    let tenant_s = "t_mode_shadow";
    let key_s = "key_mode_shadow_123";
    {
        let db = TenantDB::open(tenant_s, key_s)?;
        db.set_anticipatory_settings(AnticipatoryMode::Shadow, &AnticipatoryThresholds::default())?;
        db.create_standing_order(
            "Gastos chicos",
            "log_expense",
            &json!({}),
            "auto_execute_with_undo",
            true,
            now,
        )?;
        let mut sig = test_signal_input(
            "shadow:a:1",
            "payment_detected",
            json!({ "amount": 4500.0 }),
            now,
        );
        sig.source_sensor = "android_notification".to_string();
        sig.trusted_level0 = true;
        db.record_proactive_signal(&sig)?;
    }
    let summary_s =
        run_anticipatory_cycle(tenant_s, key_s, 0, now, &cfg, &inflight, None, None).await?;
    assert_eq!(summary_s.opportunities_created, 1);
    assert_eq!(summary_s.auto_executed, 0);
    assert_eq!(summary_s.dispatches, 0);
    let db_s = TenantDB::open(tenant_s, key_s)?;
    let expenses_s: i64 =
        db_s.connection()
            .query_row("SELECT COUNT(*) FROM expenses", [], |row| row.get(0))?;
    assert_eq!(expenses_s, 0);

    // Off: no corre el motor; la señal queda sin procesar.
    let tenant_o = "t_mode_off";
    let key_o = "key_mode_off_123";
    {
        let db = TenantDB::open(tenant_o, key_o)?;
        db.set_anticipatory_settings(AnticipatoryMode::Off, &AnticipatoryThresholds::default())?;
        db.record_proactive_signal(&test_signal_input(
            "off:a:1",
            "payment_detected",
            json!({ "amount": 100.0 }),
            now,
        ))?;
    }
    let summary_o =
        run_anticipatory_cycle(tenant_o, key_o, 0, now, &cfg, &inflight, None, None).await?;
    assert_eq!(summary_o.opportunities_created, 0);
    let db_o = TenantDB::open(tenant_o, key_o)?;
    assert_eq!(db_o.list_unprocessed_signals(10)?.len(), 1);
    Ok(())
}

#[test]
fn test_utility_guardrail_and_contextual_delivery_tracking() -> anyhow::Result<()> {
    let _env = ScopedTestDataDir::new()?;
    let db = TenantDB::open("t_guardrail", "key_guardrail_123")?;
    let now = chrono::Utc::now();

    // Alta tasa de descarte en un kind eleva el umbral.
    assert!(!db.kind_needs_raised_threshold("payment_reconciliation", 14)?);
    for _ in 0..5 {
        db.record_feedback_event("payment_reconciliation", "dismissed", now)?;
    }
    assert!(db.kind_needs_raised_threshold("payment_reconciliation", 14)?);

    // Entrega contextual: se lista una vez y se marca `delivered_chat`.
    let opp = NewOpportunity {
        kind: "open_loop_followup".to_string(),
        title: "Seguimiento de presupuesto".to_string(),
        rationale: "Pasar presupuesto a Martín".to_string(),
        payload: json!({}),
        confidence: 0.9,
        urgency: 0.5,
        impact: 0.5,
        relevance: 0.8,
        fatigue_cost: 0.1,
        score: Some(0.72),
        delivery_tier: "contextual_chat".to_string(),
        not_before: None,
        expires_at: None,
        dedup_key: "ctx:1".to_string(),
        correlation_id: None,
        proposal_id: None,
    };
    let (opp_id, created) = db.create_opportunity(&opp, now)?;
    assert!(created);
    db.transition_opportunity(opp_id, "predicted", "correlated", now)?;
    db.transition_opportunity(opp_id, "prepared", "prep_ready", now)?;
    let pending = db.list_undelivered_contextual_opportunities(10)?;
    assert_eq!(pending.len(), 1);
    assert!(db.mark_opportunity_delivered_via(opp_id, "delivered_chat", now)?);
    assert!(db.list_undelivered_contextual_opportunities(10)?.is_empty());
    Ok(())
}
