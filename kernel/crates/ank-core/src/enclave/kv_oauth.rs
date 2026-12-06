use super::TenantDB;
use anyhow::Result;
use std::time::{SystemTime, UNIX_EPOCH};

impl TenantDB {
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
