#[cfg(test)]
use super::TenantDB;

#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

#[cfg(test)]
pub(crate) fn acquire_test_lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub(crate) struct ScopedTestDataDir {
    prev: Option<String>,
    tempdir: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl ScopedTestDataDir {
    pub(crate) fn new() -> anyhow::Result<Self> {
        let guard = acquire_test_lock();
        let prev = std::env::var("AEGIS_DATA_DIR").ok();
        let tempdir = tempfile::tempdir()?;
        std::env::set_var("AEGIS_DATA_DIR", tempdir.path());
        Ok(Self {
            prev,
            tempdir,
            _guard: guard,
        })
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        self.tempdir.path()
    }
}

#[cfg(test)]
impl Drop for ScopedTestDataDir {
    fn drop(&mut self) {
        TenantDB::evict_prefix_for_test(&self.tempdir.path().to_string_lossy());
        match &self.prev {
            Some(old) => std::env::set_var("AEGIS_DATA_DIR", old),
            None => std::env::remove_var("AEGIS_DATA_DIR"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enclave::pool::{tenant_db_path, TenantDbPool, TENANT_DB_POOL};
    use crate::enclave::*;
    use anyhow::Context;
    use std::time::Instant;
    use tempfile::tempdir;

    #[test]
    fn test_secure_enclave_decryption_failure() -> anyhow::Result<()> {
        let _guard = acquire_test_lock();
        let dir = tempdir().context("Failed to create tempdir")?;
        let base_path = dir.path();

        // Cambiamos el CWD o simplemente usamos una ruta controlada para el test
        let tenant_id = "test_user_789";
        let correct_key = "secure_pass_123";
        let wrong_key = "hacker_attack_456";

        // 1. Crear la DB con la llave correcta
        // Mocking the path for the test
        let db_path = base_path.join(format!("{}_memory.db", tenant_id));

        {
            let conn = Connection::open(&db_path).context("Failed to open test database")?;
            conn.pragma_update(None, "key", correct_key)
                .context("Failed to set correct key")?;
            conn.execute("CREATE TABLE test (id INTEGER)", [])
                .context("Failed to create test table")?;
            conn.execute("INSERT INTO test VALUES (1)", [])
                .context("Failed to insert test data")?;
        }

        // 2. Intentar abrir con la llave incorrectA y verificar fallo de desencriptación
        let conn_fail =
            Connection::open(&db_path).context("Failed to open database for wrong key test")?;
        conn_fail
            .pragma_update(None, "key", wrong_key)
            .context("Failed to set wrong key")?;

        // SQLCipher fallará aquí (file is not a database)
        let result = conn_fail.query_row("SELECT count(*) FROM test", [], |_| Ok(()));

        assert!(
            result.is_err(),
            "La base de datos NO debería permitir acceso con llave incorrecta"
        );
        Ok(())
    }

    #[test]
    fn test_tenant_db_persistence() {
        // En un entorno real './users' se crearía, aquí usamos tempdir para no ensuciar
        // Pero el struct TenantDB usa rutas relativas fijas, así que este test es de integración 'light'
        // NOTA: Para tests unitarios puros, TenantDB debería aceptar un 'base_path'.
        // Sin embargo, sigo la orden del usuario de usar ./users/{tenant_id}/memory.db.
    }

    #[test]
    fn test_persona_set_get_delete() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let tenant_id = "test_persona_user";
        let correct_key = "test_key_123";

        {
            let db = TenantDB::open(tenant_id, correct_key)?;
            db.set_persona("Eres Eve, asistente de ACME Corp.")?;
            let loaded = db.get_persona()?;
            assert!(loaded.is_some(), "Persona should be stored");
            assert_eq!(
                loaded.unwrap_or_default(),
                "Eres Eve, asistente de ACME Corp."
            );
        }

        {
            let db = TenantDB::open(tenant_id, correct_key)?;
            let loaded = db.get_persona()?;
            assert!(loaded.is_some());
            db.delete_persona()?;
            let after_delete = db.get_persona()?;
            assert!(after_delete.is_none(), "Persona should be deleted");
        }

        Ok(())
    }

    #[test]
    fn test_persona_max_length() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let tenant_id = "test_maxlen_user";
        let correct_key = "test_key_456";

        let too_long = "x".repeat(4001);
        {
            let db = TenantDB::open(tenant_id, correct_key)?;
            let result = db.set_persona(&too_long);
            assert!(result.is_err(), "Persona of 4001 chars should fail");

            let valid = "x".repeat(4000);
            db.set_persona(&valid)?;
            let loaded = db.get_persona()?;
            assert_eq!(loaded.unwrap_or_default().len(), 4000);
        }

        Ok(())
    }

    /// CORE-399: opening a tenant DB with a wrong, empty, or `"default"` key must
    /// fail without quarantining or recreating `memory.db`, so the tenant's original
    /// encrypted data remains intact for the real session key.
    #[test]
    fn test_open_with_wrong_key_fails_without_quarantine() -> anyhow::Result<()> {
        let scoped = ScopedTestDataDir::new()?;
        let tenant_id = "test_no_quarantine_user";

        {
            let db = TenantDB::open(tenant_id, "old_password_key")?;
            db.set_persona("Soy Aegis, directo y conciso.")?;
        }

        for bad_key in ["", "   ", "default", "wrong_password_key"] {
            let err = TenantDB::open(tenant_id, bad_key);
            assert!(
                err.is_err(),
                "TenantDB::open must reject invalid/wrong key '{bad_key}'"
            );
        }

        let user_dir = scoped.path().join("users").join(tenant_id);
        let had_backup = std::fs::read_dir(&user_dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .any(|e| e.file_name().to_string_lossy().contains(".locked-"))
            })
            .unwrap_or(false);
        assert!(
            !had_backup,
            "TenantDB::open must NEVER auto-quarantine memory.db"
        );

        let db = TenantDB::open(tenant_id, "old_password_key")?;
        assert_eq!(
            db.get_persona()?.unwrap_or_default(),
            "Soy Aegis, directo y conciso."
        );
        Ok(())
    }

    #[test]
    fn test_explicit_quarantine_for_password_reset() -> anyhow::Result<()> {
        let scoped = ScopedTestDataDir::new()?;
        let tenant_id = "test_explicit_reset_user";

        {
            let db = TenantDB::open(tenant_id, "old_password_key")?;
            db.set_persona("Persona anterior")?;
        }

        let backup = TenantDB::quarantine_for_password_reset(tenant_id)?;
        assert!(backup.is_some(), "Expected .locked-* backup to be created");

        let db = TenantDB::open(tenant_id, "new_password_key")?;
        assert!(db.get_persona()?.is_none());
        db.set_persona("Persona nueva")?;
        assert_eq!(db.get_persona()?.unwrap_or_default(), "Persona nueva");

        let user_dir = scoped.path().join("users").join(tenant_id);
        let had_backup = std::fs::read_dir(&user_dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .any(|e| e.file_name().to_string_lossy().contains(".locked-"))
            })
            .unwrap_or(false);
        assert!(had_backup, "Expected .locked-* backup file in user_dir");
        Ok(())
    }

    #[test]
    fn test_sync_log_recording() -> anyhow::Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let tenant_id = "test_synclog_user";
        let correct_key = "test_key_sync_999";

        struct SyncEntry {
            table_name: String,
            row_key: String,
            operation: String,
            data_json: Option<String>,
            seq_num: i64,
        }

        let results: Vec<SyncEntry> = {
            let db = TenantDB::open(tenant_id, correct_key)?;

            // 1. KV write
            db.set_kv("agent_persona", "Hello test persona")?;

            // 2. Gasto write
            db.add_expense(450.0, "Almuerzo de negocios", Some("comida"))?;

            // 3. Recordatorio write
            db.add_reminder("2026-06-01 12:00:00", "Reunión de alineación")?;

            // Verificar entradas en sync_log
            let mut stmt = db.connection.prepare(
                "SELECT table_name, row_key, operation, data_json, seq_num FROM sync_log ORDER BY seq_num ASC"
            )?;

            let rows = stmt.query_map([], |row| {
                Ok(SyncEntry {
                    table_name: row.get(0)?,
                    row_key: row.get(1)?,
                    operation: row.get(2)?,
                    data_json: row.get(3)?,
                    seq_num: row.get(4)?,
                })
            })?;

            rows.filter_map(|r| r.ok()).collect()
        };

        // Debería haber exactamente 3 entradas
        assert_eq!(results.len(), 3);

        // Turno 1: kv_store
        assert_eq!(results[0].table_name, "kv_store");
        assert_eq!(results[0].row_key, "agent_persona");
        assert_eq!(results[0].operation, "UPDATE");
        assert!(results[0]
            .data_json
            .as_ref()
            .map(|s| s.contains("Hello test persona"))
            .unwrap_or(false));
        assert_eq!(results[0].seq_num, 1);

        // Turno 2: expenses
        assert_eq!(results[1].table_name, "expenses");
        assert_eq!(results[1].operation, "INSERT");
        assert_eq!(results[1].seq_num, 2);

        // Turno 3: reminders
        assert_eq!(results[2].table_name, "reminders");
        assert_eq!(results[2].operation, "INSERT");
        assert_eq!(results[2].seq_num, 3);

        Ok(())
    }

    #[tokio::test]
    async fn test_delete_tenant_purges_physical_directory() -> Result<()> {
        let _env = ScopedTestDataDir::new()?;
        use sha2::Digest;
        let master = MasterEnclave::new_in_memory().await?;

        let tenant_id = "test_purge_tenant";
        let (port, temp_pass) = master.create_tenant(tenant_id).await?;
        assert!(port > 0);

        let pass_hash = format!("{:x}", sha2::Sha256::digest(temp_pass.as_bytes()));
        let session_key = format!("sk_{}", pass_hash);

        let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let tenant_dir = std::path::Path::new(&base_dir)
            .join("users")
            .join(tenant_id);

        {
            let tenant_db = TenantDB::open(tenant_id, &session_key)?;
            tenant_db.set_kv("test_key", "test_val")?;
            assert!(
                tenant_dir.exists(),
                "Tenant physical directory should exist after open"
            );
        }

        // Execute tenant deletion
        master.delete_tenant(tenant_id).await?;

        // Verify physical directory is completely purged
        assert!(
            !tenant_dir.exists(),
            "Tenant physical directory must be purged on delete"
        );

        Ok(())
    }

    #[test]
    fn test_core_375_normalize_expense_category() {
        assert_eq!(
            normalize_expense_category("otros", "compra en el súper"),
            "comida"
        );
        assert_eq!(normalize_expense_category("comida", "almuerzo"), "comida");
        assert_eq!(
            normalize_expense_category("", "15000 de nafta"),
            "transporte"
        );
        assert_eq!(
            normalize_expense_category("general", "viaje en uber al centro"),
            "transporte"
        );
        assert_eq!(
            normalize_expense_category("gastos", "pago de luz y gas"),
            "hogar"
        );
        assert_eq!(
            normalize_expense_category("", "remedios de la farmacia"),
            "salud"
        );
        assert_eq!(normalize_expense_category("ocio", "cine"), "ocio");
        assert_eq!(normalize_expense_category("", "algo raro"), "general");
    }

    #[test]
    fn test_core_375_personal_facts_and_expenses() -> Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let tenant_id = "test_personal_user";
        let key = "test_key_personal_123";

        let db = TenantDB::open(tenant_id, key)?;

        // Facts
        assert!(db.add_personal_fact("preferencias", "Le gusta el café sin azúcar", "chat")?);
        // Duplicate should return false
        assert!(!db.add_personal_fact("preferencias", "le gusta el café sin azúcar", "chat")?);

        let facts = db.get_personal_facts(10)?;
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0]["fact"], "Le gusta el café sin azúcar");

        let fact_id = facts[0]["id"].as_i64().unwrap_or(0);
        assert!(fact_id > 0);

        // Expenses
        db.add_expense(5000.0, "Supermercado Coto", Some("comida"))?;
        db.add_expense(3500.0, "Carga de SUBE", Some("transporte"))?;
        db.add_expense(2000.0, "Panadería", Some("comida"))?;

        let summary = db.query_expenses_summary(None)?;
        assert_eq!(summary["total"], 10500.0);
        assert_eq!(summary["totals_by_category"]["comida"], 7000.0);
        assert_eq!(summary["totals_by_category"]["transporte"], 3500.0);

        let filtered_summary = db.query_expenses_summary(Some("comida"))?;
        assert_eq!(filtered_summary["total"], 7000.0);

        // Reminders: add, list (with id + recurrence), update, complete (with empty-guard), delete, due-fire
        let r1 = db.add_reminder_with_recurrence("2026-11-10 10:00", "Dentista a las 10", None)?;
        let r2 = db.add_reminder_with_recurrence(
            "2026-11-20 17:00",
            "Clase refrigeración",
            Some("todos los viernes"),
        )?;
        let listed = db.get_reminders(10)?;
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0]["id"], r1);
        assert_eq!(listed[1]["id"], r2);
        assert_eq!(listed[1]["recurrence"], "weekly:fri");

        // Update by #id
        assert_eq!(
            db.update_reminder(&format!("#{}", r1), Some("2026-11-10 11:30"), None, None)?,
            1
        );
        // Empty string must never complete everything
        assert_eq!(db.complete_reminder("")?, 0);
        assert_eq!(db.complete_reminder("dentista")?, 1);
        assert_eq!(db.delete_reminder(&format!("#{}", r1))?, 1);
        assert_eq!(db.get_reminders(10)?.len(), 1);

        // Prompt block
        let block = db.build_personal_memory_prompt_block()?;
        assert!(block.contains("[MEMORIA A LARGO PLAZO DEL USUARIO]"));
        assert!(block.contains("café sin azúcar"));
        assert!(block.contains("[RESUMEN FINANCIERO Y RECORDATORIOS]"));
        assert!(block.contains("recurrente: weekly:fri"));

        // Due reminder firing: non-recurring completes, weekly:fri advances 7 days
        let _r_once = db.add_reminder_with_recurrence("2020-01-01 09:00", "Viejo único", None)?;
        let _r_past_rec = db.add_reminder_with_recurrence(
            "2026-11-06 17:00",
            "Clase semanal pasada",
            Some("weekly:fri"),
        )?;
        let fixed_now = chrono::DateTime::parse_from_rfc3339("2026-11-13T18:00:00-03:00")
            .unwrap()
            .with_timezone(&chrono::Local);
        let fired = db.fire_due_reminders(fixed_now)?;
        assert_eq!(fired.len(), 2);
        let after = db.get_reminders(10)?;
        let weekly = after
            .iter()
            .find(|r| r["description"] == "Clase semanal pasada")
            .unwrap();
        assert_eq!(weekly["status"], "pending");
        assert!(weekly["remind_at"].as_str().unwrap() > "2026-11-13 18:00");

        // Time normalization helper check
        let norm = normalize_remind_at("hoy 17hs", "todos los viernes", fixed_now);
        assert_eq!(norm, "2026-11-13 17:00");
        assert_eq!(normalize_recurrence("todos los viernes"), "weekly:fri");

        // Delete fact
        assert!(db.delete_personal_fact(fact_id)?);
        assert_eq!(db.get_personal_facts(10)?.len(), 0);

        Ok(())
    }

    #[test]
    fn test_personal_facts_topic_consolidation_and_update() -> Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let tenant_id = "test_facts_consolidation";
        let db = TenantDB::open(tenant_id, "test_key_consolidation_123")?;

        // 1. Progressive updates of the same topic must consolidate into ONE note
        let out1 = db.upsert_personal_fact(
            None,
            "trabajo",
            "Es profesor de un curso de refrigeración",
            "chat",
        )?;
        assert!(matches!(out1, PersonalFactUpsertOutcome::Inserted { .. }));

        let out2 = db.upsert_personal_fact(
            None,
            "trabajo",
            "Es profesor de 2 cursos de refrigeración",
            "chat",
        )?;
        assert!(matches!(out2, PersonalFactUpsertOutcome::Updated { .. }));

        let out3 = db.upsert_personal_fact(
            None,
            "trabajo",
            "Es profesor de 3 cursos de refrigeración",
            "chat",
        )?;
        assert!(matches!(out3, PersonalFactUpsertOutcome::Updated { .. }));

        // 2. Distinct fact in the same category must stay separate
        let out_other = db.upsert_personal_fact(
            None,
            "trabajo",
            "Trabaja en su taller por la mañana",
            "chat",
        )?;
        assert!(matches!(
            out_other,
            PersonalFactUpsertOutcome::Inserted { .. }
        ));

        let facts = db.get_personal_facts(20)?;
        assert_eq!(facts.len(), 2);
        let prof_fact = facts
            .iter()
            .find(|f| f["fact"].as_str().unwrap_or("").contains("refrigeración"))
            .unwrap();
        assert_eq!(
            prof_fact["fact"],
            "Es profesor de 3 cursos de refrigeración"
        );

        // 3. Explicit update by ID modifies the existing note
        let prof_id = prof_fact["id"].as_i64().unwrap();
        assert!(db.update_personal_fact(
            prof_id,
            Some("trabajo"),
            "Dicta 4 cursos de refrigeración industrial",
            "user_ui",
        )?);
        let updated_facts = db.get_personal_facts(20)?;
        assert_eq!(updated_facts.len(), 2);
        assert!(updated_facts.iter().any(
            |f| f["id"] == prof_id && f["fact"] == "Dicta 4 cursos de refrigeración industrial"
        ));

        // 4. Prompt block includes [#id] tags so the assistant can reference existing notes
        let block = db.build_personal_memory_prompt_block()?;
        assert!(block.contains(&format!("[#{}]", prof_id)));

        Ok(())
    }

    #[test]
    fn test_write_secret_file_writes_content_and_unix_mode() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let secret_path = dir.path().join("nested").join("secret.key");
        let payload = b"super-secret-material";

        write_secret_file(&secret_path, payload)?;
        let read_back = std::fs::read(&secret_path)?;
        assert_eq!(read_back, payload);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&secret_path)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        Ok(())
    }

    #[test]
    fn test_tenant_db_pool_reuses_connection_and_evicts() -> Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let tenant_id = "pool_reuse_user";
        let key = "pool_secret_key_123";
        let db_path = tenant_db_path(tenant_id);

        {
            let db = TenantDB::open(tenant_id, key)?;
            db.set_kv("greeting", "hola_aegis")?;
        }

        {
            let pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
            assert!(pool.initialized_schemas.contains(&db_path));
            let idle_for_tenant = pool.idle.iter().filter(|e| e.key.0 == db_path).count();
            assert_eq!(idle_for_tenant, 1);
        }

        {
            let db = TenantDB::open(tenant_id, key)?;
            assert_eq!(db.get_kv("greeting")?.as_deref(), Some("hola_aegis"));
            // While checked out, the handle is not in the idle queue.
            let pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
            let idle_for_tenant = pool.idle.iter().filter(|e| e.key.0 == db_path).count();
            assert_eq!(idle_for_tenant, 0);
        }

        TenantDB::evict_tenant(tenant_id);
        {
            let pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
            assert!(!pool.initialized_schemas.contains(&db_path));
            let idle_for_tenant = pool.idle.iter().filter(|e| e.key.0 == db_path).count();
            assert_eq!(idle_for_tenant, 0);
        }
        Ok(())
    }

    #[test]
    fn test_tenant_db_pool_lru_capacity_evicts_oldest() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut pool = TenantDbPool::default();

        let p1 = dir.path().join("t1.db");
        let p2 = dir.path().join("t2.db");
        let p3 = dir.path().join("t3.db");
        for p in [&p1, &p2, &p3] {
            std::fs::write(p, b"")?;
        }

        let k1 = (p1.to_string_lossy().into_owned(), "k1".to_string());
        let k2 = (p2.to_string_lossy().into_owned(), "k2".to_string());
        let k3 = (p3.to_string_lossy().into_owned(), "k3".to_string());

        pool.put(k1.clone(), Connection::open_in_memory()?, 0, 2);
        pool.put(k2.clone(), Connection::open_in_memory()?, 0, 2);
        // Touch k1 so k2 becomes the least-recently-used entry.
        let (reused, gen) = pool
            .take(&k1, Instant::now())
            .ok_or_else(|| anyhow::anyhow!("k1 should be present"))?;
        pool.put(k1.clone(), reused, gen, 2);

        // Adding k3 with capacity=2 must evict k2 and retain k1 + k3.
        pool.put(k3.clone(), Connection::open_in_memory()?, 0, 2);
        assert_eq!(pool.idle.len(), 2);
        assert!(pool.take(&k2, Instant::now()).is_none());
        assert!(pool.take(&k1, Instant::now()).is_some());
        assert!(pool.take(&k3, Instant::now()).is_some());
        Ok(())
    }

    #[tokio::test]
    async fn test_tenant_db_with_async_concurrent() -> Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let tenant_id = "async_concurrent_user";
        let key = "async_secret_key_999";

        TenantDB::with_async(tenant_id.to_string(), key.to_string(), |db| {
            db.set_kv("seed", "ok")
        })
        .await?;

        let mut tasks = Vec::new();
        for i in 0..8u32 {
            let tid = tenant_id.to_string();
            let k = key.to_string();
            tasks.push(tokio::spawn(async move {
                TenantDB::with_async(tid, k, move |db| {
                    db.set_kv(&format!("k_{i}"), &format!("v_{i}"))?;
                    db.get_kv("seed")
                })
                .await
            }));
        }

        for t in tasks {
            let val = t.await??;
            assert_eq!(val.as_deref(), Some("ok"));
        }

        let count: i64 = TenantDB::with_async(tenant_id.to_string(), key.to_string(), |db| {
            let c = db.connection().query_row(
                "SELECT count(*) FROM kv_store WHERE key LIKE 'k_%'",
                [],
                |row| row.get(0),
            )?;
            Ok(c)
        })
        .await?;
        assert_eq!(count, 8);
        Ok(())
    }

    #[test]
    fn test_enrolled_voices_crud_and_gate_toggle() -> Result<()> {
        let _scoped = ScopedTestDataDir::new()?;
        let db = TenantDB::open("voice_crud_tenant", "voice_secret_key_777")?;

        assert!(db.get_voice_gate_enabled()?);
        db.set_voice_gate_enabled(false)?;
        assert!(!db.get_voice_gate_enabled()?);
        db.set_voice_gate_enabled(true)?;
        assert!(db.get_voice_gate_enabled()?);

        assert_eq!(db.get_voice_wake_phrase()?, None);
        db.set_voice_wake_phrase("  Oye Titán  ")?;
        assert_eq!(db.get_voice_wake_phrase()?.as_deref(), Some("Oye Titán"));
        db.set_voice_wake_phrase("")?;
        assert_eq!(db.get_voice_wake_phrase()?, None);

        assert!(db.get_voice_always_on_enabled()?);
        db.set_voice_always_on_enabled(false)?;
        assert!(!db.get_voice_always_on_enabled()?);
        db.set_voice_always_on_enabled(true)?;
        assert!(db.get_voice_always_on_enabled()?);

        let p1 = crate::speaker_id::EnrolledSpeakerProfile {
            id: "v_primary".to_string(),
            label: "Tavo PC".to_string(),
            fingerprint: vec![0.1; 56],
            threshold: 0.78,
            sample_count: 3,
            created_at: String::new(),
        };
        let p2 = crate::speaker_id::EnrolledSpeakerProfile {
            id: "v_partner".to_string(),
            label: "Invitado".to_string(),
            fingerprint: vec![0.2; 56],
            threshold: 0.78,
            sample_count: 2,
            created_at: String::new(),
        };
        db.upsert_enrolled_voice(&p1)?;
        db.upsert_enrolled_voice(&p2)?;

        let list = db.list_enrolled_voices()?;
        assert_eq!(list.len(), 2);
        assert!(list
            .iter()
            .any(|p| p.label == "Tavo PC" && p.sample_count == 3));
        assert!(list.iter().any(|p| p.label == "Invitado"));

        assert!(db.delete_enrolled_voice("v_partner")?);
        assert!(!db.delete_enrolled_voice("v_partner")?);
        let remaining = db.list_enrolled_voices()?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "v_primary");
        Ok(())
    }
}
