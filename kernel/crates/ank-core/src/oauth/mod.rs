use crate::enclave::TenantDB;
use anyhow::Result;
use std::sync::Arc;

pub mod google_calendar;

/// Default public PKCE Client IDs registered for Aegis OS / Orion ID
/// (matching `app/src/constants/oauth.ts`).
pub const DEFAULT_GOOGLE_CLIENT_ID: &str =
    "554832916061-h41pnta5dhtl4o46e0fh7b1kc8srs83m.apps.googleusercontent.com";
pub const DEFAULT_SPOTIFY_CLIENT_ID: &str = "3b1ff5d1f6d04fb3af5bdb1489062644";
const DEFAULT_RELAY_HTTP_ORIGIN: &str = "https://connect.orioncrea.com";

/// Resolves the Orion Connect Relay HTTP(S) origin from a hint URL, `AEGIS_RELAY_URL`,
/// or the default `https://connect.orioncrea.com`.
pub fn resolve_relay_http_origin(hint_url: Option<&str>) -> String {
    let extract_origin = |raw: &str| -> Option<String> {
        let normalized = raw
            .trim()
            .replace("wss://", "https://")
            .replace("ws://", "http://");
        let parsed = reqwest::Url::parse(&normalized).ok()?;
        let scheme = parsed.scheme();
        if scheme != "https" && scheme != "http" {
            return None;
        }
        let host = parsed.host_str()?;
        let is_loopback = host == "localhost" || host == "::1" || host.starts_with("127.");
        if is_loopback {
            return None;
        }
        let host_fmt = if host.contains(':') && !host.starts_with('[') {
            format!("[{}]", host)
        } else {
            host.to_string()
        };
        Some(match parsed.port() {
            Some(p) => format!("{}://{}:{}", scheme, host_fmt, p),
            None => format!("{}://{}", scheme, host_fmt),
        })
    };

    if let Some(hint) = hint_url.and_then(extract_origin) {
        return hint;
    }
    if let Ok(env_url) = std::env::var("AEGIS_RELAY_URL") {
        if let Some(origin) = extract_origin(&env_url) {
            return origin;
        }
    }
    DEFAULT_RELAY_HTTP_ORIGIN.to_string()
}

/// Resolves `(orion_id_token, relay_url_hint)` from `<data_dir>/aegis_connect.json`,
/// `AEGIS_DATA_DIR`, `ORION_ID_TOKEN`/`AEGIS_CONNECT_TOKEN` env vars, or `TenantDB`.
pub fn resolve_orion_connect_credentials(
    data_dir: Option<&std::path::Path>,
    db_token: Option<&str>,
) -> Option<(String, Option<String>)> {
    let dir = data_dir.map(|p| p.to_path_buf()).or_else(|| {
        std::env::var("AEGIS_DATA_DIR")
            .ok()
            .map(std::path::PathBuf::from)
    });

    if let Some(d) = dir {
        let cfg_path = d.join("aegis_connect.json");
        if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(tok) = v["token"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let relay = v["relay_url"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                    return Some((tok.to_string(), relay));
                }
            }
        }
    }

    if let Ok(tok) =
        std::env::var("ORION_ID_TOKEN").or_else(|_| std::env::var("AEGIS_CONNECT_TOKEN"))
    {
        let trimmed = tok.trim();
        if !trimmed.is_empty() {
            return Some((
                trimmed.to_string(),
                std::env::var("AEGIS_CONNECT_RELAY").ok(),
            ));
        }
    }

    db_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| (s.to_string(), None))
}

/// Proxies a Google OAuth token exchange or refresh through the Orion Connect Relay
/// so `GOOGLE_OAUTH_CLIENT_SECRET` never leaves the relay server.
pub async fn post_google_token_via_relay(
    http_client: &reqwest::Client,
    relay_origin: &str,
    tenant_id: &str,
    orion_id_token: &str,
    payload: serde_json::Value,
) -> std::result::Result<reqwest::Response, reqwest::Error> {
    let effective_tenant = orion_id_token
        .strip_prefix("orion_id_tok_live_aegis_")
        .and_then(|rest| rest.rsplit_once('_').map(|(t, _)| t))
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(tenant_id);
    let url = format!("{}/oauth/token/google", relay_origin.trim_end_matches('/'));
    http_client
        .post(url)
        .header("x-citadel-tenant", effective_tenant)
        .bearer_auth(orion_id_token)
        .json(&payload)
        .timeout(std::time::Duration::from_secs(14))
        .send()
        .await
}

#[derive(Debug, Clone, Default)]
pub struct OAuthClientCredentials {
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub redirect_uri: Option<String>,
}

/// Resolves per-tenant OAuth client credentials from `TenantDB`, falling back
/// to process environment variables and then Aegis OS's built-in public Client IDs.
pub fn resolve_client_credentials(db: &TenantDB, provider: &str) -> OAuthClientCredentials {
    let (db_id, db_secret, db_redirect) = db.get_oauth_client_config(provider).unwrap_or_default();

    let (env_id, env_secret, env_redirect, default_id) = match provider {
        "google" => (
            std::env::var("GOOGLE_OAUTH_CLIENT_ID")
                .or_else(|_| std::env::var("GOOGLE_CLIENT_ID"))
                .ok(),
            std::env::var("GOOGLE_OAUTH_CLIENT_SECRET")
                .or_else(|_| std::env::var("GOOGLE_CLIENT_SECRET"))
                .ok(),
            std::env::var("GOOGLE_OAUTH_REDIRECT_URI")
                .or_else(|_| std::env::var("GOOGLE_REDIRECT_URI"))
                .ok(),
            Some(DEFAULT_GOOGLE_CLIENT_ID.to_string()),
        ),
        "spotify" => (
            std::env::var("SPOTIFY_OAUTH_CLIENT_ID")
                .or_else(|_| std::env::var("SPOTIFY_CLIENT_ID"))
                .ok(),
            std::env::var("SPOTIFY_OAUTH_CLIENT_SECRET")
                .or_else(|_| std::env::var("SPOTIFY_CLIENT_SECRET"))
                .ok(),
            std::env::var("SPOTIFY_OAUTH_REDIRECT_URI")
                .or_else(|_| std::env::var("SPOTIFY_REDIRECT_URI"))
                .ok(),
            Some(DEFAULT_SPOTIFY_CLIENT_ID.to_string()),
        ),
        _ => (None, None, None, None),
    };

    let clean = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    OAuthClientCredentials {
        client_id: clean(db_id).or_else(|| clean(env_id)).or(default_id),
        client_secret: clean(db_secret).or_else(|| clean(env_secret)),
        redirect_uri: clean(db_redirect).or_else(|| clean(env_redirect)),
    }
}

fn token_endpoint_for(provider: &str) -> Result<&'static str> {
    match provider {
        "google" => Ok("https://oauth2.googleapis.com/token"),
        "spotify" => Ok("https://accounts.spotify.com/api/token"),
        other => anyhow::bail!("Unknown OAuth provider: {}", other),
    }
}

async fn exchange_refresh_token_http(
    http_client: &Arc<reqwest::Client>,
    provider: &str,
    refresh_token: &str,
    creds: &OAuthClientCredentials,
    existing_scope: &str,
    tenant_id: &str,
    orion_id_token: Option<&str>,
) -> Result<(String, Option<String>, u64, String)> {
    let resp_raw = if provider == "google" && creds.client_secret.is_none() {
        if let Some((orion_tok, relay_hint)) =
            resolve_orion_connect_credentials(None, orion_id_token)
        {
            let relay_origin =
                resolve_relay_http_origin(relay_hint.as_deref().or(creds.redirect_uri.as_deref()));
            post_google_token_via_relay(
                http_client,
                &relay_origin,
                tenant_id,
                &orion_tok,
                serde_json::json!({
                    "grant_type": "refresh_token",
                    "client_id": creds.client_id,
                    "refresh_token": refresh_token,
                }),
            )
            .await?
        } else {
            let token_url = token_endpoint_for(provider)?;
            let mut params: Vec<(&str, String)> = vec![
                ("grant_type", "refresh_token".to_string()),
                ("refresh_token", refresh_token.to_string()),
            ];
            if let Some(ref cid) = creds.client_id {
                params.push(("client_id", cid.clone()));
            }
            http_client
                .post(token_url)
                .form(&params)
                .timeout(std::time::Duration::from_secs(12))
                .send()
                .await?
        }
    } else {
        let token_url = token_endpoint_for(provider)?;

        let mut params: Vec<(&str, String)> = vec![
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh_token.to_string()),
        ];
        if let Some(ref cid) = creds.client_id {
            params.push(("client_id", cid.clone()));
        }
        if let Some(ref csec) = creds.client_secret {
            params.push(("client_secret", csec.clone()));
        }

        http_client
            .post(token_url)
            .form(&params)
            .timeout(std::time::Duration::from_secs(12))
            .send()
            .await?
    };

    let status = resp_raw.status();
    let resp: serde_json::Value = resp_raw.json().await?;

    if !status.is_success() || resp.get("access_token").and_then(|v| v.as_str()).is_none() {
        let err_code = resp["error"].as_str().unwrap_or("refresh_failed");
        let err_desc = resp["error_description"]
            .as_str()
            .unwrap_or("No se pudo renovar el token OAuth");
        anyhow::bail!(
            "OAuth refresh error for '{}' (HTTP {}): {} - {}",
            provider,
            status,
            err_code,
            err_desc
        );
    }

    let new_token = resp["access_token"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let rotated_rt = resp["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from);
    let expires_in = resp["expires_in"].as_u64().unwrap_or(3600);
    let scope = resp["scope"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(existing_scope)
        .to_string();

    Ok((new_token, rotated_rt, expires_in, scope))
}

/// Refreshes an OAuth token using a `&TenantDB` reference (single-thread contexts).
pub async fn get_or_refresh_token(
    http_client: &Arc<reqwest::Client>,
    db: &TenantDB,
    provider: &str,
) -> Result<String> {
    if let Some(token) = db.get_valid_access_token(provider)? {
        return Ok(token);
    }

    let refresh_token = db.get_refresh_token(provider)?.ok_or_else(|| {
        anyhow::anyhow!(
            "Provider '{}' not connected or token expired without refresh_token. \
             Reconnect in Settings → Cuentas Conectadas.",
            provider
        )
    })?;

    let creds = resolve_client_credentials(db, provider);
    let existing_scope = db.get_oauth_scope(provider)?.unwrap_or_default();
    let orion_id_token = db.workspace_config_get("orion_id_token").ok().flatten();
    let derived_tenant = orion_id_token
        .as_deref()
        .and_then(|t| t.strip_prefix("orion_id_tok_live_aegis_"))
        .and_then(|rest| rest.rsplit_once('_').map(|(tenant, _)| tenant))
        .unwrap_or("default");

    let (new_token, rotated_rt, expires_in, scope) = exchange_refresh_token_http(
        http_client,
        provider,
        &refresh_token,
        &creds,
        &existing_scope,
        derived_tenant,
        orion_id_token.as_deref(),
    )
    .await?;

    db.set_oauth_token(
        provider,
        &new_token,
        rotated_rt.as_deref(),
        expires_in,
        &scope,
    )?;

    Ok(new_token)
}

/// `Send`-safe OAuth token retrieval + refresh for multi-threaded async tasks
/// (`ank-http` and `chal`): opens and drops `TenantDB` strictly before any `.await`.
pub async fn get_or_refresh_token_for_tenant(
    http_client: &Arc<reqwest::Client>,
    tenant_id: &str,
    session_key: &str,
    provider: &str,
    force_refresh: bool,
) -> Result<String> {
    let (cached_token, refresh_token, creds, existing_scope, orion_id_token) = {
        let db = TenantDB::open(tenant_id, session_key)?;
        let cached = if force_refresh {
            None
        } else {
            db.get_valid_access_token(provider)?
        };
        if let Some(tok) = cached {
            return Ok(tok);
        }
        let rt = db.get_refresh_token(provider)?.ok_or_else(|| {
            anyhow::anyhow!(
                "Provider '{}' not connected (missing refresh_token). Connect in Settings → Cuentas Conectadas.",
                provider
            )
        })?;
        let creds = resolve_client_credentials(&db, provider);
        let scope = db.get_oauth_scope(provider)?.unwrap_or_default();
        let orion_tok = db.workspace_config_get("orion_id_token").ok().flatten();
        (None::<String>, rt, creds, scope, orion_tok)
    };
    let _ = cached_token;

    let (new_token, rotated_rt, expires_in, scope) = exchange_refresh_token_http(
        http_client,
        provider,
        &refresh_token,
        &creds,
        &existing_scope,
        tenant_id,
        orion_id_token.as_deref(),
    )
    .await?;

    {
        let db = TenantDB::open(tenant_id, session_key)?;
        db.set_oauth_token(
            provider,
            &new_token,
            rotated_rt.as_deref(),
            expires_in,
            &scope,
        )?;
    }

    Ok(new_token)
}
