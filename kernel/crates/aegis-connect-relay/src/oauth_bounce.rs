use crate::auth::normalize_tenant_slug;
use crate::{proxy_http_to_tenant, RelayState};
use axum::{
    body::Bytes,
    extract::{OriginalUri, Path, Query, State},
    http::{HeaderMap, Method, StatusCode},
    response::{Html, IntoResponse, Response},
};
use std::collections::HashMap;
use std::sync::Arc;

/// Parses `state` formatted as `<tenant_slug>.<nonce>`.
/// Returns `None` if malformed or missing a sufficiently long nonce.
pub fn parse_tenant_prefixed_state(state_param: &str) -> Option<(String, String)> {
    let trimmed = state_param.trim();
    let (raw_tenant, nonce) = trimmed.split_once('.')?;
    let tenant = normalize_tenant_slug(raw_tenant);
    if tenant.is_empty() || tenant.len() > 64 || nonce.trim().len() < 8 {
        return None;
    }
    Some((tenant, nonce.to_string()))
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
        Ok(())
    }
}
