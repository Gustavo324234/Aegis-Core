use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Capacidad máxima de mensajes en cola por túnel activo (evita OOM ante clientes lentos).
pub const TUNNEL_QUEUE_CAPACITY: usize = 256;
/// Tamaño máximo permitido de cuerpo HTTP proxificado (16 MiB).
pub const MAX_TUNNEL_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Tamaño máximo permitido de frame binario WS entrante (18 MiB incluyendo cabeceras JSON).
pub const MAX_WS_FRAME_BYTES: usize = 18 * 1024 * 1024;
/// Máximo de streams WebSocket multiplexados simultáneos por túnel activo.
pub const MAX_CONCURRENT_WS_STREAMS_PER_TUNNEL: usize = 32;
/// Capacidad de cola por stream WebSocket multiplexado.
pub const WS_STREAM_QUEUE_CAPACITY: usize = 128;
/// Tamaño máximo permitido de payload por mensaje WebSocket tunelizado (8 MiB).
pub const MAX_WS_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
/// Timeout máximo para completar el handshake `WsOpen` → `WsAccepted`/`WsRejected`.
pub const WS_HANDSHAKE_TIMEOUT_SECS: u64 = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TunnelWsPayload {
    Text(String),
    Binary(Vec<u8>),
}

impl TunnelWsPayload {
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Binary(b) => b.len(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TunnelFrame {
    Request {
        id: Uuid,
        method: String,
        path: String,
        headers: HashMap<String, String>,
        body: Option<Vec<u8>>,
    },
    Response {
        id: Uuid,
        status: u16,
        headers: HashMap<String, String>,
        body: Option<Vec<u8>>,
    },
    WsOpen {
        stream_id: Uuid,
        path: String,
        headers: HashMap<String, String>,
        subprotocols: Vec<String>,
    },
    WsAccepted {
        stream_id: Uuid,
        selected_protocol: Option<String>,
    },
    WsRejected {
        stream_id: Uuid,
        status: u16,
        body: Option<Vec<u8>>,
    },
    WsData {
        stream_id: Uuid,
        payload: TunnelWsPayload,
    },
    WsClose {
        stream_id: Uuid,
        code: Option<u16>,
        reason: Option<String>,
    },
}

pub fn is_hop_by_hop_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "host"
            | "content-length"
    )
}

pub fn is_ws_handshake_header(name: &str) -> bool {
    is_hop_by_hop_header(name)
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "sec-websocket-key"
                | "sec-websocket-version"
                | "sec-websocket-extensions"
                | "sec-websocket-protocol"
                | "sec-websocket-accept"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tunnel_frame_ws_roundtrip() -> anyhow::Result<()> {
        let stream_id = Uuid::new_v4();
        let open = TunnelFrame::WsOpen {
            stream_id,
            path: "/ws/chat/root".to_string(),
            headers: HashMap::from([("x-test".to_string(), "1".to_string())]),
            subprotocols: vec!["session-key.abc".to_string()],
        };
        let encoded = serde_json::to_vec(&open)?;
        let decoded: TunnelFrame = serde_json::from_slice(&encoded)?;
        match decoded {
            TunnelFrame::WsOpen {
                stream_id: got_id,
                path,
                subprotocols,
                ..
            } => {
                assert_eq!(got_id, stream_id);
                assert_eq!(path, "/ws/chat/root");
                assert_eq!(subprotocols, vec!["session-key.abc".to_string()]);
            }
            _ => anyhow::bail!("expected WsOpen frame"),
        }

        let data = TunnelFrame::WsData {
            stream_id,
            payload: TunnelWsPayload::Text("hola".to_string()),
        };
        let encoded_data = serde_json::to_vec(&data)?;
        let decoded_data: TunnelFrame = serde_json::from_slice(&encoded_data)?;
        match decoded_data {
            TunnelFrame::WsData { payload, .. } => {
                assert_eq!(payload.byte_len(), 4);
            }
            _ => anyhow::bail!("expected WsData frame"),
        }
        Ok(())
    }
}
