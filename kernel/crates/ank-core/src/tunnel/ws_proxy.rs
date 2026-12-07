use crate::tunnel::client::resolve_safe_local_url;
use crate::tunnel::protocol::{
    TunnelFrame, TunnelWsPayload, MAX_CONCURRENT_WS_STREAMS_PER_TUNNEL, MAX_WS_PAYLOAD_BYTES,
    WS_HANDSHAKE_TIMEOUT_SECS, WS_STREAM_QUEUE_CAPACITY,
};
use futures::{SinkExt, StreamExt};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, RwLock};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        self,
        handshake::client::{generate_key, Request},
        protocol::CloseFrame,
        Message,
    },
};
use tracing::warn;
use uuid::Uuid;

pub type LocalWsStreams = Arc<RwLock<HashMap<Uuid, mpsc::Sender<TunnelFrame>>>>;

fn is_disallowed_ws_forward_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host"
            | "connection"
            | "upgrade"
            | "content-length"
            | "transfer-encoding"
            | "keep-alive"
            | "sec-websocket-key"
            | "sec-websocket-version"
            | "sec-websocket-extensions"
            | "sec-websocket-protocol"
            | "sec-websocket-accept"
    )
}

pub(crate) fn build_local_ws_request(
    local_base_url: &str,
    rel_path: &str,
    headers: &HashMap<String, String>,
    subprotocols: &[String],
) -> Result<Request, (u16, String)> {
    let target_http =
        resolve_safe_local_url(local_base_url, rel_path).map_err(|reason| (400u16, reason))?;

    let ws_scheme = match target_http.scheme() {
        "https" | "wss" => "wss",
        _ => "ws",
    };

    let host = target_http
        .host_str()
        .ok_or_else(|| (400u16, "Missing host in local URL".to_string()))?;
    let host_header = match target_http.port() {
        Some(port) => format!("{}:{}", host, port),
        None => host.to_string(),
    };

    let path_and_query = match target_http.query() {
        Some(q) if !q.is_empty() => format!("{}?{}", target_http.path(), q),
        _ => target_http.path().to_string(),
    };
    let ws_uri = format!("{}://{}{}", ws_scheme, host_header, path_and_query);

    let mut builder = Request::builder()
        .uri(&ws_uri)
        .header("Host", &host_header)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", generate_key());

    for (k, v) in headers {
        if !is_disallowed_ws_forward_header(k) {
            builder = builder.header(k.as_str(), v.as_str());
        }
    }

    if !subprotocols.is_empty() {
        builder = builder.header("Sec-WebSocket-Protocol", subprotocols.join(", "));
    }

    builder
        .body(())
        .map_err(|e| (400u16, format!("Invalid local WS request: {}", e)))
}

async fn send_tunnel_frame(tunnel_tx: &mpsc::Sender<Message>, frame: &TunnelFrame) -> bool {
    let Ok(bytes) = serde_json::to_vec(frame) else {
        return false;
    };
    tunnel_tx.send(Message::Binary(bytes)).await.is_ok()
}

pub fn spawn_local_ws_stream(
    stream_id: Uuid,
    path: String,
    headers: HashMap<String, String>,
    subprotocols: Vec<String>,
    local_base_url: String,
    tunnel_tx: mpsc::Sender<Message>,
    streams: LocalWsStreams,
) {
    tokio::spawn(async move {
        {
            let guard = streams.read().await;
            if guard.len() >= MAX_CONCURRENT_WS_STREAMS_PER_TUNNEL {
                let rejected = TunnelFrame::WsRejected {
                    stream_id,
                    status: 503,
                    body: Some(b"Too many concurrent local WS streams".to_vec()),
                };
                let _ = send_tunnel_frame(&tunnel_tx, &rejected).await;
                return;
            }
        }

        let req = match build_local_ws_request(&local_base_url, &path, &headers, &subprotocols) {
            Ok(r) => r,
            Err((status, reason)) => {
                warn!("TunnelClient rejected local WS '{}': {}", path, reason);
                let rejected = TunnelFrame::WsRejected {
                    stream_id,
                    status,
                    body: Some(reason.into_bytes()),
                };
                let _ = send_tunnel_frame(&tunnel_tx, &rejected).await;
                return;
            }
        };

        let connect_res = tokio::time::timeout(
            Duration::from_secs(WS_HANDSHAKE_TIMEOUT_SECS),
            connect_async(req),
        )
        .await;

        let (ws_stream, response) = match connect_res {
            Ok(Ok(pair)) => pair,
            Ok(Err(tungstenite::Error::Http(resp))) => {
                let status = resp.status().as_u16();
                let body = resp.into_body();
                let rejected = TunnelFrame::WsRejected {
                    stream_id,
                    status,
                    body,
                };
                let _ = send_tunnel_frame(&tunnel_tx, &rejected).await;
                return;
            }
            Ok(Err(e)) => {
                let rejected = TunnelFrame::WsRejected {
                    stream_id,
                    status: 502,
                    body: Some(format!("Local WS connect failed: {}", e).into_bytes()),
                };
                let _ = send_tunnel_frame(&tunnel_tx, &rejected).await;
                return;
            }
            Err(_) => {
                let rejected = TunnelFrame::WsRejected {
                    stream_id,
                    status: 504,
                    body: Some(b"Local WS handshake timed out".to_vec()),
                };
                let _ = send_tunnel_frame(&tunnel_tx, &rejected).await;
                return;
            }
        };

        let selected_protocol = response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (from_relay_tx, mut from_relay_rx) =
            mpsc::channel::<TunnelFrame>(WS_STREAM_QUEUE_CAPACITY);
        {
            let mut guard = streams.write().await;
            guard.insert(stream_id, from_relay_tx);
        }

        let accepted = TunnelFrame::WsAccepted {
            stream_id,
            selected_protocol,
        };
        if !send_tunnel_frame(&tunnel_tx, &accepted).await {
            let mut guard = streams.write().await;
            guard.remove(&stream_id);
            return;
        }

        let (mut local_tx, mut local_rx) = ws_stream.split();

        let writer_task = tokio::spawn(async move {
            while let Some(frame) = from_relay_rx.recv().await {
                match frame {
                    TunnelFrame::WsData { payload, .. } => {
                        let msg = match payload {
                            TunnelWsPayload::Text(t) => Message::Text(t),
                            TunnelWsPayload::Binary(b) => Message::Binary(b),
                        };
                        if local_tx.send(msg).await.is_err() {
                            break;
                        }
                    }
                    TunnelFrame::WsClose { code, reason, .. } => {
                        let cf = code.map(|c| CloseFrame {
                            code: c.into(),
                            reason: Cow::Owned(reason.unwrap_or_default()),
                        });
                        let _ = local_tx.send(Message::Close(cf)).await;
                        break;
                    }
                    _ => {}
                }
            }
        });

        let mut close_code: Option<u16> = None;
        let mut close_reason: Option<String> = None;

        while let Some(msg_res) = local_rx.next().await {
            match msg_res {
                Ok(Message::Text(text)) => {
                    if text.len() > MAX_WS_PAYLOAD_BYTES {
                        close_code = Some(1009);
                        close_reason = Some("Local WS text payload exceeded limit".to_string());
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
                        close_code = Some(1009);
                        close_reason = Some("Local WS binary payload exceeded limit".to_string());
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
                        close_code = Some(u16::from(cf.code));
                        close_reason = Some(cf.reason.into_owned());
                    }
                    break;
                }
                Ok(Message::Frame(_)) => {}
                Err(_) => break,
            }
        }

        {
            let mut guard = streams.write().await;
            guard.remove(&stream_id);
        }

        let close_frame = TunnelFrame::WsClose {
            stream_id,
            code: close_code,
            reason: close_reason,
        };
        let _ = send_tunnel_frame(&tunnel_tx, &close_frame).await;

        writer_task.abort();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_local_ws_request_blocks_ssrf_and_preserves_subprotocols() {
        let err = build_local_ws_request(
            "http://127.0.0.1:8090",
            "//evil.example/steal",
            &HashMap::new(),
            &[],
        );
        assert!(matches!(err, Err((400, _))));

        let ok = build_local_ws_request(
            "http://127.0.0.1:8090",
            "/ws/chat/tavo?lang=es",
            &HashMap::from([("x-custom".to_string(), "v".to_string())]),
            &["session-key.secret123".to_string()],
        );
        assert!(ok.is_ok());
        if let Ok(req) = ok {
            assert_eq!(
                req.uri().to_string(),
                "ws://127.0.0.1:8090/ws/chat/tavo?lang=es"
            );
            assert_eq!(
                req.headers()
                    .get("sec-websocket-protocol")
                    .and_then(|v| v.to_str().ok()),
                Some("session-key.secret123")
            );
        }
    }
}
