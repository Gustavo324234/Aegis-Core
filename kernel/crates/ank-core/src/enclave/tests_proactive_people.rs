#[cfg(test)]
mod tests {
    use super::super::people_parsing::extract_relationship;
    use super::super::tests::ScopedTestDataDir;
    use super::super::*;
    use anyhow::Context;

    // ── CORE-420: Directorio de Personas Unificado ──────────────────────

    #[test]
    fn test_people_normalization_helpers() {
        assert_eq!(normalize_birthday("5/3"), Some("--03-05".to_string()));
        assert_eq!(normalize_birthday("05-03"), Some("--03-05".to_string()));
        assert_eq!(
            normalize_birthday("05/03/2015"),
            Some("2015-03-05".to_string())
        );
        assert_eq!(
            normalize_birthday("5 de marzo"),
            Some("--03-05".to_string())
        );
        assert_eq!(normalize_birthday("marzo 5"), Some("--03-05".to_string()));
        assert_eq!(normalize_birthday("no es una fecha"), None);
        assert_eq!(
            normalize_phone_e164("+54 9 11 1234-5678"),
            Some("+5491112345678".to_string())
        );
        assert_eq!(
            normalize_phone_e164("5491112345678@s.whatsapp.net"),
            Some("+5491112345678".to_string())
        );
        assert_eq!(normalize_phone_e164("123"), None);
        assert_eq!(
            extract_relationship("la fecha de nacimiento de mi hija"),
            Some("hija".to_string())
        );
    }

    #[test]
    fn test_people_upsert_merge_and_directory_block() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_people_merge_user", "test_people_key_1")?;

        let fields = serde_json::json!({
            "birthday": "5/3",
            "phone": "+54 9 11 1234-5678"
        });
        let ana = db.upsert_person(
            "Ana",
            Some("hija"),
            &["Anita".to_string()],
            &fields,
            Some("le gusta el té"),
            None,
            "chat",
        )?;
        assert_eq!(ana.relationship.as_deref(), Some("hija"));
        assert_eq!(
            ana.fields.get("birthday").map(String::as_str),
            Some("--03-05")
        );
        assert_eq!(
            ana.fields.get("phone").map(String::as_str),
            Some("+5491112345678")
        );
        assert!(ana.aliases.iter().any(|a| a == "mi hija"));

        // Reingreso por vínculo: fusiona, no crea otra ficha.
        let merged = db.upsert_person(
            "Ana María",
            None,
            &[],
            &serde_json::json!({ "phone": "+54 9 11 9999-8888" }),
            None,
            Some("mi hija"),
            "chat",
        )?;
        assert_eq!(merged.id, ana.id);
        assert_eq!(merged.canonical_name, "Ana María");
        assert_eq!(db.list_people()?.len(), 1);

        let by_alias = db.get_person("Anita")?.expect("alias must resolve");
        assert_eq!(by_alias.id, ana.id);
        let updated = db
            .set_person_field("mi hija", "birthday", "06/07", "chat")?
            .expect("field update must return the person");
        assert_eq!(
            updated.fields.get("birthday").map(String::as_str),
            Some("--07-06")
        );

        // >8 notas léxicas: el bloque del directorio va ANTES del top-8 y trae el cumple.
        for i in 0..10 {
            db.add_personal_fact("general", &format!("Nota Ana número {}", i), "chat")?;
        }
        let block = db.build_contextual_personal_memory_block("¿cuándo cumple mi hija?")?;
        assert!(block.contains("[DIRECTORIO DE PERSONAS]"));
        assert!(block.contains("cumple: --07-06"));
        assert!(
            block.find("[DIRECTORIO DE PERSONAS]").unwrap()
                < block.find("[MEMORIA A LARGO PLAZO DEL USUARIO]").unwrap()
        );

        // Borrado explícito no elimina las notas originales.
        let facts_before = db.get_personal_facts(50)?.len();
        assert!(db.delete_person("Anita")?);
        assert_eq!(db.list_people()?.len(), 0);
        assert_eq!(db.get_personal_facts(50)?.len(), facts_before);
        Ok(())
    }

    #[test]
    fn test_people_ambiguous_resolution_never_guesses() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_people_ambiguous_user", "test_people_key_2")?;
        // Dos fichas con el MISMO nombre peroalias distintos: cada alta se
        // fuerza por un merge_by único para que la fusión automática por
        // nombre no las una. La resolución por nombre debe ser ambigua.
        db.upsert_person(
            "Ana",
            Some("hija"),
            &["Hija Principal".to_string()],
            &serde_json::json!({}),
            None,
            Some("Hija Principal"),
            "chat",
        )?;
        db.upsert_person(
            "Ana",
            Some("amiga"),
            &["Amiga Principal".to_string()],
            &serde_json::json!({}),
            None,
            Some("Amiga Principal"),
            "chat",
        )?;

        match db.resolve_person("Ana")? {
            PersonResolution::Ambiguous(ids) => assert_eq!(ids.len(), 2),
            other => panic!("expected ambiguous resolution, got {:?}", other),
        }
        let err = db
            .upsert_person(
                "Ana",
                None,
                &[],
                &serde_json::json!({}),
                None,
                Some("Ana"),
                "chat",
            )
            .expect_err("ambiguous upsert must fail instead of guessing");
        assert!(err.to_string().contains("Decime cuál"));
        Ok(())
    }

    #[test]
    fn test_people_backfill_is_non_destructive_and_idempotent() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_people_backfill_user", "test_people_key_3")?;

        let aliases = serde_json::json!([{
            "alias": "Guada",
            "target": "+54 9 11 2222-3333",
            "note": "mi pareja",
            "updated_at_epoch": 1
        }]);
        db.set_kv("wa_contact_aliases", &aliases.to_string())?;
        db.add_personal_fact(
            "familia",
            "Mi hija Ana: cumple 5/3, teléfono +54 9 11 1234-5678",
            "chat",
        )?;
        let facts_before = db.get_personal_facts(50)?.len();

        let migrated = db.backfill_people_from_existing_data_with_force(true)?;
        assert!(
            migrated >= 2,
            "expected WA alias + family fact migration, got {}",
            migrated
        );

        let ana = db.get_person("Ana")?.expect("Ana should be migrated");
        assert_eq!(ana.relationship.as_deref(), Some("hija"));
        assert_eq!(
            ana.fields.get("birthday").map(String::as_str),
            Some("--03-05")
        );
        assert_eq!(
            ana.fields.get("phone").map(String::as_str),
            Some("+5491112345678")
        );
        assert!(ana
            .linked_facts
            .iter()
            .any(|f| f["fact"].as_str().unwrap_or("").contains("Mi hija Ana")));

        let guada = db
            .get_person("Guada")?
            .expect("WA alias should be migrated");
        assert_eq!(guada.relationship.as_deref(), Some("pareja"));
        assert_eq!(
            guada.fields.get("phone").map(String::as_str),
            Some("+5491122223333")
        );
        assert_eq!(guada.source, "migrated");

        assert_eq!(
            db.backfill_people_from_existing_data()?,
            0,
            "marker must make backfill idempotent"
        );
        assert_eq!(
            db.get_personal_facts(50)?.len(),
            facts_before,
            "original facts must survive"
        );
        assert!(
            db.get_kv("wa_contact_aliases")?.is_some(),
            "original aliases must survive"
        );
        Ok(())
    }

    // ── CORE-440: propuestas proactivas, outbox, watchers y bóveda ──────────

    #[test]
    fn test_proactive_proposals_outbox_and_feedback() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_proactive_user", "test_key_proactive")?;

        let proposal_id = db.create_proactive_proposal(
            "log_expense",
            "Café en el centro",
            "Detecté un gasto recurrente sin registrar",
            r#"{"amount":12.5,"description":"Café","category":"gastos"}"#,
            0.92,
            "chronos",
        )?;
        assert!(proposal_id > 0);
        assert_eq!(db.list_pending_proposals(10)?.len(), 1);

        let outbox_id = db.enqueue_proactive_outbox(
            Some(proposal_id),
            "Registré un gasto de 12.5 en café",
            "normal",
        )?;
        assert!(outbox_id > 0);
        assert_eq!(db.list_queued_outbox(10)?.len(), 1);

        let resolved = db
            .resolve_proposal(proposal_id, "approved", None)?
            .context("proposal should resolve")?;
        assert_eq!(
            resolved.get("status").and_then(|v| v.as_str()),
            Some("approved")
        );
        assert!(db.list_pending_proposals(10)?.is_empty());

        assert_eq!(
            db.mark_outbox_delivered_for_proposal(proposal_id, "ui_approve")?,
            1
        );
        assert!(db.list_queued_outbox(10)?.is_empty());
        let delivered_via: String = db.connection().query_row(
            "SELECT delivered_via FROM proactive_outbox WHERE id = ?1",
            [outbox_id],
            |row| row.get(0),
        )?;
        assert_eq!(delivered_via, "ui_approve");

        let approved_count: i64 = db.connection().query_row(
            "SELECT approved_count FROM proactive_feedback WHERE kind = 'log_expense'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(approved_count, 1);

        let dismissed_id = db.create_proactive_proposal(
            "create_reminder",
            "Llamar al dentista",
            "",
            r#"{"remind_at":"2026-12-05 10:00","description":"Llamar"}"#,
            0.7,
            "chronos",
        )?;
        db.resolve_proposal(dismissed_id, "dismissed", None)?;
        let dismissed_count: i64 = db.connection().query_row(
            "SELECT dismissed_count FROM proactive_feedback WHERE kind = 'create_reminder'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(dismissed_count, 1);

        Ok(())
    }

    #[test]
    fn test_proactive_snooze_and_expiry_filtering() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_proactive_time_user", "test_key_time")?;

        let id = db.create_proactive_proposal(
            "create_reminder",
            "Reunión",
            "",
            r#"{"remind_at":"2026-12-05 10:00"}"#,
            0.8,
            "chronos",
        )?;
        let future = (chrono::Utc::now() + chrono::Duration::hours(1))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        db.resolve_proposal(id, "pending", Some(&future))?;
        assert!(
            db.list_pending_proposals(10)?.is_empty(),
            "future snooze must hide the card"
        );

        let past = (chrono::Utc::now() - chrono::Duration::minutes(1))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        db.resolve_proposal(id, "pending", Some(&past))?;
        assert_eq!(
            db.list_pending_proposals(10)?.len(),
            1,
            "elapsed snooze must reappear"
        );

        db.connection().execute(
            "UPDATE proactive_proposals SET expires_at = datetime('now', '-1 hour') WHERE id = ?1",
            [id],
        )?;
        assert!(
            db.list_pending_proposals(10)?.is_empty(),
            "expired proposal must be filtered out"
        );
        Ok(())
    }

    #[test]
    fn test_web_watchers_and_domain_policies() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_watcher_user", "test_key_watcher")?;

        let watcher_id = db.create_web_watcher(
            "Precio vuelo",
            "https://example.com/flights",
            "avisame si baja de 500",
            60,
        )?;
        assert!(watcher_id > 0);
        let watchers = db.list_web_watchers(10)?;
        assert_eq!(watchers.len(), 1);
        assert_eq!(
            watchers[0].get("status").and_then(|v| v.as_str()),
            Some("active")
        );

        assert!(db.update_web_watcher_check(watcher_id, Some("abc123"), Some("sin cambios"))?);
        let watcher = &db.list_web_watchers(10)?[0];
        assert_eq!(
            watcher.get("last_content_hash").and_then(|v| v.as_str()),
            Some("abc123")
        );
        assert!(db.set_web_watcher_status(watcher_id, "paused")?);
        assert!(db.delete_web_watcher(watcher_id)?);
        assert!(db.list_web_watchers(10)?.is_empty());

        db.set_browser_domain_policy("Example.com", "trusted")?;
        assert_eq!(
            db.get_browser_domain_policy("example.com")?.as_deref(),
            Some("trusted_non_financial")
        );
        db.set_browser_domain_policy("bank.example.com", "restricted")?;
        assert_eq!(
            db.get_browser_domain_policy("bank.example.com")?.as_deref(),
            Some("ask_always")
        );
        db.set_browser_domain_policy("docs.example.com", "ask_always")?;
        assert_eq!(
            db.get_browser_domain_policy("docs.example.com")?.as_deref(),
            Some("ask_always")
        );
        let policies = db.list_browser_domain_policies()?;
        assert_eq!(policies.len(), 3);
        assert_eq!(
            policies[0].get("domain").and_then(|v| v.as_str()),
            Some("bank.example.com")
        );
        Ok(())
    }

    #[test]
    fn test_site_credentials_are_encrypted_and_never_listed_plaintext() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_vault_user", "test_key_vault")?;

        db.upsert_site_credential("Example.com", "alice", "super-secret-password")?;
        let (username, secret) = db
            .get_site_credential_secret("example.com")?
            .context("credential should exist")?;
        assert_eq!(username, "alice");
        assert_eq!(secret, "super-secret-password");

        let listing = db.list_site_credentials()?;
        assert_eq!(listing.len(), 1);
        let entry = &listing[0];
        assert_eq!(
            entry.get("domain").and_then(|v| v.as_str()),
            Some("example.com")
        );
        assert_eq!(
            entry.get("username").and_then(|v| v.as_str()),
            Some("alice")
        );
        let serialized = serde_json::to_string(entry)?;
        assert!(!serialized.contains("super-secret-password"));
        assert!(!serialized.contains("secret_b64"));
        assert!(!serialized.contains("nonce_b64"));

        let raw_ciphertext: String = db.connection().query_row(
            "SELECT secret_b64 FROM site_credentials WHERE domain = 'example.com'",
            [],
            |row| row.get(0),
        )?;
        assert_ne!(raw_ciphertext, "super-secret-password");

        assert!(db.delete_site_credential("example.com")?);
        assert!(db.get_site_credential_secret("example.com")?.is_none());
        Ok(())
    }

    #[test]
    fn test_site_credential_invalid_nonce_length_returns_err() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_vault_nonce", "test_key_nonce")?;
        db.upsert_site_credential("badnonce.example.com", "alice", "secret")?;
        db.connection().execute(
            "UPDATE site_credentials SET nonce_b64 = 'AQIDBA==' WHERE domain = 'badnonce.example.com'",
            [],
        )?;
        let err = db
            .get_site_credential_secret("badnonce.example.com")
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("Invalid site credential nonce length"),
            "unexpected error: {}",
            err
        );
        Ok(())
    }

    #[test]
    fn test_release_processing_proposal_reverts_only_processing() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_release_user", "test_key_release")?;
        let id = db.create_proactive_proposal(
            "send_whatsapp",
            "Enviar mensaje",
            "Test",
            &serde_json::json!({ "to_jid": "123", "text": "hola" }).to_string(),
            0.9,
            "chronos",
        )?;
        assert!(db.claim_pending_proposal(id)?.is_some());
        assert_eq!(
            db.get_proposal(id)?
                .and_then(|p| p.get("status").and_then(|v| v.as_str()).map(str::to_string)),
            Some("processing".to_string())
        );

        assert!(db.release_processing_proposal(id)?);
        assert_eq!(
            db.get_proposal(id)?
                .and_then(|p| p.get("status").and_then(|v| v.as_str()).map(str::to_string)),
            Some("pending".to_string())
        );

        db.resolve_proposal(id, "approved", None)?;
        assert!(!db.release_processing_proposal(id)?);
        Ok(())
    }

    #[test]
    fn test_dashboard_panels_validation_and_hydration() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_panels_user", "test_key_panels")?;

        // Unknown block type must be rejected
        let bad_spec = serde_json::json!({
            "blocks": [{ "type": "script_html", "html": "<script>alert(1)</script>" }]
        });
        assert!(db
            .create_dashboard_panel("Bad", "Sparkles", &bad_spec)
            .is_err());

        db.add_expense(15_000.0, "Compra súper", Some("comida"))?;
        let valid_spec = serde_json::json!({
            "blocks": [
                {
                    "type": "budget_progress",
                    "label": "Comida",
                    "category": "comida",
                    "limit_amount": 200000.0
                },
                {
                    "type": "checklist",
                    "label": "Tareas",
                    "items": [{ "id": "i1", "label": "Pagar luz", "done": false }]
                }
            ]
        });
        let pid = db.create_dashboard_panel("Mi Mes", "Wallet", &valid_spec)?;
        assert!(db.toggle_dashboard_panel_checklist(pid, "i1", true)?);

        let hydrated = db.list_hydrated_dashboard_panels()?;
        assert_eq!(hydrated.len(), 1);
        let blocks = hydrated[0]["spec"]["blocks"].as_array().unwrap();
        assert_eq!(blocks[0]["spent_amount"].as_f64(), Some(15_000.0));
        assert_eq!(blocks[1]["items"][0]["done"].as_bool(), Some(true));
        assert!(db.delete_dashboard_panel(pid)?);
        Ok(())
    }
}
