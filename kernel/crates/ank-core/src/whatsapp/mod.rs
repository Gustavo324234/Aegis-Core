use crate::enclave::TenantDB;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;
use tracing::{info, warn};

mod contacts;
mod inbound;
mod manager;
mod messaging;
mod outbox_delivery;
mod types;

pub use contacts::*;
pub use inbound::*;
pub use manager::*;
pub use messaging::*;
pub use types::*;

const KV_REQUIRE_CONFIRMATION: &str = "wa_require_confirmation";
const KV_RATE_CONFIG: &str = "wa_rate_config";
const KV_PENDING_MESSAGES: &str = "wa_pending_messages";
const KV_SEND_LOG: &str = "wa_send_log";
const KV_CONTACT_ALIASES: &str = "wa_contact_aliases";

const PENDING_TTL_SECS: u64 = 1800; // 30 minutes
const MAX_PENDING_ITEMS: usize = 25;

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn hash_message(to_jid: &str, text: &str) -> String {
    let mut h = Sha256::new();
    h.update(to_jid.as_bytes());
    h.update(b"::");
    h.update(text.trim().to_lowercase().as_bytes());
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_flag_defaults_true_and_toggles() {
        let _env = crate::enclave::ScopedTestDataDir::new().unwrap();
        let db = TenantDB::open("t_wa_conf", "secret_key_123").unwrap();

        assert!(get_require_confirmation(&db));
        set_require_confirmation(&db, false).unwrap();
        assert!(!get_require_confirmation(&db));
        set_require_confirmation(&db, true).unwrap();
        assert!(get_require_confirmation(&db));
    }

    #[test]
    fn pending_queue_and_cancel_roundtrip() {
        let _env = crate::enclave::ScopedTestDataDir::new().unwrap();
        let db = TenantDB::open("t_wa_pending", "secret_key_123").unwrap();

        let item =
            queue_pending_message(&db, "Juan", "5491112345678@s.whatsapp.net", "Juan", "Hola!")
                .unwrap();
        assert!(item.id.starts_with("wa_"));
        assert_eq!(list_pending_messages(&db).len(), 1);

        let removed = cancel_pending_messages(&db, Some(&item.id)).unwrap();
        assert_eq!(removed, 1);
        assert!(list_pending_messages(&db).is_empty());
    }

    #[test]
    fn rate_limiter_blocks_burst_duplicates_and_interval() {
        let _env = crate::enclave::ScopedTestDataDir::new().unwrap();
        let db = TenantDB::open("t_wa_rate", "secret_key_123").unwrap();

        let cfg = WhatsAppRateConfig {
            min_interval_secs: 5,
            max_per_minute: 3,
            max_per_recipient_10m: 3,
            dedup_window_secs: 60,
            ..Default::default()
        };
        let saved = set_rate_config(&db, cfg).unwrap();
        assert_eq!(saved.min_interval_secs, 5);

        let t0 = 1_700_000_000;
        assert!(
            super::messaging::check_rate_limit_at(&db, "54911@s.whatsapp.net", "hola", t0).is_ok()
        );
        super::messaging::record_outbound_send_at(&db, "54911@s.whatsapp.net", "hola", t0).unwrap();

        // 2s later -> blocked by min_interval_secs (5s)
        let err_interval =
            super::messaging::check_rate_limit_at(&db, "54922@s.whatsapp.net", "otro", t0 + 2)
                .unwrap_err();
        assert!(err_interval.contains("esperá"));

        // 10s later, same text to same recipient -> blocked by dedup_window_secs
        let err_dup =
            super::messaging::check_rate_limit_at(&db, "54911@s.whatsapp.net", "hola", t0 + 10)
                .unwrap_err();
        assert!(err_dup.contains("mismo mensaje"));

        // Send 2 more unique messages spaced 6s apart -> hits max_per_minute (3)
        super::messaging::record_outbound_send_at(&db, "54922@s.whatsapp.net", "uno", t0 + 10)
            .unwrap();
        super::messaging::record_outbound_send_at(&db, "54933@s.whatsapp.net", "dos", t0 + 16)
            .unwrap();
        let err_rpm =
            super::messaging::check_rate_limit_at(&db, "54944@s.whatsapp.net", "tres", t0 + 22)
                .unwrap_err();
        assert!(err_rpm.contains("por minuto"));
    }

    #[test]
    fn rate_config_sanitize_enforces_hard_ceilings() {
        let wild = WhatsAppRateConfig {
            min_interval_secs: 0,
            max_per_minute: 9999,
            max_per_hour: 9999,
            max_per_day: 9999,
            max_per_recipient_10m: 9999,
            dedup_window_secs: 0,
        }
        .sanitize();
        assert_eq!(wild.min_interval_secs, 2);
        assert_eq!(wild.max_per_minute, 20);
        assert_eq!(wild.max_per_hour, 120);
        assert_eq!(wild.max_per_day, 400);
        assert_eq!(wild.max_per_recipient_10m, 15);
        assert_eq!(wild.dedup_window_secs, 10);
    }

    #[test]
    fn contact_aliases_save_normalize_and_resolve_roundtrip() {
        let _env = crate::enclave::ScopedTestDataDir::new().unwrap();
        let db = TenantDB::open("t_wa_alias", "secret_key_123").unwrap();

        let saved =
            save_contact_alias(&db, "Ana", "+54 9 11 1234-5678", Some("mi compañera Ana")).unwrap();
        assert_eq!(saved.alias, "Ana");
        assert_eq!(saved.target, "+5491112345678");

        assert_eq!(
            resolve_contact_alias(&db, "ana").unwrap().target,
            "+5491112345678"
        );
        assert_eq!(
            resolve_contact_alias(&db, "mi companera").unwrap().target,
            "+5491112345678"
        );
        assert_eq!(
            resolve_contact_alias(&db, "mi compañera").unwrap().target,
            "+5491112345678"
        );
        assert_eq!(
            resolve_contact_alias(&db, "Ana").unwrap().target,
            "+5491112345678"
        );

        // Updating same alias (different casing/whitespace) overwrites cleanly
        save_contact_alias(&db, "  ANA ", "5491112345678", Some("pareja")).unwrap();
        assert_eq!(list_contact_aliases(&db).len(), 1);
    }

    #[test]
    fn inbound_whatsapp_level0_filters_noise_and_sandboxes_external_text() {
        let _env = crate::enclave::ScopedTestDataDir::new().unwrap();
        let db = TenantDB::open("t_wa_inbound", "secret_key_inbound").unwrap();

        // Short ack discarded at Level 0
        assert_eq!(
            classify_inbound_whatsapp(&db, false, "549111@s.whatsapp.net", "549111", "Juan", "ok")
                .unwrap(),
            InboundWhatsappOutcome::Ignored
        );

        // Group message without mention ignored
        assert_eq!(
            classify_inbound_whatsapp(
                &db,
                true,
                "123@g.us",
                "549111",
                "Juan",
                "Nos vemos mañana a las 10?"
            )
            .unwrap(),
            InboundWhatsappOutcome::Ignored
        );

        // Actionable message from contact creates pending proposal with untrusted delimiters
        let res = classify_inbound_whatsapp(
            &db,
            false,
            "549111@s.whatsapp.net",
            "549111",
            "Juan",
            "Te paso la factura de $15000 para pagar mañana",
        )
        .unwrap();
        match res {
            InboundWhatsappOutcome::ProposalCreated { proposal_id, .. } => {
                let prop = db.get_proposal(proposal_id).unwrap().unwrap();
                assert_eq!(prop["status"], "pending");
                assert!(prop["rationale"]
                    .as_str()
                    .unwrap()
                    .contains("[MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]"));
            }
            other => panic!("Expected ProposalCreated, got {:?}", other),
        }
    }
}
