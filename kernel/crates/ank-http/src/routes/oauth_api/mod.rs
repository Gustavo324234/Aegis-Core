use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use ank_core::enclave::TenantDB;
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::Html,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

mod google;
mod spotify;

#[cfg(test)]
mod tests;

pub use google::{
    google_oauth_callback, save_google_config, start_google_oauth, GoogleCallbackQuery,
    GoogleClientConfigBody, GoogleStartBody,
};
pub use spotify::{
    get_spotify_access_token, save_spotify_config, spotify_oauth_callback, start_spotify_oauth,
};

pub(super) const OAUTH_FLOW_TTL_SECS: u64 = 600;

#[derive(Debug, Clone)]
pub struct PendingOAuthFlow {
    pub tenant_id: String,
    pub session_key_hash: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub client_mode: String,
    pub created_at: u64,
}

pub type PendingOAuthStore = std::sync::Arc<dashmap::DashMap<String, PendingOAuthFlow>>;

pub fn new_pending_oauth_store() -> PendingOAuthStore {
    std::sync::Arc::new(dashmap::DashMap::new())
}

pub(super) fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Deserialize)]
pub struct OAuthTokensBody {
    provider: String,
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default = "default_expires_in")]
    expires_in: u64,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    client_secret: Option<String>,
    #[serde(default)]
    redirect_uri: Option<String>,
}

fn default_expires_in() -> u64 {
    3600
}

#[derive(Serialize)]
pub struct ProviderStatus {
    connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    client_configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_id: Option<String>,
    has_client_secret: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    redirect_uri: Option<String>,
}

#[derive(Serialize)]
pub struct OAuthStatusResponse {
    google: ProviderStatus,
    spotify: ProviderStatus,
}

#[derive(Deserialize)]
pub struct DisconnectQuery {
    #[serde(default)]
    clear_client: bool,
}

pub async fn receive_tokens(
    State(_state): State<crate::AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<OAuthTokensBody>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    if !["google", "spotify"].contains(&body.provider.as_str()) {
        return Err(AegisHttpError::BadRequest("Unknown provider".into()));
    }

    let tenant_log = auth.tenant_id.clone();
    let provider_log = body.provider.clone();
    let mut resolved_email = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    if resolved_email.is_none() {
        resolved_email = fetch_provider_email(&body.provider, &body.access_token).await;
    }

    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        if let Some(cid) = body.client_id.as_deref().filter(|s| !s.trim().is_empty()) {
            db.set_oauth_client_config(
                &body.provider,
                cid,
                body.client_secret.as_deref(),
                body.redirect_uri.as_deref(),
            )?;
        }

        db.set_oauth_token(
            &body.provider,
            &body.access_token,
            body.refresh_token.as_deref(),
            body.expires_in,
            &body.scope,
        )?;

        if let Some(ref email) = resolved_email {
            db.set_oauth_email(&body.provider, email)?;
        }
        Ok(())
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    tracing::info!(
        tenant = %tenant_log,
        provider = %provider_log,
        "OAuth tokens stored"
    );

    Ok(Json(json!({ "success": true })))
}

pub async fn get_status(
    State(_state): State<crate::AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<OAuthStatusResponse>, AegisHttpError> {
    let status = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        let google_connected = db.is_oauth_connected("google")?;
        let google_scope = db.get_oauth_scope("google")?;
        let google_email = db.get_oauth_email("google")?;
        let google_creds = ank_core::oauth::resolve_client_credentials(db, "google");

        let spotify_connected = db.is_oauth_connected("spotify")?;
        let spotify_scope = db.get_oauth_scope("spotify")?;
        let spotify_email = db.get_oauth_email("spotify")?;
        let spotify_creds = ank_core::oauth::resolve_client_credentials(db, "spotify");

        Ok(OAuthStatusResponse {
            google: ProviderStatus {
                connected: google_connected,
                scope: google_scope,
                email: google_email,
                client_configured: google_creds.client_id.is_some(),
                client_id: google_creds.client_id,
                has_client_secret: google_creds.client_secret.is_some(),
                redirect_uri: google_creds.redirect_uri,
            },
            spotify: ProviderStatus {
                connected: spotify_connected,
                scope: spotify_scope,
                email: spotify_email,
                client_configured: spotify_creds.client_id.is_some(),
                client_id: spotify_creds.client_id,
                has_client_secret: spotify_creds.client_secret.is_some(),
                redirect_uri: spotify_creds.redirect_uri,
            },
        })
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    Ok(Json(status))
}

pub(super) fn infer_redirect_uri_for(
    headers: &HeaderMap,
    saved: Option<String>,
    body_uri: Option<String>,
    provider: &str,
) -> String {
    let raw = if let Some(u) = saved.filter(|s| !s.trim().is_empty()) {
        u
    } else if let Some(u) = body_uri
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
    {
        u
    } else {
        let proto = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("http");
        let host = headers
            .get("x-forwarded-host")
            .or_else(|| headers.get("host"))
            .and_then(|v| v.to_str().ok())
            .unwrap_or("localhost:8090");
        format!("{}://{}/api/oauth/{}/callback", proto, host, provider)
    };

    // Spotify Developer Dashboard rejects `http://localhost:...` and requires `127.0.0.1`.
    if provider == "spotify" {
        if let Some(rest) = raw.strip_prefix("http://localhost:") {
            return format!("http://127.0.0.1:{}", rest);
        }
        if let Some(rest) = raw.strip_prefix("http://localhost/") {
            return format!("http://127.0.0.1/{}", rest);
        }
    }
    raw
}

#[cfg(test)]
pub(super) fn infer_redirect_uri(
    headers: &HeaderMap,
    saved: Option<String>,
    body_uri: Option<String>,
) -> String {
    infer_redirect_uri_for(headers, saved, body_uri, "google")
}

pub(super) fn normalize_oauth_tenant_slug(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

/// CORE-467: identifica el prefijo `state` preservando `_` de un `node_id`.
pub(super) fn normalize_oauth_route_identifier(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn oauth_route_identifier_from_url(parsed: &reqwest::Url) -> Option<String> {
    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    let pos = segments.iter().position(|s| *s == "u")?;
    let raw = segments.get(pos + 1)?;
    let id = normalize_oauth_route_identifier(raw);
    if id.is_empty() || id.len() > 64 {
        None
    } else {
        Some(id)
    }
}

/// Resolves `(redirect_uri, state)` preferring explicit overrides first, then the public HTTPS
/// relay bounce (`/oauth/callback/:provider` with `<tenant_slug>.<nonce>`), and finally local inference.
pub(super) fn resolve_oauth_redirect_and_state(
    tunnel_url: Option<&str>,
    headers: &HeaderMap,
    saved: Option<String>,
    body_uri: Option<String>,
    provider: &str,
    tenant_id: &str,
    nonce: &str,
) -> (String, String) {
    let has_saved = saved.as_deref().is_some_and(|s| !s.trim().is_empty());
    let has_explicit_body = body_uri
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .is_some_and(|s| {
            !s.contains("/u/") || !s.ends_with(&format!("/api/oauth/{}/callback", provider))
        });

    if has_saved || has_explicit_body {
        return (
            infer_redirect_uri_for(headers, saved, body_uri, provider),
            nonce.to_string(),
        );
    }

    if let Some(raw_tunnel) = tunnel_url.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(parsed) = reqwest::Url::parse(raw_tunnel) {
            if parsed.scheme() == "https" {
                if let Some(host) = parsed.host_str() {
                    let is_loopback =
                        host == "localhost" || host == "::1" || host.starts_with("127.");
                    let is_ephemeral_cf = host.ends_with(".trycloudflare.com");
                    if !is_loopback && !is_ephemeral_cf {
                        let host_fmt = if host.contains(':') && !host.starts_with('[') {
                            format!("[{}]", host)
                        } else {
                            host.to_string()
                        };
                        let authority = match parsed.port() {
                            Some(p) => format!("{}:{}", host_fmt, p),
                            None => host_fmt,
                        };
                        // CORE-467: si la URL pública es /u/<node_id>, el state se ata al
                        // node_id para enrutar sin colisiones entre tenants homónimos.
                        let slug = oauth_route_identifier_from_url(&parsed)
                            .unwrap_or_else(|| normalize_oauth_tenant_slug(tenant_id));
                        if !slug.is_empty() {
                            return (
                                format!("https://{}/oauth/callback/{}", authority, provider),
                                format!("{}.{}", slug, nonce),
                            );
                        }
                    }
                }
            }
        }
    }

    (
        infer_redirect_uri_for(headers, saved, body_uri, provider),
        nonce.to_string(),
    )
}

pub(super) fn render_mobile_done_html(
    provider: &str,
    success: bool,
    title: &str,
    detail: &str,
) -> Html<String> {
    let status = if success { "ok" } else { "error" };
    let deeplink = format!("aegis://oauth-done?provider={}&status={}", provider, status);
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    Html(format!(
        r#"<!DOCTYPE html>
<html lang="es">
<head>
  <meta charset="utf-8" />
  <meta http-equiv="refresh" content="0;url={deeplink}" />
  <title>Aegis OS — OAuth</title>
</head>
<body style="background:#07090f;color:#e2e8f0;font-family:sans-serif;text-align:center;padding:32px;">
  <h2>{title}</h2>
  <p>{detail}</p>
  <a href="{deeplink}" style="display:inline-block;padding:12px 20px;background:#00e5cc;color:#000;border-radius:8px;text-decoration:none;font-weight:bold;">Volver a Aegis</a>
  <script>window.location.replace("{deeplink}");</script>
</body>
</html>"#,
        deeplink = deeplink,
        title = esc(title),
        detail = esc(detail)
    ))
}

pub(super) fn render_callback_for_flow(
    client_mode: &str,
    provider: &str,
    success: bool,
    title: &str,
    detail: &str,
    email: Option<&str>,
) -> Html<String> {
    if client_mode == "mobile" {
        render_mobile_done_html(provider, success, title, detail)
    } else {
        render_callback_html_for(provider, success, title, detail, email)
    }
}

pub(super) async fn fetch_provider_email(provider: &str, access_token: &str) -> Option<String> {
    let client = reqwest::Client::new();
    match provider {
        "google" => {
            let r = client
                .get("https://www.googleapis.com/oauth2/v2/userinfo")
                .bearer_auth(access_token)
                .timeout(std::time::Duration::from_secs(6))
                .send()
                .await
                .ok()?;
            if !r.status().is_success() {
                return None;
            }
            let v: serde_json::Value = r.json().await.ok()?;
            v["email"].as_str().map(String::from)
        }
        "spotify" => {
            let r = client
                .get("https://api.spotify.com/v1/me")
                .bearer_auth(access_token)
                .timeout(std::time::Duration::from_secs(6))
                .send()
                .await
                .ok()?;
            if !r.status().is_success() {
                return None;
            }
            let v: serde_json::Value = r.json().await.ok()?;
            v["email"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| v["display_name"].as_str().filter(|s| !s.trim().is_empty()))
                .or_else(|| v["id"].as_str())
                .map(String::from)
        }
        _ => None,
    }
}

pub(super) fn render_callback_html_for(
    provider: &str,
    success: bool,
    title: &str,
    detail: &str,
    email: Option<&str>,
) -> Html<String> {
    let payload_json = serde_json::json!({
        "type": "aegis-oauth-complete",
        "provider": provider,
        "success": success,
        "email": email,
        "message": detail,
    })
    .to_string()
    .replace('<', "\\u003c")
    .replace('>', "\\u003e");

    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };

    let color = if success { "#10b981" } else { "#f87171" };
    let icon = if success { "✓" } else { "✕" };
    let provider_label = if provider == "spotify" {
        "Spotify"
    } else {
        "Google"
    };

    Html(format!(
        r#"<!DOCTYPE html>
<html lang="es">
<head>
  <meta charset="utf-8" />
  <title>Aegis OS — {provider_label} OAuth</title>
  <style>
    body {{
      margin: 0; font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
      background: #07090f; color: #e2e8f0; display: flex; align-items: center;
      justify-content: center; min-height: 100vh; padding: 24px;
    }}
    .card {{
      max-width: 460px; width: 100%; background: #0f172a; border: 1px solid #1e293b;
      border-radius: 16px; padding: 28px; text-align: center;
      box-shadow: 0 20px 50px rgba(0,0,0,0.5);
    }}
    .badge {{
      width: 48px; height: 48px; border-radius: 999px; margin: 0 auto 16px;
      display: flex; align-items: center; justify-content: center; font-size: 22px;
      background: rgba(255,255,255,0.06); color: {color}; border: 1px solid {color};
    }}
    h1 {{ font-size: 16px; margin: 0 0 10px; letter-spacing: 0.05em; }}
    p {{ font-size: 12px; color: #94a3b8; line-height: 1.6; margin: 0 0 18px; }}
    button {{
      background: #06b6d4; color: #020617; border: 0; border-radius: 10px;
      padding: 10px 18px; font-weight: 700; font-family: inherit; font-size: 12px; cursor: pointer;
    }}
  </style>
</head>
<body>
  <div class="card">
    <div class="badge">{icon}</div>
    <h1>{title}</h1>
    <p>{detail}</p>
    <button onclick="window.close()">Cerrar ventana</button>
  </div>
  <script>
    try {{
      if (window.opener) {{
        window.opener.postMessage({payload_json}, window.location.origin);
      }}
    }} catch (e) {{}}
    if ({auto_close}) {{
      setTimeout(() => {{ try {{ window.close(); }} catch (e) {{}} }}, 1400);
    }}
  </script>
</body>
</html>"#,
        color = color,
        icon = icon,
        provider_label = provider_label,
        title = esc(title),
        detail = esc(detail),
        payload_json = payload_json,
        auto_close = if success { "true" } else { "false" }
    ))
}

pub(super) fn render_callback_html(
    success: bool,
    title: &str,
    detail: &str,
    email: Option<&str>,
) -> Html<String> {
    render_callback_html_for("google", success, title, detail, email)
}

pub async fn disconnect_provider(
    State(_state): State<crate::AppState>,
    auth: CitadelAuthenticated,
    Path(provider): Path<String>,
    Query(query): Query<DisconnectQuery>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    if !["google", "spotify"].contains(&provider.as_str()) {
        return Err(AegisHttpError::BadRequest("Unknown provider".into()));
    }

    let tid_log = auth.tenant_id.clone();
    let prov_db = provider.clone();
    let clear_client = query.clear_client;
    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.revoke_oauth(&prov_db)?;
        if clear_client {
            db.clear_oauth_client_config(&prov_db)?;
        }
        Ok(())
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    tracing::info!(
        tenant = %tid_log,
        provider = %provider,
        clear_client = query.clear_client,
        "OAuth disconnected"
    );

    Ok(Json(json!({ "success": true })))
}

pub fn router() -> axum::Router<crate::AppState> {
    axum::Router::new()
        .route("/tokens", axum::routing::post(receive_tokens))
        .route("/status", axum::routing::get(get_status))
        .route("/google/config", axum::routing::post(save_google_config))
        .route("/google/start", axum::routing::post(start_google_oauth))
        .route(
            "/google/callback",
            axum::routing::get(google_oauth_callback),
        )
        .route("/spotify/config", axum::routing::post(save_spotify_config))
        .route("/spotify/start", axum::routing::post(start_spotify_oauth))
        .route(
            "/spotify/token",
            axum::routing::get(get_spotify_access_token),
        )
        .route(
            "/spotify/callback",
            axum::routing::get(spotify_oauth_callback),
        )
        .route("/:provider", axum::routing::delete(disconnect_provider))
}

#[cfg(test)]
mod cf_redirect_tests {
    use super::resolve_oauth_redirect_and_state;
    use axum::http::HeaderMap;

    #[test]
    fn oauth_redirect_ignores_ephemeral_trycloudflare_and_uses_orion_broker() {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::HOST,
            axum::http::HeaderValue::from_static("aegistest.orioncrea.com"),
        );
        headers.insert(
            "x-forwarded-proto",
            axum::http::HeaderValue::from_static("https"),
        );

        let (cf_google, cf_state) = resolve_oauth_redirect_and_state(
            Some("https://random-words-here.trycloudflare.com"),
            &headers,
            None,
            None,
            "google",
            "tavo",
            "nonce123",
        );
        assert!(
            !cf_google.contains("trycloudflare.com"),
            "must never use ephemeral trycloudflare URL for OAuth, got {cf_google}"
        );
        assert_eq!(cf_state, "nonce123");

        let (cf_spotify, _) = resolve_oauth_redirect_and_state(
            Some("https://random-words-here.trycloudflare.com"),
            &headers,
            None,
            None,
            "spotify",
            "tavo",
            "nonce456",
        );
        assert!(!cf_spotify.contains("trycloudflare.com"));

        let (broker_google, broker_state) = resolve_oauth_redirect_and_state(
            Some("https://connect.orioncrea.com/u/tavo"),
            &headers,
            None,
            None,
            "google",
            "tavo",
            "nonce789",
        );
        assert_eq!(
            broker_google,
            "https://connect.orioncrea.com/oauth/callback/google"
        );
        assert_eq!(broker_state, "tavo.nonce789");
    }
}
