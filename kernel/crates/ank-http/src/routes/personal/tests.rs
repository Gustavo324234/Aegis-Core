use super::mobile_ingest::{process_mobile_notification_db, MobileNotificationRequest};
use super::proactive::sanitize_channels;
use ank_core::enclave::TenantDB;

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
