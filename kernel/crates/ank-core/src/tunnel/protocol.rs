use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub const MAX_CONCURRENT_WS_STREAMS_PER_TUNNEL: usize = 32;
pub const WS_STREAM_QUEUE_CAPACITY: usize = 128;
pub const MAX_WS_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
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

/// Derives the public `/u/<identity>` URL from `relay_url` or an explicit `public_override`
/// (`AEGIS_CONNECT_PUBLIC_URL` or `aegis_connect.json::public_url`) without hardcoding domains.
/// CORE-467: `identity` es el `node_id` global si existe; si no, el tenant local.
pub fn derive_public_tunnel_url(
    relay_url: &str,
    identity: &str,
    public_override: Option<&str>,
) -> Option<String> {
    let clean_tenant = identity.trim().trim_matches('/');
    if clean_tenant.is_empty() {
        return None;
    }

    if let Some(override_raw) = public_override.map(str::trim).filter(|s| !s.is_empty()) {
        let base = override_raw.trim_end_matches('/');
        let suffix = format!("/u/{}", clean_tenant);
        if base.ends_with(&suffix) {
            return Some(base.to_string());
        }
        return Some(format!("{}{}", base, suffix));
    }

    let parsed = reqwest::Url::parse(relay_url.trim()).ok()?;
    let http_scheme = match parsed.scheme() {
        "wss" | "https" => "https",
        "ws" | "http" => "http",
        _ => return None,
    };

    let host = parsed.host_str()?;
    let formatted_host = if host.contains(':') && !host.starts_with('[') {
        format!("[{}]", host)
    } else {
        host.to_string()
    };

    let authority = match parsed.port() {
        Some(port) => format!("{}:{}", formatted_host, port),
        None => formatted_host,
    };

    Some(format!(
        "{}://{}/u/{}",
        http_scheme, authority, clean_tenant
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_derive_public_tunnel_url_dynamic_and_override() {
        assert_eq!(
            derive_public_tunnel_url("wss://connect.orioncrea.com/ws/connect", "tavo", None)
                .as_deref(),
            Some("https://connect.orioncrea.com/u/tavo")
        );
        assert_eq!(
            derive_public_tunnel_url("wss://relay.example.com:8443/ws/connect", "alice", None)
                .as_deref(),
            Some("https://relay.example.com:8443/u/alice")
        );
        assert_eq!(
            derive_public_tunnel_url("ws://127.0.0.1:8083/ws/connect", "root", None).as_deref(),
            Some("http://127.0.0.1:8083/u/root")
        );
        assert_eq!(
            derive_public_tunnel_url(
                "ws://127.0.0.1:8083/ws/connect",
                "tavo",
                Some("https://my-node.example.org/"),
            )
            .as_deref(),
            Some("https://my-node.example.org/u/tavo")
        );
        assert_eq!(
            derive_public_tunnel_url(
                "ws://127.0.0.1:8083/ws/connect",
                "tavo",
                Some("https://my-node.example.org/u/tavo"),
            )
            .as_deref(),
            Some("https://my-node.example.org/u/tavo")
        );
        assert_eq!(
            derive_public_tunnel_url(
                "wss://connect.orioncrea.com/ws/connect",
                "nd_7f3a9c2b",
                None,
            )
            .as_deref(),
            Some("https://connect.orioncrea.com/u/nd_7f3a9c2b")
        );
        assert_eq!(derive_public_tunnel_url("not-a-url", "tavo", None), None);
    }
}
