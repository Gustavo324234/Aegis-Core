use crate::auth::compute_expected_hmac_hex;
use crate::protocol::TunnelFrame;
use crate::{build_router, RelayAuthConfig, RelayState};
use futures::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        handshake::client::{generate_key, Request},
        Message,
    },
};

async fn spawn_server(state: std::sync::Arc<RelayState>) -> anyhow::Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, build_router(state)).await;
    });
    Ok(addr)
}

fn tunnel_request(
    relay_addr: SocketAddr,
    local_tenant: &str,
    node_id: &str,
    token: &str,
) -> anyhow::Result<Request> {
    Ok(Request::builder()
        .uri(format!(
            "ws://{}/ws/connect?tenant={}&node_id={}",
            relay_addr, local_tenant, node_id
        ))
        .header("Host", relay_addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", generate_key())
        .header("x-citadel-tenant", local_tenant)
        .header("x-citadel-node-id", node_id)
        .header("Authorization", format!("Bearer {}", token))
        .body(())?)
}

/// Mock tunnel that echoes `<node_id>|<path>` for each proxied HTTP request.
async fn connect_mock_tunnel(
    relay_addr: SocketAddr,
    local_tenant: &str,
    node_id: &str,
    token: &str,
) -> anyhow::Result<tokio::task::JoinHandle<()>> {
    let req = tunnel_request(relay_addr, local_tenant, node_id, token)?;
    let (ws, _) = connect_async(req).await?;
    let (mut tx, mut rx) = ws.split();
    let node = node_id.to_string();
    let handle = tokio::spawn(async move {
        while let Some(Ok(Message::Binary(bytes))) = rx.next().await {
            let Ok(TunnelFrame::Request { id, path, .. }) =
                serde_json::from_slice::<TunnelFrame>(&bytes)
            else {
                continue;
            };
            let response = TunnelFrame::Response {
                id,
                status: 200,
                headers: HashMap::new(),
                body: Some(format!("{}|{}", node, path).into_bytes()),
            };
            if let Ok(encoded) = serde_json::to_vec(&response) {
                if tx.send(Message::Binary(encoded)).await.is_err() {
                    break;
                }
            }
        }
    });
    Ok(handle)
}

#[tokio::test]
async fn test_two_nodes_same_local_tenant_route_by_node_id() -> anyhow::Result<()> {
    let secret = "relay_node_id_secret";
    let state = RelayState::new(RelayAuthConfig {
        hmac_secret: Some(secret.to_string()),
        static_tokens: HashMap::new(),
        allow_dev_tokens: false,
    });
    let relay_addr = spawn_server(state).await?;

    let mac_aaa = compute_expected_hmac_hex(secret, "nd_aaa")
        .ok_or_else(|| anyhow::anyhow!("hmac failed"))?;
    let mac_bbb = compute_expected_hmac_hex(secret, "nd_bbb")
        .ok_or_else(|| anyhow::anyhow!("hmac failed"))?;
    let token_aaa = format!("orion_id_tok_live_aegis_nd_aaa_{}", mac_aaa);
    let token_bbb = format!("orion_id_tok_live_aegis_nd_bbb_{}", mac_bbb);

    // Two different nodes with the same local tenant `tavo` connect at the same time.
    let _h1 = connect_mock_tunnel(relay_addr, "tavo", "nd_aaa", &token_aaa).await?;
    let _h2 = connect_mock_tunnel(relay_addr, "tavo", "nd_bbb", &token_bbb).await?;
    tokio::time::sleep(Duration::from_millis(80)).await;

    let client = reqwest::Client::builder().no_proxy().build()?;

    // Both `/u/<node_id>` and `/u/<node_id>/` resolve to the right node.
    let aaa = client
        .get(format!("http://{}/u/nd_aaa/", relay_addr))
        .send()
        .await?;
    assert_eq!(aaa.status(), 200);
    assert_eq!(aaa.text().await?, "nd_aaa|/");

    let bbb = client
        .get(format!("http://{}/u/nd_bbb", relay_addr))
        .send()
        .await?;
    assert_eq!(bbb.status(), 200);
    assert_eq!(bbb.text().await?, "nd_bbb|/");

    let bbb_path = client
        .get(format!("http://{}/u/nd_bbb/health", relay_addr))
        .send()
        .await?;
    assert_eq!(bbb_path.text().await?, "nd_bbb|/health");

    // A token bound to nd_aaa cannot register as nd_bbb.
    let wrong = tunnel_request(relay_addr, "tavo", "nd_bbb", &token_aaa)?;
    assert!(connect_async(wrong).await.is_err());

    // OAuth bounce state `<node_id>.<nonce>` routes to nd_bbb even though local tenant is tavo.
    let bounce = client
        .get(format!(
            "http://{}/oauth/callback/google?code=abc&state=nd_bbb.nonce123456",
            relay_addr
        ))
        .send()
        .await?;
    assert_eq!(bounce.status(), 200);
    let bounce_body = bounce.text().await?;
    assert!(bounce_body
        .starts_with("nd_bbb|/api/oauth/google/callback?code=abc&state=nd_bbb.nonce123456"));

    Ok(())
}

#[tokio::test]
async fn test_legacy_tunnel_without_node_id_still_works() -> anyhow::Result<()> {
    let secret = "relay_legacy_secret";
    let state = RelayState::new(RelayAuthConfig {
        hmac_secret: Some(secret.to_string()),
        static_tokens: HashMap::new(),
        allow_dev_tokens: false,
    });
    let relay_addr = spawn_server(state).await?;
    let mac =
        compute_expected_hmac_hex(secret, "tavo").ok_or_else(|| anyhow::anyhow!("hmac failed"))?;
    let token = format!("orion_id_tok_live_aegis_tavo_{}", mac);

    let req = Request::builder()
        .uri(format!("ws://{}/ws/connect?tenant=tavo", relay_addr))
        .header("Host", relay_addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", generate_key())
        .header("x-citadel-tenant", "tavo")
        .header("Authorization", format!("Bearer {}", token))
        .body(())?;
    let (ws, _) = connect_async(req).await?;
    let (mut tx, mut rx) = ws.split();
    tokio::spawn(async move {
        while let Some(Ok(Message::Binary(bytes))) = rx.next().await {
            if let Ok(TunnelFrame::Request { id, path, .. }) =
                serde_json::from_slice::<TunnelFrame>(&bytes)
            {
                let response = TunnelFrame::Response {
                    id,
                    status: 200,
                    headers: HashMap::new(),
                    body: Some(format!("legacy|{}", path).into_bytes()),
                };
                if let Ok(encoded) = serde_json::to_vec(&response) {
                    let _ = tx.send(Message::Binary(encoded)).await;
                }
            }
        }
    });
    tokio::time::sleep(Duration::from_millis(80)).await;

    let client = reqwest::Client::builder().no_proxy().build()?;
    let res = client
        .get(format!("http://{}/u/tavo/health", relay_addr))
        .send()
        .await?;
    assert_eq!(res.status(), 200);
    assert_eq!(res.text().await?, "legacy|/health");
    Ok(())
}
