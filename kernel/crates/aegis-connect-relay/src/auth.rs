use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

type HmacSha256 = Hmac<Sha256>;

pub struct RelayAuthConfig {
    pub hmac_secret: Option<String>,
    pub static_tokens: HashMap<String, String>,
    pub allow_dev_tokens: bool,
}

impl RelayAuthConfig {
    pub fn from_env() -> Self {
        let hmac_secret = std::env::var("AEGIS_RELAY_SECRET")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let static_tokens = std::env::var("AEGIS_RELAY_TOKENS_JSON")
            .ok()
            .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
            .unwrap_or_default();

        let allow_dev_tokens = std::env::var("AEGIS_RELAY_ALLOW_DEV_TOKENS")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(cfg!(debug_assertions));

        Self {
            hmac_secret,
            static_tokens,
            allow_dev_tokens,
        }
    }
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn token_fingerprint_hex(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn normalize_tenant_slug(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

/// CORE-467: normaliza un `node_id` global preservando `_` (ej. `nd_7f3a9c2b`).
pub fn normalize_node_id(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

/// Identidad del relay: puede ser un `node_id` global o el slug legado del tenant.
pub fn compute_expected_hmac_hex(secret: &str, relay_identity: &str) -> Option<String> {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(format!("aegis-relay:{}", relay_identity).as_bytes());
    Some(hex::encode(mac.finalize().into_bytes()))
}

pub fn verify_token_against_config(auth: &RelayAuthConfig, tenant_id: &str, token: &str) -> bool {
    if !token.starts_with("orion_id_tok_live_aegis_") || token.len() < 30 {
        return false;
    }

    if !auth.static_tokens.is_empty() {
        if let Some(expected) = auth.static_tokens.get(tenant_id) {
            return constant_time_eq(expected.as_bytes(), token.as_bytes());
        }
        if auth.hmac_secret.is_none() {
            return false;
        }
    }

    if let Some(ref secret) = auth.hmac_secret {
        let Some(expected_mac) = compute_expected_hmac_hex(secret, tenant_id) else {
            return false;
        };
        let suffix = token.rsplit('_').next().unwrap_or("");
        return constant_time_eq(expected_mac.as_bytes(), suffix.as_bytes());
    }

    auth.allow_dev_tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hmac_token_verification_and_tenant_binding() -> anyhow::Result<()> {
        let secret = "top_secret_relay_master_key_2026";
        let auth = RelayAuthConfig {
            hmac_secret: Some(secret.to_string()),
            static_tokens: HashMap::new(),
            allow_dev_tokens: false,
        };

        let mac_alice = compute_expected_hmac_hex(secret, "alice")
            .ok_or_else(|| anyhow::anyhow!("hmac failed"))?;
        let valid_alice_token = format!("orion_id_tok_live_aegis_alice_{}", mac_alice);

        assert!(verify_token_against_config(
            &auth,
            "alice",
            &valid_alice_token
        ));
        // Token valid for alice MUST NOT authenticate for bob!
        assert!(!verify_token_against_config(
            &auth,
            "bob",
            &valid_alice_token
        ));
        // Forged prefix-only token MUST be rejected!
        assert!(!verify_token_against_config(
            &auth,
            "alice",
            "orion_id_tok_live_aegis_forged_1234567890"
        ));
        Ok(())
    }

    #[test]
    fn test_normalize_tenant_slug_strips_dangerous_chars() {
        assert_eq!(normalize_tenant_slug(" ../Root_User! "), "root-user");
    }

    #[test]
    fn test_normalize_node_id_preserves_underscore() {
        assert_eq!(normalize_node_id(" nd_7F3A9c2b "), "nd_7f3a9c2b");
        assert_eq!(normalize_node_id("tavo-9f2a"), "tavo-9f2a");
        assert_eq!(normalize_node_id("../evil"), "evil");
    }
}
