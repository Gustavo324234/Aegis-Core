use crate::auth::{normalize_tenant_slug, verify_token_against_config};
use crate::RelayState;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::sync::RwLock;
use tracing::warn;

const MAX_WAKE_TOKENS_PER_REQUEST: usize = 20;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
const RATE_LIMIT_MAX_REQUESTS: usize = 30;

/// Strict zero-knowledge schema: unknown fields (like `title`, `body`, `message`)
/// are rejected with 400 Bad Request so private text can never pass through FCM.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushWakeRequest {
    pub device_tokens: Vec<String>,
    pub event: String,
    #[serde(default)]
    pub proposal_id: Option<i64>,
    #[serde(default = "default_priority")]
    pub priority: String,
}

fn default_priority() -> String {
    "normal".to_string()
}

#[derive(Debug, Serialize)]
pub struct PushWakeResponse {
    pub sent: usize,
    pub failed: usize,
    pub unregistered_tokens: Vec<String>,
}

#[derive(Clone, Default)]
pub struct PushRateLimiter {
    windows: Arc<RwLock<HashMap<String, (Instant, usize)>>>,
}

impl PushRateLimiter {
    pub async fn check_and_increment(&self, tenant_id: &str) -> bool {
        let now = Instant::now();
        let mut guard = self.windows.write().await;
        let entry = guard.entry(tenant_id.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= RATE_LIMIT_WINDOW {
            *entry = (now, 1);
            return true;
        }
        if entry.1 >= RATE_LIMIT_MAX_REQUESTS {
            return false;
        }
        entry.1 += 1;
        true
    }
}

#[derive(Clone, Deserialize)]
struct FcmServiceAccount {
    project_id: Option<String>,
    client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".to_string()
}

#[derive(Clone)]
struct CachedAccessToken {
    token: String,
    expires_at: Instant,
}

#[derive(Clone)]
pub struct FcmWakeConfig {
    pub endpoint_override: Option<String>,
    pub bearer_token_override: Option<String>,
    pub project_id: Option<String>,
    service_account: Option<FcmServiceAccount>,
    cached_token: Arc<RwLock<Option<CachedAccessToken>>>,
    http: reqwest::Client,
}

impl FcmWakeConfig {
    pub fn from_env() -> Self {
        let endpoint_override = std::env::var("AEGIS_FCM_ENDPOINT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let bearer_token_override = std::env::var("AEGIS_FCM_BEARER_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let raw_sa = std::env::var("AEGIS_FCM_SERVICE_ACCOUNT_JSON")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("AEGIS_FCM_SERVICE_ACCOUNT_PATH")
                    .ok()
                    .and_then(|p| std::fs::read_to_string(p).ok())
            });

        let service_account =
            raw_sa.and_then(|raw| serde_json::from_str::<FcmServiceAccount>(&raw).ok());

        let project_id = std::env::var("AEGIS_FCM_PROJECT_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                service_account
                    .as_ref()
                    .and_then(|sa| sa.project_id.clone())
            });

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            endpoint_override,
            bearer_token_override,
            project_id,
            service_account,
            cached_token: Arc::new(RwLock::new(None)),
            http,
        }
    }

    pub fn is_configured(&self) -> bool {
        if self.endpoint_override.is_some() && self.bearer_token_override.is_some() {
            return true;
        }
        self.project_id.is_some()
            && (self.bearer_token_override.is_some() || self.service_account.is_some())
    }

    fn target_url(&self) -> Option<String> {
        if let Some(ref ep) = self.endpoint_override {
            return Some(ep.clone());
        }
        let pid = self.project_id.as_deref()?;
        Some(format!(
            "https://fcm.googleapis.com/v1/projects/{}/messages:send",
            pid
        ))
    }

    async fn resolve_bearer_token(&self) -> Result<String, String> {
        if let Some(ref direct) = self.bearer_token_override {
            return Ok(direct.clone());
        }

        {
            let guard = self.cached_token.read().await;
            if let Some(ref cached) = *guard {
                if Instant::now() < cached.expires_at {
                    return Ok(cached.token.clone());
                }
            }
        }

        let sa = self
            .service_account
            .as_ref()
            .ok_or_else(|| "FCM service account not configured".to_string())?;

        if sa.token_uri != "https://oauth2.googleapis.com/token" {
            return Err("Rejected untrusted FCM service account token_uri".to_string());
        }

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let header_b64 = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = json!({
            "iss": sa.client_email,
            "scope": "https://www.googleapis.com/auth/firebase.messaging",
            "aud": sa.token_uri,
            "iat": now,
            "exp": now + 3600,
        });
        let claims_b64 = URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
        let signing_input = format!("{}.{}", header_b64, claims_b64);

        struct TempKeyGuard {
            dir: std::path::PathBuf,
            file: std::path::PathBuf,
        }
        impl Drop for TempKeyGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.file);
                let _ = std::fs::remove_dir(&self.dir);
            }
        }

        let temp_dir = std::env::temp_dir().join(format!("aegis_fcm_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&temp_dir)
            .map_err(|e| format!("Failed creating private temp dir: {}", e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temp_dir, std::fs::Permissions::from_mode(0o700));
        }
        let key_path = temp_dir.join("sa.pem");
        let _temp_guard = TempKeyGuard {
            dir: temp_dir,
            file: key_path.clone(),
        };

        {
            use std::io::Write;
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts
                .open(&key_path)
                .map_err(|e| format!("Failed creating temp key: {}", e))?;
            f.write_all(sa.private_key.as_bytes())
                .map_err(|e| format!("Failed writing temp key: {}", e))?;
        }

        let child_res = tokio::process::Command::new("openssl")
            .args(["dgst", "-sha256", "-sign"])
            .arg(&key_path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn();

        let sig_res = match child_res {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(signing_input.as_bytes()).await;
                    let _ = stdin.shutdown().await;
                }
                child.wait_with_output().await
            }
            Err(e) => {
                return Err(format!("Failed running openssl for FCM JWT: {}", e));
            }
        };

        let sig_out = sig_res.map_err(|e| format!("OpenSSL sign wait failed: {}", e))?;
        if !sig_out.status.success() {
            return Err("OpenSSL failed signing FCM service account JWT".to_string());
        }

        let sig_b64 = URL_SAFE_NO_PAD.encode(&sig_out.stdout);
        let assertion = format!("{}.{}", signing_input, sig_b64);

        let res = self
            .http
            .post(&sa.token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("FCM OAuth exchange failed: {}", e))?;

        if !res.status().is_success() {
            return Err(format!(
                "FCM OAuth token endpoint returned {}",
                res.status()
            ));
        }
        let body: Value = res
            .json()
            .await
            .map_err(|e| format!("Invalid FCM OAuth JSON: {}", e))?;
        let access_token = body
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Missing access_token in FCM OAuth response".to_string())?
            .to_string();

        let mut guard = self.cached_token.write().await;
        *guard = Some(CachedAccessToken {
            token: access_token.clone(),
            expires_at: Instant::now() + Duration::from_secs(3000),
        });
        Ok(access_token)
    }
}

pub async fn handle_push_wake(
    State(state): State<Arc<RelayState>>,
    headers: HeaderMap,
    Json(req): Json<PushWakeRequest>,
) -> Response {
    let raw_tenant = headers
        .get("x-citadel-tenant")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let tenant_id = normalize_tenant_slug(raw_tenant);
    if tenant_id.is_empty() || tenant_id.len() > 64 {
        return (StatusCode::BAD_REQUEST, "Invalid x-citadel-tenant").into_response();
    }

    let raw_token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .unwrap_or("");
    if !verify_token_against_config(&state.auth, &tenant_id, raw_token) {
        return (StatusCode::UNAUTHORIZED, "Unauthorized Orion ID Token").into_response();
    }

    if !state.push_limiter.check_and_increment(&tenant_id).await {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "Push wake rate limit exceeded",
        )
            .into_response();
    }

    if req.event != "proactive_sync" {
        return (StatusCode::BAD_REQUEST, "Unsupported wake event").into_response();
    }
    if req.device_tokens.is_empty() || req.device_tokens.len() > MAX_WAKE_TOKENS_PER_REQUEST {
        return (
            StatusCode::BAD_REQUEST,
            "device_tokens must contain between 1 and 20 tokens",
        )
            .into_response();
    }

    if !state.fcm.is_configured() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "FCM push wake service is not configured on this relay",
        )
            .into_response();
    }

    let Some(target_url) = state.fcm.target_url() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "FCM endpoint unavailable").into_response();
    };
    let bearer = match state.fcm.resolve_bearer_token().await {
        Ok(t) => t,
        Err(e) => {
            warn!(tenant = %tenant_id, error = %e, "Failed resolving FCM access token");
            return (StatusCode::BAD_GATEWAY, "FCM auth unavailable").into_response();
        }
    };

    let mut sent = 0usize;
    let mut failed = 0usize;
    let mut unregistered_tokens = Vec::new();
    let android_priority = if req.priority.eq_ignore_ascii_case("critical")
        || req.priority.eq_ignore_ascii_case("high")
    {
        "HIGH"
    } else {
        "NORMAL"
    };

    for tok in req.device_tokens {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            failed += 1;
            continue;
        }
        let fcm_body = json!({
            "message": {
                "token": trimmed,
                "android": { "priority": android_priority },
                "data": {
                    "event": "proactive_sync",
                    "proposal_id": req.proposal_id.map(|id| id.to_string()).unwrap_or_default(),
                    "priority": req.priority,
                }
            }
        });

        match state
            .fcm
            .http
            .post(&target_url)
            .bearer_auth(&bearer)
            .json(&fcm_body)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                sent += 1;
            }
            Ok(resp) => {
                failed += 1;
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                if status == StatusCode::NOT_FOUND || text.contains("UNREGISTERED") {
                    unregistered_tokens.push(trimmed.to_string());
                }
            }
            Err(_) => {
                failed += 1;
            }
        }
    }

    (
        StatusCode::OK,
        Json(PushWakeResponse {
            sent,
            failed,
            unregistered_tokens,
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{compute_expected_hmac_hex, RelayAuthConfig};
    use axum::{routing::post, Router};

    #[tokio::test]
    async fn test_push_wake_zero_knowledge_contract_and_auth() -> anyhow::Result<()> {
        let received = Arc::new(RwLock::new(Vec::<Value>::new()));
        let rec_clone = Arc::clone(&received);

        let mock_fcm = Router::new().route(
            "/messages:send",
            post(move |Json(payload): Json<Value>| {
                let rec = Arc::clone(&rec_clone);
                async move {
                    rec.write().await.push(payload);
                    StatusCode::OK
                }
            }),
        );
        let fcm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let fcm_addr = fcm_listener.local_addr()?;
        tokio::spawn(async move {
            let _ = axum::serve(fcm_listener, mock_fcm).await;
        });

        let secret = "relay_push_secret_2026";
        let mac = compute_expected_hmac_hex(secret, "tavo")
            .ok_or_else(|| anyhow::anyhow!("hmac failed"))?;
        let token = format!("orion_id_tok_live_aegis_tavo_{}", mac);

        let mut state = RelayState::new_with_fcm(
            RelayAuthConfig {
                hmac_secret: Some(secret.to_string()),
                static_tokens: HashMap::new(),
                allow_dev_tokens: false,
            },
            FcmWakeConfig {
                endpoint_override: Some(format!("http://{}/messages:send", fcm_addr)),
                bearer_token_override: Some("mock_fcm_bearer".to_string()),
                project_id: Some("mock-proj".to_string()),
                service_account: None,
                cached_token: Arc::new(RwLock::new(None)),
                http: reqwest::Client::builder().no_proxy().build()?,
            },
        );
        let _ = &mut state;
        let app = crate::build_router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let relay_addr = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::builder().no_proxy().build()?;

        // 1. Extra PII fields MUST be rejected with 400/422 by #[serde(deny_unknown_fields)]
        let pii_res = client
            .post(format!("http://{}/push/wake", relay_addr))
            .header("Authorization", format!("Bearer {}", token))
            .header("x-citadel-tenant", "tavo")
            .json(&json!({
                "device_tokens": ["dev_tok_1"],
                "event": "proactive_sync",
                "proposal_id": 7,
                "priority": "high",
                "message_text": "Private secret"
            }))
            .send()
            .await?;
        assert!(pii_res.status().is_client_error());

        // 2. Unauthorized token MUST be rejected with 401
        let unauth_res = client
            .post(format!("http://{}/push/wake", relay_addr))
            .header("Authorization", "Bearer bad_token")
            .header("x-citadel-tenant", "tavo")
            .json(&json!({
                "device_tokens": ["dev_tok_1"],
                "event": "proactive_sync",
                "proposal_id": 7,
                "priority": "high"
            }))
            .send()
            .await?;
        assert_eq!(unauth_res.status(), StatusCode::UNAUTHORIZED);

        // 3. Valid zero-knowledge wake succeeds and sends only opaque data fields
        let ok_res = client
            .post(format!("http://{}/push/wake", relay_addr))
            .header("Authorization", format!("Bearer {}", token))
            .header("x-citadel-tenant", "tavo")
            .json(&json!({
                "device_tokens": ["dev_tok_1"],
                "event": "proactive_sync",
                "proposal_id": 7,
                "priority": "high"
            }))
            .send()
            .await?;
        assert_eq!(ok_res.status(), StatusCode::OK);

        let captured = received.read().await;
        assert_eq!(captured.len(), 1);
        assert!(captured[0]["message"].get("notification").is_none());
        assert_eq!(captured[0]["message"]["data"]["event"], "proactive_sync");
        assert_eq!(captured[0]["message"]["data"]["proposal_id"], "7");
        Ok(())
    }
}
