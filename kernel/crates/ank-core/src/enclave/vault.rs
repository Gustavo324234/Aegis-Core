use super::TenantDB;
use anyhow::Result;

impl TenantDB {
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
        if domain.is_empty() || username.is_empty() || secret.is_empty() {
            anyhow::bail!("Site credential requires domain, username and secret");
        }

        let aad = format!("{}:{}", self.tenant_id, domain);
        let cipher = self.vault_cipher()?;
        let mut nonce_bytes = [0u8; 12];
        OsRng.fill_bytes(&mut nonce_bytes);
        let payload = aes_gcm::aead::Payload {
            msg: secret.as_bytes(),
            aad: aad.as_bytes(),
        };
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), payload)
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
            [domain.as_str()],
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
        let aad = format!("{}:{}", self.tenant_id, domain);
        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                aes_gcm::aead::Payload {
                    msg: ciphertext.as_slice(),
                    aad: aad.as_bytes(),
                },
            )
            .or_else(|_| {
                // Backward-compatibility for legacy entries encrypted before AAD binding.
                cipher.decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_slice())
            })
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
}
