use crate::protocol::{TunnelFrame, TunnelWsPayload};
use crate::{build_router, RelayAuthConfig, RelayState};
use axum::{
    extract::{
        ws::{Message as AxumWsMsg, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use futures::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        handshake::client::{generate_key, Request},
        Message as TungsteniteMsg,
    },
};

async fn spawn_test_server(app: Router) -> anyhow::Result<SocketAddr> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(addr)
}

async fn local_ws_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    State(expected_proto): State<String>,
) -> impl IntoResponse {
    let proto_header = headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if proto_header != expected_proto {
        return (StatusCode::UNAUTHORIZED, "Missing or invalid subprotocol").into_response();
    }
    ws.protocols([expected_proto])
        .on_upgrade(handle_local_echo_ws)
}

async fn handle_local_echo_ws(mut socket: WebSocket) {
    while let Some(Ok(msg)) = socket.recv().await {
        match msg {
            AxumWsMsg::Text(t) => {
                if socket
                    .send(AxumWsMsg::Text(format!("echo:{}", t)))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            AxumWsMsg::Binary(b) => {
                if socket.send(AxumWsMsg::Binary(b)).await.is_err() {
                    break;
                }
            }
            AxumWsMsg::Close(_) => break,
            _ => {}
        }
    }
}

/// Minimal test tunnel client connecting relay WS to a local Axum WS server, exercising
/// `WsOpen` -> `WsAccepted`/`WsRejected` -> `WsData(Text & Binary)` -> `WsClose`.
async fn run_mock_tunnel_client(
    relay_addr: SocketAddr,
    local_addr: SocketAddr,
    tenant: &str,
    token: &str,
) -> anyhow::Result<tokio::task::JoinHandle<()>> {
    let uri = format!("ws://{}/ws/connect?tenant={}", relay_addr, tenant);
    let req = Request::builder()
        .uri(&uri)
        .header("Host", relay_addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", generate_key())
        .header("x-citadel-tenant", tenant)
        .header("Authorization", format!("Bearer {}", token))
        .body(())?;

    let (ws_stream, _) = connect_async(req).await?;
    let (mut relay_tx, mut relay_rx) = ws_stream.split();
    let (out_tx, mut out_rx) = mpsc::channel::<TungsteniteMsg>(64);

    tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if relay_tx.send(msg).await.is_err() {
                break;
            }
        }
    });

    let handle = tokio::spawn(async move {
        let streams: Arc<tokio::sync::RwLock<HashMap<uuid::Uuid, mpsc::Sender<TunnelFrame>>>> =
            Arc::new(tokio::sync::RwLock::new(HashMap::new()));

        while let Some(Ok(TungsteniteMsg::Binary(bytes))) = relay_rx.next().await {
            let Ok(frame) = serde_json::from_slice::<TunnelFrame>(&bytes) else {
                continue;
            };
            match frame {
                TunnelFrame::WsOpen {
                    stream_id,
                    path,
                    subprotocols,
                    ..
                } => {
                    let out_clone = out_tx.clone();
                    let streams_clone = Arc::clone(&streams);
                    tokio::spawn(async move {
                        let local_uri = format!("ws://{}{}", local_addr, path);
                        let mut builder = Request::builder()
                            .uri(&local_uri)
                            .header("Host", local_addr.to_string())
                            .header("Connection", "Upgrade")
                            .header("Upgrade", "websocket")
                            .header("Sec-WebSocket-Version", "13")
                            .header("Sec-WebSocket-Key", generate_key());
                        if !subprotocols.is_empty() {
                            builder =
                                builder.header("Sec-WebSocket-Protocol", subprotocols.join(", "));
                        }
                        let Ok(local_req) = builder.body(()) else {
                            return;
                        };
                        match connect_async(local_req).await {
                            Ok((local_ws, resp)) => {
                                let selected_protocol = resp
                                    .headers()
                                    .get("sec-websocket-protocol")
                                    .and_then(|v| v.to_str().ok())
                                    .map(|s| s.to_string());
                                let (stx, mut srx) = mpsc::channel::<TunnelFrame>(32);
                                streams_clone.write().await.insert(stream_id, stx);

                                let accepted = TunnelFrame::WsAccepted {
                                    stream_id,
                                    selected_protocol,
                                };
                                if let Ok(b) = serde_json::to_vec(&accepted) {
                                    let _ = out_clone.send(TungsteniteMsg::Binary(b)).await;
                                }

                                let (mut ltx, mut lrx) = local_ws.split();
                                tokio::spawn(async move {
                                    while let Some(f) = srx.recv().await {
                                        match f {
                                            TunnelFrame::WsData { payload, .. } => {
                                                let m = match payload {
                                                    TunnelWsPayload::Text(t) => {
                                                        TungsteniteMsg::Text(t)
                                                    }
                                                    TunnelWsPayload::Binary(b) => {
                                                        TungsteniteMsg::Binary(b)
                                                    }
                                                };
                                                if ltx.send(m).await.is_err() {
                                                    break;
                                                }
                                            }
                                            TunnelFrame::WsClose { .. } => {
                                                let _ = ltx.send(TungsteniteMsg::Close(None)).await;
                                                break;
                                            }
                                            _ => {}
                                        }
                                    }
                                });

                                while let Some(Ok(m)) = lrx.next().await {
                                    let f = match m {
                                        TungsteniteMsg::Text(t) => TunnelFrame::WsData {
                                            stream_id,
                                            payload: TunnelWsPayload::Text(t),
                                        },
                                        TungsteniteMsg::Binary(b) => TunnelFrame::WsData {
                                            stream_id,
                                            payload: TunnelWsPayload::Binary(b),
                                        },
                                        TungsteniteMsg::Close(_) => {
                                            let c = TunnelFrame::WsClose {
                                                stream_id,
                                                code: None,
                                                reason: None,
                                            };
                                            if let Ok(b) = serde_json::to_vec(&c) {
                                                let _ =
                                                    out_clone.send(TungsteniteMsg::Binary(b)).await;
                                            }
                                            break;
                                        }
                                        _ => continue,
                                    };
                                    if let Ok(b) = serde_json::to_vec(&f) {
                                        if out_clone.send(TungsteniteMsg::Binary(b)).await.is_err()
                                        {
                                            break;
                                        }
                                    }
                                }
                            }
                            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                                let rej = TunnelFrame::WsRejected {
                                    stream_id,
                                    status: resp.status().as_u16(),
                                    body: resp.into_body(),
                                };
                                if let Ok(b) = serde_json::to_vec(&rej) {
                                    let _ = out_clone.send(TungsteniteMsg::Binary(b)).await;
                                }
                            }
                            Err(_) => {}
                        }
                    });
                }
                frame @ (TunnelFrame::WsData { stream_id, .. }
                | TunnelFrame::WsClose { stream_id, .. }) => {
                    if let Some(stx) = streams.read().await.get(&stream_id).cloned() {
                        let _ = stx.send(frame).await;
                    }
                }
                _ => {}
            }
        }
    });

    Ok(handle)
}

#[tokio::test]
async fn test_ws_multiplexing_end_to_end_and_rejection() -> anyhow::Result<()> {
    let secret = "e2e_relay_secret_key_2026";
    let mac = crate::auth::compute_expected_hmac_hex(secret, "tavo")
        .ok_or_else(|| anyhow::anyhow!("hmac failed"))?;
    let token = format!("orion_id_tok_live_aegis_tavo_{}", mac);

    let state = RelayState::new(RelayAuthConfig {
        hmac_secret: Some(secret.to_string()),
        static_tokens: HashMap::new(),
        allow_dev_tokens: false,
    });
    let relay_addr = spawn_test_server(build_router(state)).await?;

    let expected_subprotocol = "session-key.test123".to_string();
    let local_app = Router::new()
        .route("/ws/chat/tavo", get(local_ws_handler))
        .with_state(expected_subprotocol.clone());
    let local_addr = spawn_test_server(local_app).await?;

    let tunnel_handle = run_mock_tunnel_client(relay_addr, local_addr, "tavo", &token).await?;
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    // 1. Rejection case: missing/wrong subprotocol must return HTTP 401 without WS upgrade
    let bad_req = Request::builder()
        .uri(format!("ws://{}/u/tavo/ws/chat/tavo", relay_addr))
        .header("Host", relay_addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", generate_key())
        .header("Sec-WebSocket-Protocol", "session-key.wrong")
        .body(())?;

    match connect_async(bad_req).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
            assert_eq!(resp.status().as_u16(), 401);
        }
        other => anyhow::bail!("Expected HTTP 401 rejection, got {:?}", other),
    }

    // 2. Success case: valid Citadel subprotocol negotiated & Text/Binary echoed
    let good_req = Request::builder()
        .uri(format!("ws://{}/u/tavo/ws/chat/tavo", relay_addr))
        .header("Host", relay_addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", generate_key())
        .header("Sec-WebSocket-Protocol", &expected_subprotocol)
        .body(())?;

    let (mut client_ws, resp) = connect_async(good_req).await?;
    assert_eq!(
        resp.headers()
            .get("sec-websocket-protocol")
            .and_then(|v| v.to_str().ok()),
        Some(expected_subprotocol.as_str())
    );

    client_ws
        .send(TungsteniteMsg::Text("hola_tunnel".to_string()))
        .await?;
    let reply = client_ws
        .next()
        .await
        .ok_or_else(|| anyhow::anyhow!("missing text reply"))??;
    assert_eq!(reply, TungsteniteMsg::Text("echo:hola_tunnel".to_string()));

    let bin_payload = vec![1u8, 2, 3, 4];
    client_ws
        .send(TungsteniteMsg::Binary(bin_payload.clone()))
        .await?;
    let bin_reply = client_ws
        .next()
        .await
        .ok_or_else(|| anyhow::anyhow!("missing binary reply"))??;
    assert_eq!(bin_reply, TungsteniteMsg::Binary(bin_payload));

    let _ = client_ws.close(None).await;
    tunnel_handle.abort();
    Ok(())
}
