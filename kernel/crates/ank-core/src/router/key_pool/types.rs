use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct ApiKeyEntry {
    pub key_id: String,
    pub provider: String,
    pub api_key: String,
    #[serde(default)]
    pub api_url: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub rate_limited_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub active_models: Option<Vec<String>>,
    /// Si es true, esta clave usa el nivel gratuito del proveedor.
    /// El router prioriza claves gratuitas y cae a las pagas cuando
    /// todas las gratuitas están rate-limitadas.
    #[serde(default)]
    pub is_free_tier: bool,
}

// Custom Debug to redact the api_key
impl std::fmt::Debug for ApiKeyEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiKeyEntry")
            .field("key_id", &self.key_id)
            .field("provider", &self.provider)
            .field("api_key", &"***REDACTED***")
            .field("label", &self.label)
            .field("is_active", &self.is_active)
            .field("rate_limited_until", &self.rate_limited_until)
            .finish()
    }
}

impl ApiKeyEntry {
    pub fn is_available(&self) -> bool {
        if !self.is_active {
            return false;
        }
        match self.rate_limited_until {
            Some(until) => Utc::now() > until,
            None => true,
        }
    }

    /// Returns a copy with api_key redacted — safe for listing/logging
    pub fn redacted(&self) -> Self {
        let mut copy = self.clone();
        copy.api_key = "***".to_string();
        copy
    }
}

pub(crate) fn model_id_matches(catalog_id: &str, stored_id: &str) -> bool {
    if catalog_id == stored_id {
        return true;
    }
    // Strip the leading "provider/" prefix from the catalog ID and compare.
    if let Some(bare) = catalog_id.split_once('/').map(|(_, s)| s) {
        if bare == stored_id {
            return true;
        }
    }
    // Also accept if the catalog ID ends with "/" + stored_id (nested prefixes).
    if catalog_id.ends_with(&format!("/{}", stored_id)) {
        return true;
    }
    // Strip prefixes from both and compare bare IDs (e.g. "openai/gpt-oss-120b" vs "groq/gpt-oss-120b")
    if let Some(stored_bare) = stored_id.split_once('/').map(|(_, s)| s) {
        if catalog_id == stored_bare {
            return true;
        }
        if let Some(cat_bare) = catalog_id.split_once('/').map(|(_, s)| s) {
            if cat_bare == stored_bare {
                return true;
            }
        }
    }
    stored_id.ends_with(&format!("/{}", catalog_id))
}

/// CORE-361: Whether a cloud catalog model (`org/model`) can fall back to an
/// `"openrouter"` key when no native key exists for `provider`.
pub(crate) fn can_route_via_openrouter(provider: &str, model_id: &str) -> bool {
    if provider == "openrouter" {
        return true;
    }
    if matches!(
        provider,
        "ollama"
            | "ollama_cloud"
            | "groq"
            | "gemini"
            | "mistral"
            | "cerebras"
            | "sambanova"
            | "github_models"
    ) {
        return false;
    }
    model_id.contains('/')
}

pub(crate) fn sanitize_entry(mut entry: ApiKeyEntry) -> ApiKeyEntry {
    entry.provider = crate::router::normalize_provider_id(&entry.provider);
    if let Some(url) = entry.api_url.take() {
        entry.api_url = Some(crate::router::normalize_chat_api_url(&entry.provider, url));
    }
    if let Some(models) = entry.active_models.as_mut() {
        for m in models.iter_mut() {
            if m == "gemini-1.5-flash" || m == "gemini-1.5-pro" {
                *m = "gemini-2.5-flash".to_string();
            }
        }
    }
    entry
}

#[derive(Serialize, Deserialize, Clone)]
pub struct EncryptedKeysBackup {
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
}
