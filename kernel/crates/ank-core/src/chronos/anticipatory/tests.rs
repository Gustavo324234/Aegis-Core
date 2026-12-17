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
