use anyhow::Result;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::info;

pub mod master;
pub use master::MasterEnclave;

const DEFAULT_TENANT_DB_POOL_SIZE: usize = 64;
const TENANT_DB_IDLE_TTL: Duration = Duration::from_secs(15 * 60);

type PoolCacheKey = (String, String);
type PersonRow = (
    String,
    Option<String>,
    Option<String>,
    String,
    String,
    String,
);

struct PooledEntry {
    key: PoolCacheKey,
    conn: Connection,
    last_used: Instant,
}

#[derive(Default)]
struct TenantDbPool {
    idle: VecDeque<PooledEntry>,
    initialized_schemas: HashSet<String>,
    generations: HashMap<String, u64>,
}

impl TenantDbPool {
    fn normalize_path(path: &str) -> String {
        path.replace('\\', "/")
    }

    fn generation_of(&self, db_path: &str) -> u64 {
        self.generations.get(db_path).copied().unwrap_or(0)
    }

    fn purge_expired(&mut self, now: Instant) {
        self.idle
            .retain(|entry| now.saturating_duration_since(entry.last_used) <= TENANT_DB_IDLE_TTL);
    }

    fn take(&mut self, key: &PoolCacheKey, now: Instant) -> Option<(Connection, u64)> {
        self.purge_expired(now);
        let idx = self.idle.iter().rposition(|entry| &entry.key == key)?;
        let entry = self.idle.remove(idx)?;
        let generation = self.generation_of(&key.0);
        Some((entry.conn, generation))
    }

    fn put(&mut self, key: PoolCacheKey, conn: Connection, expected_gen: u64, capacity: usize) {
        if capacity == 0 || self.generation_of(&key.0) != expected_gen {
            return;
        }
        if !Path::new(&key.0).exists() {
            return;
        }
        while self.idle.len() >= capacity {
            self.idle.pop_front();
        }
        self.idle.push_back(PooledEntry {
            key,
            conn,
            last_used: Instant::now(),
        });
    }

    fn evict_path(&mut self, db_path: &str) {
        let next_gen = self.generation_of(db_path).saturating_add(1);
        self.generations.insert(db_path.to_string(), next_gen);
        let norm_target = Self::normalize_path(db_path);
        self.idle
            .retain(|entry| Self::normalize_path(&entry.key.0) != norm_target);
        self.initialized_schemas.remove(db_path);
    }

    fn evict_tenant(&mut self, tenant_id: &str, current_db_path: &str) {
        self.evict_path(current_db_path);
        let suffix = format!("/users/{}/memory.db", tenant_id);
        let mut affected_paths: HashSet<String> = HashSet::new();
        for entry in &self.idle {
            if Self::normalize_path(&entry.key.0).ends_with(&suffix) {
                affected_paths.insert(entry.key.0.clone());
            }
        }
        for path in &self.initialized_schemas {
            if Self::normalize_path(path).ends_with(&suffix) {
                affected_paths.insert(path.clone());
            }
        }
        for path in affected_paths {
            self.evict_path(&path);
        }
    }

    #[cfg(test)]
    fn evict_prefix(&mut self, prefix: &str) {
        let norm_prefix = Self::normalize_path(prefix);
        let mut affected: HashSet<String> = HashSet::new();
        for entry in &self.idle {
            if Self::normalize_path(&entry.key.0).starts_with(&norm_prefix) {
                affected.insert(entry.key.0.clone());
            }
        }
        for path in &self.initialized_schemas {
            if Self::normalize_path(path).starts_with(&norm_prefix) {
                affected.insert(path.clone());
            }
        }
        for path in affected {
            self.evict_path(&path);
        }
    }
}

static TENANT_DB_POOL: LazyLock<Mutex<TenantDbPool>> =
    LazyLock::new(|| Mutex::new(TenantDbPool::default()));

fn configured_pool_capacity() -> usize {
    std::env::var("AEGIS_TENANT_DB_POOL_SIZE")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|n| n.clamp(1, 256))
        .unwrap_or(DEFAULT_TENANT_DB_POOL_SIZE)
}

fn tenant_db_path(tenant_id: &str) -> String {
    let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
    format!("{}/users/{}/memory.db", base_dir, tenant_id)
}

fn key_fingerprint(session_key: &str) -> String {
    hex::encode(Sha256::digest(session_key.as_bytes()))
}

/// CORE-440: deriva la llave AES-256 de la bóveda de credenciales de sitios con
/// un dominio de separación explícito para no reutilizar directamente la
/// `session_key` de SQLCipher.
fn derive_vault_key(session_key: &str) -> [u8; 32] {
    let digest = Sha256::digest(format!("{}::aegis_site_vault", session_key).as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

/// CORE-401: Escribe secretos o llaves privadas en disco con permisos restrictivos
/// (`0600` en Unix) para evitar lectura por otros usuarios locales.
pub fn write_secret_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(content)?;
        file.sync_all()?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(())
    }

    #[cfg(not(unix))]
    {
        std::fs::write(path, content)
    }
}

/// --- TENANT DB (SECURE ENCLAVE) ---
/// Gestiona una base de datos SQLite encriptada con SQLCipher por cada tenant,
/// reutilizando conexiones descifradas mediante un pool LRU en memoria (ADR-034 / CORE-402).
pub struct TenantDB {
    connection: ManuallyDrop<Connection>,
    pool_key: Option<PoolCacheKey>,
    generation: u64,
    /// CORE-440: llave maestra de la bóveda de sitios, derivada de la
    /// `session_key` con dominio separado (`::aegis_site_vault`). Nunca sale
    /// de este struct ni se serializa hacia prompts/logs.
    vault_key: [u8; 32],
}

impl Drop for TenantDB {
    fn drop(&mut self) {
        // SAFETY: `self.connection` is only taken once in `Drop::drop` and never accessed after.
        let conn = unsafe { ManuallyDrop::take(&mut self.connection) };
        if let Some(key) = self.pool_key.take() {
            let cap = configured_pool_capacity();
            let mut pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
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
        let trimmed_key = session_key.trim();
        if trimmed_key.is_empty() || trimmed_key == "default" {
            anyhow::bail!("Invalid or empty session key for tenant {}", tenant_id);
        }

        let db_path = tenant_db_path(tenant_id);
        let cache_key = (db_path.clone(), key_fingerprint(session_key));
        let vault_key = derive_vault_key(session_key);
        let disk_exists = Path::new(&db_path).exists();

        let (generation, schema_already_initialized) = {
            let mut pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
            if !disk_exists {
                // If an external cleanup removed the DB file, clear any stale cached handles/schema state.
                pool.evict_path(&db_path);
                (pool.generation_of(&db_path), false)
            } else if let Some((conn, generation)) = pool.take(&cache_key, Instant::now()) {
                return Ok(Self {
                    connection: ManuallyDrop::new(conn),
                    pool_key: Some(cache_key),
                    generation,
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
            vault_key,
        };

        if !schema_already_initialized {
            if let Err(err) = db.init_schema() {
                db.pool_key = None;
                return Err(err);
            }
            let mut pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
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
        let db_path = tenant_db_path(tenant_id);
        let mut pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
        pool.evict_tenant(tenant_id, &db_path);
    }

    /// CORE-403: Cierra ordenadamente todas las conexiones en el pool LRU durante el apagado.
    pub fn evict_all() {
        let mut pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
        pool.idle.clear();
        pool.initialized_schemas.clear();
        pool.generations.clear();
    }

    #[cfg(test)]
    pub(crate) fn evict_prefix_for_test(prefix: &str) {
        let mut pool = TENANT_DB_POOL.lock().unwrap_or_else(|e| e.into_inner());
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
        Self::evict_tenant(tenant_id);
        let db_path = tenant_db_path(tenant_id);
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
                    ON proactive_outbox(status, priority);",
            )
            .context("Failed to initialize EPIC 67 proactive tables")?;

        // CORE-420: backfill no destructivo (idempotente por marca en kv_store).
        // Si falla, el esquema queda operativo: degradation graceful.
        if let Err(err) = self.backfill_people_from_existing_data() {
            tracing::warn!(error = %err, "CORE-420: people backfill deferred/failed");
        }

        Ok(())
    }

    /// Registra una entrada en el diario de sincronización para replicación delta.
    pub fn record_sync_log(
        &self,
        table_name: &str,
        row_key: &str,
        operation: &str,
        data_json: Option<&str>,
    ) -> Result<()> {
        use anyhow::Context;
        // Obtener el próximo seq_num de forma monótona
        let next_seq: i64 = self
            .connection
            .query_row(
                "SELECT COALESCE(MAX(seq_num), 0) + 1 FROM sync_log",
                [],
                |row| row.get(0),
            )
            .unwrap_or(1);

        self.connection.execute(
            "INSERT INTO sync_log (table_name, row_key, operation, data_json, client_id, seq_num, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 'server', ?5, CURRENT_TIMESTAMP)",
            rusqlite::params![table_name, row_key, operation, data_json, next_seq],
        ).with_context(|| format!("Failed to record sync log entry for {}", table_name))?;

        Ok(())
    }

    /// Inserta o actualiza un valor en el almacén seguro.
    pub fn set_kv(&self, key: &str, value: &str) -> Result<()> {
        use anyhow::Context;
        self.connection.execute(
            "INSERT OR REPLACE INTO kv_store (key, value, updated_at) VALUES (?1, ?2, CURRENT_TIMESTAMP)",
            [key, value],
        ).with_context(|| format!("Failed to set KV: {}", key))?;

        // Evitamos registrar los tokens OAuth temporales o estados de onboarding
        if !key.starts_with("oauth_") && !key.starts_with("onboarding_") {
            let data = serde_json::json!({ "value": value });
            let _ = self.record_sync_log("kv_store", key, "UPDATE", Some(&data.to_string()));
        }

        Ok(())
    }

    /// Recupera un valor del almacén seguro.
    pub fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self
            .connection
            .prepare("SELECT value FROM kv_store WHERE key = ?1")?;
        let mut rows = stmt.query([key])?;

        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    pub fn set_oauth_token(
        &self,
        provider: &str,
        access_token: &str,
        refresh_token: Option<&str>,
        expires_in_secs: u64,
        scope: &str,
    ) -> Result<()> {
        let expiry = SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_secs()
            .saturating_add(expires_in_secs);

        self.set_kv(&format!("oauth_{}_access_token", provider), access_token)?;
        self.set_kv(&format!("oauth_{}_expiry", provider), &expiry.to_string())?;
        self.set_kv(&format!("oauth_{}_scope", provider), scope)?;
        if let Some(rt) = refresh_token {
            self.set_kv(&format!("oauth_{}_refresh_token", provider), rt)?;
        }
        Ok(())
    }

    pub fn get_valid_access_token(&self, provider: &str) -> Result<Option<String>> {
        let token = self.get_kv(&format!("oauth_{}_access_token", provider))?;
        let expiry = self.get_kv(&format!("oauth_{}_expiry", provider))?;
        match (token, expiry) {
            (Some(t), Some(exp)) => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
                let exp_secs: u64 = exp.parse().unwrap_or(0);
                if now + 60 < exp_secs {
                    Ok(Some(t))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        }
    }

    pub fn get_refresh_token(&self, provider: &str) -> Result<Option<String>> {
        self.get_kv(&format!("oauth_{}_refresh_token", provider))
    }

    // ── Internal accessor (Epic 44) ──────────────────────────────────────
    pub fn connection(&self) -> &rusqlite::Connection {
        &self.connection
    }

    // ── Managed PRs helpers (Epic 44) ─────────────────────────────────────
    pub fn pr_set_merge_mode(&self, pr_number: u64, mode: &str) -> Result<()> {
        use anyhow::Context;
        let now = chrono::Utc::now().to_rfc3339();
        self.connection
            .execute(
                "UPDATE managed_prs SET merge_mode = ?1, updated_at = ?2 WHERE pr_number = ?3",
                rusqlite::params![mode, now, pr_number as i64],
            )
            .context("Failed to update merge_mode")?;
        Ok(())
    }

    pub fn pr_set_auto_fix_ci(&self, pr_number: u64, enabled: bool) -> Result<()> {
        use anyhow::Context;
        let now = chrono::Utc::now().to_rfc3339();
        self.connection
            .execute(
                "UPDATE managed_prs SET auto_fix_ci = ?1, updated_at = ?2 WHERE pr_number = ?3",
                rusqlite::params![enabled as i64, now, pr_number as i64],
            )
            .context("Failed to update auto_fix_ci")?;
        Ok(())
    }

    // ── Workspace Config (Epic 44) ────────────────────────────────────────
    pub fn workspace_config_set(&self, key: &str, value: &str) -> Result<()> {
        use anyhow::Context;
        self.connection
            .execute(
                "INSERT OR REPLACE INTO workspace_config (key, value) VALUES (?1, ?2)",
                [key, value],
            )
            .with_context(|| format!("Failed to set workspace_config key: {}", key))?;
        Ok(())
    }

    pub fn workspace_config_get(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self
            .connection
            .prepare("SELECT value FROM workspace_config WHERE key = ?1")?;
        let mut rows = stmt.query([key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    pub fn get_oauth_scope(&self, provider: &str) -> Result<Option<String>> {
        self.get_kv(&format!("oauth_{}_scope", provider))
    }

    pub fn set_oauth_email(&self, provider: &str, email: &str) -> Result<()> {
        self.set_kv(&format!("oauth_{}_email", provider), email)
    }

    pub fn get_oauth_email(&self, provider: &str) -> Result<Option<String>> {
        self.get_kv(&format!("oauth_{}_email", provider))
    }

    pub fn set_oauth_client_config(
        &self,
        provider: &str,
        client_id: &str,
        client_secret: Option<&str>,
        redirect_uri: Option<&str>,
    ) -> Result<()> {
        let trimmed_id = client_id.trim();
        if !trimmed_id.is_empty() {
            self.set_kv(&format!("oauth_{}_client_id", provider), trimmed_id)?;
        }
        if let Some(secret) = client_secret {
            let trimmed_secret = secret.trim();
            if !trimmed_secret.is_empty() {
                self.set_kv(&format!("oauth_{}_client_secret", provider), trimmed_secret)?;
            }
        }
        if let Some(uri) = redirect_uri {
            self.set_kv(&format!("oauth_{}_redirect_uri", provider), uri.trim())?;
        }
        Ok(())
    }

    pub fn get_oauth_client_config(
        &self,
        provider: &str,
    ) -> Result<(Option<String>, Option<String>, Option<String>)> {
        let client_id = self
            .get_kv(&format!("oauth_{}_client_id", provider))?
            .filter(|s| !s.trim().is_empty());
        let client_secret = self
            .get_kv(&format!("oauth_{}_client_secret", provider))?
            .filter(|s| !s.trim().is_empty());
        let redirect_uri = self
            .get_kv(&format!("oauth_{}_redirect_uri", provider))?
            .filter(|s| !s.trim().is_empty());
        Ok((client_id, client_secret, redirect_uri))
    }

    pub fn clear_oauth_client_config(&self, provider: &str) -> Result<()> {
        for suffix in &["client_id", "client_secret", "redirect_uri"] {
            let _ = self.connection.execute(
                "DELETE FROM kv_store WHERE key = ?1",
                [&format!("oauth_{}_{}", provider, suffix)],
            );
        }
        Ok(())
    }

    pub fn is_oauth_connected(&self, provider: &str) -> Result<bool> {
        Ok(self.get_refresh_token(provider)?.is_some()
            || self.get_valid_access_token(provider)?.is_some())
    }

    pub fn revoke_oauth(&self, provider: &str) -> Result<()> {
        for suffix in &["access_token", "refresh_token", "expiry", "scope", "email"] {
            let _ = self.connection.execute(
                "DELETE FROM kv_store WHERE key = ?1",
                [&format!("oauth_{}_{}", provider, suffix)],
            );
        }
        Ok(())
    }
}

// ── CORE-440 (EPIC 67): propuestas proactivas, outbox, watchers y bóveda ────

const WEB_WATCHER_ROW_COLUMNS: &str = "id, name, url, instruction, interval_minutes, last_content_hash, last_summary, last_checked_at, status, created_at";

impl TenantDB {
    fn proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
        let payload_json: String = row.get(4)?;
        let payload = serde_json::from_str::<serde_json::Value>(&payload_json)
            .unwrap_or_else(|_| serde_json::json!({}));
        Ok(serde_json::json!({
            "id": row.get::<_, i64>(0)?,
            "kind": row.get::<_, String>(1)?,
            "title": row.get::<_, String>(2)?,
            "rationale": row.get::<_, String>(3)?,
            "payload_json": payload_json,
            "payload": payload,
            "confidence": row.get::<_, f64>(5)?,
            "source_sensor": row.get::<_, String>(6)?,
            "status": row.get::<_, String>(7)?,
            "snoozed_until": row.get::<_, Option<String>>(8)?,
            "expires_at": row.get::<_, Option<String>>(9)?,
            "created_at": row.get::<_, String>(10)?,
        }))
    }

    /// Inserta una propuesta accionable pendiente y devuelve su id.
    pub fn create_proactive_proposal(
        &self,
        kind: &str,
        title: &str,
        rationale: &str,
        payload_json: &str,
        confidence: f64,
        source_sensor: &str,
    ) -> Result<i64> {
        use anyhow::Context;
        let kind = kind.trim();
        let title = title.trim();
        if kind.is_empty() || title.is_empty() {
            anyhow::bail!("Proactive proposal requires non-empty kind and title");
        }
        // Validar que el payload sea JSON serializable antes de persistirlo.
        serde_json::from_str::<serde_json::Value>(payload_json)
            .context("Proactive proposal payload must be valid JSON")?;

        self.connection
            .execute(
                "INSERT INTO proactive_proposals
                    (kind, title, rationale, payload_json, confidence, source_sensor)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    kind,
                    title,
                    rationale,
                    payload_json,
                    confidence.clamp(0.0, 1.0),
                    source_sensor
                ],
            )
            .context("Failed to insert proactive proposal")?;
        let id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "id": id,
            "kind": kind,
            "title": title,
            "status": "pending",
            "source_sensor": source_sensor,
        });
        let _ = self.record_sync_log(
            "proactive_proposals",
            &id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );
        Ok(id)
    }

    /// Devuelve propuestas `pending` no expiradas y no silenciadas.
    pub fn list_pending_proposals(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, kind, title, rationale, payload_json, confidence,
                    source_sensor, status, snoozed_until, expires_at, created_at
             FROM proactive_proposals
             WHERE status = 'pending'
               AND (snoozed_until IS NULL OR datetime(snoozed_until) <= CURRENT_TIMESTAMP)
               AND (expires_at IS NULL OR datetime(expires_at) > CURRENT_TIMESTAMP)
             ORDER BY confidence DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.clamp(1, 200)], Self::proposal_from_row)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn get_proposal(&self, id: i64) -> Result<Option<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, kind, title, rationale, payload_json, confidence,
                    source_sensor, status, snoozed_until, expires_at, created_at
             FROM proactive_proposals WHERE id = ?1",
        )?;
        match stmt.query_row([id], Self::proposal_from_row) {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read proposal: {}", e)),
        }
    }

    /// Atomically claims a `pending` proposal by transitioning it to `processing`
    /// so concurrent approve requests cannot execute the same action twice.
    pub fn claim_pending_proposal(&self, id: i64) -> Result<Option<serde_json::Value>> {
        let changed = self
            .connection
            .execute(
                "UPDATE proactive_proposals
                 SET status = 'processing'
                 WHERE id = ?1 AND status = 'pending'",
                [id],
            )
            .map_err(|e| anyhow::anyhow!("Failed to claim proposal: {}", e))?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_proposal(id)
    }

    /// Reverts a `processing` proposal back to `pending` if execution fails.
    pub fn release_processing_proposal(&self, id: i64) -> Result<bool> {
        let changed = self
            .connection
            .execute(
                "UPDATE proactive_proposals
                 SET status = 'pending'
                 WHERE id = ?1 AND status = 'processing'",
                [id],
            )
            .map_err(|e| anyhow::anyhow!("Failed to release processing proposal: {}", e))?;
        Ok(changed > 0)
    }

    /// Resuelve una propuesta (`approved` / `dismissed` / `pending` para snooze)
    /// y actualiza `proactive_feedback` cuando corresponde.
    pub fn resolve_proposal(
        &self,
        id: i64,
        new_status: &str,
        snoozed_until: Option<&str>,
    ) -> Result<Option<serde_json::Value>> {
        let status = new_status.trim();
        if !matches!(status, "pending" | "approved" | "dismissed" | "expired") {
            anyhow::bail!("Invalid proposal status: {}", status);
        }

        let changed = self
            .connection
            .execute(
                "UPDATE proactive_proposals
                 SET status = ?2, snoozed_until = ?3
                 WHERE id = ?1",
                rusqlite::params![id, status, snoozed_until],
            )
            .map_err(|e| anyhow::anyhow!("Failed to resolve proposal: {}", e))?;
        if changed == 0 {
            return Ok(None);
        }

        if matches!(status, "approved" | "dismissed") {
            if let Ok((kind, sensor)) = self.connection.query_row(
                "SELECT kind, source_sensor FROM proactive_proposals WHERE id = ?1",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            ) {
                let (approved, dismissed) = if status == "approved" {
                    (1_i64, 0_i64)
                } else {
                    (0_i64, 1_i64)
                };
                let _ = self.connection.execute(
                    "INSERT INTO proactive_feedback
                        (kind, source_sensor, approved_count, dismissed_count)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(kind, source_sensor) DO UPDATE SET
                        approved_count = proactive_feedback.approved_count + excluded.approved_count,
                        dismissed_count = proactive_feedback.dismissed_count + excluded.dismissed_count",
                    rusqlite::params![kind, sensor, approved, dismissed],
                );
            }
            let data = serde_json::json!({ "id": id, "status": status });
            let _ = self.record_sync_log(
                "proactive_proposals",
                &id.to_string(),
                "UPDATE",
                Some(&data.to_string()),
            );
        }

        self.get_proposal(id)
    }

    pub fn get_proactive_feedback(&self, kind: &str, source_sensor: &str) -> Result<(i64, i64)> {
        match self.connection.query_row(
            "SELECT approved_count, dismissed_count
             FROM proactive_feedback
             WHERE kind = ?1 AND source_sensor = ?2",
            rusqlite::params![kind, source_sensor],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        ) {
            Ok(pair) => Ok(pair),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok((0, 0)),
            Err(e) => Err(anyhow::anyhow!("Failed to read proactive feedback: {}", e)),
        }
    }

    pub fn enqueue_proactive_outbox(
        &self,
        proposal_id: Option<i64>,
        message_text: &str,
        priority: &str,
    ) -> Result<i64> {
        let text = message_text.trim();
        if text.is_empty() {
            anyhow::bail!("Outbox message cannot be empty");
        }
        let priority = match priority.trim() {
            "high" | "critical" => priority.trim(),
            _ => "normal",
        };
        self.connection.execute(
            "INSERT INTO proactive_outbox (proposal_id, message_text, priority)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![proposal_id, text, priority],
        )?;
        let id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "id": id,
            "proposal_id": proposal_id,
            "priority": priority,
            "status": "queued",
        });
        let _ = self.record_sync_log(
            "proactive_outbox",
            &id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );
        Ok(id)
    }

    pub fn list_queued_outbox(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, proposal_id, message_text, priority, status, delivered_via,
                    created_at, delivered_at
             FROM proactive_outbox
             WHERE status = 'queued'
             ORDER BY CASE priority WHEN 'critical' THEN 0 WHEN 'high' THEN 1 ELSE 2 END,
                      id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.clamp(1, 200)], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "proposal_id": row.get::<_, Option<i64>>(1)?,
                "message_text": row.get::<_, String>(2)?,
                "priority": row.get::<_, String>(3)?,
                "status": row.get::<_, String>(4)?,
                "delivered_via": row.get::<_, Option<String>>(5)?,
                "created_at": row.get::<_, String>(6)?,
                "delivered_at": row.get::<_, Option<String>>(7)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Marca ítems de `proactive_outbox` como entregados. El sufijo de estado
    /// conserva la trazabilidad exigida por CORE-442 (`delivered_chat`).
    pub fn mark_outbox_delivered(&self, ids: &[i64], via: &str) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let status = match via {
            "chat_turn" => "delivered_chat",
            "ui_approve" => "delivered_ui",
            _ => "delivered_channel",
        };
        let mut total = 0usize;
        for id in ids {
            total += self.connection.execute(
                "UPDATE proactive_outbox
                 SET status = ?2, delivered_via = ?3, delivered_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND status = 'queued'",
                rusqlite::params![id, status, via],
            )?;
        }
        Ok(total)
    }

    pub fn mark_outbox_delivered_for_proposal(&self, proposal_id: i64, via: &str) -> Result<usize> {
        let ids: Vec<i64> = {
            let mut stmt = self.connection.prepare(
                "SELECT id FROM proactive_outbox WHERE proposal_id = ?1 AND status = 'queued'",
            )?;
            let mapped = stmt.query_map([proposal_id], |row| row.get(0))?;
            let collected: Vec<i64> = mapped.filter_map(|r| r.ok()).collect();
            collected
        };
        self.mark_outbox_delivered(&ids, via)
    }

    // ── Web watchers ────────────────────────────────────────────────────────

    pub fn create_web_watcher(
        &self,
        name: &str,
        url: &str,
        instruction: &str,
        interval_minutes: u32,
    ) -> Result<i64> {
        let name = name.trim();
        let url = url.trim();
        let instruction = instruction.trim();
        if name.is_empty() || url.is_empty() || instruction.is_empty() {
            anyhow::bail!("Web watcher requires name, url and instruction");
        }
        self.connection.execute(
            "INSERT INTO web_watchers (name, url, instruction, interval_minutes)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                name,
                url,
                instruction,
                interval_minutes.clamp(5, 10_080) as i64
            ],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn list_web_watchers(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let sql = format!(
            "SELECT {} FROM web_watchers ORDER BY id DESC LIMIT ?1",
            WEB_WATCHER_ROW_COLUMNS
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let rows = stmt.query_map([limit.clamp(1, 200)], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "name": row.get::<_, String>(1)?,
                "url": row.get::<_, String>(2)?,
                "instruction": row.get::<_, String>(3)?,
                "interval_minutes": row.get::<_, i64>(4)?,
                "last_content_hash": row.get::<_, Option<String>>(5)?,
                "last_summary": row.get::<_, Option<String>>(6)?,
                "last_checked_at": row.get::<_, Option<String>>(7)?,
                "status": row.get::<_, String>(8)?,
                "created_at": row.get::<_, String>(9)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn update_web_watcher_check(
        &self,
        id: i64,
        content_hash: Option<&str>,
        summary: Option<&str>,
    ) -> Result<bool> {
        let rows = self.connection.execute(
            "UPDATE web_watchers
             SET last_content_hash = COALESCE(?2, last_content_hash),
                 last_summary = COALESCE(?3, last_summary),
                 last_checked_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            rusqlite::params![id, content_hash, summary],
        )?;
        Ok(rows > 0)
    }

    pub fn set_web_watcher_status(&self, id: i64, status: &str) -> Result<bool> {
        let rows = self.connection.execute(
            "UPDATE web_watchers SET status = ?2 WHERE id = ?1",
            rusqlite::params![id, status.trim()],
        )?;
        Ok(rows > 0)
    }

    pub fn delete_web_watcher(&self, id: i64) -> Result<bool> {
        let rows = self
            .connection
            .execute("DELETE FROM web_watchers WHERE id = ?1", [id])?;
        Ok(rows > 0)
    }

    // ── Políticas de dominio del navegador ───────────────────────────────────

    pub fn set_browser_domain_policy(&self, domain: &str, trust_level: &str) -> Result<()> {
        let domain = domain.trim().to_lowercase();
        if domain.is_empty() {
            anyhow::bail!("Domain cannot be empty");
        }
        let trust = match trust_level.trim() {
            "ask_always" | "restricted" => "ask_always",
            "trusted_non_financial" | "trusted" => "trusted_non_financial",
            _ => "standard",
        };
        self.connection.execute(
            "INSERT INTO browser_domain_policies (domain, trust_level, updated_at)
             VALUES (?1, ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(domain) DO UPDATE SET
                trust_level = excluded.trust_level,
                updated_at = CURRENT_TIMESTAMP",
            rusqlite::params![domain, trust],
        )?;
        Ok(())
    }

    pub fn get_browser_domain_policy(&self, domain: &str) -> Result<Option<String>> {
        let domain = domain.trim().to_lowercase();
        match self.connection.query_row(
            "SELECT trust_level FROM browser_domain_policies WHERE domain = ?1",
            [domain],
            |row| row.get(0),
        ) {
            Ok(level) => Ok(Some(level)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read domain policy: {}", e)),
        }
    }

    pub fn list_browser_domain_policies(&self) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT domain, trust_level, updated_at
             FROM browser_domain_policies ORDER BY domain ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(serde_json::json!({
                "domain": row.get::<_, String>(0)?,
                "trust_level": row.get::<_, String>(1)?,
                "updated_at": row.get::<_, String>(2)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    // ── Bóveda de credenciales de sitios ─────────────────────────────────────

    fn vault_cipher(&self) -> Result<aes_gcm::Aes256Gcm> {
        use aes_gcm::{aead::KeyInit, Aes256Gcm};
        Aes256Gcm::new_from_slice(&self.vault_key)
            .map_err(|e| anyhow::anyhow!("Failed to initialize site vault cipher: {}", e))
    }

    pub fn upsert_site_credential(&self, domain: &str, username: &str, secret: &str) -> Result<()> {
        use aes_gcm::aead::Aead;
        use aes_gcm::Nonce;
        use argon2::password_hash::rand_core::{OsRng, RngCore};
        use base64::{prelude::BASE64_STANDARD, Engine};

        let domain = domain.trim().to_lowercase();
        let username = username.trim();
        let secret = secret.trim();
        if domain.is_empty() || username.is_empty() || secret.is_empty() {
            anyhow::bail!("Site credential requires domain, username and secret");
        }

        let cipher = self.vault_cipher()?;
        let mut nonce_bytes = [0u8; 12];
        OsRng.fill_bytes(&mut nonce_bytes);
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), secret.as_bytes())
            .map_err(|e| anyhow::anyhow!("Failed to encrypt site secret: {}", e))?;

        let secret_b64 = BASE64_STANDARD.encode(ciphertext);
        let nonce_b64 = BASE64_STANDARD.encode(nonce_bytes);
        self.connection.execute(
            "INSERT INTO site_credentials (domain, username, secret_b64, nonce_b64, updated_at)
             VALUES (?1, ?2, ?3, ?4, CURRENT_TIMESTAMP)
             ON CONFLICT(domain) DO UPDATE SET
                username = excluded.username,
                secret_b64 = excluded.secret_b64,
                nonce_b64 = excluded.nonce_b64,
                updated_at = CURRENT_TIMESTAMP",
            rusqlite::params![domain, username, secret_b64, nonce_b64],
        )?;
        Ok(())
    }

    /// Solo para inyección ciega desde el ejecutor CDP. Nunca serializar.
    pub fn get_site_credential_secret(&self, domain: &str) -> Result<Option<(String, String)>> {
        use aes_gcm::aead::Aead;
        use aes_gcm::Nonce;
        use base64::{prelude::BASE64_STANDARD, Engine};

        let domain = domain.trim().to_lowercase();
        let row = match self.connection.query_row(
            "SELECT username, secret_b64, nonce_b64 FROM site_credentials WHERE domain = ?1",
            [domain],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        ) {
            Ok(row) => row,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(anyhow::anyhow!("Failed to read site credential: {}", e)),
        };

        let (username, secret_b64, nonce_b64) = row;
        let nonce_bytes = BASE64_STANDARD
            .decode(nonce_b64)
            .map_err(|e| anyhow::anyhow!("Invalid site credential nonce: {}", e))?;
        if nonce_bytes.len() != 12 {
            anyhow::bail!("Invalid site credential nonce length");
        }
        let ciphertext = BASE64_STANDARD
            .decode(secret_b64)
            .map_err(|e| anyhow::anyhow!("Invalid site credential ciphertext: {}", e))?;
        let cipher = self.vault_cipher()?;
        let plaintext = cipher
            .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_slice())
            .map_err(|_| anyhow::anyhow!("Failed to decrypt site credential"))?;
        let secret = String::from_utf8(plaintext)
            .map_err(|e| anyhow::anyhow!("Decrypted site secret is not UTF-8: {}", e))?;
        Ok(Some((username, secret)))
    }

    /// Listado seguro: jamás incluye `secret_b64`, `nonce_b64` ni el plaintext.
    pub fn list_site_credentials(&self) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT domain, username, updated_at FROM site_credentials ORDER BY domain ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(serde_json::json!({
                "domain": row.get::<_, String>(0)?,
                "username": row.get::<_, String>(1)?,
                "updated_at": row.get::<_, String>(2)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn delete_site_credential(&self, domain: &str) -> Result<bool> {
        let domain = domain.trim().to_lowercase();
        let rows = self
            .connection
            .execute("DELETE FROM site_credentials WHERE domain = ?1", [domain])?;
        Ok(rows > 0)
    }

    // ── CORE-449: Paneles Dinámicos Declarativos del Dashboard ───────────────

    pub fn validate_dashboard_panel_spec(spec: &serde_json::Value) -> Result<()> {
        let blocks = spec
            .get("blocks")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow::anyhow!("spec_json debe incluir un arreglo 'blocks' no vacío"))?;
        if blocks.is_empty() || blocks.len() > 12 {
            anyhow::bail!("'blocks' debe tener entre 1 y 12 bloques declarativos");
        }

        const ALLOWED_KPI_SOURCES: &[&str] = &[
            "ledger_category_month_total",
            "ledger_month_total",
            "pending_reminders_count",
            "active_watchers_count",
            "pending_proposals_count",
        ];

        for (idx, block) in blocks.iter().enumerate() {
            let kind = block
                .get("type")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .ok_or_else(|| anyhow::anyhow!("Bloque #{} sin campo 'type'", idx))?;

            match kind {
                "kpi_stat" => {
                    let source = block
                        .get("source")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if !ALLOWED_KPI_SOURCES.contains(&source) {
                        anyhow::bail!(
                            "Bloque #{} kpi_stat: 'source' inválido '{}'. Permitidos: {:?}",
                            idx,
                            source,
                            ALLOWED_KPI_SOURCES
                        );
                    }
                }
                "budget_progress" => {
                    let limit = block
                        .get("limit_amount")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    if !limit.is_finite() || limit <= 0.0 {
                        anyhow::bail!(
                            "Bloque #{} budget_progress requiere 'limit_amount' > 0",
                            idx
                        );
                    }
                }
                "watcher_status_list" | "upcoming_agenda" => {}
                "checklist" => {
                    let items = block
                        .get("items")
                        .and_then(|v| v.as_array())
                        .ok_or_else(|| anyhow::anyhow!("Bloque #{} checklist requiere 'items'", idx))?;
                    for (j, item) in items.iter().enumerate() {
                        let label = item.get("label").and_then(|v| v.as_str()).unwrap_or("");
                        if label.trim().is_empty() {
                            anyhow::bail!("Checklist bloque #{} item #{} sin 'label'", idx, j);
                        }
                    }
                }
                other => {
                    anyhow::bail!(
                        "Tipo de bloque desconocido '{}'. Permitidos: kpi_stat, budget_progress, watcher_status_list, upcoming_agenda, checklist",
                        other
                    );
                }
            }
        }
        Ok(())
    }

    pub fn create_dashboard_panel(
        &self,
        title: &str,
        icon: &str,
        spec: &serde_json::Value,
    ) -> Result<i64> {
        let title = title.trim();
        if title.is_empty() {
            anyhow::bail!("El título del panel no puede estar vacío");
        }
        Self::validate_dashboard_panel_spec(spec)?;
        let icon = if icon.trim().is_empty() {
            "Sparkles"
        } else {
            icon.trim()
        };
        let next_pos: i64 = self
            .connection
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM dashboard_panels",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let spec_str = serde_json::to_string(spec)?;
        self.connection.execute(
            "INSERT INTO dashboard_panels (title, icon, spec_json, position)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![title, icon, spec_str, next_pos],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn update_dashboard_panel(
        &self,
        id: i64,
        title: Option<&str>,
        icon: Option<&str>,
        spec: Option<&serde_json::Value>,
    ) -> Result<bool> {
        if let Some(s) = spec {
            Self::validate_dashboard_panel_spec(s)?;
        }
        let spec_str = spec.map(serde_json::to_string).transpose()?;
        let changed = self.connection.execute(
            "UPDATE dashboard_panels
             SET title = COALESCE(?2, title),
                 icon = COALESCE(?3, icon),
                 spec_json = COALESCE(?4, spec_json),
                 updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            rusqlite::params![id, title, icon, spec_str],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_dashboard_panel(&self, id: i64) -> Result<bool> {
        let changed = self
            .connection
            .execute("DELETE FROM dashboard_panels WHERE id = ?1", [id])?;
        Ok(changed > 0)
    }

    pub fn toggle_dashboard_panel_checklist(
        &self,
        panel_id: i64,
        item_id: &str,
        done: bool,
    ) -> Result<bool> {
        let spec_raw: String = match self.connection.query_row(
            "SELECT spec_json FROM dashboard_panels WHERE id = ?1",
            [panel_id],
            |row| row.get(0),
        ) {
            Ok(s) => s,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        let mut spec: serde_json::Value = serde_json::from_str(&spec_raw)?;
        let mut found = false;
        if let Some(blocks) = spec.get_mut("blocks").and_then(|v| v.as_array_mut()) {
            for block in blocks {
                if block.get("type").and_then(|v| v.as_str()) == Some("checklist") {
                    if let Some(items) = block.get_mut("items").and_then(|v| v.as_array_mut()) {
                        for item in items {
                            if item.get("id").and_then(|v| v.as_str()) == Some(item_id) {
                                item["done"] = serde_json::Value::Bool(done);
                                found = true;
                            }
                        }
                    }
                }
            }
        }
        if !found {
            return Ok(false);
        }
        self.update_dashboard_panel(panel_id, None, None, Some(&spec))
    }

    fn month_expense_total(&self, category: Option<&str>) -> Result<f64> {
        let month_prefix = chrono::Local::now().format("%Y-%m").to_string();
        let pattern = format!("{}%", month_prefix);
        let total: f64 = match category.map(str::trim).filter(|c| !c.is_empty()) {
            Some(cat) => self.connection.query_row(
                "SELECT COALESCE(SUM(amount), 0.0)
                 FROM expenses
                 WHERE LOWER(category) = LOWER(?1) AND created_at LIKE ?2",
                rusqlite::params![cat, pattern],
                |row| row.get(0),
            )?,
            None => self.connection.query_row(
                "SELECT COALESCE(SUM(amount), 0.0)
                 FROM expenses
                 WHERE created_at LIKE ?1",
                [pattern],
                |row| row.get(0),
            )?,
        };
        Ok(total)
    }

    pub fn list_hydrated_dashboard_panels(&self) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, title, icon, spec_json, position, updated_at
             FROM dashboard_panels
             ORDER BY position ASC, id ASC",
        )?;
        let raw_rows: Vec<(i64, String, String, String, i64, String)> = stmt
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let all_watchers = self.list_web_watchers(20).unwrap_or_default();
        let all_reminders = self.get_reminders(30).unwrap_or_default();
        let pending_proposals = self.list_pending_proposals(20).unwrap_or_default();

        let mut panels = Vec::with_capacity(raw_rows.len());
        for (id, title, icon, spec_raw, position, updated_at) in raw_rows {
            let mut spec: serde_json::Value =
                serde_json::from_str(&spec_raw).unwrap_or_else(|_| serde_json::json!({ "blocks": [] }));

            if let Some(blocks) = spec.get_mut("blocks").and_then(|v| v.as_array_mut()) {
                for block in blocks {
                    let kind = block
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    match kind.as_str() {
                        "kpi_stat" => {
                            let source = block
                                .get("source")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let cat = block.get("category").and_then(|v| v.as_str());
                            let value: serde_json::Value = match source {
                                "ledger_category_month_total" | "ledger_month_total" => {
                                    serde_json::json!(self.month_expense_total(cat).unwrap_or(0.0))
                                }
                                "pending_reminders_count" => serde_json::json!(
                                    all_reminders
                                        .iter()
                                        .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some("pending"))
                                        .count()
                                ),
                                "active_watchers_count" => serde_json::json!(
                                    all_watchers
                                        .iter()
                                        .filter(|w| w.get("status").and_then(|v| v.as_str()) == Some("active"))
                                        .count()
                                ),
                                "pending_proposals_count" => {
                                    serde_json::json!(pending_proposals.len())
                                }
                                _ => serde_json::json!(0),
                            };
                            block["value"] = value;
                        }
                        "budget_progress" => {
                            let cat = block.get("category").and_then(|v| v.as_str());
                            let spent = self.month_expense_total(cat).unwrap_or(0.0);
                            block["spent_amount"] = serde_json::json!(spent);
                        }
                        "watcher_status_list" => {
                            let lim = block.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                            let items: Vec<_> = all_watchers.iter().take(lim).cloned().collect();
                            block["watchers"] = serde_json::Value::Array(items);
                        }
                        "upcoming_agenda" => {
                            let lim = block.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                            let kw = block
                                .get("keyword")
                                .and_then(|v| v.as_str())
                                .map(|s| s.trim().to_lowercase())
                                .unwrap_or_default();
                            let items: Vec<_> = all_reminders
                                .iter()
                                .filter(|r| {
                                    r.get("status").and_then(|v| v.as_str()) == Some("pending")
                                        && (kw.is_empty()
                                            || r.get("description")
                                                .and_then(|v| v.as_str())
                                                .map(|d| d.to_lowercase().contains(&kw))
                                                .unwrap_or(false))
                                })
                                .take(lim)
                                .cloned()
                                .collect();
                            block["items"] = serde_json::Value::Array(items);
                        }
                        _ => {}
                    }
                }
            }

            panels.push(serde_json::json!({
                "id": id,
                "title": title,
                "icon": icon,
                "spec": spec,
                "position": position,
                "updated_at": updated_at,
            }));
        }
        Ok(panels)
    }
}

const PERSONA_KEY: &str = "agent_persona";
const PERSONA_MAX_LEN: usize = 4000;
const ONBOARDING_STEP_KEY: &str = "onboarding_step";
const ONBOARDING_NAME_KEY: &str = "onboarding_pending_name";

impl TenantDB {
    pub fn set_persona(&self, persona: &str) -> Result<()> {
        anyhow::ensure!(
            persona.len() <= PERSONA_MAX_LEN,
            "Persona exceeds maximum length of {} characters",
            PERSONA_MAX_LEN
        );
        self.set_kv(PERSONA_KEY, persona)
    }

    pub fn get_persona(&self) -> Result<Option<String>> {
        self.get_kv(PERSONA_KEY)
    }

    pub fn delete_persona(&self) -> Result<()> {
        use anyhow::Context;
        self.connection
            .execute("DELETE FROM kv_store WHERE key = ?1", [PERSONA_KEY])
            .context("Failed to delete agent persona")?;
        Ok(())
    }

    /// Retorna el step actual del onboarding:
    /// None = no iniciado, Some("name") = esperando nombre, Some("style") = esperando estilo
    pub fn get_onboarding_step(&self) -> Result<Option<String>> {
        self.get_kv(ONBOARDING_STEP_KEY)
    }

    pub fn set_onboarding_step(&self, step: &str) -> Result<()> {
        self.set_kv(ONBOARDING_STEP_KEY, step)
    }

    pub fn clear_onboarding(&self) -> Result<()> {
        self.connection.execute(
            "DELETE FROM kv_store WHERE key IN (?1, ?2)",
            [ONBOARDING_STEP_KEY, ONBOARDING_NAME_KEY],
        )?;
        Ok(())
    }

    pub fn set_onboarding_name(&self, name: &str) -> Result<()> {
        self.set_kv(ONBOARDING_NAME_KEY, name)
    }

    pub fn get_onboarding_name(&self) -> Result<Option<String>> {
        self.get_kv(ONBOARDING_NAME_KEY)
    }

    // --- LEDGER METHODS ---
    pub fn add_expense(
        &self,
        amount: f64,
        description: &str,
        category: Option<&str>,
    ) -> Result<()> {
        use anyhow::Context;
        self.connection
            .execute(
                "INSERT INTO expenses (amount, description, category) VALUES (?1, ?2, ?3)",
                (amount, description, category),
            )
            .context("Failed to insert expense")?;

        let row_id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "amount": amount,
            "description": description,
            "category": category
        });
        let _ = self.record_sync_log(
            "expenses",
            &row_id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );

        Ok(())
    }

    pub fn get_expenses(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, amount, description, category, created_at FROM expenses ORDER BY created_at DESC LIMIT ?1"
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "amount": row.get::<_, f64>(1)?,
                "description": row.get::<_, String>(2)?,
                "category": row.get::<_, Option<String>>(3)?,
                "created_at": row.get::<_, String>(4)?,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn delete_expense(&self, id: i64) -> Result<bool> {
        let affected = self
            .connection
            .execute("DELETE FROM expenses WHERE id = ?1", [id])?;
        if affected > 0 {
            let _ = self.record_sync_log("expenses", &id.to_string(), "DELETE", None);
        }
        Ok(affected > 0)
    }

    // --- CHRONOS METHODS ---
    pub fn add_reminder(&self, remind_at: &str, description: &str) -> Result<()> {
        self.add_reminder_with_recurrence(remind_at, description, None)?;
        Ok(())
    }

    pub fn add_reminder_with_recurrence(
        &self,
        remind_at: &str,
        description: &str,
        recurrence: Option<&str>,
    ) -> Result<i64> {
        use anyhow::Context;
        let rec = recurrence.map(normalize_recurrence).unwrap_or_default();
        self.connection
            .execute(
                "INSERT INTO reminders (remind_at, description, recurrence) VALUES (?1, ?2, ?3)",
                rusqlite::params![remind_at, description, rec],
            )
            .context("Failed to insert reminder")?;

        let row_id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "id": row_id,
            "remind_at": remind_at,
            "description": description,
            "status": "pending",
            "recurrence": rec
        });
        let _ = self.record_sync_log(
            "reminders",
            &row_id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );

        Ok(row_id)
    }

    pub fn get_reminders(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, remind_at, description, status, COALESCE(recurrence, ''), created_at
             FROM reminders
             ORDER BY CASE WHEN status = 'pending' THEN 0 ELSE 1 END, remind_at ASC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "remind_at": row.get::<_, String>(1)?,
                "description": row.get::<_, String>(2)?,
                "status": row.get::<_, String>(3)?,
                "recurrence": row.get::<_, String>(4)?,
                "created_at": row.get::<_, String>(5)?,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    fn resolve_reminder_ids(&self, id_or_match: &str, only_pending: bool) -> Result<Vec<i64>> {
        let trimmed = id_or_match.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let id_candidate = trimmed.trim_start_matches('#').trim();
        let status_clause = if only_pending {
            "status != 'completed' AND "
        } else {
            ""
        };
        if let Ok(id) = id_candidate.parse::<i64>() {
            let sql = format!("SELECT id FROM reminders WHERE {}id = ?1", status_clause);
            let mut stmt = self.connection.prepare(&sql)?;
            let ids: Vec<i64> = stmt
                .query_map([id], |row| row.get(0))?
                .filter_map(|r| r.ok())
                .collect();
            return Ok(ids);
        }

        let pattern = format!("%{}%", trimmed.to_lowercase());
        let sql = format!(
            "SELECT id FROM reminders WHERE {}LOWER(description) LIKE ?1 ORDER BY id ASC",
            status_clause
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let ids: Vec<i64> = stmt
            .query_map([pattern], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    pub fn update_reminder(
        &self,
        id_or_match: &str,
        new_remind_at: Option<&str>,
        new_description: Option<&str>,
        new_recurrence: Option<&str>,
    ) -> Result<usize> {
        let ids = self.resolve_reminder_ids(id_or_match, false)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let norm_rec = new_recurrence.map(normalize_recurrence);
        let mut updated = 0usize;
        for id in ids {
            let mut count = 0usize;
            if let Some(remind_at) = new_remind_at.filter(|s| !s.trim().is_empty()) {
                count += self.connection.execute(
                    "UPDATE reminders SET remind_at = ?1, status = 'pending' WHERE id = ?2",
                    rusqlite::params![remind_at.trim(), id],
                )?;
            }
            if let Some(desc) = new_description.filter(|s| !s.trim().is_empty()) {
                let c = self.connection.execute(
                    "UPDATE reminders SET description = ?1 WHERE id = ?2",
                    rusqlite::params![desc.trim(), id],
                )?;
                count = count.max(c);
            }
            if let Some(ref rec) = norm_rec {
                let c = self.connection.execute(
                    "UPDATE reminders SET recurrence = ?1, status = 'pending' WHERE id = ?2",
                    rusqlite::params![rec, id],
                )?;
                count = count.max(c);
            }
            if count > 0 {
                updated += 1;
                let data = serde_json::json!({
                    "id": id,
                    "remind_at": new_remind_at,
                    "description": new_description,
                    "recurrence": norm_rec,
                });
                let _ = self.record_sync_log(
                    "reminders",
                    &id.to_string(),
                    "UPDATE",
                    Some(&data.to_string()),
                );
            }
        }
        Ok(updated)
    }

    pub fn delete_reminder(&self, id_or_match: &str) -> Result<usize> {
        let ids = self.resolve_reminder_ids(id_or_match, false)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let mut deleted = 0usize;
        for id in ids {
            let n = self
                .connection
                .execute("DELETE FROM reminders WHERE id = ?1", [id])?;
            if n > 0 {
                deleted += n;
                let _ = self.record_sync_log("reminders", &id.to_string(), "DELETE", None);
            }
        }
        Ok(deleted)
    }

    pub fn fire_due_reminders(
        &self,
        now_local: chrono::DateTime<chrono::Local>,
    ) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, remind_at, description, COALESCE(recurrence, '')
             FROM reminders
             WHERE status = 'pending'
             ORDER BY remind_at ASC, id ASC",
        )?;
        let rows: Vec<(i64, String, String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();

        let now_naive = now_local.naive_local();
        let mut fired = Vec::new();

        for (id, remind_at, desc, recurrence) in rows {
            let Some(scheduled) = parse_reminder_datetime(&remind_at) else {
                continue;
            };
            if scheduled > now_naive {
                continue;
            }

            let norm_rec = normalize_recurrence(&recurrence);
            if let Some(mut next_dt) = compute_next_occurrence(scheduled, &norm_rec) {
                while next_dt <= now_naive {
                    match compute_next_occurrence(next_dt, &norm_rec) {
                        Some(step) => next_dt = step,
                        None => break,
                    }
                }
                let next_str = next_dt.format("%Y-%m-%d %H:%M").to_string();
                let changed = self.connection.execute(
                    "UPDATE reminders SET remind_at = ?1 WHERE id = ?2 AND remind_at = ?3 AND status = 'pending'",
                    rusqlite::params![next_str, id, remind_at],
                )?;
                if changed > 0 {
                    fired.push(serde_json::json!({
                        "id": id,
                        "description": desc,
                        "remind_at": remind_at,
                        "next_remind_at": next_str,
                        "recurrence": norm_rec,
                    }));
                }
            } else {
                let changed = self.connection.execute(
                    "UPDATE reminders SET status = 'completed' WHERE id = ?1 AND status = 'pending'",
                    [id],
                )?;
                if changed > 0 {
                    fired.push(serde_json::json!({
                        "id": id,
                        "description": desc,
                        "remind_at": remind_at,
                        "next_remind_at": serde_json::Value::Null,
                        "recurrence": "",
                    }));
                }
            }
        }

        Ok(fired)
    }

    // --- CORE-375: PERSONAL ASSISTANT METHODS ---

    pub fn update_personal_fact(
        &self,
        id: i64,
        category: Option<&str>,
        fact: &str,
        source: &str,
    ) -> Result<bool> {
        use anyhow::Context;
        let trimmed_fact = fact.trim();
        if trimmed_fact.is_empty() {
            anyhow::bail!("El hecho a actualizar no puede estar vacío");
        }

        let existing_cat: Option<String> = self
            .connection
            .query_row(
                "SELECT category FROM personal_facts WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .ok();
        let Some(old_cat) = existing_cat else {
            return Ok(false);
        };

        let cat = category
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&old_cat);
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };

        let rows = self
            .connection
            .execute(
                "UPDATE personal_facts \
                 SET category = ?1, fact = ?2, source = ?3, created_at = CURRENT_TIMESTAMP \
                 WHERE id = ?4",
                rusqlite::params![cat, trimmed_fact, src, id],
            )
            .context("Failed to update personal fact")?;

        if rows > 0 {
            let data = serde_json::json!({
                "id": id,
                "category": cat,
                "fact": trimmed_fact,
                "source": src
            });
            let _ = self.record_sync_log(
                "personal_facts",
                &id.to_string(),
                "UPDATE",
                Some(&data.to_string()),
            );
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn deduplicate_personal_facts(&self) -> Result<usize> {
        let mut stmt = self
            .connection
            .prepare("SELECT id, category, fact FROM personal_facts ORDER BY id DESC")?;
        let rows: Vec<(i64, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let mut kept: Vec<(i64, String, String)> = Vec::new();
        let mut removed = 0usize;
        for (id, cat, fact) in rows {
            if kept
                .iter()
                .any(|(_, kc, kf)| facts_share_topic(&cat, &fact, kc, kf))
            {
                if self.delete_personal_fact(id).unwrap_or(false) {
                    removed += 1;
                }
            } else {
                kept.push((id, cat, fact));
            }
        }
        Ok(removed)
    }

    pub fn upsert_personal_fact(
        &self,
        target_id: Option<i64>,
        category: &str,
        fact: &str,
        source: &str,
    ) -> Result<PersonalFactUpsertOutcome> {
        use anyhow::Context;
        let trimmed_fact = fact.trim();
        if trimmed_fact.is_empty() {
            anyhow::bail!("El hecho a recordar no puede estar vacío");
        }

        let cat = if category.trim().is_empty() {
            "general"
        } else {
            category.trim()
        };
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };

        if let Some(tid) = target_id {
            let prev: Option<String> = self
                .connection
                .query_row(
                    "SELECT fact FROM personal_facts WHERE id = ?1",
                    [tid],
                    |row| row.get(0),
                )
                .ok();
            if let Some(previous_fact) = prev {
                self.update_personal_fact(tid, Some(cat), trimmed_fact, src)?;
                // Eliminar duplicados antiguos del mismo tópico si existieran
                let mut stmt = self
                    .connection
                    .prepare("SELECT id, category, fact FROM personal_facts WHERE id != ?1")?;
                let others: Vec<(i64, String, String)> = stmt
                    .query_map([tid], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                    .filter_map(|r| r.ok())
                    .collect();
                drop(stmt);
                for (oid, ocat, ofact) in others {
                    if facts_share_topic(cat, trimmed_fact, &ocat, &ofact) {
                        let _ = self.delete_personal_fact(oid);
                    }
                }
                return Ok(PersonalFactUpsertOutcome::Updated {
                    id: tid,
                    previous_fact,
                });
            }
        }

        let mut stmt = self
            .connection
            .prepare("SELECT id, category, fact FROM personal_facts ORDER BY id DESC")?;
        let existing_rows: Vec<(i64, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        if let Some((exact_id, _, _)) = existing_rows
            .iter()
            .find(|(_, _, ef)| ef.trim().eq_ignore_ascii_case(trimmed_fact))
        {
            let primary_id = *exact_id;
            for (oid, ocat, ofact) in &existing_rows {
                if *oid != primary_id && facts_share_topic(cat, trimmed_fact, ocat, ofact) {
                    let _ = self.delete_personal_fact(*oid);
                }
            }
            return Ok(PersonalFactUpsertOutcome::AlreadyKnown { id: primary_id });
        }

        let matching: Vec<(i64, String)> = existing_rows
            .iter()
            .filter(|(_, ecat, efact)| facts_share_topic(cat, trimmed_fact, ecat, efact))
            .map(|(eid, _, efact)| (*eid, efact.clone()))
            .collect();

        if let Some((primary_id, previous_fact)) = matching.first().cloned() {
            self.update_personal_fact(primary_id, Some(cat), trimmed_fact, src)?;
            for (dup_id, _) in matching.iter().skip(1) {
                let _ = self.delete_personal_fact(*dup_id);
            }
            return Ok(PersonalFactUpsertOutcome::Updated {
                id: primary_id,
                previous_fact,
            });
        }

        self.connection
            .execute(
                "INSERT INTO personal_facts (category, fact, source) VALUES (?1, ?2, ?3)",
                [cat, trimmed_fact, src],
            )
            .context("Failed to insert personal fact")?;

        let row_id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "category": cat,
            "fact": trimmed_fact,
            "source": src
        });
        let _ = self.record_sync_log(
            "personal_facts",
            &row_id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );

        Ok(PersonalFactUpsertOutcome::Inserted { id: row_id })
    }

    pub fn add_personal_fact(&self, category: &str, fact: &str, source: &str) -> Result<bool> {
        let outcome = self.upsert_personal_fact(None, category, fact, source)?;
        Ok(matches!(
            outcome,
            PersonalFactUpsertOutcome::Inserted { .. } | PersonalFactUpsertOutcome::Updated { .. }
        ))
    }

    pub fn get_personal_facts(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let _ = self.deduplicate_personal_facts();
        let mut stmt = self.connection.prepare(
            "SELECT id, category, fact, source, created_at FROM personal_facts ORDER BY id DESC LIMIT ?1"
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "category": row.get::<_, String>(1)?,
                "fact": row.get::<_, String>(2)?,
                "source": row.get::<_, String>(3)?,
                "created_at": row.get::<_, String>(4)?,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn delete_personal_fact(&self, id: i64) -> Result<bool> {
        let rows = self
            .connection
            .execute("DELETE FROM personal_facts WHERE id = ?1", [id])?;
        if rows > 0 {
            let _ = self.record_sync_log("personal_facts", &id.to_string(), "DELETE", None);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn query_expenses_summary(
        &self,
        category_filter: Option<&str>,
    ) -> Result<serde_json::Value> {
        let filter = category_filter
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && *s != "all" && *s != "todos" && *s != "todas");

        let mut stmt = self.connection.prepare(
            "SELECT id, amount, description, category, created_at FROM expenses ORDER BY id ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?
                    .unwrap_or_else(|| "general".to_string()),
                row.get::<_, String>(4)?,
            ))
        })?;

        let mut all_entries = Vec::new();
        for r in rows {
            let (id, amount, desc, cat, created_at) = r?;
            all_entries.push((id, amount, desc, cat, created_at));
        }

        let filtered: Vec<_> = if let Some(cat_f) = filter {
            let cat_lower = cat_f.to_lowercase();
            all_entries
                .into_iter()
                .filter(|(_, _, _, cat, _)| cat.to_lowercase() == cat_lower)
                .collect()
        } else {
            all_entries
        };

        let mut total = 0.0;
        let mut by_cat: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        for (_, amount, _, cat, _) in &filtered {
            total += amount;
            *by_cat.entry(cat.clone()).or_insert(0.0) += amount;
        }

        let start_idx = if filtered.len() > 15 {
            filtered.len() - 15
        } else {
            0
        };
        let mut recent_entries = Vec::new();
        for (id, amount, desc, cat, created_at) in filtered[start_idx..].iter().rev() {
            recent_entries.push(serde_json::json!({
                "id": id,
                "amount": amount,
                "description": desc,
                "category": cat,
                "created_at": created_at,
            }));
        }

        Ok(serde_json::json!({
            "total": total,
            "totals_by_category": by_cat,
            "recent_entries": recent_entries
        }))
    }

    pub fn complete_reminder(&self, match_text: &str) -> Result<usize> {
        let ids = self.resolve_reminder_ids(match_text, true)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let mut updated = 0usize;
        for id in ids {
            let n = self.connection.execute(
                "UPDATE reminders SET status = 'completed' WHERE id = ?1 AND status != 'completed'",
                [id],
            )?;
            if n > 0 {
                updated += n;
                let data = serde_json::json!({ "id": id, "status": "completed" });
                let _ = self.record_sync_log(
                    "reminders",
                    &id.to_string(),
                    "UPDATE",
                    Some(&data.to_string()),
                );
            }
        }
        Ok(updated)
    }

    pub fn build_personal_memory_prompt_block(&self) -> Result<String> {
        let facts = self.get_personal_facts(30)?;
        let expenses = self.query_expenses_summary(None)?;
        let mut rem_stmt = self.connection.prepare(
            "SELECT id, remind_at, description, COALESCE(recurrence, '')
             FROM reminders
             WHERE status = 'pending'
             ORDER BY remind_at ASC, id ASC
             LIMIT 10",
        )?;
        let pending_reminders: Vec<(i64, String, String, String)> = rem_stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();

        let mut block = self
            .build_people_directory_block("directorio de personas")
            .unwrap_or_default();
        block.push_str("\n[MEMORIA A LARGO PLAZO DEL USUARIO]\n");
        if facts.is_empty() {
            block.push_str("- Sin hechos registrados aún.\n");
        } else {
            for f in facts {
                let fact_id = f.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                let fact_text = f.get("fact").and_then(|v| v.as_str()).unwrap_or_default();
                let category = f
                    .get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                block.push_str(&format!("- [#{}] [{}] {}\n", fact_id, category, fact_text));
            }
        }

        block.push_str("\n[RESUMEN FINANCIERO Y RECORDATORIOS]\n");
        let total = expenses
            .get("total")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        block.push_str(&format!("- Gastos totales acumulados: ${:.2}\n", total));
        if let Some(by_cat) = expenses
            .get("totals_by_category")
            .and_then(|v| v.as_object())
        {
            if !by_cat.is_empty() {
                let cat_strs: Vec<String> = by_cat
                    .iter()
                    .map(|(k, v)| format!("{}: ${:.0}", k, v.as_f64().unwrap_or(0.0)))
                    .collect();
                block.push_str(&format!("- Desglose: {}\n", cat_strs.join(", ")));
            }
        }

        if pending_reminders.is_empty() {
            block.push_str("- Recordatorios pendientes: ninguno.\n");
        } else {
            block.push_str("- Recordatorios pendientes:\n");
            for (id, remind_at, desc, recurrence) in pending_reminders {
                if recurrence.is_empty() {
                    block.push_str(&format!("  * [#{}] {} ({})\n", id, desc, remind_at));
                } else {
                    block.push_str(&format!(
                        "  * [#{}] {} ({}, recurrente: {})\n",
                        id, desc, remind_at, recurrence
                    ));
                }
            }
        }

        Ok(block)
    }

    /// CORE-408: Context-aware personal memory block for chat turns.
    /// Injects financial totals and reminder lists only when the query touches
    /// those domains (or when a reminder is due soon), and ranks long-term
    /// facts by lexical relevance when the tenant has > 8 facts.
    pub fn build_contextual_personal_memory_block(&self, query: &str) -> Result<String> {
        let lower = fold_spanish_lowercase(query);
        let wants_finance = [
            "$",
            "gast",
            "compr",
            "pag",
            "cobr",
            "sueldo",
            "ingres",
            "plata",
            "dinero",
            "presupuesto",
            "finanz",
            "super",
            "nafta",
            "alquiler",
            "ledger",
            "resumen",
            "cuanto llev",
            "cuanto gast",
        ]
        .iter()
        .any(|kw| lower.contains(kw));

        let wants_reminders = [
            "recorda",
            "alarma",
            "avis",
            "agenda",
            "pendiente",
            "turno",
            "cita",
            "clase",
            "horario",
            "reunion",
            "hoy",
            "manana",
            "semana",
            "viernes",
            "lunes",
            "martes",
            "miercoles",
            "jueves",
            "sabado",
            "domingo",
        ]
        .iter()
        .any(|kw| lower.contains(kw));

        let wants_all_facts = [
            "que sabes de mi",
            "que recordas",
            "mi memoria",
            "mis datos",
            "mis notas",
            "sobre mi",
            "olvid",
            "actualiza",
        ]
        .iter()
        .any(|kw| lower.contains(kw));

        let all_facts = self.get_personal_facts(30)?;
        let selected_facts: Vec<serde_json::Value> = if all_facts.len() <= 8 || wants_all_facts {
            all_facts
        } else {
            let q_tokens = normalize_fact_topic_tokens(query);
            let mut scored: Vec<(usize, usize, serde_json::Value)> = all_facts
                .into_iter()
                .enumerate()
                .map(|(idx, f)| {
                    let fact_txt = f.get("fact").and_then(|v| v.as_str()).unwrap_or_default();
                    let cat = f
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("general");
                    let f_tokens = normalize_fact_topic_tokens(fact_txt);
                    let overlap = q_tokens.iter().filter(|t| f_tokens.contains(*t)).count();
                    let cat_bonus = if matches!(cat, "preferencias" | "salud") {
                        1
                    } else {
                        0
                    };
                    (overlap * 3 + cat_bonus, usize::MAX - idx, f)
                })
                .collect();
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
            scored.into_iter().take(8).map(|(_, _, f)| f).collect()
        };

        let mut block = self.build_people_directory_block(query).unwrap_or_default();
        if !selected_facts.is_empty() {
            block.push_str("\n[MEMORIA A LARGO PLAZO DEL USUARIO]\n");
            for f in &selected_facts {
                let fact_id = f.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                let fact_text = f.get("fact").and_then(|v| v.as_str()).unwrap_or_default();
                let category = f
                    .get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                block.push_str(&format!("- [#{}] [{}] {}\n", fact_id, category, fact_text));
            }
        }

        if wants_finance {
            let expenses = self.query_expenses_summary(None)?;
            let total = expenses
                .get("total")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            block.push_str("\n[RESUMEN FINANCIERO]\n");
            block.push_str(&format!("- Gastos acumulados: ${:.2}\n", total));
            if let Some(by_cat) = expenses
                .get("totals_by_category")
                .and_then(|v| v.as_object())
            {
                if !by_cat.is_empty() {
                    let cat_strs: Vec<String> = by_cat
                        .iter()
                        .map(|(k, v)| format!("{}: ${:.0}", k, v.as_f64().unwrap_or(0.0)))
                        .collect();
                    block.push_str(&format!("- Desglose: {}\n", cat_strs.join(", ")));
                }
            }
        }

        if wants_reminders {
            let mut rem_stmt = self.connection.prepare(
                "SELECT id, remind_at, description, COALESCE(recurrence, '')
                 FROM reminders
                 WHERE status = 'pending'
                 ORDER BY remind_at ASC, id ASC
                 LIMIT 8",
            )?;
            let pending_reminders: Vec<(i64, String, String, String)> = rem_stmt
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .filter_map(|r| r.ok())
                .collect();

            if !pending_reminders.is_empty() {
                block.push_str("\n[RECORDATORIOS PENDIENTES]\n");
                for (id, remind_at, desc, recurrence) in pending_reminders {
                    if recurrence.is_empty() {
                        block.push_str(&format!("* [#{}] {} ({})\n", id, desc, remind_at));
                    } else {
                        block.push_str(&format!(
                            "* [#{}] {} ({}, recurrente: {})\n",
                            id, desc, remind_at, recurrence
                        ));
                    }
                }
            }
        }

        Ok(block)
    }

    // ── EPIC 63 (CORE-412): Multi-Speaker Enrolled Voices & Biometrics Gate ──

    pub fn list_enrolled_voices(&self) -> Result<Vec<crate::speaker_id::EnrolledSpeakerProfile>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, label, fingerprint_json, threshold, sample_count, COALESCE(created_at, '')
             FROM enrolled_voices
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let id: String = row.get(0)?;
                let label: String = row.get(1)?;
                let fp_json: String = row.get(2)?;
                let threshold: f32 = row.get::<_, f64>(3)? as f32;
                let sample_count: usize = row.get::<_, i64>(4)?.max(1) as usize;
                let created_at: String = row.get(5)?;
                Ok((id, label, fp_json, threshold, sample_count, created_at))
            })?
            .filter_map(|r| r.ok())
            .filter_map(
                |(id, label, fp_json, threshold, sample_count, created_at)| {
                    let fingerprint: Vec<f32> = serde_json::from_str(&fp_json).ok()?;
                    Some(crate::speaker_id::EnrolledSpeakerProfile {
                        id,
                        label,
                        fingerprint,
                        threshold,
                        sample_count,
                        created_at,
                    })
                },
            )
            .collect();
        Ok(rows)
    }

    pub fn upsert_enrolled_voice(
        &self,
        profile: &crate::speaker_id::EnrolledSpeakerProfile,
    ) -> Result<()> {
        use anyhow::Context;
        let fp_json = serde_json::to_string(&profile.fingerprint)?;
        self.connection
            .execute(
                "INSERT OR REPLACE INTO enrolled_voices (id, label, fingerprint_json, threshold, sample_count, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)",
                rusqlite::params![
                    profile.id,
                    profile.label,
                    fp_json,
                    f64::from(profile.threshold),
                    profile.sample_count as i64
                ],
            )
            .context("Failed to upsert enrolled voice")?;
        Ok(())
    }

    pub fn delete_enrolled_voice(&self, id: &str) -> Result<bool> {
        let n = self
            .connection
            .execute("DELETE FROM enrolled_voices WHERE id = ?1", [id])?;
        Ok(n > 0)
    }

    pub fn get_voice_gate_enabled(&self) -> Result<bool> {
        match self.get_kv("voice_biometrics_gate")? {
            Some(v) => Ok(v != "false" && v != "0"),
            None => Ok(true),
        }
    }

    pub fn set_voice_gate_enabled(&self, enabled: bool) -> Result<()> {
        self.set_kv(
            "voice_biometrics_gate",
            if enabled { "true" } else { "false" },
        )
    }

    pub fn get_voice_wake_phrase(&self) -> Result<Option<String>> {
        Ok(self
            .get_kv("voice_wake_phrase")?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()))
    }

    pub fn set_voice_wake_phrase(&self, phrase: &str) -> Result<()> {
        self.set_kv("voice_wake_phrase", phrase.trim())
    }

    pub fn get_voice_always_on_enabled(&self) -> Result<bool> {
        match self.get_kv("voice_always_on_enabled")? {
            Some(v) => Ok(v != "false" && v != "0"),
            None => Ok(true),
        }
    }

    pub fn set_voice_always_on_enabled(&self, enabled: bool) -> Result<()> {
        self.set_kv(
            "voice_always_on_enabled",
            if enabled { "true" } else { "false" },
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonalFactUpsertOutcome {
    Inserted { id: i64 },
    Updated { id: i64, previous_fact: String },
    AlreadyKnown { id: i64 },
}

fn fold_spanish_lowercase(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.trim().to_lowercase().chars() {
        let mapped = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            _ => ch,
        };
        out.push(mapped);
    }
    out
}

fn stem_spanish_token(tok: &str) -> String {
    if tok.len() > 6 {
        if let Some(stem) = tok.strip_suffix("ciones") {
            return format!("{}cion", stem);
        }
    }
    if tok.len() > 4 {
        if let Some(stem) = tok.strip_suffix("ces") {
            return format!("{}z", stem);
        }
        if let Some(stem) = tok.strip_suffix("es") {
            if matches!(
                stem.chars().last(),
                Some('r' | 'n' | 'l' | 'd' | 'j' | 's' | 'z')
            ) {
                return stem.to_string();
            }
        }
    }
    if tok.len() > 3 {
        if let Some(stem) = tok.strip_suffix('s') {
            return stem.to_string();
        }
    }
    tok.to_string()
}

pub fn normalize_fact_topic_tokens(fact: &str) -> Vec<String> {
    const STOP_AND_QUANTIFIERS: &[&str] = &[
        "un",
        "uno",
        "una",
        "unos",
        "unas",
        "dos",
        "tres",
        "cuatro",
        "cinco",
        "seis",
        "siete",
        "ocho",
        "nueve",
        "diez",
        "primer",
        "primero",
        "segunda",
        "segundo",
        "tercer",
        "tercera",
        "tercero",
        "otro",
        "otra",
        "otros",
        "otras",
        "mas",
        "menos",
        "varios",
        "varias",
        "solo",
        "solamente",
        "actualmente",
        "ahora",
        "hoy",
        "el",
        "la",
        "los",
        "las",
        "de",
        "del",
        "al",
        "a",
        "en",
        "con",
        "por",
        "para",
        "sin",
        "sobre",
        "es",
        "soy",
        "sos",
        "son",
        "fue",
        "era",
        "ser",
        "esta",
        "estoy",
        "estan",
        "estar",
        "tiene",
        "tengo",
        "tenes",
        "tienes",
        "tener",
        "hay",
        "hace",
        "hacer",
        "da",
        "doy",
        "dar",
        "dicta",
        "dicto",
        "dictar",
        "trabaja",
        "trabajo",
        "trabajar",
        "usuario",
        "persona",
        "que",
        "como",
        "cuando",
        "donde",
        "y",
        "e",
        "o",
        "u",
        "pero",
        "tambien",
        "ademas",
        "su",
        "sus",
        "mi",
        "mis",
        "tu",
        "tus",
        "me",
        "te",
        "se",
        "le",
        "les",
        "lo",
        "nos",
    ];

    let folded = fold_spanish_lowercase(fact);
    let mut tokens: Vec<String> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .filter(|t| !t.chars().all(|c| c.is_ascii_digit()))
        .filter(|t| !STOP_AND_QUANTIFIERS.contains(t))
        .map(stem_spanish_token)
        .filter(|t| t.chars().count() >= 3)
        .collect();

    tokens.sort();
    tokens.dedup();
    tokens
}

pub fn facts_share_topic(cat_a: &str, fact_a: &str, cat_b: &str, fact_b: &str) -> bool {
    let clean_a = fact_a.trim();
    let clean_b = fact_b.trim();
    if clean_a.eq_ignore_ascii_case(clean_b) {
        return true;
    }

    let tokens_a = normalize_fact_topic_tokens(clean_a);
    let tokens_b = normalize_fact_topic_tokens(clean_b);
    if tokens_a.is_empty() || tokens_b.is_empty() {
        return false;
    }

    if tokens_a == tokens_b {
        return true;
    }

    let intersection = tokens_a.iter().filter(|t| tokens_b.contains(*t)).count();
    if intersection < 2 {
        return false;
    }

    let union = tokens_a.len() + tokens_b.len() - intersection;
    let min_len = tokens_a.len().min(tokens_b.len());
    let jaccard = intersection as f64 / union as f64;
    let containment = intersection as f64 / min_len as f64;

    let ca = cat_a.trim().to_lowercase();
    let cb = cat_b.trim().to_lowercase();
    let same_or_general = ca == cb || ca == "general" || cb == "general";

    if same_or_general {
        jaccard >= 0.60 || containment >= 0.80
    } else {
        jaccard >= 0.75 || (containment >= 0.99 && min_len >= 2)
    }
}

const WEEKDAY_SPECS: &[(&[&str], &str, chrono::Weekday)] = &[
    (
        &["weekly:mon", "lunes", "monday", "lun"],
        "weekly:mon",
        chrono::Weekday::Mon,
    ),
    (
        &["weekly:tue", "martes", "tuesday", "mar"],
        "weekly:tue",
        chrono::Weekday::Tue,
    ),
    (
        &[
            "weekly:wed",
            "miercoles",
            "miércoles",
            "wednesday",
            "mie",
            "mié",
        ],
        "weekly:wed",
        chrono::Weekday::Wed,
    ),
    (
        &["weekly:thu", "jueves", "thursday", "jue"],
        "weekly:thu",
        chrono::Weekday::Thu,
    ),
    (
        &["weekly:fri", "viernes", "friday", "vie"],
        "weekly:fri",
        chrono::Weekday::Fri,
    ),
    (
        &["weekly:sat", "sabado", "sábado", "saturday", "sab", "sáb"],
        "weekly:sat",
        chrono::Weekday::Sat,
    ),
    (
        &["weekly:sun", "domingo", "sunday", "dom"],
        "weekly:sun",
        chrono::Weekday::Sun,
    ),
];

fn match_weekday(text: &str) -> Option<(&'static str, chrono::Weekday)> {
    let lower = text.to_lowercase();
    for (aliases, canonical, wd) in WEEKDAY_SPECS {
        if aliases
            .iter()
            .any(|a| lower.contains(a) && (a.starts_with("weekly:") || has_token(&lower, a)))
        {
            return Some((*canonical, *wd));
        }
    }
    None
}

fn has_token(haystack_lower: &str, needle: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_alphanumeric() && c != ':')
        .any(|tok| tok == needle)
}

/// Normaliza una descripción de recurrencia libre en un identificador canónico.
pub fn normalize_recurrence(raw: &str) -> String {
    let lower = raw.trim().to_lowercase();
    if lower.is_empty()
        || matches!(
            lower.as_str(),
            "none" | "once" | "unico" | "único" | "ninguna" | "ninguno" | "no"
        )
    {
        return String::new();
    }
    if lower == "weekdays"
        || lower.contains("lunes a viernes")
        || lower.contains("dias habiles")
        || lower.contains("días hábiles")
    {
        return "weekdays".to_string();
    }
    if lower == "daily"
        || lower.contains("todos los dias")
        || lower.contains("todos los días")
        || lower.contains("cada dia")
        || lower.contains("cada día")
        || lower == "diario"
        || lower == "diariamente"
    {
        return "daily".to_string();
    }
    if lower == "monthly" || lower.contains("cada mes") || lower.contains("mensual") {
        return "monthly".to_string();
    }
    if let Some((canonical, _)) = match_weekday(&lower) {
        return canonical.to_string();
    }
    if lower == "weekly" || lower.contains("semanal") || lower.contains("cada semana") {
        return "weekly".to_string();
    }
    lower
}

/// Extrae `(hora, minuto)` de referencias horarias como `"17hs"`, `"17:30"`, `"a las 9"`.
fn extract_time_hm(text: &str) -> Option<(u32, u32)> {
    let lower = text.trim().to_lowercase();
    for raw_tok in lower.split_whitespace() {
        let tok = raw_tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
        if let Some((h_str, rest)) = tok.split_once(':') {
            let m_digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !h_str.is_empty()
                && h_str.len() <= 2
                && h_str.chars().all(|c| c.is_ascii_digit())
                && m_digits.len() == 2
            {
                if let (Ok(h), Ok(m)) = (h_str.parse::<u32>(), m_digits.parse::<u32>()) {
                    if h < 24 && m < 60 {
                        return Some((h, m));
                    }
                }
            }
        }
        if let Some(num_str) = tok
            .strip_suffix("hs")
            .or_else(|| tok.strip_suffix('h'))
            .filter(|s| !s.is_empty() && s.len() <= 2 && s.chars().all(|c| c.is_ascii_digit()))
        {
            if let Ok(h) = num_str.parse::<u32>() {
                if h < 24 {
                    return Some((h, 0));
                }
            }
        }
    }

    let words: Vec<&str> = lower.split_whitespace().collect();
    for pair in words.windows(2) {
        if let Ok(h) = pair[0].parse::<u32>() {
            if h < 24 && matches!(pair[1].trim_end_matches('.'), "hs" | "h" | "horas") {
                return Some((h, 0));
            }
        }
        if pair[0] == "las" {
            let num_part = pair[1].trim_matches(|c: char| !c.is_ascii_digit());
            if !num_part.is_empty() && num_part.len() <= 2 {
                if let Ok(h) = num_part.parse::<u32>() {
                    if h < 24 {
                        return Some((h, 0));
                    }
                }
            }
        }
    }
    None
}

/// Parsea `remind_at` en `NaiveDateTime` si incluye fecha y hora concretas.
pub fn parse_reminder_datetime(remind_at: &str) -> Option<chrono::NaiveDateTime> {
    let trimmed = remind_at.trim();
    for fmt in [
        "%Y-%m-%d %H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Some(dt);
        }
    }
    None
}

/// Convierte una referencia temporal natural (`"hoy 17hs"`, `"mañana 10:00"`, etc.) a `YYYY-MM-DD HH:MM`.
pub fn normalize_remind_at(
    time_hint: &str,
    recurrence: &str,
    now_local: chrono::DateTime<chrono::Local>,
) -> String {
    let trimmed = time_hint.trim();
    if let Some(dt) = parse_reminder_datetime(trimmed) {
        return dt.format("%Y-%m-%d %H:%M").to_string();
    }
    if chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").is_ok() {
        return trimmed.to_string();
    }

    let lower = trimmed.to_lowercase();
    let hm = extract_time_hm(&lower);
    let today = now_local.date_naive();

    let mut date_opt: Option<chrono::NaiveDate> = None;
    for tok in lower.split_whitespace() {
        let clean = tok.trim_matches(|c: char| !c.is_ascii_digit() && c != '-');
        if clean.len() == 10 {
            if let Ok(d) = chrono::NaiveDate::parse_from_str(clean, "%Y-%m-%d") {
                date_opt = Some(d);
                break;
            }
        }
    }

    if date_opt.is_none() {
        if lower.contains("pasado mañana") || lower.contains("pasado manana") {
            date_opt = today.checked_add_days(chrono::Days::new(2));
        } else if lower.contains("mañana") || lower.contains("manana") || lower.contains("tomorrow")
        {
            date_opt = today.checked_add_days(chrono::Days::new(1));
        } else if has_token(&lower, "hoy") || has_token(&lower, "today") {
            date_opt = Some(today);
        } else if let Some((_, target_wd)) =
            match_weekday(recurrence).or_else(|| match_weekday(&lower))
        {
            use chrono::Datelike;
            let mut days_ahead = (target_wd.num_days_from_monday() as i64
                - today.weekday().num_days_from_monday() as i64)
                .rem_euclid(7);
            if days_ahead == 0 {
                let explicit_next = lower.contains("próximo")
                    || lower.contains("proximo")
                    || lower.contains("que viene");
                let time_passed = hm
                    .and_then(|(h, m)| chrono::NaiveTime::from_hms_opt(h, m, 0))
                    .map(|t| t <= now_local.time())
                    .unwrap_or(false);
                if explicit_next || time_passed {
                    days_ahead = 7;
                }
            }
            date_opt = today.checked_add_days(chrono::Days::new(days_ahead as u64));
        } else if let Some((h, m)) = hm {
            if let Some(t) = chrono::NaiveTime::from_hms_opt(h, m, 0) {
                date_opt = if t > now_local.time() {
                    Some(today)
                } else {
                    today.checked_add_days(chrono::Days::new(1))
                };
            }
        }
    }

    match (date_opt, hm) {
        (Some(d), Some((h, m))) => format!("{} {:02}:{:02}", d.format("%Y-%m-%d"), h, m),
        (Some(d), None) => d.format("%Y-%m-%d").to_string(),
        _ if trimmed.is_empty() => "pendiente".to_string(),
        _ => trimmed.to_string(),
    }
}

/// Calcula la próxima ocurrencia futura para un recordatorio recurrente.
pub fn compute_next_occurrence(
    current: chrono::NaiveDateTime,
    recurrence: &str,
) -> Option<chrono::NaiveDateTime> {
    use chrono::Datelike;
    let rec = normalize_recurrence(recurrence);
    if rec.is_empty() {
        return None;
    }
    match rec.as_str() {
        "daily" => Some(current + chrono::Duration::days(1)),
        "weekdays" => {
            let mut next = current + chrono::Duration::days(1);
            while matches!(next.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun) {
                next += chrono::Duration::days(1);
            }
            Some(next)
        }
        "weekly" => Some(current + chrono::Duration::days(7)),
        "monthly" => current
            .date()
            .checked_add_months(chrono::Months::new(1))
            .map(|d| chrono::NaiveDateTime::new(d, current.time())),
        other => {
            if let Some((_, target_wd)) = match_weekday(other) {
                let mut days = (target_wd.num_days_from_monday() as i64
                    - current.weekday().num_days_from_monday() as i64)
                    .rem_euclid(7);
                if days == 0 {
                    days = 7;
                }
                Some(current + chrono::Duration::days(days))
            } else {
                None
            }
        }
    }
}

/// CORE-375: Normalización semántica de categorías de gastos
pub fn normalize_expense_category(raw_category: &str, description: &str) -> String {
    let combined = format!(
        "{} {}",
        raw_category.to_lowercase(),
        description.to_lowercase()
    );

    let comida_keywords = [
        "super",
        "súper",
        "supermercado",
        "carniceria",
        "carnicería",
        "verduleria",
        "verdulería",
        "almacen",
        "almacén",
        "restaurante",
        "comida",
        "delivery",
        "panaderia",
    ];
    for kw in &comida_keywords {
        if combined.contains(kw) {
            return "comida".to_string();
        }
    }

    let transporte_keywords = [
        "nafta",
        "combustible",
        "uber",
        "cabify",
        "taxi",
        "sube",
        "colectivo",
        "peaje",
        "estacionamiento",
    ];
    for kw in &transporte_keywords {
        if combined.contains(kw) {
            return "transporte".to_string();
        }
    }

    let hogar_keywords = ["luz", "gas", "agua", "internet", "alquiler", "expensas"];
    for kw in &hogar_keywords {
        if combined.contains(kw) {
            return "hogar".to_string();
        }
    }

    let salud_keywords = ["farmacia", "medico", "médico", "dentista", "gimnasio"];
    for kw in &salud_keywords {
        if combined.contains(kw) {
            return "salud".to_string();
        }
    }

    let trimmed = raw_category.trim();
    if !trimmed.is_empty() {
        trimmed.to_lowercase()
    } else {
        "general".to_string()
    }
}

// --- CORE-276: Approved external paths ---
const APPROVED_PATHS_KEY: &str = "approved_paths";
const AUTONOMOUS_PROJECTS_KEY: &str = "autonomous_projects";

impl TenantDB {
    /// Returns the list of external paths approved by the user for specialist access.
    pub fn get_approved_paths(&self) -> Result<Vec<String>> {
        match self.get_kv(APPROVED_PATHS_KEY)? {
            Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            None => Ok(vec![]),
        }
    }

    /// Adds a path to the approved list. Idempotent.
    pub fn add_approved_path(&self, path: &str) -> Result<()> {
        let mut paths = self.get_approved_paths().unwrap_or_default();
        if !paths.iter().any(|p| p == path) {
            paths.push(path.to_string());
        }
        let json = serde_json::to_string(&paths)
            .map_err(|e| anyhow::anyhow!("Failed to serialize approved_paths: {}", e))?;
        self.set_kv(APPROVED_PATHS_KEY, &json)
    }

    /// Revokes approval for a path.
    pub fn remove_approved_path(&self, path: &str) -> Result<()> {
        let paths: Vec<String> = self
            .get_approved_paths()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p != path)
            .collect();
        let json = serde_json::to_string(&paths)
            .map_err(|e| anyhow::anyhow!("Failed to serialize approved_paths: {}", e))?;
        self.set_kv(APPROVED_PATHS_KEY, &json)
    }

    // --- Per-project autonomous mode (skip path-approval gate) ---

    /// Project IDs the user marked as "autonomous". Specialists working in these
    /// projects skip the external-path approval gate — full filesystem access,
    /// no per-path prompts. Opt-in, per project.
    pub fn get_autonomous_projects(&self) -> Result<Vec<String>> {
        match self.get_kv(AUTONOMOUS_PROJECTS_KEY)? {
            Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            None => Ok(vec![]),
        }
    }

    /// Whether a specific project is in autonomous mode.
    pub fn is_project_autonomous(&self, project_id: &str) -> bool {
        self.get_autonomous_projects()
            .map(|ps| ps.iter().any(|p| p == project_id))
            .unwrap_or(false)
    }

    /// Enable or disable autonomous mode for a project. Idempotent.
    pub fn set_project_autonomous(&self, project_id: &str, enabled: bool) -> Result<()> {
        let mut projects = self.get_autonomous_projects().unwrap_or_default();
        let present = projects.iter().any(|p| p == project_id);
        if enabled && !present {
            projects.push(project_id.to_string());
        } else if !enabled && present {
            projects.retain(|p| p != project_id);
        }
        let json = serde_json::to_string(&projects)
            .map_err(|e| anyhow::anyhow!("Failed to serialize autonomous_projects: {}", e))?;
        self.set_kv(AUTONOMOUS_PROJECTS_KEY, &json)
    }
}

// ── CORE-420 (Fase B): Directorio de Personas Unificado ──────────────────

const PEOPLE_BACKFILL_MARKER_KEY: &str = "people_backfill_v1";
const WA_CONTACT_ALIASES_KEY: &str = "wa_contact_aliases";

/// Vínculos conocidos, ordenados de más específico a más genérico para que
/// "mi hija" gane sobre "hija" al extraer relaciones de texto libre.
const PERSON_RELATIONSHIP_HINTS: &[&str] = &[
    "mi hija",
    "mi hijo",
    "mi pareja",
    "mi esposa",
    "mi esposo",
    "mi marido",
    "mi mamá",
    "mi mama",
    "mi madre",
    "mi papá",
    "mi papa",
    "mi padre",
    "mi abuela",
    "mi abuelo",
    "mi hermana",
    "mi hermano",
    "mi amiga",
    "mi amigo",
    "hija",
    "hijo",
    "pareja",
    "esposa",
    "esposo",
    "marido",
    "madre",
    "mama",
    "padre",
    "papa",
    "abuela",
    "abuelo",
    "hermana",
    "hermano",
    "amiga",
    "amigo",
    "sobrina",
    "sobrino",
    "prima",
    "primo",
    "novia",
    "novio",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonResolution {
    Found(i64),
    NotFound,
    /// Nunca adivinar: el llamador debe preguntar cuál de estas fichas usar.
    Ambiguous(Vec<i64>),
}

#[derive(Debug, Clone)]
pub struct PersonRecord {
    pub id: i64,
    pub canonical_name: String,
    pub relationship: Option<String>,
    pub notes: Option<String>,
    pub source: String,
    pub aliases: Vec<String>,
    pub fields: std::collections::BTreeMap<String, String>,
    pub linked_facts: Vec<serde_json::Value>,
    pub created_at: String,
    pub updated_at: String,
}

impl PersonRecord {
    pub fn to_json(&self) -> serde_json::Value {
        let aliases: Vec<serde_json::Value> = self
            .aliases
            .iter()
            .map(|a| serde_json::Value::String(a.clone()))
            .collect();
        let fields: serde_json::Map<String, serde_json::Value> = self
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
            .collect();
        serde_json::json!({
            "id": self.id,
            "name": self.canonical_name,
            "canonical_name": self.canonical_name,
            "relationship": self.relationship,
            "notes": self.notes,
            "source": self.source,
            "aliases": aliases,
            "fields": fields,
            "linked_facts": self.linked_facts,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        })
    }
}

fn json_value_to_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn relationship_variants(relationship: &str) -> Vec<String> {
    let clean = relationship
        .trim()
        .trim_start_matches("mi ")
        .trim()
        .to_lowercase();
    if clean.is_empty() {
        return Vec::new();
    }
    let mut out = vec![clean.clone(), format!("mi {}", clean)];
    if let Some(short) = clean.strip_prefix("mi ") {
        out.push(short.to_string());
    }
    out.sort();
    out.dedup();
    out
}

/// Extrae un vínculo conocido de texto libre. Devuelve la forma canónica
/// (`hija`, `madre`, `pareja`, ...) y registra `mi <vínculo>` como alias.
fn extract_relationship(text: &str) -> Option<String> {
    let lower = fold_spanish_lowercase(text);
    for hint in PERSON_RELATIONSHIP_HINTS {
        if lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == *hint)
        {
            return Some(hint.trim_start_matches("mi ").to_string());
        }
    }
    None
}

fn month_number(raw: &str) -> Option<u32> {
    let folded = fold_spanish_lowercase(raw);
    let trimmed = folded.trim().trim_end_matches('.');
    let month = match trimmed {
        "ene" | "enero" => 1,
        "feb" | "febrero" => 2,
        "mar" | "marzo" => 3,
        "abr" | "abril" => 4,
        "may" | "mayo" => 5,
        "jun" | "junio" => 6,
        "jul" | "julio" => 7,
        "ago" | "agosto" => 8,
        "sep" | "sept" | "septiembre" => 9,
        "oct" | "octubre" => 10,
        "nov" | "noviembre" => 11,
        "dic" | "diciembre" => 12,
        _ => trimmed.parse::<u32>().ok()?,
    };
    (1..=12).contains(&month).then_some(month)
}

/// `birthday` canónico: `YYYY-MM-DD` con año, `--MM-DD` sin año.
pub fn normalize_birthday(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return None;
    }

    // Idempotencia: el valor ya puede venir canónico (backfill lo extrae y
    // `set_person_field_by_id()` lo normaliza otra vez). Sin este guard,
    // `--MM-DD` se reinterpreta como día/mes y `--03-05` se invertiría a
    // `--05-03`.
    if let Some(rest) = trimmed.strip_prefix("--") {
        let parts: Vec<&str> = rest.split('-').collect();
        if parts.len() == 2 {
            let month = parts[0].parse::<u32>().ok();
            let day = parts[1].parse::<u32>().ok();
            if matches!((month, day), (Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d))
            {
                return Some(trimmed.to_string());
            }
        }
    }
    if trimmed.len() == 10
        && trimmed.chars().nth(4) == Some('-')
        && trimmed.chars().nth(7) == Some('-')
    {
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() == 3 && parts[0].len() == 4 {
            let year = parts[0].parse::<u32>().ok();
            let month = parts[1].parse::<u32>().ok();
            let day = parts[2].parse::<u32>().ok();
            if matches!((year, month, day), (Some(y), Some(m), Some(d)) if (1900..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d))
            {
                return Some(trimmed.to_string());
            }
        }
    }

    // "5 de marzo" / "marzo 5" / "5 marzo"
    let words: Vec<&str> = trimmed
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == 'º' || c == '°'))
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() == 2 || words.len() == 3 {
        let day_word = words.iter().find(|w| w.chars().all(|c| c.is_ascii_digit()));
        if let Some(day) = day_word {
            if let Some(month) = words
                .iter()
                .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
                .find_map(|w| month_number(w))
            {
                if let Ok(day) = day.parse::<u32>() {
                    if (1..=31).contains(&day) {
                        return Some(format!("--{:02}-{:02}", month, day));
                    }
                }
            }
        }
    }

    let parts: Vec<&str> = trimmed
        .split(['/', '-', '.'])
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() == 2 {
        let day = parts[0].parse::<u32>().ok()?;
        let month = month_number(parts[1])?;
        if !(1..=31).contains(&day) {
            return None;
        }
        return Some(format!("--{:02}-{:02}", month, day));
    }
    if parts.len() == 3 {
        if parts[0].len() == 4 {
            let year = parts[0].parse::<u32>().ok()?;
            let month = month_number(parts[1])?;
            let day = parts[2].parse::<u32>().ok()?;
            if !(1..=31).contains(&day) || !(1900..=2100).contains(&year) {
                return None;
            }
            return Some(format!("{:04}-{:02}-{:02}", year, month, day));
        }
        if parts[2].len() == 4 {
            let day = parts[0].parse::<u32>().ok()?;
            let month = month_number(parts[1])?;
            let year = parts[2].parse::<u32>().ok()?;
            if !(1..=31).contains(&day) || !(1900..=2100).contains(&year) {
                return None;
            }
            return Some(format!("{:04}-{:02}-{:02}", year, month, day));
        }
    }
    None
}

/// Normaliza teléfonos a E.164 simple (`+` + dígitos), reutilizando la
/// filosofía de `whatsapp::save_contact_alias` (dígitos con código de país).
pub fn normalize_phone_e164(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_jid = trimmed.split('@').next().unwrap_or(trimmed);
    let digits: String = without_jid.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = digits.strip_prefix("00").unwrap_or(&digits);
    if digits.len() < 7 {
        return None;
    }
    Some(format!("+{}", digits))
}

fn extract_phone_from_text(text: &str) -> Option<String> {
    // Los teléfonos en texto libre suelen venir separados por espacios,
    // guiones o paréntesis ("+54 9 11 1234-5678"). Acumulamos grupos de
    // dígitos mientras el separador tenga otro dígito adelante; así no
    // confundimos una fecha "5/3" con un teléfono ('/' no es separador).
    fn is_phone_separator(c: char) -> bool {
        matches!(c, ' ' | '\t' | '-' | '.' | '(' | ')' | '+')
    }

    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() && chars[i] != '+' {
            i += 1;
            continue;
        }

        let start = i;
        let mut digits = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                digits.push(c);
                i += 1;
            } else if is_phone_separator(c) {
                let mut j = i + 1;
                while j < chars.len() && is_phone_separator(chars[j]) {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        if digits.len() >= 7 {
            if let Some(phone) = normalize_phone_e164(&digits) {
                return Some(phone);
            }
        }
        if i == start {
            i += 1;
        }
    }
    None
}

fn extract_birthday_from_text(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    for (idx, ch) in chars.iter().enumerate() {
        if *ch != '/' && *ch != '-' {
            continue;
        }
        let mut left = idx;
        while left > 0 && chars[left - 1].is_ascii_digit() {
            left -= 1;
        }
        let mut right = idx + 1;
        while right < chars.len() && chars[right].is_ascii_digit() {
            right += 1;
        }
        if left < idx && right > idx + 1 {
            let candidate: String = chars[left..right].iter().collect();
            if let Some(birthday) = normalize_birthday(&candidate) {
                return Some(birthday);
            }
        }
    }
    // "nació el 5 de marzo" / "cumple el 5 de marzo"
    let folded = fold_spanish_lowercase(text);
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for i in 0..words.len() {
        if words[i].chars().all(|c| c.is_ascii_digit()) {
            let mut candidate = words[i].to_string();
            if i + 2 < words.len() && words[i + 1] == "de" {
                candidate.push(' ');
                candidate.push_str(words[i + 2]);
            }
            if let Some(birthday) = normalize_birthday(&candidate) {
                return Some(birthday);
            }
        }
    }
    None
}

/// Expuesto para que `manage_whatsapp(save_contact)` pueda derivar el vínculo
/// de la nota del contacto y reflejarlo también en el directorio de personas.
pub fn extract_person_relationship(text: &str) -> Option<String> {
    extract_relationship(text)
}

fn extract_name_from_fact(fact: &str) -> Option<String> {
    fn clean(word: &str) -> Option<String> {
        let w = word
            .trim()
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string();
        let skip = [
            "cumple",
            "cumpleaños",
            "cumpleanos",
            "fecha",
            "nacimiento",
            "nacio",
            "teléfono",
            "telefono",
            "mi",
            "la",
            "el",
            "de",
            "del",
            "es",
            "se",
            "llama",
            "son",
            "sus",
            "su",
            "y",
            "en",
        ];
        if w.len() >= 2
            && w.chars().next()?.is_alphabetic()
            && !skip.contains(&fold_spanish_lowercase(&w).as_str())
        {
            Some(w)
        } else {
            None
        }
    }

    let lower = fold_spanish_lowercase(fact);
    for marker in [
        "se llama ",
        "llamada ",
        "cumple de ",
        "nacimiento de ",
        "teléfono de ",
        "telefono de ",
    ] {
        if let Some(pos) = lower.find(marker) {
            let tail = &fact[pos + marker.len()..];
            if let Some(word) = tail
                .split(|c: char| !c.is_alphanumeric())
                .find(|w| !w.is_empty())
            {
                if let Some(name) = clean(word) {
                    return Some(name);
                }
            }
        }
    }

    fact.split(|c: char| !c.is_alphanumeric())
        .filter_map(clean)
        .find(|w| w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
}

impl TenantDB {
    fn load_person_record(&self, id: i64) -> Result<Option<PersonRecord>> {
        let row: Option<PersonRow> = self
            .connection
            .query_row(
                "SELECT canonical_name, relationship, notes, source,
                        COALESCE(created_at, ''), COALESCE(updated_at, '')
                 FROM persons WHERE id = ?1",
                [id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .ok();
        let Some((name, relationship, notes, source, created_at, updated_at)) = row else {
            return Ok(None);
        };

        let mut alias_stmt = self
            .connection
            .prepare("SELECT alias FROM person_aliases WHERE person_id = ?1 ORDER BY alias ASC")?;
        let aliases: Vec<String> = alias_stmt
            .query_map([id], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        drop(alias_stmt);

        let mut field_stmt = self.connection.prepare(
            "SELECT field, value FROM person_fields WHERE person_id = ?1 ORDER BY field ASC",
        )?;
        let fields: std::collections::BTreeMap<String, String> = field_stmt
            .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(field_stmt);

        // Graceful: si una DB vieja no tiene la columna, seguimos sin hechos vinculados.
        let mut linked_facts = Vec::new();
        if let Ok(mut fact_stmt) = self.connection.prepare(
            "SELECT id, category, fact, source FROM personal_facts \
             WHERE person_id = ?1 ORDER BY id DESC LIMIT 20",
        ) {
            linked_facts = fact_stmt
                .query_map([id], |row| {
                    Ok(serde_json::json!({
                        "id": row.get::<_, i64>(0)?,
                        "category": row.get::<_, String>(1)?,
                        "fact": row.get::<_, String>(2)?,
                        "source": row.get::<_, String>(3)?,
                    }))
                })?
                .filter_map(|r| r.ok())
                .collect();
        }

        Ok(Some(PersonRecord {
            id,
            canonical_name: name,
            relationship,
            notes,
            source,
            aliases,
            fields,
            linked_facts,
            created_at,
            updated_at,
        }))
    }

    /// Resolución determinística: alias exacto → vínculo exacto → coincidencia
    /// parcial única. AnteMultiple matches devuelve `Ambiguous` para preguntar.
    pub fn resolve_person(&self, query: &str) -> Result<PersonResolution> {
        // Resolución explícita por id (usada por la API `/api/people/:id`).
        if let Some(raw_id) = query.trim().strip_prefix("id:") {
            if let Ok(id) = raw_id.trim().parse::<i64>() {
                let exists = self
                    .connection
                    .query_row("SELECT 1 FROM persons WHERE id = ?1", [id], |_| Ok(true))
                    .unwrap_or(false);
                return Ok(if exists {
                    PersonResolution::Found(id)
                } else {
                    PersonResolution::NotFound
                });
            }
        }

        let q = crate::whatsapp::normalize_alias_key(query);
        if q.is_empty() {
            return Ok(PersonResolution::NotFound);
        }

        let mut stmt = self.connection.prepare(
            "SELECT p.id, p.canonical_name, p.relationship, a.alias
             FROM persons p
             LEFT JOIN person_aliases a ON a.person_id = p.id
             ORDER BY p.id ASC",
        )?;
        let rows: Vec<(i64, String, Option<String>, Option<String>)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let mut entries: Vec<(i64, Vec<String>)> = Vec::new();
        for (id, name, relationship, alias) in rows {
            let mut keys = vec![crate::whatsapp::normalize_alias_key(&name)];
            if let Some(a) = alias.filter(|a| !a.trim().is_empty()) {
                keys.push(crate::whatsapp::normalize_alias_key(&a));
            }
            if let Some(rel) = relationship {
                for variant in relationship_variants(&rel) {
                    keys.push(crate::whatsapp::normalize_alias_key(&variant));
                }
            }
            match entries.iter().position(|(pid, _)| *pid == id) {
                Some(pos) => entries[pos].1.extend(keys),
                None => entries.push((id, keys)),
            }
        }

        let unique = |ids: Vec<i64>| -> PersonResolution {
            let mut ids = ids;
            ids.sort_unstable();
            ids.dedup();
            if ids.len() == 1 {
                PersonResolution::Found(ids[0])
            } else if ids.is_empty() {
                PersonResolution::NotFound
            } else {
                PersonResolution::Ambiguous(ids)
            }
        };

        let exact: Vec<i64> = entries
            .iter()
            .filter(|(_, keys)| keys.iter().any(|k| k == &q))
            .map(|(id, _)| *id)
            .collect();
        let exact = unique(exact);
        if exact != PersonResolution::NotFound {
            return Ok(exact);
        }

        if q.len() >= 3 {
            let partial: Vec<i64> = entries
                .iter()
                .filter(|(_, keys)| {
                    keys.iter()
                        .any(|k| k.contains(&q) || (!k.is_empty() && q.contains(k)))
                })
                .map(|(id, _)| *id)
                .collect();
            return Ok(unique(partial));
        }

        Ok(PersonResolution::NotFound)
    }

    pub fn get_person(&self, query: &str) -> Result<Option<PersonRecord>> {
        match self.resolve_person(query)? {
            PersonResolution::Found(id) => self.load_person_record(id),
            PersonResolution::NotFound | PersonResolution::Ambiguous(_) => Ok(None),
        }
    }

    pub fn get_person_by_id(&self, id: i64) -> Result<Option<PersonRecord>> {
        self.load_person_record(id)
    }

    pub fn list_people(&self) -> Result<Vec<PersonRecord>> {
        let mut stmt = self
            .connection
            .prepare("SELECT id FROM persons ORDER BY canonical_name ASC, id ASC")?;
        let ids: Vec<i64> = stmt
            .query_map([], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(person) = self.load_person_record(id)? {
                out.push(person);
            }
        }
        Ok(out)
    }

    /// Crea o fusiona una ficha. `merge_by` fuerza la resolución por
    /// alias/vínculo/nombre; sin él se intenta resolver por aliases, nombre y
    /// vínculo. Nunca fusiona dos personas distintas de forma silenciosa.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_person(
        &self,
        name: &str,
        relationship: Option<&str>,
        aliases: &[String],
        fields: &serde_json::Value,
        notes: Option<&str>,
        merge_by: Option<&str>,
        source: &str,
    ) -> Result<PersonRecord> {
        let clean_name = name.trim().to_string();
        let clean_relationship = relationship
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_start_matches("mi ").trim().to_lowercase());
        let clean_notes = notes.map(str::trim).filter(|s| !s.is_empty());
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };

        let merge_hint = merge_by
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                aliases
                    .iter()
                    .find(|a| !a.trim().is_empty())
                    .map(|a| a.trim())
            })
            .or_else(|| (!clean_name.is_empty()).then_some(clean_name.as_str()))
            .or(clean_relationship.as_deref());

        let target = match merge_hint {
            Some(hint) => self.resolve_person(hint)?,
            None => PersonResolution::NotFound,
        };
        let id = match target {
            PersonResolution::Found(id) => id,
            PersonResolution::Ambiguous(ids) => {
                anyhow::bail!(
                    "Encontré {} fichas que coinciden (ids: {}). Decime cuál es la persona correcta antes de guardar.",
                    ids.len(),
                    ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
                )
            }
            PersonResolution::NotFound => {
                if clean_name.is_empty() && clean_relationship.is_none() {
                    anyhow::bail!(
                        "Indicá un nombre o un vínculo para crear la ficha de la persona."
                    );
                }
                let stored_name = if clean_name.is_empty() {
                    clean_relationship
                        .clone()
                        .unwrap_or_else(|| "Sin nombre".to_string())
                } else {
                    clean_name.clone()
                };
                self.connection.execute(
                    "INSERT INTO persons (canonical_name, relationship, notes, source) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![stored_name, clean_relationship, clean_notes, src],
                )?;
                self.connection.last_insert_rowid()
            }
        };

        // Actualización conservativa: solo sobrescribe lo que llegó con valor.
        if !clean_name.is_empty() || clean_relationship.is_some() || clean_notes.is_some() {
            let current: Option<(String, Option<String>, Option<String>, String)> = self
                .connection
                .query_row(
                    "SELECT canonical_name, relationship, notes, source FROM persons WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .ok();
            if let Some((old_name, old_rel, old_notes, old_source)) = current {
                let next_name = if clean_name.is_empty() {
                    old_name
                } else {
                    clean_name.clone()
                };
                let next_rel = clean_relationship.clone().or(old_rel);
                let next_notes = clean_notes.map(str::to_string).or(old_notes);
                // No degradar una ficha real a "migrated" al reimportar.
                let next_source = if src == "migrated" && old_source == "chat" {
                    old_source
                } else {
                    src.to_string()
                };
                self.connection.execute(
                    "UPDATE persons SET canonical_name = ?1, relationship = ?2, notes = ?3, \
                     source = ?4, updated_at = CURRENT_TIMESTAMP WHERE id = ?5",
                    rusqlite::params![next_name, next_rel, next_notes, next_source, id],
                )?;
            }
        }

        let mut alias_values: Vec<String> = aliases
            .iter()
            .map(|a| crate::whatsapp::normalize_alias_key(a))
            .filter(|a| !a.is_empty())
            .collect();
        alias_values.push(crate::whatsapp::normalize_alias_key(&clean_name));
        if let Some(rel) = &clean_relationship {
            for variant in relationship_variants(rel) {
                alias_values.push(crate::whatsapp::normalize_alias_key(&variant));
            }
        }
        alias_values.sort();
        alias_values.dedup();
        for alias in alias_values {
            self.connection.execute(
                "INSERT OR IGNORE INTO person_aliases (person_id, alias) VALUES (?1, ?2)",
                rusqlite::params![id, alias],
            )?;
        }

        if let Some(object) = fields.as_object() {
            for (field, value) in object {
                let text = json_value_to_text(value);
                if !text.is_empty() {
                    self.set_person_field_by_id(id, field, &text, src)?;
                }
            }
        }

        let _ = self.record_sync_log(
            "persons",
            &id.to_string(),
            if target == PersonResolution::NotFound {
                "INSERT"
            } else {
                "UPDATE"
            },
            Some(
                &serde_json::json!({ "name": clean_name, "relationship": clean_relationship })
                    .to_string(),
            ),
        );

        self.load_person_record(id)?
            .ok_or_else(|| anyhow::anyhow!("No se pudo cargar la ficha de persona creada"))
    }

    fn set_person_field_by_id(
        &self,
        id: i64,
        field: &str,
        value: &str,
        source: &str,
    ) -> Result<()> {
        let clean_field = field.trim().to_lowercase().replace(' ', "_");
        if clean_field.is_empty() {
            anyhow::bail!("El campo a guardar no puede estar vacío.");
        }
        let clean_value = value.trim();
        let stored_value = match clean_field.as_str() {
            "birthday" | "cumple" | "cumpleanos" => {
                normalize_birthday(clean_value).unwrap_or_else(|| clean_value.to_string())
            }
            "phone" | "telefono" | "whatsapp" => {
                normalize_phone_e164(clean_value).unwrap_or_else(|| clean_value.to_string())
            }
            _ => clean_value.to_string(),
        };
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };
        self.connection.execute(
            "INSERT INTO person_fields (person_id, field, value, confidence, source, created_at)
             VALUES (?1, ?2, ?3, 1.0, ?4, CURRENT_TIMESTAMP)
             ON CONFLICT(person_id, field) DO UPDATE SET
                 value = excluded.value,
                 confidence = 1.0,
                 source = excluded.source,
                 created_at = CURRENT_TIMESTAMP",
            rusqlite::params![id, clean_field, stored_value, src],
        )?;
        Ok(())
    }

    /// Actualiza un campo tipado sin duplicar notas en `personal_facts`.
    pub fn set_person_field(
        &self,
        alias: &str,
        field: &str,
        value: &str,
        source: &str,
    ) -> Result<Option<PersonRecord>> {
        let id = match self.resolve_person(alias)? {
            PersonResolution::Found(id) => id,
            PersonResolution::NotFound => return Ok(None),
            PersonResolution::Ambiguous(ids) => anyhow::bail!(
                "Hay varias personas que coinciden con '{}' (ids: {}). Decime cuál usar antes de guardar el campo.",
                alias,
                ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
            ),
        };
        self.set_person_field_by_id(id, field, value, source)?;
        self.load_person_record(id)
    }

    /// Asocia una nota existente de `personal_facts` a una ficha sin borrarla.
    pub fn link_person_fact(&self, alias: &str, fact_id: i64) -> Result<Option<PersonRecord>> {
        let id = match self.resolve_person(alias)? {
            PersonResolution::Found(id) => id,
            PersonResolution::NotFound => {
                // El alias proviene de la nota: crear ficha mínima en lugar de adivinar.
                self.upsert_person(alias, None, &[], &serde_json::json!({}), None, None, "chat")?
                    .id
            }
            PersonResolution::Ambiguous(ids) => anyhow::bail!(
                "Hay varias personas que coinciden con '{}' (ids: {}). Decime cuál usar antes de vincular la nota.",
                alias,
                ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
            ),
        };
        let exists: bool = self
            .connection
            .query_row(
                "SELECT 1 FROM personal_facts WHERE id = ?1",
                [fact_id],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if !exists {
            anyhow::bail!("No existe una nota con id #{}.", fact_id);
        }
        self.connection.execute(
            "UPDATE personal_facts SET person_id = ?1 WHERE id = ?2",
            rusqlite::params![id, fact_id],
        )?;
        self.load_person_record(id)
    }

    /// Borrado explícito de la ficha; las notas originales sobreviven sin vínculo.
    pub fn delete_person(&self, query: &str) -> Result<bool> {
        let id = match self.resolve_person(query)? {
            PersonResolution::Found(id) => id,
            PersonResolution::NotFound | PersonResolution::Ambiguous(_) => return Ok(false),
        };
        self.connection.execute(
            "UPDATE personal_facts SET person_id = NULL WHERE person_id = ?1",
            [id],
        )?;
        self.connection
            .execute("DELETE FROM person_aliases WHERE person_id = ?1", [id])?;
        self.connection
            .execute("DELETE FROM person_fields WHERE person_id = ?1", [id])?;
        self.connection
            .execute("DELETE FROM persons WHERE id = ?1", [id])?;
        let _ = self.record_sync_log("persons", &id.to_string(), "DELETE", None);
        Ok(true)
    }

    /// Bloque determinístico inyectado ANTES del top-8 léxico de notas.
    pub fn build_people_directory_block(&self, query: &str) -> Result<String> {
        let lower = fold_spanish_lowercase(query);
        let wants_people = [
            "mi hija",
            "mi hijo",
            "mi pareja",
            "mi mama",
            "mi mamá",
            "mi madre",
            "mi papa",
            "mi papá",
            "mi padre",
            "cumple de",
            "cumpleaños de",
            "fecha de nacimiento",
            "nacimiento de",
            "telefono de",
            "teléfono de",
            "directorio",
            "personas",
            "ficha de",
            "quien es",
            "quién es",
        ]
        .iter()
        .any(|kw| lower.contains(kw));
        if !wants_people {
            return Ok(String::new());
        }

        let people = self.list_people()?;
        if people.is_empty() {
            return Ok(String::new());
        }

        let relationship = extract_relationship(query);
        let mut selected: Vec<PersonRecord> = if let Some(rel) = &relationship {
            let filtered: Vec<PersonRecord> = people
                .iter()
                .filter(|p| {
                    p.relationship
                        .as_deref()
                        .map(|r| fold_spanish_lowercase(r).eq(rel.as_str()))
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            if filtered.is_empty() {
                people
            } else {
                filtered
            }
        } else {
            people
        };
        selected.truncate(20);

        let mut block = String::from("\n[DIRECTORIO DE PERSONAS]\n");
        for person in &selected {
            let rel = person
                .relationship
                .as_deref()
                .map(|r| {
                    if fold_spanish_lowercase(r).starts_with("mi ") {
                        r.to_string()
                    } else {
                        format!("mi {}", r)
                    }
                })
                .unwrap_or_else(|| "sin vínculo".to_string());
            let birthday = person
                .fields
                .get("birthday")
                .cloned()
                .unwrap_or_else(|| "?".to_string());
            let phone = person
                .fields
                .get("phone")
                .cloned()
                .unwrap_or_else(|| "?".to_string());
            let aliases = if person.aliases.is_empty() {
                person.canonical_name.clone()
            } else {
                person
                    .aliases
                    .iter()
                    .take(8)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            block.push_str(&format!(
                "- {} | vínculo: {} | cumple: {} | tel: {} | alias: {}\n",
                person.canonical_name, rel, birthday, phone, aliases
            ));
        }
        Ok(block)
    }

    /// Backfill no destructivo: aliases de WhatsApp + notas de familia → fichas.
    /// Las filas originales NEVER se borran; las nuevas se marcan `source='migrated'`.
    pub fn backfill_people_from_existing_data(&self) -> Result<usize> {
        self.backfill_people_from_existing_data_with_force(false)
    }

    pub fn backfill_people_from_existing_data_with_force(&self, force: bool) -> Result<usize> {
        if !force && self.get_kv(PEOPLE_BACKFILL_MARKER_KEY)?.as_deref() == Some("1") {
            return Ok(0);
        }

        let mut migrated = 0usize;

        // 1) wa_contact_aliases (KV): alias → JID/teléfono + nota libre.
        if let Some(raw) = self.get_kv(WA_CONTACT_ALIASES_KEY)? {
            if let Ok(serde_json::Value::Array(entries)) =
                serde_json::from_str::<serde_json::Value>(&raw)
            {
                for entry in entries {
                    let alias = entry
                        .get("alias")
                        .and_then(json_value_to_text_opt)
                        .unwrap_or_default();
                    let target = entry
                        .get("target")
                        .and_then(json_value_to_text_opt)
                        .unwrap_or_default();
                    let note = entry
                        .get("note")
                        .and_then(json_value_to_text_opt)
                        .unwrap_or_default();
                    if alias.is_empty() && target.is_empty() {
                        continue;
                    }
                    let name = if alias.is_empty() {
                        note.clone()
                    } else {
                        alias.clone()
                    };
                    if name.is_empty() {
                        continue;
                    }
                    let relationship =
                        extract_relationship(&note).or_else(|| extract_relationship(&alias));
                    let mut aliases: Vec<String> = Vec::new();
                    aliases.push(alias.clone());
                    if !note.is_empty()
                        && note.chars().count() <= 40
                        && !note.chars().any(|c| c.is_ascii_digit())
                        && relationship.is_none()
                    {
                        aliases.push(note.clone());
                    }
                    let mut fields = serde_json::Map::new();
                    if let Some(phone) = normalize_phone_e164(&target) {
                        fields.insert("phone".to_string(), serde_json::Value::String(phone));
                    }
                    let record = self.upsert_person(
                        &name,
                        relationship.as_deref(),
                        &aliases,
                        &serde_json::Value::Object(fields),
                        None,
                        Some(&alias),
                        "migrated",
                    )?;
                    if record.source == "migrated" || record.id > 0 {
                        migrated += 1;
                    }
                }
            }
        }

        // 2) personal_facts: categoría 'familia' o texto con vínculo conocido.
        let mut stmt = self.connection.prepare(
            "SELECT id, category, fact FROM personal_facts WHERE person_id IS NULL ORDER BY id ASC",
        )?;
        let facts: Vec<(i64, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        for (fact_id, category, fact_text) in facts {
            let relationship = extract_relationship(&fact_text);
            if !category.eq_ignore_ascii_case("familia") && relationship.is_none() {
                continue;
            }
            let name = extract_name_from_fact(&fact_text).or_else(|| relationship.clone());
            let Some(name) = name else { continue };
            let mut fields = serde_json::Map::new();
            if let Some(phone) = extract_phone_from_text(&fact_text) {
                fields.insert("phone".to_string(), serde_json::Value::String(phone));
            }
            if let Some(birthday) = extract_birthday_from_text(&fact_text) {
                fields.insert("birthday".to_string(), serde_json::Value::String(birthday));
            }
            let aliases: Vec<String> = relationship
                .as_ref()
                .map(|r| relationship_variants(r))
                .unwrap_or_default();
            let name_hint = name.clone();
            let record = self.upsert_person(
                &name,
                relationship.as_deref(),
                &aliases,
                &serde_json::Value::Object(fields),
                None,
                Some(&name_hint),
                "migrated",
            )?;
            self.connection.execute(
                "UPDATE personal_facts SET person_id = ?1 WHERE id = ?2",
                rusqlite::params![record.id, fact_id],
            )?;
            migrated += 1;
        }

        // Escritura directa: el marker es interno y NO debe ensuciar
        // `sync_log` (los tests de replicación esperan solo escrituras de
        // dominio explícitas).
        self.connection.execute(
            "INSERT OR REPLACE INTO kv_store (key, value, updated_at) VALUES (?1, '1', CURRENT_TIMESTAMP)",
            [PEOPLE_BACKFILL_MARKER_KEY],
        )?;
        Ok(migrated)
    }
}

fn json_value_to_text_opt(value: &serde_json::Value) -> Option<String> {
    let text = json_value_to_text(value);
    (!text.is_empty()).then_some(text)
}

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
    use anyhow::Context;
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
            err.to_string().contains("Invalid site credential nonce length"),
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
            db.get_proposal(id)?.and_then(|p| p.get("status").and_then(|v| v.as_str()).map(str::to_string)),
            Some("processing".to_string())
        );

        assert!(db.release_processing_proposal(id)?);
        assert_eq!(
            db.get_proposal(id)?.and_then(|p| p.get("status").and_then(|v| v.as_str()).map(str::to_string)),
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
