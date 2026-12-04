use anyhow::{anyhow, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, oneshot, Mutex};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone)]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
    pub session_id: Option<String>,
}

/// Lightweight async Chrome DevTools Protocol (CDP) JSON-RPC client over `tokio-tungstenite`.
pub struct CdpClient {
    next_id: AtomicI64,
    tx_out: tokio::sync::mpsc::Sender<String>,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value>>>>>,
    events_tx: broadcast::Sender<CdpEvent>,
}

impl CdpClient {
    pub async fn connect(ws_url: &str) -> Result<Arc<Self>> {
        let (ws_stream, _) = connect_async(ws_url)
            .await
            .map_err(|e| anyhow!("CDP WebSocket connect failed ({}): {}", ws_url, e))?;
        let (mut write, mut read) = ws_stream.split();

        let (tx_out, mut rx_out) = tokio::sync::mpsc::channel::<String>(128);
        let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (events_tx, _) = broadcast::channel::<CdpEvent>(256);

        let pending_reader = Arc::clone(&pending);
        let events_reader = events_tx.clone();

        tokio::spawn(async move {
            while let Some(msg_res) = read.next().await {
                let Ok(msg) = msg_res else { break };
                let Message::Text(text) = msg else { continue };
                let Ok(val) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                if let Some(id) = val.get("id").and_then(|v| v.as_i64()) {
                    let sender = pending_reader.lock().await.remove(&id);
                    if let Some(tx) = sender {
                        if let Some(err) = val.get("error") {
                            let _ = tx.send(Err(anyhow!("CDP error: {}", err)));
                        } else {
                            let result = val.get("result").cloned().unwrap_or(Value::Null);
                            let _ = tx.send(Ok(result));
                        }
                    }
                } else if let Some(method) = val.get("method").and_then(|v| v.as_str()) {
                    let params = val.get("params").cloned().unwrap_or(Value::Null);
                    let session_id = val
                        .get("sessionId")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let _ = events_reader.send(CdpEvent {
                        method: method.to_string(),
                        params,
                        session_id,
                    });
                }
            }
        });

        tokio::spawn(async move {
            while let Some(payload) = rx_out.recv().await {
                if write.send(Message::Text(payload)).await.is_err() {
                    break;
                }
            }
        });

        Ok(Arc::new(Self {
            next_id: AtomicI64::new(1),
            tx_out,
            pending,
            events_tx,
        }))
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<CdpEvent> {
        self.events_tx.subscribe()
    }

    pub async fn call(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        if let Some(sid) = session_id {
            msg["sessionId"] = Value::String(sid.to_string());
        }
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        self.tx_out
            .send(msg.to_string())
            .await
            .map_err(|_| anyhow!("CDP outbound channel closed"))?;
        tokio::time::timeout(std::time::Duration::from_secs(20), rx)
            .await
            .map_err(|_| anyhow!("CDP call '{}' timed out", method))?
            .map_err(|_| anyhow!("CDP response dropped for '{}'", method))?
    }

    pub async fn create_and_attach_tab(&self, url: &str) -> Result<(String, String)> {
        let created = self
            .call(None, "Target.createTarget", json!({ "url": url }))
            .await?;
        let target_id = created
            .get("targetId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("CDP Target.createTarget returned no targetId"))?
            .to_string();
        let attached = self
            .call(
                None,
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
            )
            .await?;
        let session_id = attached
            .get("sessionId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("CDP Target.attachToTarget returned no sessionId"))?
            .to_string();

        let _ = self.call(Some(&session_id), "Page.enable", json!({})).await;
        let _ = self
            .call(Some(&session_id), "Runtime.enable", json!({}))
            .await;
        let _ = self
            .call(Some(&session_id), "Network.enable", json!({}))
            .await;
        Ok((target_id, session_id))
    }
}
