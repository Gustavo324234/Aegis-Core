use anyhow::Result;
use rusqlite::Connection;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tracing::info;

mod anticipatory;
mod anticipatory_open_loops;
mod anticipatory_standing_orders;
mod anticipatory_support;
mod finance_reminders;
mod kv_oauth;
pub mod master;
mod mobile_devices;
mod panels;
mod people;
mod people_parsing;
mod personal_memory;
mod pool;
mod proactive;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_anticipatory;
#[cfg(test)]
mod tests_proactive_people;
mod vault;
mod voice_workspace;

pub use anticipatory::{
    can_transition, compute_opportunity_score, format_db_date, format_db_datetime,
    is_terminal_status, parse_db_datetime, NewOpportunity, NewProactiveSignal, NewUndoEntry,
    OpportunityTransitionError, PurgeStats, OPPORTUNITY_DELIVERY_TIERS, OPPORTUNITY_TRANSITIONS,
    TERMINAL_OPPORTUNITY_STATUSES, UNDO_STATUSES,
};
pub use anticipatory_standing_orders::{
    AnticipatoryMode, AnticipatorySettings, AnticipatoryThresholds, FeedbackTotals,
    FEEDBACK_EVENTS, KV_ANTICIPATORY_MODE, KV_ANTICIPATORY_THRESHOLDS, MIN_AMBIENT_FLOOR,
    MIN_CONTEXTUAL_FLOOR, MIN_PUSH_FLOOR, STANDING_ORDER_MODES,
};
pub use finance_reminders::{
    compute_next_occurrence, normalize_expense_category, normalize_recurrence, normalize_remind_at,
    parse_reminder_datetime,
};
pub use master::MasterEnclave;
pub use people::{PersonRecord, PersonResolution};
pub use people_parsing::{extract_person_relationship, normalize_birthday, normalize_phone_e164};
pub use personal_memory::{
    facts_share_topic, normalize_fact_topic_tokens, PersonalFactUpsertOutcome,
};
pub use pool::{validate_tenant_id, write_secret_file};
#[cfg(test)]
pub(crate) use tests::{acquire_test_lock, ScopedTestDataDir};

/// --- TENANT DB (SECURE ENCLAVE) ---
/// Gestiona una base de datos SQLite encriptada con SQLCipher por cada tenant,
/// reutilizando conexiones descifradas mediante un pool LRU en memoria (ADR-034 / CORE-402).
pub struct TenantDB {
    pub(super) connection: ManuallyDrop<Connection>,
    pub(super) pool_key: Option<pool::PoolCacheKey>,
    pub(super) generation: u64,
    /// CORE-469: identificador del tenant dueño de esta conexión (necesario
    /// para tablas que particionan por `tenant_id` aunque el archivo ya lo haga).
    pub(super) tenant_id: String,
    /// CORE-440: llave maestra de la bóveda de sitios, derivada de la
    /// `session_key` con dominio separado (`::aegis_site_vault`). Nunca sale
    /// de este struct ni se serializa hacia prompts/logs.
    pub(super) vault_key: [u8; 32],
}

impl Drop for TenantDB {
    fn drop(&mut self) {
        // SAFETY: zeroize vault key material in memory on drop.
        for byte in &mut self.vault_key {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        // SAFETY: `self.connection` is only taken once in `Drop::drop` and never accessed after.
        let conn = unsafe { ManuallyDrop::take(&mut self.connection) };
        if let Some(key) = self.pool_key.take() {
            let cap = pool::configured_pool_capacity();
            let mut pool = pool::TENANT_DB_POOL
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            pool.put(key, conn, self.generation, cap);
        }
    }
}

impl TenantDB {
    /// Inicializa o reutiliza una conexión SQLCipher descifrada desde el pool LRU para un tenant.
    /// Aplica la `session_key` mediante PRAGMA key en misses y ejecuta `init_schema()` una sola vez
    /// por ruta inicializada.
    /// CORE-399: Rechaza `session_key` vacío o `"default"` y NUNCA cuarentena ni
    /// sobrescribe `memory.db` automáticamente ante un fallo de descifrado.
    pub fn open(tenant_id: &str, session_key: &str) -> Result<Self> {
        use anyhow::Context;
        pool::validate_tenant_id(tenant_id)?;
        let trimmed_key = session_key.trim();
        if trimmed_key.is_empty() || trimmed_key == "default" {
            anyhow::bail!("Invalid or empty session key for tenant {}", tenant_id);
        }

        let db_path = pool::tenant_db_path(tenant_id);
        let cache_key = (db_path.clone(), pool::key_fingerprint(session_key));
        let vault_key = pool::derive_vault_key(session_key);
        let disk_exists = Path::new(&db_path).exists();

        let (generation, schema_already_initialized) = {
            let mut pool = pool::TENANT_DB_POOL
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !disk_exists {
                // If an external cleanup removed the DB file, clear any stale cached handles/schema state.
                pool.evict_path(&db_path);
                (pool.generation_of(&db_path), false)
            } else if let Some((conn, generation)) = pool.take(&cache_key, Instant::now()) {
                return Ok(Self {
                    connection: ManuallyDrop::new(conn),
                    pool_key: Some(cache_key),
                    generation,
                    tenant_id: tenant_id.to_string(),
                    vault_key,
                });
            } else {
                (
                    pool.generation_of(&db_path),
                    pool.initialized_schemas.contains(&db_path),
                )
            }
        };

        // Asegurar que el directorio del tenant existe
        if let Some(parent) = Path::new(&db_path).parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create directory for tenant {}", tenant_id))?;
        }

        let conn = Self::try_open_with_key(&db_path, session_key)?;
        if !schema_already_initialized {
            info!(tenant_id = %tenant_id, "Secure Enclave initialized successfully.");
        } else {
            tracing::debug!(tenant_id = %tenant_id, "Secure Enclave connection opened.");
        }

        let mut db = Self {
            connection: ManuallyDrop::new(conn),
            pool_key: Some(cache_key),
            generation,
            tenant_id: tenant_id.to_string(),
            vault_key,
        };

        if !schema_already_initialized {
            if let Err(err) = db.init_schema() {
                db.pool_key = None;
                return Err(err);
            }
            let mut pool = pool::TENANT_DB_POOL
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if pool.generation_of(&db_path) == generation {
                pool.initialized_schemas.insert(db_path);
            }
        }

        Ok(db)
    }

    /// CORE-402: Ejecuta un closure de lectura/escritura sobre `TenantDB` dentro de
    /// `tokio::task::spawn_blocking`, evitando bloquear workers async de Tokio.
    pub async fn with_async<F, T>(tenant_id: String, session_key: String, f: F) -> Result<T>
    where
        F: FnOnce(&TenantDB) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        tokio::task::spawn_blocking(move || {
            let db = Self::open(&tenant_id, &session_key)?;
            f(&db)
        })
        .await
        .map_err(|e| anyhow::anyhow!("TenantDB blocking task failed: {}", e))?
    }

    /// CORE-402: Expulsa del pool LRU todas las conexiones cacheadas e inicializaciones de esquema
    /// asociadas a `tenant_id` (obligatorio al rotar clave, cuarentenar o eliminar tenant).
    pub fn evict_tenant(tenant_id: &str) {
        let db_path = pool::tenant_db_path(tenant_id);
        let mut pool = pool::TENANT_DB_POOL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        pool.evict_tenant(tenant_id, &db_path);
    }

    /// CORE-403: Cierra ordenadamente todas las conexiones en el pool LRU durante el apagado.
    pub fn evict_all() {
        let mut pool = pool::TENANT_DB_POOL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        pool.idle.clear();
        pool.initialized_schemas.clear();
        pool.generations.clear();
    }

    #[cfg(test)]
    pub(crate) fn evict_prefix_for_test(prefix: &str) {
        let mut pool = pool::TENANT_DB_POOL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        pool.evict_prefix(prefix);
    }

    /// Opens the DB at `path`, applies the SQLCipher key and verifies it can be
    /// read. Returns the live connection on success.
    fn try_open_with_key(path: &str, session_key: &str) -> Result<Connection> {
        use anyhow::Context;
        let conn =
            Connection::open(path).with_context(|| format!("Failed to open database at {path}"))?;

        // Add busy_timeout to prevent "database is locked" during concurrent access.
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .context("Failed to set busy timeout")?;

        // PRAGMA key must be the first statement and must not return rows.
        conn.pragma_update(None, "key", session_key)
            .context("Failed to apply PRAGMA key for encryption")?;

        // SQLCipher doesn't validate the key until the data is accessed.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
            .context("Decryption failed: invalid session key or corrupted database")?;

        let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;");

        Ok(conn)
    }

    /// CORE-399: Respalda explícitamente la base cifrada de un tenant tras un reset de
    /// contraseña administrativo (renombra `memory.db`, `-wal`, `-shm` a `.locked-<ts>`),
    /// preservando el ciphertext anterior sin borrarlo.
    pub fn quarantine_for_password_reset(tenant_id: &str) -> Result<Option<String>> {
        pool::validate_tenant_id(tenant_id)?;
        Self::evict_tenant(tenant_id);
        let db_path = pool::tenant_db_path(tenant_id);
        if !Path::new(&db_path).exists() {
            return Ok(None);
        }

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backup_base = format!("{db_path}.locked-{ts}");

        for suffix in ["", "-wal", "-shm"] {
            let from = format!("{db_path}{suffix}");
            if Path::new(&from).exists() {
                let to = format!("{backup_base}{suffix}");
                std::fs::rename(&from, &to)?;
            }
        }
        tracing::warn!(
            tenant_id = %tenant_id,
            backup = %backup_base,
            "CORE-399: Tenant DB quarantined to .locked-* after explicit admin password reset."
        );
        Ok(Some(backup_base))
    }

    /// Crea las tablas necesarias para el estado del Kernel si no existen.
    fn init_schema(&self) -> Result<()> {
        use anyhow::Context;
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS kv_store (
                key TEXT PRIMARY KEY,
                value TEXT,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
                [],
            )
            .context("Failed to initialize kv_store table")?;

        // Domain: Ledger (Finanzas)
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS expenses (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                amount REAL NOT NULL,
                description TEXT NOT NULL,
                category TEXT,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
                [],
            )
            .context("Failed to initialize expenses table")?;

        // Domain: Chronos (Tiempo/Recordatorios)
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS reminders (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                remind_at DATETIME NOT NULL,
                description TEXT NOT NULL,
                status TEXT DEFAULT 'pending',
                recurrence TEXT NOT NULL DEFAULT '',
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
                [],
            )
            .context("Failed to initialize reminders table")?;

        // Migración idempotente para bases existentes sin columna `recurrence`
        if let Err(e) = self.connection.execute(
            "ALTER TABLE reminders ADD COLUMN recurrence TEXT NOT NULL DEFAULT ''",
            [],
        ) {
            let msg = e.to_string().to_lowercase();
            if !msg.contains("duplicate column") {
                return Err(anyhow::anyhow!(
                    "Failed to migrate reminders.recurrence: {}",
                    e
                ));
            }
        }

        // CORE-375: Tabla personal_facts para memoria a largo plazo del tenant
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS personal_facts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                category TEXT NOT NULL DEFAULT 'general',
                fact TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'chat',
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
                [],
            )
            .context("Failed to initialize personal_facts table")?;

        // CORE-420 (Fase B): Directorio de Personas Unificado.
        // Tablas nuevas creadas de forma idempotente; NUNCA se borran ni se
        // reemplazan `personal_facts` ni los aliases de WhatsApp del kv_store.
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS persons (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    canonical_name TEXT NOT NULL,
                    relationship TEXT,
                    notes TEXT,
                    source TEXT NOT NULL DEFAULT 'chat',
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
                )",
                [],
            )
            .context("Failed to initialize persons table")?;

        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS person_aliases (
                    person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
                    alias TEXT NOT NULL,
                    PRIMARY KEY (person_id, alias)
                )",
                [],
            )
            .context("Failed to initialize person_aliases table")?;

        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS person_fields (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
                    field TEXT NOT NULL,
                    value TEXT NOT NULL,
                    confidence REAL NOT NULL DEFAULT 1.0,
                    source TEXT NOT NULL DEFAULT 'chat',
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE (person_id, field)
                )",
                [],
            )
            .context("Failed to initialize person_fields table")?;

        // Migración best-effort: vínculo opcional de notas existentes a una ficha.
        // No altera el contenido de las notas; solo agrega una columna nullable.
        if let Err(e) = self.connection.execute(
            "ALTER TABLE personal_facts ADD COLUMN person_id INTEGER",
            [],
        ) {
            let msg = e.to_string().to_lowercase();
            if !msg.contains("duplicate column") {
                return Err(anyhow::anyhow!(
                    "Failed to migrate personal_facts.person_id: {}",
                    e
                ));
            }
        }

        // Epic 44: Developer Workspace — configuración del workspace por tenant
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS workspace_config (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )",
                [],
            )
            .context("Failed to initialize workspace_config table")?;

        // Epic 44: PR Manager — PRs gestionados por Aegis
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS managed_prs (
                pr_number         INTEGER PRIMARY KEY,
                title             TEXT NOT NULL,
                branch            TEXT NOT NULL,
                base_branch       TEXT NOT NULL DEFAULT 'main',
                url               TEXT NOT NULL,
                merge_mode        TEXT NOT NULL DEFAULT 'manual',
                auto_fix_ci       INTEGER NOT NULL DEFAULT 1,
                auto_fix_attempts INTEGER NOT NULL DEFAULT 0,
                status            TEXT NOT NULL DEFAULT 'open',
                created_at        TEXT NOT NULL,
                updated_at        TEXT NOT NULL
            )",
                [],
            )
            .context("Failed to initialize managed_prs table")?;

        // Replicación y Sincronización (Fase 3)
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS sync_metadata (
                device_id TEXT PRIMARY KEY,
                last_seq_num INTEGER NOT NULL DEFAULT 0,
                last_sync_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
                [],
            )
            .context("Failed to initialize sync_metadata table")?;

        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS sync_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                table_name TEXT NOT NULL,
                row_key TEXT NOT NULL,
                operation TEXT NOT NULL,
                data_json TEXT,
                client_id TEXT NOT NULL DEFAULT 'server',
                seq_num INTEGER NOT NULL,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
                [],
            )
            .context("Failed to initialize sync_log table")?;

        // EPIC 63 (CORE-412): Perfiles de voz autorizados por tenant para biometría multi-voz
        self.connection
            .execute(
                "CREATE TABLE IF NOT EXISTS enrolled_voices (
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                fingerprint_json TEXT NOT NULL,
                threshold REAL NOT NULL DEFAULT 0.78,
                sample_count INTEGER NOT NULL DEFAULT 1,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
                [],
            )
            .context("Failed to initialize enrolled_voices table")?;

        // CORE-440 (EPIC 67): esquema proactivo, vigilancias web y bóveda de sitios.
        self.connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS proactive_proposals (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    kind TEXT NOT NULL,
                    title TEXT NOT NULL,
                    rationale TEXT NOT NULL DEFAULT '',
                    payload_json TEXT NOT NULL,
                    confidence REAL NOT NULL DEFAULT 0.8,
                    source_sensor TEXT NOT NULL DEFAULT 'chronos',
                    status TEXT NOT NULL DEFAULT 'pending',
                    snoozed_until DATETIME,
                    expires_at DATETIME,
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );

                CREATE TABLE IF NOT EXISTS proactive_outbox (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    proposal_id INTEGER,
                    message_text TEXT NOT NULL,
                    priority TEXT NOT NULL DEFAULT 'normal',
                    status TEXT NOT NULL DEFAULT 'queued',
                    delivered_via TEXT,
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                    delivered_at DATETIME
                );

                CREATE TABLE IF NOT EXISTS proactive_feedback (
                    kind TEXT NOT NULL,
                    source_sensor TEXT NOT NULL,
                    approved_count INTEGER NOT NULL DEFAULT 0,
                    dismissed_count INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY (kind, source_sensor)
                );

                CREATE TABLE IF NOT EXISTS web_watchers (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    url TEXT NOT NULL,
                    instruction TEXT NOT NULL,
                    interval_minutes INTEGER NOT NULL DEFAULT 120,
                    last_content_hash TEXT,
                    last_summary TEXT,
                    last_checked_at DATETIME,
                    status TEXT NOT NULL DEFAULT 'active',
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );

                CREATE TABLE IF NOT EXISTS browser_domain_policies (
                    domain TEXT PRIMARY KEY,
                    trust_level TEXT NOT NULL DEFAULT 'standard',
                    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );

                CREATE TABLE IF NOT EXISTS site_credentials (
                    domain TEXT PRIMARY KEY,
                    username TEXT NOT NULL,
                    secret_b64 TEXT NOT NULL,
                    nonce_b64 TEXT NOT NULL,
                    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );

                CREATE TABLE IF NOT EXISTS dashboard_panels (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    title TEXT NOT NULL,
                    icon TEXT NOT NULL DEFAULT 'Sparkles',
                    spec_json TEXT NOT NULL,
                    position INTEGER NOT NULL DEFAULT 0,
                    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );

                CREATE INDEX IF NOT EXISTS idx_proactive_proposals_status
                    ON proactive_proposals(status, snoozed_until, expires_at);
                CREATE INDEX IF NOT EXISTS idx_proactive_outbox_status
                    ON proactive_outbox(status, priority);

                CREATE TABLE IF NOT EXISTS mobile_push_devices (
                    device_id TEXT PRIMARY KEY,
                    platform TEXT NOT NULL,
                    push_token TEXT NOT NULL,
                    app_version TEXT NOT NULL DEFAULT '',
                    updated_at INTEGER NOT NULL,
                    revoked_at INTEGER
                );

                CREATE TABLE IF NOT EXISTS chat_idempotency_keys (
                    client_msg_id TEXT PRIMARY KEY,
                    response_summary TEXT,
                    created_at INTEGER NOT NULL
                );",
            )
            .context("Failed to initialize EPIC 67 proactive tables")?;

        // CORE-468: columnas de entrega verificable y reintentos acotados del outbox.
        // Migración idempotente y no destructiva para bases existentes.
        for stmt in [
            "ALTER TABLE proactive_outbox ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE proactive_outbox ADD COLUMN last_error TEXT",
            "ALTER TABLE proactive_outbox ADD COLUMN next_retry_at DATETIME",
            "ALTER TABLE proactive_outbox ADD COLUMN card_payload_json TEXT",
        ] {
            if let Err(e) = self.connection.execute(stmt, []) {
                let msg = e.to_string().to_lowercase();
                if !msg.contains("duplicate column") {
                    return Err(anyhow::anyhow!(
                        "Failed to migrate proactive_outbox columns ({}): {}",
                        stmt,
                        e
                    ));
                }
            }
        }

        // CORE-469: bus anticipatorio, oportunidades, auditoría y undo log.
        self.init_anticipatory_schema()?;
        // CORE-470: open loops extraídos en IDLE.
        self.init_open_loops_schema()?;
        // CORE-471: Standing Orders, eventos de utilidad y entrega contextual.
        self.init_standing_orders_schema()?;
        // CORE-469: backfill idempotente de propuestas existentes. Un fallo no
        // debe impedir operar: el esquema queda listo y se reintenta al abrir.
        if let Err(err) = self.backfill_opportunities_from_proposals() {
            tracing::warn!(error = %err, "CORE-469: anticipatory backfill deferred/failed");
        }

        // CORE-420: backfill no destructivo (idempotente por marca en kv_store).
        // Si falla, el esquema queda operativo: degradation graceful.
        if let Err(err) = self.backfill_people_from_existing_data() {
            tracing::warn!(error = %err, "CORE-420: people backfill deferred/failed");
        }

        Ok(())
    }

    // ── Internal accessor (Epic 44) ──────────────────────────────────────
    pub fn connection(&self) -> &rusqlite::Connection {
        &self.connection
    }
}
