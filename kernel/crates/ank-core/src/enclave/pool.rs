use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const DEFAULT_TENANT_DB_POOL_SIZE: usize = 64;
const TENANT_DB_IDLE_TTL: Duration = Duration::from_secs(15 * 60);

pub(super) type PoolCacheKey = (String, String);

pub(super) struct PooledEntry {
    pub(super) key: PoolCacheKey,
    conn: Connection,
    last_used: Instant,
}

#[derive(Default)]
pub(super) struct TenantDbPool {
    pub(super) idle: VecDeque<PooledEntry>,
    pub(super) initialized_schemas: HashSet<String>,
    pub(super) generations: HashMap<String, u64>,
}

impl TenantDbPool {
    fn normalize_path(path: &str) -> String {
        path.replace('\\', "/")
    }

    pub(super) fn generation_of(&self, db_path: &str) -> u64 {
        self.generations.get(db_path).copied().unwrap_or(0)
    }

    fn purge_expired(&mut self, now: Instant) {
        self.idle
            .retain(|entry| now.saturating_duration_since(entry.last_used) <= TENANT_DB_IDLE_TTL);
    }

    pub(super) fn take(&mut self, key: &PoolCacheKey, now: Instant) -> Option<(Connection, u64)> {
        self.purge_expired(now);
        let idx = self.idle.iter().rposition(|entry| &entry.key == key)?;
        let entry = self.idle.remove(idx)?;
        let generation = self.generation_of(&key.0);
        Some((entry.conn, generation))
    }

    pub(super) fn put(
        &mut self,
        key: PoolCacheKey,
        conn: Connection,
        expected_gen: u64,
        capacity: usize,
    ) {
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

    pub(super) fn evict_path(&mut self, db_path: &str) {
        let next_gen = self.generation_of(db_path).saturating_add(1);
        self.generations.insert(db_path.to_string(), next_gen);
        let norm_target = Self::normalize_path(db_path);
        self.idle
            .retain(|entry| Self::normalize_path(&entry.key.0) != norm_target);
        self.initialized_schemas.remove(db_path);
    }

    pub(super) fn evict_tenant(&mut self, tenant_id: &str, current_db_path: &str) {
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
    pub(super) fn evict_prefix(&mut self, prefix: &str) {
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

pub(super) static TENANT_DB_POOL: LazyLock<Mutex<TenantDbPool>> =
    LazyLock::new(|| Mutex::new(TenantDbPool::default()));

pub(super) fn configured_pool_capacity() -> usize {
    std::env::var("AEGIS_TENANT_DB_POOL_SIZE")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|n| n.clamp(1, 256))
        .unwrap_or(DEFAULT_TENANT_DB_POOL_SIZE)
}

/// Validates a tenant identifier before using it in any filesystem path.
/// Allows only ASCII `[a-zA-Z0-9_-]`, length 1..=64, and rejects Windows reserved names.
pub fn validate_tenant_id(tenant_id: &str) -> anyhow::Result<()> {
    if tenant_id.is_empty() || tenant_id.len() > 64 {
        anyhow::bail!("Invalid tenant_id length");
    }
    if !tenant_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        anyhow::bail!("Invalid characters in tenant_id");
    }
    let upper = tenant_id.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        anyhow::bail!("Reserved tenant_id");
    }
    Ok(())
}

pub(super) fn tenant_db_path(tenant_id: &str) -> String {
    let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
    format!("{}/users/{}/memory.db", base_dir, tenant_id)
}

pub(super) fn key_fingerprint(session_key: &str) -> String {
    hex::encode(Sha256::digest(session_key.as_bytes()))
}

/// CORE-440: deriva la llave AES-256 de la bóveda de credenciales de sitios con
/// un dominio de separación explícito para no reutilizar directamente la
/// `session_key` de SQLCipher.
pub(super) fn derive_vault_key(session_key: &str) -> [u8; 32] {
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
