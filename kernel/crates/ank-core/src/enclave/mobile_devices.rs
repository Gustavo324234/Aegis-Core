use super::TenantDB;
use anyhow::{Context, Result};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl TenantDB {
    /// Registra o actualiza el token push de un dispositivo móvil para el tenant actual.
    pub fn upsert_mobile_push_device(
        &self,
        device_id: &str,
        platform: &str,
        push_token: &str,
        app_version: &str,
    ) -> Result<()> {
        let dev = device_id.trim();
        let plat = platform.trim().to_ascii_lowercase();
        let tok = push_token.trim();
        if dev.is_empty() || dev.len() > 128 {
            anyhow::bail!("Invalid mobile device_id");
        }
        if plat != "android" && plat != "ios" {
            anyhow::bail!("Unsupported mobile push platform '{}'", plat);
        }
        if tok.is_empty() || tok.len() > 4096 {
            anyhow::bail!("Invalid push_token");
        }
        let now = now_epoch_secs();
        self.connection
            .execute(
                "INSERT INTO mobile_push_devices
                    (device_id, platform, push_token, app_version, updated_at, revoked_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL)
                 ON CONFLICT(device_id) DO UPDATE SET
                    platform = excluded.platform,
                    push_token = excluded.push_token,
                    app_version = excluded.app_version,
                    updated_at = excluded.updated_at,
                    revoked_at = NULL",
                rusqlite::params![dev, plat, tok, app_version.trim(), now],
            )
            .context("Failed to upsert mobile push device")?;
        Ok(())
    }

    /// Lista `(device_id, push_token)` activos (no revocados) para el tenant.
    pub fn list_active_mobile_push_tokens(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self.connection.prepare(
            "SELECT device_id, push_token
             FROM mobile_push_devices
             WHERE revoked_at IS NULL AND TRIM(push_token) != ''
             ORDER BY updated_at DESC
             LIMIT 20",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Marca como revocado un dispositivo por `device_id`.
    pub fn revoke_mobile_push_device(&self, device_id: &str) -> Result<bool> {
        let dev = device_id.trim();
        if dev.is_empty() {
            return Ok(false);
        }
        let now = now_epoch_secs();
        let changed = self
            .connection
            .execute(
                "UPDATE mobile_push_devices
                 SET revoked_at = ?2
                 WHERE device_id = ?1 AND revoked_at IS NULL",
                rusqlite::params![dev, now],
            )
            .context("Failed to revoke mobile push device")?;
        Ok(changed > 0)
    }

    /// Marca como revocados todos los registros con ese `push_token` (ej. FCM UNREGISTERED).
    pub fn revoke_mobile_push_token(&self, push_token: &str) -> Result<usize> {
        let tok = push_token.trim();
        if tok.is_empty() {
            return Ok(0);
        }
        let now = now_epoch_secs();
        let changed = self
            .connection
            .execute(
                "UPDATE mobile_push_devices
                 SET revoked_at = ?2
                 WHERE push_token = ?1 AND revoked_at IS NULL",
                rusqlite::params![tok, now],
            )
            .context("Failed to revoke mobile push token")?;
        Ok(changed)
    }

    /// Reclama atómicamente una clave `client_msg_id` para deduplicar reintentos de chat.
    /// Retorna `true` si es nueva, `false` si ya fue procesada previamente.
    pub fn claim_chat_idempotency_key(
        &self,
        client_msg_id: &str,
        max_retain: usize,
    ) -> Result<bool> {
        let key = client_msg_id.trim();
        if key.is_empty() || key.len() > 128 {
            return Ok(true);
        }
        let now = now_epoch_ms();
        let inserted = self
            .connection
            .execute(
                "INSERT OR IGNORE INTO chat_idempotency_keys (client_msg_id, created_at)
                 VALUES (?1, ?2)",
                rusqlite::params![key, now],
            )
            .context("Failed to insert chat idempotency key")?;

        if inserted > 0 && max_retain > 0 {
            let _ = self.connection.execute(
                "DELETE FROM chat_idempotency_keys
                 WHERE client_msg_id NOT IN (
                     SELECT client_msg_id FROM chat_idempotency_keys
                     ORDER BY created_at DESC
                     LIMIT ?1
                 )",
                [max_retain as i64],
            );
        }
        Ok(inserted > 0)
    }

    /// Lista propuestas recientes creadas desde `since_epoch_ms` (o pendientes vigentes).
    pub fn list_proposals_since(
        &self,
        since_epoch_ms: i64,
        limit: u32,
    ) -> Result<Vec<serde_json::Value>> {
        let since_secs = (since_epoch_ms.max(0)) / 1000;
        let mut stmt = self.connection.prepare(
            "SELECT id, kind, title, rationale, payload_json, confidence,
                    source_sensor, status, snoozed_until, expires_at, created_at
             FROM proactive_proposals
             WHERE status = 'pending'
                OR CAST(strftime('%s', created_at) AS INTEGER) >= ?1
             ORDER BY id DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![since_secs, limit.clamp(1, 200)], |row| {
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
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enclave::ScopedTestDataDir;

    #[test]
    fn test_mobile_push_devices_and_idempotency_keys() -> Result<()> {
        let _dir = ScopedTestDataDir::new()?;
        let db = TenantDB::open("t_mobile_dev", "key_mobile_dev")?;

        db.upsert_mobile_push_device("dev-1", "android", "fcm_tok_abc123", "1.0.0")?;
        let tokens = db.list_active_mobile_push_tokens()?;
        assert_eq!(
            tokens,
            vec![("dev-1".to_string(), "fcm_tok_abc123".to_string())]
        );

        assert!(db.revoke_mobile_push_device("dev-1")?);
        assert!(db.list_active_mobile_push_tokens()?.is_empty());

        // Re-upsert un-revokes
        db.upsert_mobile_push_device("dev-1", "android", "fcm_tok_xyz", "1.0.1")?;
        assert_eq!(db.revoke_mobile_push_token("fcm_tok_xyz")?, 1);
        assert!(db.list_active_mobile_push_tokens()?.is_empty());

        // Idempotency claim
        assert!(db.claim_chat_idempotency_key("msg-uuid-1", 10)?);
        assert!(!db.claim_chat_idempotency_key("msg-uuid-1", 10)?);
        assert!(db.claim_chat_idempotency_key("msg-uuid-2", 10)?);
        Ok(())
    }
}
