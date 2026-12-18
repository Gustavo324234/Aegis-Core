use super::*;

#[test]
fn test_quiet_hours_and_dispatch_plan() {
    assert_eq!(
        evaluate_quiet_hours("23:30", Some("23:00"), Some("08:00")),
        QuietHoursDecision::Active
    );
    assert_eq!(
        evaluate_quiet_hours("07:59", Some("23:00"), Some("08:00")),
        QuietHoursDecision::Active
    );
    assert_eq!(
        evaluate_quiet_hours("08:00", Some("23:00"), Some("08:00")),
        QuietHoursDecision::Inactive
    );
    assert_eq!(
        evaluate_quiet_hours("14:00", Some("23:00"), Some("08:00")),
        QuietHoursDecision::Inactive
    );
    assert_eq!(
        evaluate_quiet_hours("13:30", Some("13:00"), Some("15:00")),
        QuietHoursDecision::Active
    );

    let channels = vec![
        "web".to_string(),
        "telegram".to_string(),
        "whatsapp".to_string(),
        "mobile_push".to_string(),
    ];

    // Normal priority in quiet hours suppresses external channels
    let quiet_normal = decide_dispatch_plan(false, true, "normal", &channels);
    assert!(quiet_normal.channels_to_try.is_empty());

    // Critical priority bypasses quiet hours
    let quiet_critical = decide_dispatch_plan(false, true, "critical", &channels);
    assert_eq!(
        quiet_critical.channels_to_try,
        vec!["telegram", "whatsapp", "mobile_push"]
    );

    // Empty preferred_channels (queue-only mode) tries no external channels
    let empty_plan = decide_dispatch_plan(true, false, "high", &[]);
    assert!(empty_plan.emit_ws);
    assert!(empty_plan.channels_to_try.is_empty());
}

#[test]
fn test_quiet_hours_fail_safe_decision() {
    // Missing config = inactive (no quiet hours).
    assert_eq!(
        evaluate_quiet_hours("10:00", None, None),
        QuietHoursDecision::Inactive
    );
    assert_eq!(
        evaluate_quiet_hours("10:00", Some(""), Some("  ")),
        QuietHoursDecision::Inactive
    );
    // Corrupt config = invalid (caller suppresses external channels).
    assert_eq!(
        evaluate_quiet_hours("10:00", Some("aa:bb"), Some("08:00")),
        QuietHoursDecision::Invalid
    );
    assert_eq!(
        evaluate_quiet_hours("10:00", Some("23:00"), Some("25:00")),
        QuietHoursDecision::Invalid
    );
    assert_eq!(
        evaluate_quiet_hours("nope", Some("23:00"), Some("08:00")),
        QuietHoursDecision::Invalid
    );
}

#[test]
fn test_relay_wake_url_requires_tls_on_public_hosts() {
    assert_eq!(
        derive_relay_push_wake_url("wss://connect.orioncrea.com/ws/connect").as_deref(),
        Some("https://connect.orioncrea.com/push/wake")
    );
    // Cleartext is rejected for public hosts.
    assert!(derive_relay_push_wake_url("ws://connect.orioncrea.com/ws/connect").is_none());
    assert!(derive_relay_push_wake_url("http://example.com/relay").is_none());
    // Cleartext remains allowed only for loopback / private ranges.
    assert_eq!(
        derive_relay_push_wake_url("http://127.0.0.1:8080/relay").as_deref(),
        Some("http://127.0.0.1:8080/push/wake")
    );
    assert_eq!(
        derive_relay_push_wake_url("ws://192.168.1.10/relay").as_deref(),
        Some("http://192.168.1.10/push/wake")
    );
}

#[test]
fn test_retry_backoff_and_status_mapping() {
    let now = DateTime::parse_from_rfc3339("2026-01-01T00:00:00+00:00")
        .expect("valid rfc3339")
        .with_timezone(&Utc);
    let first = next_retry_at(now, 1, 7);
    let parsed = DateTime::parse_from_rfc3339(&first).expect("valid rfc3339");
    assert!(parsed > now);
    // Backoff is capped at one hour plus deterministic jitter.
    let capped = next_retry_at(now, 30, 7);
    let capped_parsed = DateTime::parse_from_rfc3339(&capped).expect("valid rfc3339");
    assert!(capped_parsed <= now + chrono::Duration::seconds(3_600 + 30));

    assert_eq!(status_for_via("ws_live"), "delivered_ui");
    assert_eq!(status_for_via("chat_turn"), "delivered_chat");
    assert_eq!(status_for_via("telegram"), "delivered_channel");
}

#[test]
fn test_zero_knowledge_wake_payload_contains_no_pii() {
    let payload = build_zero_knowledge_wake_payload(&["fcm_tok_1".to_string()], Some(42), "high");
    let obj = payload.as_object();
    assert!(obj.is_some());
    if let Some(map) = obj {
        assert_eq!(map.len(), 4);
        assert_eq!(
            map.get("event").and_then(|v| v.as_str()),
            Some("proactive_sync")
        );
        assert_eq!(map.get("proposal_id").and_then(|v| v.as_i64()), Some(42));
        assert_eq!(map.get("priority").and_then(|v| v.as_str()), Some("high"));
        assert!(!map.contains_key("message_text"));
        assert!(!map.contains_key("title"));
        assert!(!map.contains_key("body"));
        assert!(!map.contains_key("card_payload"));
    }
}
