use super::*;
use anyhow::Context;
use chrono::{Duration, Utc};

fn opportunity_input(kind: &str, dedup: &str) -> NewOpportunity {
    NewOpportunity {
        kind: kind.to_string(),
        title: format!("Oportunidad {}", kind),
        rationale: "test".to_string(),
        payload: serde_json::json!({ "composite_plan": { "steps": [] } }),
        confidence: 0.9,
        urgency: 0.5,
        impact: 0.4,
        relevance: 0.8,
        fatigue_cost: 0.1,
        score: None,
        delivery_tier: "contextual_chat".to_string(),
        not_before: None,
        expires_at: None,
        dedup_key: dedup.to_string(),
        correlation_id: Some("corr-1".to_string()),
        proposal_id: None,
    }
}

fn db() -> anyhow::Result<(ScopedTestDataDir, TenantDB)> {
    let dir = ScopedTestDataDir::new()?;
    let db = TenantDB::open("test_anticipatory", "test_key_anticipatory")?;
    Ok((dir, db))
}

#[test]
fn test_proactive_signal_dedup_and_entities() -> anyhow::Result<()> {
    let (_dir, db) = db()?;
    let signal = NewProactiveSignal {
        source_sensor: "android_notification".to_string(),
        signal_kind: "payment_detected".to_string(),
        signal_ref: "notification:abc123".to_string(),
        entities: serde_json::json!({ "amount": 4500, "person_ids": [7] }),
        summary_sandboxed: "Pago detectado".to_string(),
        urgency_hint: "high".to_string(),
        trusted_level0: true,
        dedup_key: "android:abc123".to_string(),
        observed_at: None,
    };

    let (first_id, created) = db.record_proactive_signal(&signal)?;
    assert!(created);
    let (second_id, created_again) = db.record_proactive_signal(&signal)?;
    assert!(!created_again);
    assert_eq!(first_id, second_id);

    let pending = db.list_unprocessed_signals(10)?;
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0]
            .get("entities")
            .and_then(|v| v.get("amount"))
            .and_then(|v| v.as_i64()),
        Some(4500)
    );

    assert!(db.mark_proactive_signal_processed(first_id, Utc::now())?);
    assert!(db.list_unprocessed_signals(10)?.is_empty());
    Ok(())
}

#[test]
fn test_opportunity_state_machine_audits_and_rejects_illegal() -> anyhow::Result<()> {
    let (_dir, db) = db()?;
    let now = Utc::now();
    let (id, created) = db.create_opportunity(
        &opportunity_input("calendar_conflict", "opp:state-machine"),
        now,
    )?;
    assert!(created);

    db.transition_opportunity(id, "predicted", "correlated", now)?;
    db.transition_opportunity(id, "prepared", "deep_prep", now)?;
    db.transition_opportunity(id, "approved", "user_approved", now)?;
    let executed = db.transition_opportunity(id, "executed", "done", now)?;
    assert_eq!(
        executed.get("status").and_then(|v| v.as_str()),
        Some("executed")
    );

    let illegal = db.transition_opportunity(id, "approved", "retry", now);
    let err = illegal.expect_err("executed must be terminal");
    let typed = err
        .downcast::<OpportunityTransitionError>()
        .expect("typed transition error");
    assert!(matches!(
        typed,
        OpportunityTransitionError::InvalidTransition { .. }
    ));

    let audits: i64 = db.connection().query_row(
        "SELECT COUNT(*) FROM opportunity_transitions WHERE opportunity_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    assert_eq!(audits, 5, "create + 4 legal transitions");
    Ok(())
}

#[test]
fn test_opportunity_expiry_blocks_approval_and_forces_expired() -> anyhow::Result<()> {
    let (_dir, db) = db()?;
    let now = Utc::now();
    let mut input = opportunity_input("reminder_overdue", "opp:expired");
    input.expires_at = Some(format_db_datetime(now - Duration::hours(1)));
    let (id, _) = db.create_opportunity(&input, now)?;

    db.transition_opportunity(id, "predicted", "correlated", now)?;
    db.transition_opportunity(id, "prepared", "deep_prep", now)?;
    let err = db
        .transition_opportunity(id, "approved", "user_approved", now)
        .expect_err("expired opportunity must block approval");
    let typed = err
        .downcast::<OpportunityTransitionError>()
        .expect("typed transition error");
    assert!(matches!(typed, OpportunityTransitionError::Expired { .. }));

    let row = db
        .get_opportunity(id)?
        .context("opportunity should still exist")?;
    assert_eq!(row.get("status").and_then(|v| v.as_str()), Some("expired"));
    Ok(())
}

#[test]
fn test_backfill_is_idempotent_and_preserves_proposal_id() -> anyhow::Result<()> {
    let (_dir, db) = db()?;
    let proposal_id = db.create_proactive_proposal(
        "log_expense",
        "Café",
        "gasto detectado",
        r#"{"amount":10.0,"description":"Café"}"#,
        0.8,
        "chronos",
    )?;

    assert_eq!(db.backfill_opportunities_from_proposals()?, 1);
    assert_eq!(db.backfill_opportunities_from_proposals()?, 0);

    let count: i64 = db.connection().query_row(
        "SELECT COUNT(*) FROM proactive_opportunities WHERE proposal_id = ?1",
        [proposal_id],
        |row| row.get(0),
    )?;
    assert_eq!(count, 1);
    let status: String = db.connection().query_row(
        "SELECT status FROM proactive_opportunities WHERE proposal_id = ?1",
        [proposal_id],
        |row| row.get(0),
    )?;
    assert_eq!(status, "prepared");
    Ok(())
}

#[test]
fn test_undo_log_and_attention_budget() -> anyhow::Result<()> {
    let (_dir, db) = db()?;
    let now = Utc::now();
    let (opp_id, _) = db.create_opportunity(&opportunity_input("log_expense", "opp:undo"), now)?;
    db.transition_opportunity(opp_id, "predicted", "correlated", now)?;
    db.transition_opportunity(opp_id, "auto_executed", "policy", now)?;

    let undo_id = db.create_undo_entry(
        &NewUndoEntry {
            opportunity_id: Some(opp_id),
            action_kind: "log_expense".to_string(),
            target_table: "expenses".to_string(),
            target_record_id: "42".to_string(),
            reverse_op: serde_json::json!({ "op": "delete_expense", "expense_id": 42 }),
            expires_at: None,
        },
        now,
    )?;
    let entry = db.get_undo_entry(undo_id)?.context("undo entry")?;
    assert_eq!(
        entry.get("status").and_then(|v| v.as_str()),
        Some("available")
    );
    assert!(db.mark_undo_status(undo_id, "undone", now)?);
    let undone = db.transition_opportunity(opp_id, "undone", "user_undo", now)?;
    assert_eq!(
        undone.get("status").and_then(|v| v.as_str()),
        Some("undone")
    );
    assert_eq!(
        db.get_undo_entry(undo_id)?
            .and_then(|v| v.get("status").cloned())
            .and_then(|v| v.as_str().map(|s| s.to_string())),
        Some("undone".to_string())
    );

    let day = format_db_date(now);
    assert_eq!(db.bump_attention_budget("active_push", &day, 1)?, 1);
    assert_eq!(db.bump_attention_budget("active_push", &day, 2)?, 3);
    assert_eq!(db.get_attention_usage("active_push", &day)?, 3);
    Ok(())
}

#[test]
fn test_purge_removes_stale_records_but_keeps_active_ones() -> anyhow::Result<()> {
    let (_dir, db) = db()?;
    let now = Utc::now();
    let old = format_db_datetime(now - Duration::days(30));

    let (stale_signal, _) = db.record_proactive_signal(&NewProactiveSignal {
        source_sensor: "chronos".to_string(),
        signal_kind: "calendar_conflict".to_string(),
        signal_ref: "evt:1".to_string(),
        entities: serde_json::json!({}),
        summary_sandboxed: "viejo".to_string(),
        urgency_hint: "normal".to_string(),
        trusted_level0: false,
        dedup_key: "sig:stale".to_string(),
        observed_at: Some(old.clone()),
    })?;
    db.mark_proactive_signal_processed(stale_signal, now)?;

    let (stale_opp, _) =
        db.create_opportunity(&opportunity_input("calendar_conflict", "opp:stale"), now)?;
    db.transition_opportunity(stale_opp, "predicted", "old", now)?;
    db.transition_opportunity(stale_opp, "dismissed", "old", now)?;
    db.connection().execute(
        "UPDATE proactive_opportunities SET updated_at = ?1 WHERE id = ?2",
        rusqlite::params![old, stale_opp],
    )?;

    let stale_undo = db.create_undo_entry(
        &NewUndoEntry {
            opportunity_id: None,
            action_kind: "log_expense".to_string(),
            target_table: "expenses".to_string(),
            target_record_id: "1".to_string(),
            reverse_op: serde_json::json!({ "op": "delete_expense", "expense_id": 1 }),
            expires_at: Some(format_db_datetime(now - Duration::days(1))),
        },
        now,
    )?;

    let (active_opp, _) =
        db.create_opportunity(&opportunity_input("pre_meeting_prep", "opp:active"), now)?;
    let active_undo = db.create_undo_entry(
        &NewUndoEntry {
            opportunity_id: Some(active_opp),
            action_kind: "create_reminder".to_string(),
            target_table: "reminders".to_string(),
            target_record_id: "9".to_string(),
            reverse_op: serde_json::json!({ "op": "delete_reminder", "reminder_id": 9 }),
            expires_at: None,
        },
        now,
    )?;

    let stats = db.purge_stale_anticipatory_records(now, 7)?;
    assert_eq!(stats.signals, 1);
    assert_eq!(stats.opportunities, 1);
    assert_eq!(stats.undo_entries, 1);
    assert!(db.get_undo_entry(stale_undo)?.is_none());
    assert!(db.get_undo_entry(active_undo)?.is_some());
    assert!(db.get_opportunity(stale_opp)?.is_none());
    assert!(db.get_opportunity(active_opp)?.is_some());
    Ok(())
}

#[test]
fn test_score_and_transition_table_helpers() {
    let score = compute_opportunity_score(1.0, 1.0, 1.0, 1.0, 0.0);
    assert!((score - 1.0).abs() < 1e-9);
    let penalized = compute_opportunity_score(1.0, 1.0, 1.0, 1.0, 1.0);
    assert!((penalized - 0.8).abs() < 1e-9);

    assert!(can_transition("observing", "predicted"));
    assert!(!can_transition("observing", "approved"));
    assert!(!can_transition("executed", "prepared"));
    assert!(can_transition("auto_executed", "undone"));
    assert!(can_transition("executed", "undone"));
    assert!(!can_transition("undone", "executed"));
    assert!(is_terminal_status("expired"));
    assert!(!is_terminal_status("prepared"));
}
