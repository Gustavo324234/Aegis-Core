mod auth;
mod oauth_bounce;
mod protocol;
mod push_wake;
mod ws_mux;

#[cfg(test)]
mod tests_node_id;
#[cfg(test)]
mod tests_ws_mux;

use auth::{
    constant_time_eq, normalize_node_id, normalize_tenant_slug, token_fingerprint_hex,
    verify_token_against_config, RelayAuthConfig,
};
use axum::{
    body::Bytes,
    extract::{
        ws::{Message, WebSocket},
        DefaultBodyLimit, OriginalUri, Path, Query, State, WebSocketUpgrade,
    },
    http::{HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, get, post},
    Json, Router,
};
use futures::{SinkExt, StreamExt};
use protocol::{
    is_hop_by_hop_header, TunnelFrame, MAX_TUNNEL_BODY_BYTES, MAX_WS_FRAME_BYTES,
    TUNNEL_QUEUE_CAPACITY,
};
use push_wake::{FcmWakeConfig, PushRateLimiter};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, RwLock};
use tracing::{info, warn, Level};
use tracing_subscriber::FmtSubscriber;
use uuid::Uuid;
use ws_mux::{ActiveWsStream, PendingWsOpen};

struct TunnelRegistration {
    connection_id: Uuid,
    token_fingerprint: String,
    tx: mpsc::Sender<Message>,
}

struct PendingRequest {
    connection_id: Uuid,
    tx: oneshot::Sender<TunnelFrame>,
}

pub struct RelayState {
    tunnels: RwLock<HashMap<String, TunnelRegistration>>,
    pending_responses: RwLock<HashMap<Uuid, PendingRequest>>,
    pending_ws_opens: RwLock<HashMap<Uuid, PendingWsOpen>>,
    pub ws_streams: RwLock<HashMap<Uuid, ActiveWsStream>>,
    /// En modo dev, fija la primera huella de token vista por tenant para impedir hijacking cruzado.
    claimed_dev_tenants: RwLock<HashMap<String, String>>,
    pub auth: RelayAuthConfig,
    pub push_limiter: PushRateLimiter,
    pub fcm: FcmWakeConfig,
}

impl RelayState {
    fn new(auth: RelayAuthConfig) -> Arc<Self> {
        Self::new_with_fcm(auth, FcmWakeConfig::from_env())
    }

    pub fn new_with_fcm(auth: RelayAuthConfig, fcm: FcmWakeConfig) -> Arc<Self> {
        Arc::new(Self {
            tunnels: RwLock::new(HashMap::new()),
            pending_responses: RwLock::new(HashMap::new()),
            pending_ws_opens: RwLock::new(HashMap::new()),
            ws_streams: RwLock::new(HashMap::new()),
            claimed_dev_tenants: RwLock::new(HashMap::new()),
            auth,
            push_limiter: PushRateLimiter::default(),
            fcm,
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let subscriber = FmtSubscriber::builder()
        .with_max_level(Level::INFO)
        .finish();
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        eprintln!("Failed to set global subscriber: {}", e);
    }

    let auth = RelayAuthConfig::from_env();
    if auth.hmac_secret.is_none() && auth.static_tokens.is_empty() {
        if auth.allow_dev_tokens {
            warn!(
                "SEC-WARN: AEGIS_RELAY_SECRET / AEGIS_RELAY_TOKENS_JSON not set. \
                 Running in dev-pinned token mode (first token claims tenant slug)."
            );
        } else {
            warn!(
                "SEC-ALERT: AEGIS_RELAY_SECRET and AEGIS_RELAY_TOKENS_JSON are unset in release mode — \
                 all tunnel handshakes will be rejected until configured."
            );
        }
    }

    let state = RelayState::new(auth);
    let app = build_router(state);

    let port = std::env::var("AEGIS_RELAY_PORT").unwrap_or_else(|_| "8083".to_string());
    let addr = format!("0.0.0.0:{}", port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    info!("Aegis Connect Relay starting on http://{}", addr);
    axum::serve(listener, app).await?;

    Ok(())
}

fn build_router(state: Arc<RelayState>) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/ws/connect", get(handle_tunnel_websocket))
        .route("/push/wake", post(push_wake::handle_push_wake))
        .route(
            "/oauth/callback/:provider",
            get(oauth_bounce::handle_oauth_callback_bounce),
        )
        .route(
            "/oauth/token/:provider",
            post(oauth_bounce::handle_oauth_token_exchange),
        )
        .route("/u/:tenant", any(proxy_request))
        .route("/u/:tenant/", any(proxy_request))
        .route("/u/:tenant/*path", any(proxy_request))
        .layer(DefaultBodyLimit::max(MAX_TUNNEL_BODY_BYTES))
        .with_state(state)
}

async fn health_handler() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

// WebSocket Tunnel Connection endpoint (Local Aegis connects here)
async fn handle_tunnel_websocket(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<Arc<RelayState>>,
) -> impl IntoResponse {
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .or_else(|| params.get("token").map(|s| s.as_str()));

    // CORE-467: un `node_id` global (header o query) reemplaza al tenant local
    // como identidad pública del relay. Sin `node_id` se mantiene el slug legado.
    let node_raw = headers
        .get("x-citadel-node-id")
        .and_then(|h| h.to_str().ok())
        .map(str::to_string)
        .or_else(|| params.get("node_id").cloned())
        .filter(|s| !s.trim().is_empty());

    let tenant = headers
        .get("x-citadel-tenant")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string())
        .or_else(|| params.get("tenant").cloned())
        .filter(|s| !s.trim().is_empty());

    let tenant_id = if let Some(raw_node) = node_raw {
        let node_id = normalize_node_id(&raw_node);
        if node_id.is_empty() || node_id.len() > 64 {
            return (StatusCode::BAD_REQUEST, "Invalid node_id").into_response();
        }
        node_id
    } else {
        let Some(tenant_raw) = tenant else {
            warn!("Rejecting tunnel: missing tenant or node_id");
            return (
                StatusCode::BAD_REQUEST,
                "x-citadel-tenant or x-citadel-node-id header required",
            )
                .into_response();
        };
        let tenant_slug = normalize_tenant_slug(&tenant_raw);
        if tenant_slug.is_empty() || tenant_slug.len() > 64 {
            return (StatusCode::BAD_REQUEST, "Invalid tenant slug").into_response();
        }
        tenant_slug
    };

    let Some(raw_token) = token else {
        warn!(
            "Rejecting tunnel for '{}': missing Orion ID Token",
            tenant_id
        );
        return (
            StatusCode::UNAUTHORIZED,
            "Unauthorized Orion ID Token required",
        )
            .into_response();
    };

    if !verify_token_against_config(&state.auth, &tenant_id, raw_token) {
        warn!(
            "Rejecting tunnel for '{}': invalid or unauthorized Orion ID Token",
            tenant_id
        );
        return (
            StatusCode::UNAUTHORIZED,
            "Unauthorized Orion ID Token required",
        )
            .into_response();
    }

    let fingerprint = token_fingerprint_hex(raw_token);

    // Pin token fingerprint per tenant in dev mode and block cross-token hijacking of active tunnels
    {
        if state.auth.hmac_secret.is_none() && state.auth.static_tokens.is_empty() {
            let mut claimed = state.claimed_dev_tenants.write().await;
            match claimed.get(&tenant_id) {
                Some(existing_fp)
                    if !constant_time_eq(existing_fp.as_bytes(), fingerprint.as_bytes()) =>
                {
                    warn!(
                        "Rejecting tunnel hijack attempt on dev-pinned tenant '{}'",
                        tenant_id
                    );
                    return (
                        StatusCode::FORBIDDEN,
                        "Tenant slug already claimed by a different token",
                    )
                        .into_response();
                }
                None => {
                    claimed.insert(tenant_id.clone(), fingerprint.clone());
                }
                _ => {}
            }
        }

        let tunnels = state.tunnels.read().await;
        if let Some(active) = tunnels.get(&tenant_id) {
            if !constant_time_eq(active.token_fingerprint.as_bytes(), fingerprint.as_bytes()) {
                warn!(
                    "Rejecting conflicting token for active tunnel tenant '{}'",
                    tenant_id
                );
                return (
                    StatusCode::FORBIDDEN,
                    "Active tunnel belongs to a different token",
                )
                    .into_response();
            }
        }
    }

    info!(
        "Orion ID validated successfully for tunnel tenant '{}'",
        tenant_id
    );

    ws.max_message_size(MAX_WS_FRAME_BYTES)
        .on_upgrade(move |socket| register_tunnel(socket, tenant_id, fingerprint, state))
}

async fn handle_incoming_tunnel_frame(
    frame: TunnelFrame,
    state: &RelayState,
    tunnel_tx: &mpsc::Sender<Message>,
) {
    match frame {
        TunnelFrame::Response { id, .. } => {
            let mut pending = state.pending_responses.write().await;
            if let Some(req) = pending.remove(&id) {
                let _ = req.tx.send(frame);
            }
        }
        TunnelFrame::WsAccepted { stream_id, .. } | TunnelFrame::WsRejected { stream_id, .. } => {
            let mut pending = state.pending_ws_opens.write().await;
            if let Some(open_waiter) = pending.remove(&stream_id) {
                let _ = open_waiter.tx.send(frame);
            }
        }
        TunnelFrame::WsData { stream_id, .. } => {
            let stream_tx = {
                let streams = state.ws_streams.read().await;
                streams.get(&stream_id).map(|s| s.tx.clone())
            };
            if let Some(tx) = stream_tx {
                if tx.try_send(frame).is_err() {
                    let mut streams = state.ws_streams.write().await;
                    streams.remove(&stream_id);
                    let close = TunnelFrame::WsClose {
                        stream_id,
                        code: Some(1008),
                        reason: Some("WebSocket client backpressure exceeded".to_string()),
                    };
                    if let Ok(bytes) = serde_json::to_vec(&close) {
                        let _ = tunnel_tx.try_send(Message::Binary(bytes));
                    }
                }
            }
        }
        TunnelFrame::WsClose { stream_id, .. } => {
            let stream_tx = {
                let mut streams = state.ws_streams.write().await;
                streams.remove(&stream_id).map(|s| s.tx)
            };
            if let Some(tx) = stream_tx {
                let _ = tx.try_send(frame);
            }
        }
        TunnelFrame::Request { .. } | TunnelFrame::WsOpen { .. } => {}
    }
}

// Registers the WebSocket client into active tunnels map and routes traffic
async fn register_tunnel(
    socket: WebSocket,
    tenant: String,
    token_fingerprint: String,
    state: Arc<RelayState>,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (tx, mut rx) = mpsc::channel::<Message>(TUNNEL_QUEUE_CAPACITY);
    let connection_id = Uuid::new_v4();

    {
        let mut tunnels = state.tunnels.write().await;
        tunnels.insert(
            tenant.clone(),
            TunnelRegistration {
                connection_id,
                token_fingerprint,
                tx: tx.clone(),
            },
        );
        info!(
            "Aegis Connect: Tunnel established for tenant '{}' (conn={})",
            tenant, connection_id
        );
    }

    let tenant_name = tenant.clone();
    let send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if ws_tx.send(msg).await.is_err() {
                break;
            }
        }
        info!(
            "Aegis Connect: Tunnel sender loop closed for tenant '{}'",
            tenant_name
        );
    });

    while let Some(result) = ws_rx.next().await {
        match result {
            Ok(Message::Binary(bytes)) => {
                if bytes.len() > MAX_WS_FRAME_BYTES {
                    warn!("Tunnel frame exceeded MAX_WS_FRAME_BYTES; closing.");
                    break;
                }
                if let Ok(frame) = serde_json::from_slice::<TunnelFrame>(&bytes) {
                    handle_incoming_tunnel_frame(frame, &state, &tx).await;
                }
            }
            Ok(Message::Ping(payload)) => {
                let _ = tx.try_send(Message::Pong(payload));
            }
            Ok(Message::Close(_)) | Err(_) => {
                break;
            }
            _ => {}
        }
    }

    // CORE-366: Only unregister if `connection_id` still matches (prevents stale socket
    // disconnect from evicting a newer reconnected tunnel for the same tenant).
    {
        let mut tunnels = state.tunnels.write().await;
        let should_remove = tunnels
            .get(&tenant)
            .map(|reg| reg.connection_id == connection_id)
            .unwrap_or(false);
        if should_remove {
            tunnels.remove(&tenant);
            info!(
                "Aegis Connect: Tunnel disconnected and unregistered for tenant '{}' (conn={})",
                tenant, connection_id
            );
        }
    }

    // Fail-fast all in-flight browser requests and WS streams tied to this closed connection_id
    {
        let mut pending = state.pending_responses.write().await;
        pending.retain(|_, waiter| waiter.connection_id != connection_id);
    }
    {
        let mut pending_ws = state.pending_ws_opens.write().await;
        pending_ws.retain(|_, waiter| waiter.connection_id != connection_id);
    }
    {
        let mut streams = state.ws_streams.write().await;
        streams.retain(|_, stream| stream.connection_id != connection_id);
    }

    send_task.abort();
}

async fn resolve_tunnel(
    state: &RelayState,
    identifier: &str,
) -> Option<(Uuid, mpsc::Sender<Message>)> {
    let tunnels = state.tunnels.read().await;
    if let Some(reg) = tunnels.get(identifier) {
        return Some((reg.connection_id, reg.tx.clone()));
    }
    let legacy = normalize_tenant_slug(identifier);
    if legacy != identifier {
        if let Some(reg) = tunnels.get(&legacy) {
            return Some((reg.connection_id, reg.tx.clone()));
        }
    }
    None
}

pub async fn proxy_http_to_tenant(
    state: &RelayState,
    tenant: &str,
    method: Method,
    path: String,
    headers: &HeaderMap,
    body: Bytes,
) -> Response {
    if body.len() > MAX_TUNNEL_BODY_BYTES {
        return (StatusCode::PAYLOAD_TOO_LARGE, "Request body exceeds 16 MiB").into_response();
    }

    let Some((connection_id, ws_sender)) = resolve_tunnel(state, tenant).await else {
        return (
            StatusCode::NOT_FOUND,
            format!(
                "Aegis instance for '{}' is offline (Tunnel not found)",
                tenant
            ),
        )
            .into_response();
    };

    let request_id = Uuid::new_v4();
    let mut headers_map = HashMap::new();
    for (k, v) in headers.iter() {
        if !is_hop_by_hop_header(k.as_str()) {
            if let Ok(val) = v.to_str() {
                headers_map.insert(k.to_string(), val.to_string());
            }
        }
    }

    let frame = TunnelFrame::Request {
        id: request_id,
        method: method.to_string(),
        path,
        headers: headers_map,
        body: if body.is_empty() {
            None
        } else {
            Some(body.to_vec())
        },
    };

    let frame_bytes = match serde_json::to_vec(&frame) {
        Ok(b) => b,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to serialize request",
            )
                .into_response()
        }
    };

    let (tx, rx) = oneshot::channel::<TunnelFrame>();
    {
        let mut pending = state.pending_responses.write().await;
        pending.insert(request_id, PendingRequest { connection_id, tx });
    }

    if tokio::time::timeout(
        Duration::from_secs(5),
        ws_sender.send(Message::Binary(frame_bytes)),
    )
    .await
    .map(|r| r.is_err())
    .unwrap_or(true)
    {
        let mut pending = state.pending_responses.write().await;
        pending.remove(&request_id);
        return (
            StatusCode::BAD_GATEWAY,
            "Tunnel connection congested or lost",
        )
            .into_response();
    }

    match tokio::time::timeout(Duration::from_secs(30), rx).await {
        Ok(Ok(TunnelFrame::Response {
            status,
            headers,
            body,
            ..
        })) => {
            let mut response_builder = Response::builder().status(status);
            for (k, v) in headers {
                if !is_hop_by_hop_header(&k) {
                    response_builder = response_builder.header(k, v);
                }
            }
            let body_bytes = body.unwrap_or_default();
            match response_builder.body(axum::body::Body::from(body_bytes)) {
                Ok(res) => res,
                Err(e) => {
                    warn!("Failed to construct proxy response: {}", e);
                    Response::builder()
                        .status(StatusCode::INTERNAL_SERVER_ERROR)
                        .body(axum::body::Body::from("Internal Server Error"))
                        .unwrap_or_else(|_| Response::new(axum::body::Body::empty()))
                }
            }
        }
        Ok(Ok(_)) => (
            StatusCode::BAD_GATEWAY,
            "Unexpected tunnel frame received from Aegis instance",
        )
            .into_response(),
        Ok(Err(_)) => (
            StatusCode::BAD_GATEWAY,
            "Aegis instance disconnected while processing request",
        )
            .into_response(),
        Err(_) => {
            let mut pending = state.pending_responses.write().await;
            pending.remove(&request_id);
            (StatusCode::GATEWAY_TIMEOUT, "Aegis instance timed out").into_response()
        }
    }
}

// Proxies incoming public browser HTTP or WebSocket request down the WebSocket tunnel
async fn proxy_request(
    OriginalUri(original_uri): OriginalUri,
    Path(params): Path<HashMap<String, String>>,
    method: Method,
    headers: HeaderMap,
    State(state): State<Arc<RelayState>>,
    ws_upgrade: Option<WebSocketUpgrade>,
    body: Bytes,
) -> Response {
    let tenant = match params.get("tenant") {
        Some(t) => normalize_node_id(t),
        None => return (StatusCode::BAD_REQUEST, "Missing tenant path parameter").into_response(),
    };

    let base_path = params
        .get("path")
        .map(|p| format!("/{}", p.trim_start_matches('/')))
        .unwrap_or_else(|| "/".to_string());
    let path = match original_uri.query() {
        Some(q) if !q.is_empty() => format!("{}?{}", base_path, q),
        _ => base_path,
    };

    if let Some(ws) = ws_upgrade {
        let Some((connection_id, ws_sender)) = resolve_tunnel(&state, &tenant).await else {
            return (
                StatusCode::NOT_FOUND,
                format!(
                    "Aegis instance for '{}' is offline (Tunnel not found)",
                    tenant
                ),
            )
                .into_response();
        };
        return ws_mux::handle_ws_proxy(ws, state, connection_id, ws_sender, path, &headers).await;
    }

    proxy_http_to_tenant(&state, &tenant, method, path, &headers, body).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::TunnelWsPayload;

    fn test_state() -> Arc<RelayState> {
        RelayState::new_with_fcm(
            RelayAuthConfig {
                hmac_secret: None,
                static_tokens: HashMap::new(),
                allow_dev_tokens: false,
            },
            FcmWakeConfig::from_env(),
        )
    }

    #[tokio::test]
    async fn routes_response_to_matching_pending_request() -> anyhow::Result<()> {
        let state = test_state();
        let id = Uuid::new_v4();
        let (response_tx, response_rx) = oneshot::channel();
        state.pending_responses.write().await.insert(
            id,
            PendingRequest {
                connection_id: Uuid::new_v4(),
                tx: response_tx,
            },
        );
        let (tunnel_tx, _tunnel_rx) = mpsc::channel(1);
        let frame = TunnelFrame::Response {
            id,
            status: 201,
            headers: HashMap::new(),
            body: Some(b"created".to_vec()),
        };

        handle_incoming_tunnel_frame(frame, &state, &tunnel_tx).await;

        assert!(state.pending_responses.read().await.is_empty());
        let response = response_rx.await?;
        assert!(matches!(
            response,
            TunnelFrame::Response { status: 201, .. }
        ));
        Ok(())
    }

    #[tokio::test]
    async fn ignores_unknown_response_and_malformed_wire_payload() {
        let state = test_state();
        let (tunnel_tx, _tunnel_rx) = mpsc::channel(1);
        handle_incoming_tunnel_frame(
            TunnelFrame::Response {
                id: Uuid::new_v4(),
                status: 200,
                headers: HashMap::new(),
                body: None,
            },
            &state,
            &tunnel_tx,
        )
        .await;
        assert!(state.pending_responses.read().await.is_empty());
        assert!(serde_json::from_slice::<TunnelFrame>(b"{malformed").is_err());
    }

    #[tokio::test]
    async fn routes_ws_data_and_removes_stream_on_close() {
        let state = test_state();
        let stream_id = Uuid::new_v4();
        let (stream_tx, mut stream_rx) = mpsc::channel(1);
        state.ws_streams.write().await.insert(
            stream_id,
            ActiveWsStream {
                connection_id: Uuid::new_v4(),
                tx: stream_tx,
            },
        );
        let (tunnel_tx, _tunnel_rx) = mpsc::channel(1);

        handle_incoming_tunnel_frame(
            TunnelFrame::WsData {
                stream_id,
                payload: TunnelWsPayload::Text("hello".into()),
            },
            &state,
            &tunnel_tx,
        )
        .await;
        assert!(matches!(
            stream_rx.recv().await,
            Some(TunnelFrame::WsData { .. })
        ));

        handle_incoming_tunnel_frame(
            TunnelFrame::WsClose {
                stream_id,
                code: Some(1000),
                reason: Some("done".into()),
            },
            &state,
            &tunnel_tx,
        )
        .await;
        assert!(!state.ws_streams.read().await.contains_key(&stream_id));
        assert!(matches!(
            stream_rx.recv().await,
            Some(TunnelFrame::WsClose {
                code: Some(1000),
                ..
            })
        ));
    }

    #[tokio::test]
    async fn slow_ws_stream_is_removed_and_tunnel_receives_backpressure_close() -> anyhow::Result<()>
    {
        let state = test_state();
        let stream_id = Uuid::new_v4();
        let (stream_tx, _stream_rx) = mpsc::channel(1);
        stream_tx
            .try_send(TunnelFrame::WsData {
                stream_id,
                payload: TunnelWsPayload::Text("queued".into()),
            })
            .map_err(|error| anyhow::anyhow!("failed to prefill stream queue: {error}"))?;
        state.ws_streams.write().await.insert(
            stream_id,
            ActiveWsStream {
                connection_id: Uuid::new_v4(),
                tx: stream_tx,
            },
        );
        let (tunnel_tx, mut tunnel_rx) = mpsc::channel(1);

        handle_incoming_tunnel_frame(
            TunnelFrame::WsData {
                stream_id,
                payload: TunnelWsPayload::Text("overflow".into()),
            },
            &state,
            &tunnel_tx,
        )
        .await;

        assert!(!state.ws_streams.read().await.contains_key(&stream_id));
        let message = tunnel_rx
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("tunnel closed before backpressure frame"))?;
        let bytes = match message {
            Message::Binary(bytes) => bytes,
            other => anyhow::bail!("expected binary close frame, received {other:?}"),
        };
        let frame = serde_json::from_slice::<TunnelFrame>(&bytes)?;
        assert!(matches!(
            frame,
            TunnelFrame::WsClose {
                code: Some(1008),
                ..
            }
        ));
        Ok(())
    }

    #[tokio::test]
    async fn resolves_exact_and_legacy_tenant_names() {
        let state = test_state();
        let (tx, _rx) = mpsc::channel(1);
        let connection_id = Uuid::new_v4();
        state.tunnels.write().await.insert(
            "team-a".into(),
            TunnelRegistration {
                connection_id,
                token_fingerprint: "fingerprint".into(),
                tx,
            },
        );

        assert_eq!(
            resolve_tunnel(&state, "team-a").await.map(|v| v.0),
            Some(connection_id)
        );
        assert_eq!(
            resolve_tunnel(&state, "TEAM_A").await.map(|v| v.0),
            Some(connection_id)
        );
        assert!(resolve_tunnel(&state, "missing").await.is_none());
    }

    #[tokio::test]
    async fn routes_ws_handshake_results_and_ignores_unknown_streams() -> anyhow::Result<()> {
        let state = test_state();
        let (tunnel_tx, _tunnel_rx) = mpsc::channel(1);
        let accepted_id = Uuid::new_v4();
        let rejected_id = Uuid::new_v4();
        let (accepted_tx, accepted_rx) = oneshot::channel();
        let (rejected_tx, rejected_rx) = oneshot::channel();
        {
            let mut pending = state.pending_ws_opens.write().await;
            pending.insert(
                accepted_id,
                PendingWsOpen {
                    connection_id: Uuid::new_v4(),
                    tx: accepted_tx,
                },
            );
            pending.insert(
                rejected_id,
                PendingWsOpen {
                    connection_id: Uuid::new_v4(),
                    tx: rejected_tx,
                },
            );
        }

        handle_incoming_tunnel_frame(
            TunnelFrame::WsAccepted {
                stream_id: accepted_id,
                selected_protocol: Some("chat".into()),
            },
            &state,
            &tunnel_tx,
        )
        .await;
        handle_incoming_tunnel_frame(
            TunnelFrame::WsRejected {
                stream_id: rejected_id,
                status: 403,
                body: Some(b"denied".to_vec()),
            },
            &state,
            &tunnel_tx,
        )
        .await;
        handle_incoming_tunnel_frame(
            TunnelFrame::WsAccepted {
                stream_id: Uuid::new_v4(),
                selected_protocol: None,
            },
            &state,
            &tunnel_tx,
        )
        .await;

        assert!(state.pending_ws_opens.read().await.is_empty());
        match accepted_rx.await? {
            TunnelFrame::WsAccepted {
                stream_id,
                selected_protocol,
            } => {
                assert_eq!(stream_id, accepted_id);
                assert_eq!(selected_protocol.as_deref(), Some("chat"));
            }
            _ => anyhow::bail!("expected accepted WebSocket handshake"),
        }
        match rejected_rx.await? {
            TunnelFrame::WsRejected {
                stream_id,
                status,
                body,
            } => {
                assert_eq!(stream_id, rejected_id);
                assert_eq!(status, 403);
                assert_eq!(body.as_deref(), Some(b"denied".as_slice()));
            }
            _ => anyhow::bail!("expected rejected WebSocket handshake"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn proxy_rejects_oversized_and_offline_requests_without_creating_pending_work() {
        let state = test_state();
        let headers = HeaderMap::new();
        let too_large = proxy_http_to_tenant(
            &state,
            "team-a",
            Method::GET,
            "/".into(),
            &headers,
            Bytes::from(vec![0; MAX_TUNNEL_BODY_BYTES + 1]),
        )
        .await;
        assert_eq!(too_large.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let offline = proxy_http_to_tenant(
            &state,
            "team-a",
            Method::GET,
            "/".into(),
            &headers,
            Bytes::new(),
        )
        .await;
        assert_eq!(offline.status(), StatusCode::NOT_FOUND);
        assert!(state.pending_responses.read().await.is_empty());
    }

    #[tokio::test]
    async fn proxy_forwards_request_and_builds_response_while_filtering_hop_headers(
    ) -> anyhow::Result<()> {
        let state = test_state();
        let (tunnel_tx, mut tunnel_rx) = mpsc::channel(1);
        let connection_id = Uuid::new_v4();
        state.tunnels.write().await.insert(
            "team-a".into(),
            TunnelRegistration {
                connection_id,
                token_fingerprint: "fp".into(),
                tx: tunnel_tx,
            },
        );
        let mut headers = HeaderMap::new();
        headers.insert("host", "public.example".parse()?);
        headers.insert("x-request", "kept".parse()?);
        let proxy_state = state.clone();
        let request_task = tokio::spawn(async move {
            proxy_http_to_tenant(
                &proxy_state,
                "team-a",
                Method::POST,
                "/resource".into(),
                &headers,
                Bytes::from_static(b"input"),
            )
            .await
        });
        let message = tunnel_rx
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("tunnel closed before request frame"))?;
        let bytes = match message {
            Message::Binary(bytes) => bytes,
            other => anyhow::bail!("expected request frame, received {other:?}"),
        };
        let frame: TunnelFrame = serde_json::from_slice(&bytes)?;
        let request_id = match frame {
            TunnelFrame::Request {
                id,
                method,
                path,
                headers,
                body,
            } => {
                assert_eq!(method, "POST");
                assert_eq!(path, "/resource");
                assert_eq!(headers.get("x-request").map(String::as_str), Some("kept"));
                assert!(!headers.contains_key("host"));
                assert_eq!(body.as_deref(), Some(b"input".as_slice()));
                id
            }
            _ => anyhow::bail!("expected HTTP request frame"),
        };
        handle_incoming_tunnel_frame(
            TunnelFrame::Response {
                id: request_id,
                status: 202,
                headers: HashMap::from([
                    ("x-result".into(), "ok".into()),
                    ("connection".into(), "close".into()),
                ]),
                body: Some(b"done".to_vec()),
            },
            &state,
            &state
                .tunnels
                .read()
                .await
                .get("team-a")
                .ok_or_else(|| anyhow::anyhow!("tunnel disappeared"))?
                .tx,
        )
        .await;
        let response = request_task.await?;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        assert_eq!(
            response
                .headers()
                .get("x-result")
                .and_then(|v| v.to_str().ok()),
            Some("ok")
        );
        assert!(!response.headers().contains_key("connection"));
        assert_eq!(
            axum::body::to_bytes(response.into_body(), MAX_TUNNEL_BODY_BYTES)
                .await?
                .as_ref(),
            b"done"
        );
        Ok(())
    }
}
