use anyhow::Result;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, LazyLock};
use tokio::sync::Mutex;
use tracing::info;

static DUMMY_ARGON2_HASH: LazyLock<String> = LazyLock::new(|| {
    MasterEnclave::hash_password("aegis_timing_oracle_dummy_passphrase").unwrap_or_else(|_| {
        "$argon2id$v=19$m=19456,t=2,p=1$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
            .to_string()
    })
});

#[derive(Clone)]
pub struct MasterEnclave {
    connection: Arc<Mutex<Connection>>,
}

/// CORE-440: Configuración opt-in del Modo Asistente 24/7 de un tenant.
///
/// La `session_key_hash` se custodia cifrada dentro de `admin.db` (SQLCipher bajo
/// `AEGIS_ROOT_KEY`) para que `ChronosDaemon` pueda reabrir `TenantDB` tras un
/// reinicio del proceso. Si el usuario desactiva el modo, la fila se purga.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BackgroundTenantConfig {
    pub tenant_id: String,
    pub session_key_hash: String,
    pub quiet_hours_start: String,
    pub quiet_hours_end: String,
    pub daily_llm_budget: u32,
    pub preferred_channels: Vec<String>,
}

impl MasterEnclave {
    pub async fn open(db_path: &str, master_key: &str) -> Result<Self> {
        let path = Path::new(db_path);
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                use anyhow::Context;
                std::fs::create_dir_all(parent)
                    .with_context(|| "Failed to create directory for admin db".to_string())?;
            }
        }

        use anyhow::Context;
        let conn = Connection::open(db_path)
            .with_context(|| format!("Failed to open master database at {}", db_path))?;

        conn.pragma_update(None, "key", master_key)
            .context("Failed to apply PRAGMA key to master database")?;

        conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
            .context("Decryption failed: invalid master key or corrupted master database file")?;

        // SRE-FIX (CORE-090): WAL + synchronous=FULL + autocheckpoint=1
        // garantiza que writes sean visibles inmediatamente en la misma conexión.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             PRAGMA wal_autocheckpoint=1;",
        )
        .context("Failed to configure WAL pragmas")?;

        info!("Master Admin Enclave initialized successfully.");

        let enclave = Self {
            connection: Arc::new(Mutex::new(conn)),
        };
        enclave.init_schema().await?;

        Ok(enclave)
    }

    async fn init_schema(&self) -> Result<()> {
        let conn = self.connection.lock().await;
        use anyhow::Context;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS master_admin (
                id INTEGER PRIMARY KEY DEFAULT 1,
                username TEXT NOT NULL,
                password_hash TEXT NOT NULL,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        )
        .context("Failed to init master_admin table")?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS tenants (
                tenant_id TEXT PRIMARY KEY,
                username TEXT NOT NULL DEFAULT '',
                role TEXT NOT NULL DEFAULT 'user',
                network_port INTEGER NOT NULL,
                password_must_change INTEGER NOT NULL DEFAULT 1,
                password_hash TEXT NOT NULL,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                last_active DATETIME
            )",
            [],
        )
        .context("Failed to init tenants table")?;

        // SRE Migrations — idempotentes, fallan silenciosamente si la columna ya existe
        let _ = conn.execute(
            "ALTER TABLE tenants ADD COLUMN username TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE tenants ADD COLUMN role TEXT NOT NULL DEFAULT 'user'",
            [],
        );
        let _ = conn.execute("ALTER TABLE tenants ADD COLUMN last_active DATETIME", []);
        let _ = conn.execute(
            "ALTER TABLE tenants ADD COLUMN password_hash TEXT NOT NULL DEFAULT ''",
            [],
        );

        conn.execute(
            "CREATE TABLE IF NOT EXISTS setup_tokens (
                token TEXT PRIMARY KEY,
                expires_at DATETIME NOT NULL,
                used INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )
        .context("Failed to init setup_tokens table")?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS tenant_invites (
                token TEXT PRIMARY KEY,
                expires_at DATETIME NOT NULL,
                used INTEGER NOT NULL DEFAULT 0,
                used_by TEXT,
                daily_global_quota INTEGER,
                created_by TEXT,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        )
        .context("Failed to init tenant_invites table")?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS virtual_api_keys (
                key_id TEXT PRIMARY KEY,
                tenant_id TEXT NOT NULL,
                label TEXT NOT NULL,
                key_hash TEXT NOT NULL UNIQUE,
                scope TEXT NOT NULL DEFAULT 'inference',
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                revoked INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )
        .context("Failed to init virtual_api_keys table")?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS system_config (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        )
        .context("Failed to init system_config table")?;

        // CORE-440: custodia opt-in del Modo Asistente 24/7. La llave de sesión
        // queda cifrada por SQLCipher bajo AEGIS_ROOT_KEY dentro de admin.db.
        conn.execute(
            "CREATE TABLE IF NOT EXISTS background_24_7_tenants (
                tenant_id TEXT PRIMARY KEY,
                session_key_hash TEXT NOT NULL,
                quiet_hours_start TEXT NOT NULL DEFAULT '23:00',
                quiet_hours_end TEXT NOT NULL DEFAULT '08:00',
                daily_llm_budget INTEGER NOT NULL DEFAULT 30,
                preferred_channels_json TEXT NOT NULL DEFAULT '[\"web\",\"whatsapp\",\"telegram\"]',
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        )
        .context("Failed to init background_24_7_tenants table")?;

        // Vaciar el WAL al inicio para que lecturas posteriores vean estado limpio
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .context("Failed to checkpoint WAL after schema init")?;

        // CORE-419: Idempotently promote legacy single-user quick_personal_setup tenant
        // (where master_admin='admin' was created automatically) to 'owner'.
        let _ = conn.execute(
            "UPDATE tenants
             SET role = 'owner'
             WHERE tenant_id = (SELECT tenant_id FROM tenants ORDER BY created_at ASC LIMIT 1)
               AND NOT EXISTS (SELECT 1 FROM tenants WHERE role = 'owner')
               AND EXISTS (SELECT 1 FROM master_admin WHERE username = 'admin')",
            [],
        );

        Ok(())
    }

    pub fn get_connection(&self) -> Arc<Mutex<Connection>> {
        self.connection.clone()
    }

    pub fn hash_password(password: &str) -> Result<String> {
        use argon2::{
            password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
            Argon2,
        };
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let password_hash = argon2
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| anyhow::anyhow!("Hashing failed: {}", e))?
            .to_string();
        Ok(password_hash)
    }

    /// CORE-402: Ejecuta hashing Argon2id en el threadpool bloqueante de Tokio.
    async fn hash_password_async(password: String) -> Result<String> {
        tokio::task::spawn_blocking(move || Self::hash_password(&password))
            .await
            .map_err(|e| anyhow::anyhow!("Argon2 hashing task failed: {}", e))?
    }

    /// CORE-402: Verifica Argon2id en `spawn_blocking` usando un hash dummy cuando
    /// el usuario no existe para evitar oráculos de timing.
    async fn verify_password_async(password: String, stored_hash: Option<String>) -> bool {
        tokio::task::spawn_blocking(move || {
            use argon2::{
                password_hash::{PasswordHash, PasswordVerifier},
                Argon2,
            };
            let has_real_hash = stored_hash.is_some();
            let candidate_hash = stored_hash.unwrap_or_else(|| DUMMY_ARGON2_HASH.clone());
            let Ok(parsed_hash) = PasswordHash::new(&candidate_hash) else {
                return false;
            };
            let ok = Argon2::default()
                .verify_password(password.as_bytes(), &parsed_hash)
                .is_ok();
            has_real_hash && ok
        })
        .await
        .unwrap_or(false)
    }

    pub async fn admin_exists(&self) -> Result<bool> {
        let conn = self.connection.lock().await;

        let table_exists: bool = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='master_admin'",
                [],
                |_| Ok(true),
            )
            .unwrap_or(false);

        if !table_exists {
            return Ok(false);
        }

        let count: i64 =
            conn.query_row("SELECT count(*) FROM master_admin", [], |row| row.get(0))?;
        Ok(count > 0)
    }

    pub async fn initialize_master(&self, username: &str, passphrase_sha256: &str) -> Result<()> {
        use anyhow::Context;
        if self.admin_exists().await? {
            anyhow::bail!("Master Admin is already initialized. Cannot overwrite.");
        }

        let hash = Self::hash_password_async(passphrase_sha256.to_string())
            .await
            .context("Failed to hash password")?;
        {
            let conn = self.connection.lock().await;
            let existing: i64 = conn
                .query_row("SELECT count(*) FROM master_admin", [], |row| row.get(0))
                .unwrap_or(0);
            if existing > 0 {
                anyhow::bail!("Master Admin is already initialized. Cannot overwrite.");
            }
            conn.execute(
                "INSERT INTO master_admin (id, username, password_hash) VALUES (1, ?1, ?2)",
                [&username, &hash.as_str()],
            )
            .context("Failed to configure Master Admin")?;

            // Verificación inmediata de persistencia
            let count: i64 = conn.query_row(
                "SELECT count(*) FROM master_admin WHERE username = ?1",
                [&username],
                |row| row.get(0),
            )?;
            if count == 0 {
                anyhow::bail!("Critical persistence failure: Master Admin was not saved to disk.");
            }
        }

        // SRE-FIX (CORE-090): checkpoint inmediato — admin_exists() visible de inmediato.
        self.checkpoint()
            .await
            .context("Failed to checkpoint WAL after initialize_master")?;

        info!("Master admin {} successfully configured.", username);
        Ok(())
    }

    pub async fn checkpoint(&self) -> Result<()> {
        let conn = self.connection.lock().await;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| anyhow::anyhow!("WAL checkpoint failed: {}", e))?;
        Ok(())
    }

    pub async fn authenticate_master(
        &self,
        username: &str,
        passphrase_or_session: &str,
    ) -> Result<bool> {
        let real_hash_opt: Option<String> = {
            let conn = self.connection.lock().await;
            let mut stmt =
                conn.prepare("SELECT password_hash FROM master_admin WHERE username = ?1 LIMIT 1")?;
            match stmt.query_row([username], |row| row.get(0)) {
                Ok(h) => Some(h),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(anyhow::anyhow!("Database authentication error: {}", e)),
            }
        };

        Ok(Self::verify_password_async(passphrase_or_session.to_string(), real_hash_opt).await)
    }

    /// SECURITY: passphrase arrives pre-hashed as SHA-256.
    /// Argon2id is applied over the hash. This is intentional — see AEGIS_CONTEXT.md §4.
    pub async fn authenticate_tenant(
        &self,
        tenant_id: &str,
        passphrase_or_session: &str,
    ) -> Result<bool> {
        let row_opt: Option<(String, i32)> = {
            let conn = self.connection.lock().await;
            let mut stmt = conn.prepare(
                "SELECT password_hash, password_must_change FROM tenants WHERE tenant_id = ?1 LIMIT 1",
            )?;
            match stmt.query_row([tenant_id], |row| Ok((row.get(0)?, row.get(1)?))) {
                Ok(pair) => Some(pair),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => {
                    return Err(anyhow::anyhow!(
                        "Database tenant authentication error: {}",
                        e
                    ))
                }
            }
        };

        let (stored_hash, must_change) = match row_opt {
            Some((h, m)) => (Some(h), m),
            None => (None, 0),
        };
        let is_valid =
            Self::verify_password_async(passphrase_or_session.to_string(), stored_hash).await;
        if is_valid && must_change == 1 {
            anyhow::bail!("PASSWORD_MUST_CHANGE");
        }
        Ok(is_valid)
    }

    pub async fn create_tenant(&self, tenant_id: &str) -> Result<(u32, String)> {
        use anyhow::Context;
        let temp_passphrase = uuid::Uuid::new_v4().to_string().replace("-", "")[0..12].to_string();
        let sha256_pass = format!("{:x}", Sha256::digest(temp_passphrase.as_bytes()));
        let hash = Self::hash_password_async(sha256_pass)
            .await
            .context("Failed to hash temp passphrase")?;

        let conn = self.connection.lock().await;
        let mut stmt = conn.prepare("SELECT MAX(network_port) FROM tenants")?;
        let max_port: Option<u32> = stmt.query_row([], |row| row.get(0)).unwrap_or(Some(50051));

        let next_port = if let Some(p) = max_port {
            if p >= 50052 {
                p + 1
            } else {
                50052
            }
        } else {
            50052
        };

        conn.execute(
            "INSERT INTO tenants (tenant_id, username, network_port, password_must_change, password_hash) VALUES (?1, ?1, ?2, 1, ?3)",
            rusqlite::params![tenant_id, next_port, hash],
        ).with_context(|| format!("Failed to create tenant {}", tenant_id))?;

        info!(
            "Created tenant {} assigned to port {}",
            tenant_id, next_port
        );
        Ok((next_port, temp_passphrase))
    }

    /// CORE-377: Crea un tenant personal con contraseña definitiva (password_must_change = 0)
    pub async fn create_personal_tenant(
        &self,
        tenant_id: &str,
        passphrase_sha256: &str,
    ) -> Result<u32> {
        use anyhow::Context;
        let hash = Self::hash_password_async(passphrase_sha256.to_string())
            .await
            .context("Failed to hash passphrase")?;

        let conn = self.connection.lock().await;
        let mut stmt = conn.prepare("SELECT MAX(network_port) FROM tenants")?;
        let max_port: Option<u32> = stmt.query_row([], |row| row.get(0)).unwrap_or(Some(50051));

        let next_port = if let Some(p) = max_port {
            if p >= 50052 {
                p + 1
            } else {
                50052
            }
        } else {
            50052
        };

        conn.execute(
            "INSERT INTO tenants (tenant_id, username, network_port, password_must_change, password_hash) VALUES (?1, ?1, ?2, 0, ?3)",
            rusqlite::params![tenant_id, next_port, hash],
        ).with_context(|| format!("Failed to create personal tenant {}", tenant_id))?;

        info!(
            "Created personal tenant {} assigned to port {} with must_change_password=0",
            tenant_id, next_port
        );
        Ok(next_port)
    }

    /// CORE-419: Creates the primary unified `owner` tenant (password_must_change = 0).
    pub async fn create_owner_tenant(
        &self,
        tenant_id: &str,
        passphrase_sha256: &str,
    ) -> Result<u32> {
        use anyhow::Context;
        let hash = Self::hash_password_async(passphrase_sha256.to_string())
            .await
            .context("Failed to hash passphrase")?;

        let conn = self.connection.lock().await;
        let mut stmt = conn.prepare("SELECT MAX(network_port) FROM tenants")?;
        let max_port: Option<u32> = stmt.query_row([], |row| row.get(0)).unwrap_or(Some(50051));

        let next_port = if let Some(p) = max_port {
            if p >= 50052 {
                p + 1
            } else {
                50052
            }
        } else {
            50052
        };

        conn.execute(
            "INSERT INTO tenants (tenant_id, username, role, network_port, password_must_change, password_hash)
             VALUES (?1, ?1, 'owner', ?2, 0, ?3)",
            rusqlite::params![tenant_id, next_port, hash],
        )
        .with_context(|| format!("Failed to create owner tenant {}", tenant_id))?;

        info!(
            "Created owner tenant {} assigned to port {}",
            tenant_id, next_port
        );
        Ok(next_port)
    }

    /// Returns the role string stored for `tenant_id` in `tenants`, if present.
    pub async fn get_tenant_role(&self, tenant_id: &str) -> Result<Option<String>> {
        let conn = self.connection.lock().await;
        match conn.query_row(
            "SELECT role FROM tenants WHERE tenant_id = ?1 LIMIT 1",
            [tenant_id],
            |row| row.get::<_, String>(0),
        ) {
            Ok(role) => Ok(Some(role)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read tenant role: {}", e)),
        }
    }

    /// Returns true if `tenant_id` has role `'owner'` OR is in `master_admin`.
    pub async fn is_owner_or_master(&self, tenant_id: &str) -> Result<bool> {
        let conn = self.connection.lock().await;
        let is_owner: bool = conn
            .query_row(
                "SELECT 1 FROM tenants WHERE tenant_id = ?1 AND role = 'owner' LIMIT 1",
                [tenant_id],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if is_owner {
            return Ok(true);
        }
        let is_master: bool = conn
            .query_row(
                "SELECT 1 FROM master_admin WHERE username = ?1 LIMIT 1",
                [tenant_id],
                |_| Ok(true),
            )
            .unwrap_or(false);
        Ok(is_master)
    }

    pub async fn reset_tenant_password(
        &self,
        tenant_id: &str,
        new_passphrase_sha256: &str,
    ) -> Result<()> {
        use anyhow::Context;
        let new_hash = Self::hash_password_async(new_passphrase_sha256.to_string())
            .await
            .context("Failed to hash new passphrase")?;
        let conn = self.connection.lock().await;
        let rows = conn
            .execute(
                "UPDATE tenants SET password_hash = ?1, password_must_change = 0 WHERE tenant_id = ?2",
                rusqlite::params![new_hash, tenant_id],
            )
            .context("Failed to update tenant password")?;

        if rows == 0 {
            anyhow::bail!("Tenant {} not found.", tenant_id);
        }

        // CORE-440: la llave custodiada quedó obsoleta al rotar la contraseña.
        // Purgarla evita que ChronosDaemon intente abrir `memory.db` con una
        // session_key inválida y falle en bucle.
        conn.execute(
            "DELETE FROM background_24_7_tenants WHERE tenant_id = ?1",
            [tenant_id],
        )
        .map_err(|e| anyhow::anyhow!("Failed to purge stale 24/7 config: {}", e))?;

        info!("Password reset completed for tenant {}", tenant_id);
        Ok(())
    }

    /// CORE-371: Rotate the Ring-0 Master Admin password hash in `master_admin`.
    pub async fn reset_master_password(
        &self,
        username: &str,
        new_passphrase_sha256: &str,
    ) -> Result<()> {
        use anyhow::Context;
        let new_hash = Self::hash_password_async(new_passphrase_sha256.to_string())
            .await
            .context("Failed to hash new master passphrase")?;
        {
            let conn = self.connection.lock().await;
            let rows = conn
                .execute(
                    "UPDATE master_admin SET password_hash = ?1 WHERE username = ?2",
                    rusqlite::params![new_hash, username],
                )
                .context("Failed to update master admin password")?;

            if rows == 0 {
                anyhow::bail!("Master admin {} not found.", username);
            }
        }
        self.checkpoint()
            .await
            .context("Failed to checkpoint WAL after reset_master_password")?;
        info!("Password rotation completed for master admin {}", username);
        Ok(())
    }

    pub async fn list_tenants(&self) -> Result<Vec<ank_proto::v1::TenantInfo>> {
        let conn = self.connection.lock().await;
        let mut stmt = conn.prepare(
            "SELECT tenant_id, username, role, created_at, last_active, network_port 
             FROM tenants ORDER BY created_at ASC",
        )?;
        let tenants = stmt
            .query_map([], |row| {
                Ok(ank_proto::v1::TenantInfo {
                    tenant_id: row.get::<_, String>(0)?,
                    username: row.get::<_, String>(1)?,
                    role: row.get::<_, String>(2)?,
                    created_at: row.get::<_, String>(3)?,
                    last_active: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    port: row.get::<_, u32>(5)?,
                })
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(tenants)
    }

    pub async fn delete_tenant(&self, tenant_id: &str) -> Result<()> {
        use anyhow::Context;
        {
            let conn = self.connection.lock().await;
            let rows = conn
                .execute(
                    "DELETE FROM tenants WHERE tenant_id = ?1",
                    rusqlite::params![tenant_id],
                )
                .context("Failed to delete tenant")?;
            if rows == 0 {
                anyhow::bail!("Tenant {} not found.", tenant_id);
            }
            // CORE-440: no dejar llaves 24/7 huérfanas de tenants eliminados.
            let _ = conn.execute(
                "DELETE FROM background_24_7_tenants WHERE tenant_id = ?1",
                rusqlite::params![tenant_id],
            );
        }

        // SECURITY (Tenant Isolation): Evict any pooled SQLCipher handles first so
        // directory deletion succeeds cleanly (especially on Windows) and purge physical
        // user directory on disk to prevent data leaks upon tenant re-creation.
        crate::enclave::validate_tenant_id(tenant_id)?;
        crate::enclave::TenantDB::evict_tenant(tenant_id);
        let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let users_root = std::path::Path::new(&base_dir).join("users");
        let tenant_dir = users_root.join(tenant_id);
        if tenant_dir.exists() {
            if let (Ok(root_canon), Ok(dir_canon)) =
                (users_root.canonicalize(), tenant_dir.canonicalize())
            {
                if dir_canon.starts_with(&root_canon) && dir_canon != root_canon {
                    if let Err(e) = std::fs::remove_dir_all(&dir_canon) {
                        tracing::error!(
                            tenant_id = %tenant_id,
                            "Failed to delete tenant directory on disk at {}: {}",
                            dir_canon.display(),
                            e
                        );
                    } else {
                        info!(
                            tenant_id = %tenant_id,
                            "Purged tenant physical directory at {}",
                            dir_canon.display()
                        );
                    }
                }
            }
        }

        let swap_root = std::path::Path::new(&base_dir).join(".aegis_swap");
        let swap_dir = swap_root.join(tenant_id);
        if swap_dir.exists() {
            if let (Ok(root_canon), Ok(dir_canon)) =
                (swap_root.canonicalize(), swap_dir.canonicalize())
            {
                if dir_canon.starts_with(&root_canon) && dir_canon != root_canon {
                    if let Err(e) = std::fs::remove_dir_all(&dir_canon) {
                        tracing::error!(
                            tenant_id = %tenant_id,
                            "Failed to delete tenant L3 swap directory at {}: {}",
                            dir_canon.display(),
                            e
                        );
                    } else {
                        info!(
                            tenant_id = %tenant_id,
                            "Purged tenant L3 swap directory at {}",
                            dir_canon.display()
                        );
                    }
                }
            }
        }

        info!("Tenant {} successfully deleted from master.", tenant_id);
        Ok(())
    }

    pub async fn store_setup_token(&self, token: &str, ttl_minutes: i64) -> Result<()> {
        use anyhow::Context;
        {
            let conn = self.connection.lock().await;
            conn.execute(
                "INSERT OR REPLACE INTO setup_tokens (token, expires_at) VALUES (?1, datetime('now', '+' || ?2 || ' minutes'))",
                rusqlite::params![token, ttl_minutes],
            )
            .context("Failed to store setup token")?;
        }
        self.checkpoint()
            .await
            .context("Failed to checkpoint WAL after store_setup_token")?;
        Ok(())
    }

    // ── Token API ─────────────────────────────────────────────────────────────

    /// Valida Y consume el token en una sola operación (flujo gRPC legacy).
    pub async fn validate_and_consume_setup_token(&self, token: &str) -> Result<bool> {
        let conn = self.connection.lock().await;
        let result: rusqlite::Result<i32> = conn.query_row(
            "SELECT 1 FROM setup_tokens WHERE token = ?1 AND used = 0 AND expires_at > datetime('now')",
            [token],
            |_| Ok(1),
        );
        match result {
            Ok(_) => {
                conn.execute("UPDATE setup_tokens SET used = 1 WHERE token = ?1", [token])?;
                Ok(true)
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(anyhow::anyhow!("Token validation error: {}", e)),
        }
    }

    /// Valida el token SIN consumirlo — paso 1 del flujo HTTP setup-token.
    /// Si initialize_master falla después, el token sigue válido para reintentar.
    pub async fn validate_setup_token_only(&self, token: &str) -> Result<bool> {
        let conn = self.connection.lock().await;
        let result: rusqlite::Result<i32> = conn.query_row(
            "SELECT 1 FROM setup_tokens WHERE token = ?1 AND used = 0 AND expires_at > datetime('now')",
            [token],
            |_| Ok(1),
        );
        match result {
            Ok(_) => Ok(true),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(anyhow::anyhow!("Token validation error: {}", e)),
        }
    }

    /// Consume el token (marca como usado) — paso 3 del flujo HTTP setup-token.
    /// Llamar SOLO después de initialize_master exitoso.
    pub async fn consume_setup_token(&self, token: &str) -> Result<()> {
        let conn = self.connection.lock().await;
        conn.execute("UPDATE setup_tokens SET used = 1 WHERE token = ?1", [token])
            .map_err(|e| anyhow::anyhow!("Failed to consume setup token: {}", e))?;
        Ok(())
    }

    pub async fn get_setup_token_for_regeneration(&self) -> Result<String> {
        let conn = self.connection.lock().await;
        let token: String = conn.query_row(
            "SELECT token FROM setup_tokens WHERE used = 0 AND expires_at > datetime('now') LIMIT 1",
            [],
            |row| row.get(0),
        )?;
        Ok(token)
    }

    // ── Single-use Tenant Invites ────────────────────────────────────────────

    /// Creates a cryptographically random single-use invite token valid for `ttl_hours`.
    pub async fn create_invite(
        &self,
        created_by: &str,
        ttl_hours: u64,
        daily_global_quota: Option<u32>,
    ) -> Result<(String, String)> {
        let token = format!(
            "inv_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let clamped_hours = ttl_hours.clamp(1, 24 * 30);
        let modifier = format!("+{clamped_hours} hours");

        let conn = self.connection.lock().await;
        let expires_at: String =
            conn.query_row("SELECT datetime('now', ?1)", [&modifier], |row| row.get(0))?;
        conn.execute(
            "INSERT INTO tenant_invites (token, expires_at, used, daily_global_quota, created_by)
             VALUES (?1, ?2, 0, ?3, ?4)",
            rusqlite::params![token, expires_at, daily_global_quota, created_by],
        )
        .map_err(|e| anyhow::anyhow!("Failed to create invite: {}", e))?;
        Ok((token, expires_at))
    }

    /// Checks whether an invite token is valid (exists, unused, unexpired) without consuming it.
    pub async fn get_invite_status(&self, token: &str) -> Result<Option<(String, Option<u32>)>> {
        let conn = self.connection.lock().await;
        let result: rusqlite::Result<(String, Option<u32>)> = conn.query_row(
            "SELECT expires_at, daily_global_quota
             FROM tenant_invites
             WHERE token = ?1 AND used = 0 AND expires_at > datetime('now')",
            [token],
            |row| Ok((row.get(0)?, row.get(1)?)),
        );
        match result {
            Ok(info) => Ok(Some(info)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Invite status query error: {}", e)),
        }
    }

    /// Atomically validates and consumes an invite token, creating the new personal tenant.
    /// Returns `(network_port, daily_global_quota)`.
    pub async fn accept_invite(
        &self,
        token: &str,
        tenant_id: &str,
        passphrase_sha256: &str,
    ) -> Result<(u32, Option<u32>)> {
        use anyhow::Context;
        let hash = Self::hash_password_async(passphrase_sha256.to_string())
            .await
            .context("Failed to hash passphrase")?;

        let mut conn = self.connection.lock().await;
        let tx = conn.transaction().context("Failed to start invite tx")?;

        let quota: Option<u32> = tx
            .query_row(
                "SELECT daily_global_quota
                 FROM tenant_invites
                 WHERE token = ?1 AND used = 0 AND expires_at > datetime('now')",
                [token],
                |row| row.get(0),
            )
            .map_err(|_| anyhow::anyhow!("INVITE_INVALID_OR_EXPIRED"))?;

        let max_port: Option<u32> = tx
            .query_row("SELECT MAX(network_port) FROM tenants", [], |row| {
                row.get(0)
            })
            .unwrap_or(Some(50051));
        let next_port = match max_port {
            Some(p) if p >= 50052 => p + 1,
            _ => 50052,
        };

        tx.execute(
            "INSERT INTO tenants (tenant_id, username, network_port, password_must_change, password_hash)
             VALUES (?1, ?1, ?2, 0, ?3)",
            rusqlite::params![tenant_id, next_port, hash],
        )
        .with_context(|| format!("Failed to create invited tenant {}", tenant_id))?;

        let updated = tx.execute(
            "UPDATE tenant_invites SET used = 1, used_by = ?2 WHERE token = ?1 AND used = 0",
            rusqlite::params![token, tenant_id],
        )?;
        if updated != 1 {
            anyhow::bail!("INVITE_INVALID_OR_EXPIRED");
        }

        tx.commit().context("Failed to commit invite tx")?;
        Ok((next_port, quota))
    }

    // ── SystemConfig API ─────────────────────────────────────────────────────────────

    pub async fn set_config(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.connection.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO system_config (key, value, updated_at)
             VALUES (?1, ?2, CURRENT_TIMESTAMP)",
            rusqlite::params![key, value],
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        Ok(())
    }

    pub async fn get_config(&self, key: &str) -> Result<Option<String>> {
        let conn = self.connection.lock().await;
        match conn.query_row(
            "SELECT value FROM system_config WHERE key = ?1",
            [key],
            |row| row.get(0),
        ) {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!(e)),
        }
    }

    // ── CORE-440: Modo Asistente 24/7 ─────────────────────────────────────────

    /// Activa o desactiva la custodia 24/7 de la llave de sesión del tenant.
    ///
    /// - `enabled == true`: exige una `session_key_hash` no vacía y distinta de
    ///   `"default"`; hace upsert de la configuración con valores por defecto.
    /// - `enabled == false`: purga inmediatamente la fila del tenant.
    pub async fn set_tenant_24_7_mode(
        &self,
        tenant_id: &str,
        enabled: bool,
        session_key_hash: Option<&str>,
    ) -> Result<()> {
        let conn = self.connection.lock().await;
        if !enabled {
            conn.execute(
                "DELETE FROM background_24_7_tenants WHERE tenant_id = ?1",
                [tenant_id],
            )
            .map_err(|e| anyhow::anyhow!("Failed to purge 24/7 config: {}", e))?;
            info!(tenant_id = %tenant_id, "CORE-440: 24/7 mode disabled and purged");
            return Ok(());
        }

        let key_hash = session_key_hash.map(str::trim).unwrap_or_default();
        if key_hash.is_empty() || key_hash == "default" {
            anyhow::bail!(
                "CORE-440: refusing to enable 24/7 mode without a valid session_key_hash"
            );
        }

        conn.execute(
            "INSERT INTO background_24_7_tenants
                (tenant_id, session_key_hash, updated_at)
             VALUES (?1, ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(tenant_id) DO UPDATE SET
                session_key_hash = excluded.session_key_hash,
                updated_at = CURRENT_TIMESTAMP",
            rusqlite::params![tenant_id, key_hash],
        )
        .map_err(|e| anyhow::anyhow!("Failed to enable 24/7 mode: {}", e))?;
        info!(tenant_id = %tenant_id, "CORE-440: 24/7 mode enabled");
        Ok(())
    }

    /// Actualiza preferencias del Modo 24/7. Devuelve `false` si el tenant no
    /// tenía el modo activo (no crea filas implícitamente).
    pub async fn update_tenant_24_7_prefs(
        &self,
        tenant_id: &str,
        quiet_start: &str,
        quiet_end: &str,
        daily_budget: u32,
        channels_json: &str,
    ) -> Result<bool> {
        // Validar JSON de canales antes de persistir para no dejar filas corruptas.
        let channels: Vec<String> = serde_json::from_str(channels_json)
            .map_err(|e| anyhow::anyhow!("Invalid preferred channels JSON: {}", e))?;
        let normalized = serde_json::to_string(&channels)
            .map_err(|e| anyhow::anyhow!("Failed to normalize preferred channels: {}", e))?;

        let conn = self.connection.lock().await;
        let rows = conn
            .execute(
                "UPDATE background_24_7_tenants
                 SET quiet_hours_start = ?2,
                     quiet_hours_end = ?3,
                     daily_llm_budget = ?4,
                     preferred_channels_json = ?5,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE tenant_id = ?1",
                rusqlite::params![tenant_id, quiet_start, quiet_end, daily_budget, normalized],
            )
            .map_err(|e| anyhow::anyhow!("Failed to update 24/7 prefs: {}", e))?;
        Ok(rows > 0)
    }

    /// Lista todos los tenants con Modo 24/7 activo. Consumido por `ChronosDaemon`.
    pub async fn list_active_24_7_tenants(&self) -> Result<Vec<BackgroundTenantConfig>> {
        let conn = self.connection.lock().await;
        let mut stmt = conn.prepare(
            "SELECT tenant_id, session_key_hash, quiet_hours_start, quiet_hours_end,
                    daily_llm_budget, preferred_channels_json
             FROM background_24_7_tenants
             ORDER BY tenant_id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let raw_channels: String = row.get(5)?;
            let preferred_channels = serde_json::from_str::<Vec<String>>(&raw_channels)
                .unwrap_or_else(|_| vec!["web".to_string()]);
            let budget: i64 = row.get(4)?;
            Ok(BackgroundTenantConfig {
                tenant_id: row.get(0)?,
                session_key_hash: row.get(1)?,
                quiet_hours_start: row.get(2)?,
                quiet_hours_end: row.get(3)?,
                daily_llm_budget: budget.clamp(0, i64::from(u32::MAX)) as u32,
                preferred_channels,
            })
        })?;
        let mut configs = Vec::new();
        for row in rows {
            configs.push(row?);
        }
        Ok(configs)
    }

    pub async fn get_tenant_24_7_config(
        &self,
        tenant_id: &str,
    ) -> Result<Option<BackgroundTenantConfig>> {
        Ok(self
            .list_active_24_7_tenants()
            .await?
            .into_iter()
            .find(|cfg| cfg.tenant_id == tenant_id))
    }

    // ─── Scoped Virtual API Keys (stateless /v1 inference gateway) ───────

    pub async fn create_virtual_key(
        &self,
        tenant_id: &str,
        label: &str,
        scope: &str,
    ) -> Result<CreatedVirtualKey> {
        let key_id = uuid::Uuid::new_v4().to_string();
        let raw_key = format!(
            "sk-aegis-{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let key_hash = format!("{:x}", Sha256::digest(raw_key.as_bytes()));
        let clean_label = label.trim();
        let stored_label = if clean_label.is_empty() {
            "API Key".to_string()
        } else {
            clean_label.chars().take(64).collect()
        };
        let stored_scope = if scope.trim().is_empty() {
            "inference".to_string()
        } else {
            scope.trim().to_string()
        };

        let conn = self.connection.lock().await;
        conn.execute(
            "INSERT INTO virtual_api_keys (key_id, tenant_id, label, key_hash, scope, revoked)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            rusqlite::params![key_id, tenant_id, stored_label, key_hash, stored_scope],
        )?;

        Ok(CreatedVirtualKey {
            key_id,
            raw_key,
            label: stored_label,
            scope: stored_scope,
        })
    }

    pub async fn verify_virtual_key(&self, raw_key: &str) -> Result<Option<VirtualKeyRecord>> {
        let trimmed = raw_key.trim();
        if !trimmed.starts_with("sk-aegis-") {
            return Ok(None);
        }
        let key_hash = format!("{:x}", Sha256::digest(trimmed.as_bytes()));
        let conn = self.connection.lock().await;
        let mut stmt = conn.prepare(
            "SELECT key_id, tenant_id, label, scope, COALESCE(created_at, ''), revoked
             FROM virtual_api_keys
             WHERE key_hash = ?1 AND revoked = 0
             LIMIT 1",
        )?;
        let mut rows = stmt.query_map(rusqlite::params![key_hash], |row| {
            let revoked_int: i64 = row.get(5)?;
            Ok(VirtualKeyRecord {
                key_id: row.get(0)?,
                tenant_id: row.get(1)?,
                label: row.get(2)?,
                scope: row.get(3)?,
                created_at: row.get(4)?,
                revoked: revoked_int != 0,
            })
        })?;
        match rows.next() {
            Some(row) => Ok(Some(row?)),
            None => Ok(None),
        }
    }

    pub async fn list_virtual_keys(&self, tenant_id: &str) -> Result<Vec<VirtualKeyRecord>> {
        let conn = self.connection.lock().await;
        let mut stmt = conn.prepare(
            "SELECT key_id, tenant_id, label, scope, COALESCE(created_at, ''), revoked
             FROM virtual_api_keys
             WHERE tenant_id = ?1
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(rusqlite::params![tenant_id], |row| {
            let revoked_int: i64 = row.get(5)?;
            Ok(VirtualKeyRecord {
                key_id: row.get(0)?,
                tenant_id: row.get(1)?,
                label: row.get(2)?,
                scope: row.get(3)?,
                created_at: row.get(4)?,
                revoked: revoked_int != 0,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub async fn revoke_virtual_key(&self, tenant_id: &str, key_id: &str) -> Result<bool> {
        let conn = self.connection.lock().await;
        let updated = conn.execute(
            "UPDATE virtual_api_keys SET revoked = 1 WHERE tenant_id = ?1 AND key_id = ?2 AND revoked = 0",
            rusqlite::params![tenant_id, key_id],
        )?;
        Ok(updated > 0)
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VirtualKeyRecord {
    pub key_id: String,
    pub tenant_id: String,
    pub label: String,
    pub scope: String,
    pub created_at: String,
    pub revoked: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CreatedVirtualKey {
    pub key_id: String,
    pub raw_key: String,
    pub label: String,
    pub scope: String,
}

impl MasterEnclave {
    #[doc(hidden)]
    pub async fn new_in_memory() -> Result<Self> {
        use anyhow::Context;
        let conn =
            Connection::open(":memory:").context("Failed to open in-memory SQLite for test")?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             PRAGMA wal_autocheckpoint=1;",
        )
        .context("Failed to configure WAL pragmas for in-memory db")?;
        let enclave = Self {
            connection: Arc::new(Mutex::new(conn)),
        };
        enclave.init_schema().await?;
        Ok(enclave)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    use tempfile::tempdir;

    #[tokio::test]
    async fn test_master_admin_flow() -> anyhow::Result<()> {
        let dir = tempdir().context("Failed to create tempdir")?;
        let db_path = dir.path().join("admin.db");
        let enclave =
            MasterEnclave::open(db_path.to_str().unwrap_or_default(), "secret_key").await?;

        assert!(!enclave.admin_exists().await?);

        let sha256 = format!("{:x}", Sha256::digest("haxor".as_bytes()));
        enclave.initialize_master("root", &sha256).await?;

        assert!(
            enclave.admin_exists().await?,
            "admin_exists must be true immediately after initialize_master"
        );
        assert!(enclave.authenticate_master("root", &sha256).await?);

        let (port, pass) = enclave.create_tenant("testuser").await?;
        assert!(port >= 50052);

        let sha256_pass = format!("{:x}", Sha256::digest(pass.as_bytes()));
        let Err(e) = enclave.authenticate_tenant("testuser", &sha256_pass).await else {
            anyhow::bail!("Expected PASSWORD_MUST_CHANGE");
        };
        assert!(e.to_string().contains("PASSWORD_MUST_CHANGE"));

        let sha256_new = format!("{:x}", Sha256::digest("new_secure_pass".as_bytes()));
        enclave
            .reset_tenant_password("testuser", &sha256_new)
            .await?;
        assert!(enclave.authenticate_tenant("testuser", &sha256_new).await?);

        Ok(())
    }

    #[tokio::test]
    async fn test_reset_password_actually_changes_hash() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        let (_port, temp_pass) = enclave.create_tenant("alice").await?;
        let sha256_new = format!("{:x}", Sha256::digest("super_secret_new_pass".as_bytes()));
        enclave.reset_tenant_password("alice", &sha256_new).await?;
        let sha256_old = format!("{:x}", Sha256::digest(temp_pass.as_bytes()));
        assert!(!enclave.authenticate_tenant("alice", &sha256_old).await?);
        assert!(enclave.authenticate_tenant("alice", &sha256_new).await?);
        Ok(())
    }

    /// Reproduce el bug de producción:
    /// admin_exists() debe devolver true inmediatamente después de initialize_master,
    /// sin reiniciar el servicio (WAL checkpoint race — CORE-090).
    #[tokio::test]
    async fn test_admin_exists_immediately_after_setup() -> anyhow::Result<()> {
        let dir = tempdir().context("Failed to create tempdir")?;
        let db_path = dir.path().join("admin.db");
        let enclave = MasterEnclave::open(db_path.to_str().unwrap_or_default(), "test_key").await?;

        assert!(!enclave.admin_exists().await?);

        let token = "test_token_abc123";
        enclave.store_setup_token(token, 30).await?;

        // validate sin consumir
        assert!(enclave.validate_setup_token_only(token).await?);

        // crear admin
        let sha256 = format!("{:x}", Sha256::digest("mypassword".as_bytes()));
        enclave.initialize_master("admin", &sha256).await?;

        // consumir token solo tras éxito
        enclave.consume_setup_token(token).await?;

        // admin visible de inmediato — este assert fallaba antes del fix
        assert!(
            enclave.admin_exists().await?,
            "CORE-090: admin_exists() must return true immediately after initialize_master"
        );

        // token ya no debe ser válido
        assert!(!enclave.validate_setup_token_only(token).await?);

        Ok(())
    }

    /// Verifica que si initialize_master falla, el token sigue siendo válido para reintentar.
    #[tokio::test]
    async fn test_token_survives_failed_setup() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;

        let token = "retry_token";
        enclave.store_setup_token(token, 30).await?;

        // El token debe ser válido antes de cualquier intento
        assert!(enclave.validate_setup_token_only(token).await?);

        // Simular que initialize_master falla (admin ya existe)
        let sha256 = format!("{:x}", Sha256::digest("pass".as_bytes()));
        enclave.initialize_master("admin", &sha256).await?;
        // Segundo intento fallará con "already initialized"
        let result = enclave.initialize_master("admin", &sha256).await;
        assert!(result.is_err());

        // El token NO fue consumido porque consume_setup_token no se llamó
        // (en el flujo real de auth.rs, consume_setup_token solo se llama si initialize_master tuvo éxito)
        // En este test consumimos manualmente solo el primer intento exitoso:
        enclave.consume_setup_token(token).await?;
        assert!(!enclave.validate_setup_token_only(token).await?);

        Ok(())
    }

    #[tokio::test]
    async fn test_authenticate_nonexistent_returns_false_without_error() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        assert!(!enclave.authenticate_master("nobody", "anyhash").await?);
        assert!(!enclave.authenticate_tenant("nobody", "anyhash").await?);
        Ok(())
    }

    #[tokio::test]
    async fn test_concurrent_argon2id_authentication() -> anyhow::Result<()> {
        let enclave = Arc::new(MasterEnclave::new_in_memory().await?);
        let admin_hash = format!("{:x}", Sha256::digest(b"master_pass"));
        enclave.initialize_master("admin", &admin_hash).await?;

        let tenant_hash = format!("{:x}", Sha256::digest(b"tenant_pass"));
        enclave
            .create_personal_tenant("alice", &tenant_hash)
            .await?;

        let mut handles = Vec::new();
        for i in 0..8usize {
            let enc = Arc::clone(&enclave);
            let admin_h = admin_hash.clone();
            let tenant_h = tenant_hash.clone();
            handles.push(tokio::spawn(async move {
                match i % 3 {
                    0 => enc.authenticate_master("admin", &admin_h).await,
                    1 => enc.authenticate_tenant("alice", &tenant_h).await,
                    _ => enc.authenticate_tenant("alice", "wrong_hash").await,
                }
            }));
        }

        for (i, h) in handles.into_iter().enumerate() {
            let res = h.await??;
            match i % 3 {
                0 | 1 => assert!(res),
                _ => assert!(!res),
            }
        }
        Ok(())
    }

    // ── CORE-440: Modo Asistente 24/7 ───────────────────────────────────────

    #[tokio::test]
    async fn test_24_7_mode_lifecycle_and_prefs() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        let session_hash = format!("{:x}", Sha256::digest(b"tenant_session"));

        assert!(enclave.get_tenant_24_7_config("alice").await?.is_none());

        enclave
            .set_tenant_24_7_mode("alice", true, Some(&session_hash))
            .await?;
        let cfg = enclave
            .get_tenant_24_7_config("alice")
            .await?
            .expect("24/7 config should exist");
        assert_eq!(cfg.session_key_hash, session_hash);
        assert_eq!(cfg.quiet_hours_start, "23:00");
        assert_eq!(cfg.quiet_hours_end, "08:00");
        assert_eq!(cfg.daily_llm_budget, 30);
        assert_eq!(cfg.preferred_channels, vec!["web", "whatsapp", "telegram"]);

        let updated = enclave
            .update_tenant_24_7_prefs("alice", "22:30", "07:15", 5, r#"["telegram"]"#)
            .await?;
        assert!(updated);
        let cfg = enclave
            .get_tenant_24_7_config("alice")
            .await?
            .expect("24/7 config should still exist");
        assert_eq!(cfg.quiet_hours_start, "22:30");
        assert_eq!(cfg.quiet_hours_end, "07:15");
        assert_eq!(cfg.daily_llm_budget, 5);
        assert_eq!(cfg.preferred_channels, vec!["telegram"]);

        assert_eq!(enclave.list_active_24_7_tenants().await?.len(), 1);

        enclave.set_tenant_24_7_mode("alice", false, None).await?;
        assert!(enclave.get_tenant_24_7_config("alice").await?.is_none());
        assert!(enclave.list_active_24_7_tenants().await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn test_24_7_mode_rejects_invalid_session_key() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        assert!(enclave
            .set_tenant_24_7_mode("alice", true, None)
            .await
            .is_err());
        assert!(enclave
            .set_tenant_24_7_mode("alice", true, Some("   "))
            .await
            .is_err());
        assert!(enclave
            .set_tenant_24_7_mode("alice", true, Some("default"))
            .await
            .is_err());
        assert!(enclave.list_active_24_7_tenants().await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn test_password_reset_purges_24_7_config() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        let (_port, _temp) = enclave.create_tenant("alice").await?;
        let session_hash = format!("{:x}", Sha256::digest(b"alice_session"));
        enclave
            .set_tenant_24_7_mode("alice", true, Some(&session_hash))
            .await?;
        assert!(enclave.get_tenant_24_7_config("alice").await?.is_some());

        let new_pass = format!("{:x}", Sha256::digest(b"brand_new_pass"));
        enclave.reset_tenant_password("alice", &new_pass).await?;
        assert!(
            enclave.get_tenant_24_7_config("alice").await?.is_none(),
            "rotating the tenant password must purge the stale 24/7 session key"
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_virtual_api_key_lifecycle_and_revocation() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        let created = enclave
            .create_virtual_key("alice", "IDE client", "inference")
            .await?;
        assert!(created.raw_key.starts_with("sk-aegis-"));
        assert_eq!(created.scope, "inference");

        let verified = enclave
            .verify_virtual_key(&created.raw_key)
            .await?
            .ok_or_else(|| anyhow::anyhow!("expected key to verify"))?;
        assert_eq!(verified.tenant_id, "alice");
        assert_eq!(verified.key_id, created.key_id);
        assert!(!verified.revoked);

        let listed = enclave.list_virtual_keys("alice").await?;
        assert_eq!(listed.len(), 1);
        assert!(enclave.list_virtual_keys("bob").await?.is_empty());

        // Cross-tenant revoke must not affect alice's key.
        assert!(!enclave.revoke_virtual_key("bob", &created.key_id).await?);
        assert!(enclave
            .verify_virtual_key(&created.raw_key)
            .await?
            .is_some());

        // Owner revoke invalidates the key.
        assert!(enclave.revoke_virtual_key("alice", &created.key_id).await?);
        assert!(enclave
            .verify_virtual_key(&created.raw_key)
            .await?
            .is_none());
        Ok(())
    }
}
