use crate::protocol::{
    is_ws_handshake_header, TunnelFrame, TunnelWsPayload, MAX_CONCURRENT_WS_STREAMS_PER_TUNNEL,
    MAX_WS_FRAME_BYTES, MAX_WS_PAYLOAD_BYTES, WS_HANDSHAKE_TIMEOUT_SECS, WS_STREAM_QUEUE_CAPACITY,
};
use crate::RelayState;
use axum::{
    extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use futures::{SinkExt, StreamExt};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tracing::warn;
use uuid::Uuid;

pub struct PendingWsOpen {
    pub connection_id: Uuid,
    pub tx: oneshot::Sender<TunnelFrame>,
}

pub struct ActiveWsStream {
    pub connection_id: Uuid,
    pub tx: mpsc::Sender<TunnelFrame>,
}

fn extract_subprotocols(headers: &HeaderMap) -> Vec<String> {
    let mut out = Vec::new();
    for val in headers.get_all("sec-websocket-protocol") {
        if let Ok(raw) = val.to_str() {
            for item in raw.split(',') {
                let trimmed = item.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
        }
    }
    out
}

fn collect_forwarded_headers(headers: &HeaderMap) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (k, v) in headers.iter() {
        if !is_ws_handshake_header(k.as_str()) {
            if let Ok(val) = v.to_str() {
                map.insert(k.to_string(), val.to_string());
            }
        }
    }
    map
}

pub async fn handle_ws_proxy(
    ws: WebSocketUpgrade,
    state: Arc<RelayState>,
    connection_id: Uuid,
    tunnel_tx: mpsc::Sender<Message>,
    path: String,
    headers: &HeaderMap,
) -> Response {
    {
        let streams = state.ws_streams.read().await;
        let active_count = streams
            .values()
            .filter(|s| s.connection_id == connection_id)
            .count();
        if active_count >= MAX_CONCURRENT_WS_STREAMS_PER_TUNNEL {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "Too many concurrent WebSocket streams for this tunnel",
            )
                .into_response();
        }
    }

    let stream_id = Uuid::new_v4();
    let subprotocols = extract_subprotocols(headers);
    let forwarded_headers = collect_forwarded_headers(headers);

    let open_frame = TunnelFrame::WsOpen {
        stream_id,
        path,
        headers: forwarded_headers,
        subprotocols,
    };

    let open_bytes = match serde_json::to_vec(&open_frame) {
        Ok(b) => b,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to serialize WebSocket open frame",
            )
                .into_response()
        }
    };

    let (open_tx, open_rx) = oneshot::channel::<TunnelFrame>();
    {
        let mut pending = state.pending_ws_opens.write().await;
        pending.insert(
            stream_id,
            PendingWsOpen {
                connection_id,
                tx: open_tx,
            },
        );
    }

    if tokio::time::timeout(
        Duration::from_secs(5),
        tunnel_tx.send(Message::Binary(open_bytes)),
    )
    .await
    .map(|r| r.is_err())
    .unwrap_or(true)
    {
        let mut pending = state.pending_ws_opens.write().await;
        pending.remove(&stream_id);
        return (
            StatusCode::BAD_GATEWAY,
            "Tunnel connection congested or lost",
        )
            .into_response();
    }

    match tokio::time::timeout(Duration::from_secs(WS_HANDSHAKE_TIMEOUT_SECS), open_rx).await {
        Ok(Ok(TunnelFrame::WsAccepted {
            selected_protocol, ..
        })) => {
            let (stream_tx, stream_rx) = mpsc::channel::<TunnelFrame>(WS_STREAM_QUEUE_CAPACITY);
            {
                let mut streams = state.ws_streams.write().await;
                streams.insert(
                    stream_id,
                    ActiveWsStream {
                        connection_id,
                        tx: stream_tx,
                    },
                );
            }

            let mut upgrade = ws.max_message_size(MAX_WS_FRAME_BYTES);
            if let Some(proto) = selected_protocol {
                upgrade = upgrade.protocols([proto]);
            }

            upgrade.on_upgrade(move |socket| {
                bridge_ws_stream(socket, stream_id, stream_rx, tunnel_tx, state)
            })
        }
        Ok(Ok(TunnelFrame::WsRejected { status, body, .. })) => {
            let status_code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            (status_code, body.unwrap_or_default()).into_response()
        }
        Ok(Ok(_)) => (StatusCode::BAD_GATEWAY, "Unexpected tunnel handshake frame").into_response(),
        Ok(Err(_)) => (
            StatusCode::BAD_GATEWAY,
            "Aegis instance disconnected during WebSocket handshake",
        )
            .into_response(),
        Err(_) => {
            let mut pending = state.pending_ws_opens.write().await;
            pending.remove(&stream_id);
            (
                StatusCode::GATEWAY_TIMEOUT,
                "Aegis instance WebSocket handshake timed out",
            )
                .into_response()
        }
    }
}

async fn send_tunnel_frame(tunnel_tx: &mpsc::Sender<Message>, frame: &TunnelFrame) -> bool {
    let Ok(bytes) = serde_json::to_vec(frame) else {
        return false;
    };
    tunnel_tx.send(Message::Binary(bytes)).await.is_ok()
}

async fn bridge_ws_stream(
    socket: WebSocket,
    stream_id: Uuid,
    mut from_tunnel_rx: mpsc::Receiver<TunnelFrame>,
    tunnel_tx: mpsc::Sender<Message>,
    state: Arc<RelayState>,
) {
    let (mut client_tx, mut client_rx) = socket.split();

    let writer_task = tokio::spawn(async move {
        while let Some(frame) = from_tunnel_rx.recv().await {
            match frame {
                TunnelFrame::WsData { payload, .. } => {
                    let msg = match payload {
                        TunnelWsPayload::Text(t) => Message::Text(t),
                        TunnelWsPayload::Binary(b) => Message::Binary(b),
                    };
                    if client_tx.send(msg).await.is_err() {
                        break;
                    }
                }
                TunnelFrame::WsClose { code, reason, .. } => {
                    let close_frame = code.map(|c| CloseFrame {
                        code: c,
                        reason: Cow::Owned(reason.unwrap_or_default()),
                    });
                    let _ = client_tx.send(Message::Close(close_frame)).await;
                    break;
                }
                _ => {}
            }
        }
    });

    let mut close_code: Option<u16> = None;
    let mut close_reason: Option<String> = None;

    while let Some(msg_res) = client_rx.next().await {
        match msg_res {
            Ok(Message::Text(text)) => {
                if text.len() > MAX_WS_PAYLOAD_BYTES {
                    warn!(stream = %stream_id, "Client WS text payload exceeded MAX_WS_PAYLOAD_BYTES");
                    close_code = Some(1009);
                    close_reason = Some("Message too big".to_string());
                    break;
                }
                let frame = TunnelFrame::WsData {
                    stream_id,
                    payload: TunnelWsPayload::Text(text),
                };
                if !send_tunnel_frame(&tunnel_tx, &frame).await {
                    break;
                }
            }
            Ok(Message::Binary(bin)) => {
                if bin.len() > MAX_WS_PAYLOAD_BYTES {
                    warn!(stream = %stream_id, "Client WS binary payload exceeded MAX_WS_PAYLOAD_BYTES");
                    close_code = Some(1009);
                    close_reason = Some("Message too big".to_string());
                    break;
                }
                let frame = TunnelFrame::WsData {
                    stream_id,
                    payload: TunnelWsPayload::Binary(bin),
                };
                if !send_tunnel_frame(&tunnel_tx, &frame).await {
                    break;
                }
            }
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {}
            Ok(Message::Close(opt_cf)) => {
                if let Some(cf) = opt_cf {
                    close_code = Some(cf.code);
                    close_reason = Some(cf.reason.into_owned());
                }
                break;
            }
            Err(_) => break,
        }
    }

    {
        let mut streams = state.ws_streams.write().await;
        streams.remove(&stream_id);
    }

    let close_frame = TunnelFrame::WsClose {
        stream_id,
        code: close_code,
        reason: close_reason,
    };
    let _ = send_tunnel_frame(&tunnel_tx, &close_frame).await;

    writer_task.abort();
}
