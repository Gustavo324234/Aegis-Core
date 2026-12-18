use super::mobile_ingest::{process_mobile_notification_db, MobileNotificationRequest};
use super::proactive::sanitize_channels;
use super::proactive_standing_orders::{
    composite_plan_from_payload, radar_action_item, radar_resolved_item, standing_orders_summary,
};
use ank_core::enclave::TenantDB;
use serde_json::json;

#[test]
fn test_sanitize_channels_allows_empty_for_queue_only_mode() {
    let channels = sanitize_channels(vec![]).expect("empty channel list should be allowed");
    assert!(channels.is_empty());

    let whitespace_only =
        sanitize_channels(vec!["  ".to_string()]).expect("whitespace-only normalizes to empty");
    assert!(whitespace_only.is_empty());

    let deduped = sanitize_channels(vec![
        "Web".to_string(),
        "telegram".to_string(),
        "web".to_string(),
    ])
    .expect("valid channels should normalize and deduplicate");
    assert_eq!(deduped, vec!["web", "telegram"]);
}

#[test]
fn test_mobile_notification_dedup_and_expense_proposal() {
    let dir = std::env::temp_dir().join(format!("aegis_mob_notif_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::env::set_var("AEGIS_DATA_DIR", &dir);
    let db = TenantDB::open("test_mob_notif", "test_key_mob").unwrap();

    let req = MobileNotificationRequest {
        package_name: "com.mercadopago.wallet".to_string(),
        app_label: "Mercado Pago".to_string(),
        title: "Pagaste $4500 en Supermercado".to_string(),
        body: "Compra aprobada".to_string(),
        posted_at_ms: 1733300000000,
        dedup_key: "com.mercadopago.wallet:101:1733300000000".to_string(),
    };

    let first = process_mobile_notification_db(&db, &req, 1_733_300_000).unwrap();
    assert!(first.is_some());

    // Duplicate within 24h returns None
    let dup = process_mobile_notification_db(&db, &req, 1_733_300_100).unwrap();
    assert!(dup.is_none());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn test_radar_action_item_extracts_composite_plan_and_sources() {
    let opp = json!({
        "id": 7,
        "kind": "composite_plan",
        "title": "Choque de agenda",
        "rationale": "Hueco libre 11:30",
        "status": "prepared",
        "score": 0.82,
        "delivery_tier": "active_push",
        "expires_at": "2999-01-01 10:00:00",
        "proposal_id": 12,
        "correlation_id": "corr-1",
        "payload": {
            "composite_plan": { "steps": [
                { "kind": "reschedule_calendar_event", "payload": { "start": "11:30" } },
                { "kind": "send_whatsapp", "payload": { "text": "Nos vemos 11:30" } }
            ] }
        }
    });
    let now = chrono::Utc::now();
    let item = radar_action_item(&opp, now);
    assert_eq!(item["proposal_id"], 12);
    assert_eq!(item["composite_plan"]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(item["sources"][0], "corr-1");
    assert_eq!(item["expired"], false);

    let expired = json!({
        "id": 8,
        "kind": "send_whatsapp",
        "title": "Vieja",
        "status": "prepared",
        "expires_at": "2000-01-01 00:00:00",
        "payload": { "steps": [{ "kind": "send_whatsapp" }] }
    });
    let expired_item = radar_action_item(&expired, now);
    assert_eq!(expired_item["expired"], true);
    assert!(expired_item["composite_plan"]["steps"].is_array());
    assert!(composite_plan_from_payload(&json!({})).is_none());
}

#[test]
fn test_radar_resolved_item_reports_reversibility() {
    let opp = json!({
        "id": 3,
        "kind": "log_expense",
        "title": "Gasto registrado",
        "status": "auto_executed",
        "undo_id": 9,
        "updated_at": "2026-12-18 10:00:00"
    });
    let undo = json!({ "status": "available", "expires_at": "2026-12-19 10:00:00" });
    let available = radar_resolved_item(&opp, Some(&undo));
    assert_eq!(available["reversible"], true);
    assert_eq!(available["undo_status"], "available");
    assert_eq!(available["undo_expires_at"], "2026-12-19 10:00:00");

    let undone = json!({ "status": "undone", "expires_at": "2026-12-19 10:00:00" });
    let not_reversible = radar_resolved_item(&opp, Some(&undone));
    assert_eq!(not_reversible["reversible"], false);
    assert_eq!(not_reversible["undo_status"], "undone");

    let missing = radar_resolved_item(&opp, None);
    assert_eq!(missing["undo_status"], "none");
    assert_eq!(missing["reversible"], false);
}

#[test]
fn test_standing_orders_summary_counts_paused_by_undo() {
    let orders = vec![
        json!({ "id": 1, "name": "Gastos", "enabled": true }),
        json!({ "id": 2, "name": "Briefing", "enabled": false, "paused_reason": "consecutive_undos" }),
        json!({ "id": 3, "name": "Manual", "enabled": false }),
    ];
    let summary = standing_orders_summary(&orders);
    assert_eq!(summary["total_count"], 3);
    assert_eq!(summary["active_count"], 1);
    assert_eq!(summary["paused_count"], 1);
    assert_eq!(summary["paused_by_undo"], true);
    assert_eq!(summary["paused_orders"][0]["id"], 2);

    let clean = standing_orders_summary(&[json!({ "id": 1, "enabled": true })]);
    assert_eq!(clean["paused_by_undo"], false);
}
