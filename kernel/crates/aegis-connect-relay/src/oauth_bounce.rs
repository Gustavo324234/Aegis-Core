use crate::auth::{normalize_node_id, verify_token_against_config};
use crate::{proxy_http_to_tenant, RelayState};
use axum::{
    body::Bytes,
    extract::{OriginalUri, Path, Query, State},
    http::{HeaderMap, Method, StatusCode},
    response::{Html, IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

const DEFAULT_GOOGLE_CLIENT_ID: &str =
    "554832916061-h41pnta5dhtl4o46e0fh7b1kc8srs83m.apps.googleusercontent.com";

/// Parses `state` formatted as `<node_id_o_tenant>.<nonce>`.
/// Returns `None` if malformed or missing a sufficiently long nonce.
pub fn parse_tenant_prefixed_state(state_param: &str) -> Option<(String, String)> {
    let trimmed = state_param.trim();
    let (raw_identifier, nonce) = trimmed.split_once('.')?;
    let identifier = normalize_node_id(raw_identifier);
    if identifier.is_empty() || identifier.len() > 64 || nonce.trim().len() < 8 {
        return None;
    }
    Some((identifier, nonce.to_string()))
}

pub async fn handle_oauth_callback_bounce(
    OriginalUri(original_uri): OriginalUri,
    Path(provider): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    State(state): State<Arc<RelayState>>,
) -> Response {
    let prov = provider.trim().to_ascii_lowercase();
    if prov != "google" && prov != "spotify" {
        return (StatusCode::BAD_REQUEST, "Unsupported OAuth provider").into_response();
    }

    let Some(raw_state) = query.get("state") else {
        return (
            StatusCode::BAD_REQUEST,
            Html(
                "<h3>OAuth inválido</h3><p>Falta el parámetro state con prefijo de tenant.</p>"
                    .to_string(),
            ),
        )
            .into_response();
    };

    let Some((tenant, _nonce)) = parse_tenant_prefixed_state(raw_state) else {
        return (
            StatusCode::BAD_REQUEST,
            Html("<h3>OAuth inválido</h3><p>Formato de state malformado.</p>".to_string()),
        )
            .into_response();
    };

    let target_path = match original_uri.query() {
        Some(q) if !q.is_empty() => format!("/api/oauth/{}/callback?{}", prov, q),
        _ => format!("/api/oauth/{}/callback", prov),
    };

    proxy_http_to_tenant(
        &state,
        &tenant,
        Method::GET,
        target_path,
        &headers,
        Bytes::new(),
    )
    .await
}

#[derive(Deserialize)]
pub struct OAuthTokenExchangeRequest {
    pub grant_type: String,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub code_verifier: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
}

/// Stateless OAuth token exchange/refresh proxy for Google Web Client credentials.
/// Keeps `GOOGLE_OAUTH_CLIENT_SECRET` exclusively on the relay host while requiring
/// a valid Orion ID token (`x-citadel-tenant` + `Authorization: Bearer ...`).
pub async fn handle_oauth_token_exchange(
    Path(provider): Path<String>,
    headers: HeaderMap,
    State(state): State<Arc<RelayState>>,
    Json(req): Json<OAuthTokenExchangeRequest>,
) -> Response {
    let prov = provider.trim().to_ascii_lowercase();
    if prov != "google" {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "unsupported_provider" })),
        )
            .into_response();
    }

    let raw_identity = headers
        .get("x-citadel-node-id")
        .and_then(|h| h.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            headers
                .get("x-citadel-tenant")
                .and_then(|h| h.to_str().ok())
        })
        .unwrap_or("");
    let tenant_id = normalize_node_id(raw_identity);
    if tenant_id.is_empty() || tenant_id.len() > 64 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid_tenant" })),
        )
            .into_response();
    }

    let raw_token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .unwrap_or("");
    // SECURITY (CORE-525): Strictly bind token validation to the requested tenant_id.
    let token_valid = verify_token_against_config(&state.auth, &tenant_id, raw_token);
    if !token_valid {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "unauthorized_orion_id_token" })),
        )
            .into_response();
    }

    let Some(client_secret) = std::env::var("GOOGLE_OAUTH_CLIENT_SECRET")
        .or_else(|_| std::env::var("GOOGLE_CLIENT_SECRET"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "error": "relay_secret_unconfigured",
                "error_description": "GOOGLE_OAUTH_CLIENT_SECRET is not configured on the Orion relay."
            })),
        )
            .into_response();
    };

    let expected_client_id = std::env::var("GOOGLE_OAUTH_CLIENT_ID")
        .or_else(|_| std::env::var("GOOGLE_CLIENT_ID"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_GOOGLE_CLIENT_ID.to_string());

    if let Some(req_cid) = req
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if req_cid != expected_client_id {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "client_id_mismatch",
                    "error_description": "Relay secret only authorizes Aegis OS's registered Google Client ID."
                })),
            )
                .into_response();
        }
    }

    let mut form_params: Vec<(&str, &str)> = Vec::new();
    match req.grant_type.as_str() {
        "authorization_code" => {
            let (Some(code), Some(redirect_uri), Some(code_verifier)) = (
                req.code.as_deref().filter(|s| !s.trim().is_empty()),
                req.redirect_uri.as_deref().filter(|s| !s.trim().is_empty()),
                req.code_verifier
                    .as_deref()
                    .filter(|s| !s.trim().is_empty()),
            ) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "missing_authorization_code_params" })),
                )
                    .into_response();
            };
            let redirect_allowed = redirect_uri.starts_with("https://")
                || redirect_uri.starts_with("http://127.0.0.1")
                || redirect_uri.starts_with("http://localhost");
            if !redirect_allowed {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid_redirect_uri_scheme" })),
                )
                    .into_response();
            }
            form_params.push(("grant_type", "authorization_code"));
            form_params.push(("code", code));
            form_params.push(("redirect_uri", redirect_uri));
            form_params.push(("code_verifier", code_verifier));
        }
        "refresh_token" => {
            let Some(rt) = req
                .refresh_token
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "missing_refresh_token" })),
                )
                    .into_response();
            };
            form_params.push(("grant_type", "refresh_token"));
            form_params.push(("refresh_token", rt));
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "unsupported_grant_type" })),
            )
                .into_response();
        }
    }

    form_params.push(("client_id", &expected_client_id));
    form_params.push(("client_secret", &client_secret));

    let http = reqwest::Client::new();
    let resp = match http
        .post("https://oauth2.googleapis.com/token")
        .form(&form_params)
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({
                    "error": "upstream_google_error",
                    "error_description": e.to_string()
                })),
            )
                .into_response();
        }
    };

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let body: serde_json::Value = resp
        .json()
        .await
        .unwrap_or_else(|_| serde_json::json!({ "error": "invalid_google_json" }));

    (status, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{compute_expected_hmac_hex, RelayAuthConfig};
    use crate::protocol::TunnelFrame;
    use futures::{SinkExt, StreamExt};
    use std::time::Duration;
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{
            handshake::client::{generate_key, Request},
            Message,
        },
    };

    #[test]
    fn test_parse_tenant_prefixed_state() {
        assert_eq!(
            parse_tenant_prefixed_state("tavo.abcdef123456"),
            Some(("tavo".to_string(), "abcdef123456".to_string()))
        );
        assert_eq!(
            parse_tenant_prefixed_state("nd_aaa.abcdef123456"),
            Some(("nd_aaa".to_string(), "abcdef123456".to_string()))
        );
        assert_eq!(parse_tenant_prefixed_state("noncedwithoutdot"), None);
        assert_eq!(parse_tenant_prefixed_state(".short"), None);
        assert_eq!(parse_tenant_prefixed_state("tavo.123"), None);
    }

    #[tokio::test]
    async fn test_oauth_bounce_validation_and_tunnel_forwarding() -> anyhow::Result<()> {
        let secret = "relay_oauth_bounce_secret";
        let mac = compute_expected_hmac_hex(secret, "tavo")
            .ok_or_else(|| anyhow::anyhow!("hmac failed"))?;
        let token = format!("orion_id_tok_live_aegis_tavo_{}", mac);

        let state = RelayState::new(RelayAuthConfig {
            hmac_secret: Some(secret.to_string()),
            static_tokens: HashMap::new(),
            allow_dev_tokens: false,
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let relay_addr = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = axum::serve(listener, crate::build_router(state)).await;
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;

        // 1. Unsupported provider -> 400
        let bad_prov = client
            .get(format!(
                "http://{}/oauth/callback/github?state=tavo.12345678",
                relay_addr
            ))
            .send()
            .await?;
        assert_eq!(bad_prov.status(), StatusCode::BAD_REQUEST);

        // 2. Malformed state -> 400
        let bad_state = client
            .get(format!(
                "http://{}/oauth/callback/google?state=missing_dot",
                relay_addr
            ))
            .send()
            .await?;
        assert_eq!(bad_state.status(), StatusCode::BAD_REQUEST);

        // 3. Connect tunnel for tenant `tavo` and verify stateless forwarding
        let ws_req = Request::builder()
            .uri(format!("ws://{}/ws/connect?tenant=tavo", relay_addr))
            .header("Host", relay_addr.to_string())
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", generate_key())
            .header("x-citadel-tenant", "tavo")
            .header("Authorization", format!("Bearer {}", token))
            .body(())?;

        let (ws_stream, _) = connect_async(ws_req).await?;
        let (mut wtx, mut wrx) = ws_stream.split();
        tokio::spawn(async move {
            while let Some(Ok(Message::Binary(bytes))) = wrx.next().await {
                if let Ok(TunnelFrame::Request { id, path, .. }) =
                    serde_json::from_slice::<TunnelFrame>(&bytes)
                {
                    let mut hdrs = HashMap::new();
                    hdrs.insert(
                        "location".to_string(),
                        "aegis://oauth-done?provider=google&status=ok".to_string(),
                    );
                    let resp = TunnelFrame::Response {
                        id,
                        status: 302,
                        headers: hdrs,
                        body: Some(path.into_bytes()),
                    };
                    if let Ok(b) = serde_json::to_vec(&resp) {
                        let _ = wtx.send(Message::Binary(b)).await;
                    }
                }
            }
        });
        tokio::time::sleep(Duration::from_millis(60)).await;

        let ok_res = client
            .get(format!(
                "http://{}/oauth/callback/google?code=secret_code_1&state=tavo.nonce123456",
                relay_addr
            ))
            .send()
            .await?;
        assert_eq!(ok_res.status(), StatusCode::FOUND);
        assert_eq!(
            ok_res
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok()),
            Some("aegis://oauth-done?provider=google&status=ok")
        );
        let forwarded_path = ok_res.text().await?;
        assert_eq!(
            forwarded_path,
            "/api/oauth/google/callback?code=secret_code_1&state=tavo.nonce123456"
        );

        // 4. Token exchange requires valid Orion ID token
        let unauth_tok = client
            .post(format!("http://{}/oauth/token/google", relay_addr))
            .header("x-citadel-tenant", "tavo")
            .header("Authorization", "Bearer invalid_tok")
            .json(&serde_json::json!({
                "grant_type": "refresh_token",
                "refresh_token": "rt_dummy"
            }))
            .send()
            .await?;
        assert_eq!(unauth_tok.status(), StatusCode::UNAUTHORIZED);

        // 5. Valid Orion ID token passes auth (503 when GOOGLE_OAUTH_CLIENT_SECRET is unset)
        let valid_tok_res = client
            .post(format!("http://{}/oauth/token/google", relay_addr))
            .header("x-citadel-tenant", "tavo")
            .header("Authorization", format!("Bearer {}", token))
            .json(&serde_json::json!({
                "grant_type": "refresh_token",
                "refresh_token": "rt_dummy"
            }))
            .send()
            .await?;
        assert!(
            valid_tok_res.status() == StatusCode::SERVICE_UNAVAILABLE
                || valid_tok_res.status() == StatusCode::BAD_REQUEST
        );
        Ok(())
    }
}
