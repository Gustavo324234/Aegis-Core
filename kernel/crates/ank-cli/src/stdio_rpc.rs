//! Minimal newline-delimited JSON-RPC 2.0 stdio adapter backed by the
//! stateless OpenAI-compatible `/v1` inference gateway.

use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_err(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

pub(crate) fn handle_local_method(req: &Value) -> Option<Value> {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    match method {
        "initialize" => Some(jsonrpc_ok(
            id,
            json!({
                "name": "aegis-stdio-rpc",
                "version": env!("CARGO_PKG_VERSION"),
                "capabilities": {
                    "models_list": true,
                    "chat_completions": true,
                }
            }),
        )),
        "ping" => Some(jsonrpc_ok(id, json!({ "pong": true }))),
        _ => None,
    }
}

pub(crate) fn run_stdio_rpc(base_url: &str, virtual_key: Option<&str>) -> anyhow::Result<()> {
    let trimmed_base = base_url.trim_end_matches('/');
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();

    for line_res in stdin.lock().lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                writeln!(
                    stdout,
                    "{}",
                    jsonrpc_err(Value::Null, -32700, "Parse error")
                )?;
                stdout.flush()?;
                continue;
            }
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let resp = if let Some(local) = handle_local_method(&req) {
            local
        } else {
            let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
            match method {
                "models/list" => {
                    let mut rb = client.get(format!("{trimmed_base}/v1/models"));
                    if let Some(k) = virtual_key.filter(|s| !s.trim().is_empty()) {
                        rb = rb.bearer_auth(k.trim());
                    }
                    match rb.send().and_then(|r| r.json::<Value>()) {
                        Ok(body) => jsonrpc_ok(id, body),
                        Err(e) => {
                            jsonrpc_err(id, -32001, &format!("Upstream /v1/models failed: {e}"))
                        }
                    }
                }
                "chat/completions" => {
                    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
                    let mut rb = client
                        .post(format!("{trimmed_base}/v1/chat/completions"))
                        .json(&params);
                    if let Some(k) = virtual_key.filter(|s| !s.trim().is_empty()) {
                        rb = rb.bearer_auth(k.trim());
                    }
                    match rb.send().and_then(|r| r.json::<Value>()) {
                        Ok(body) => jsonrpc_ok(id, body),
                        Err(e) => jsonrpc_err(
                            id,
                            -32002,
                            &format!("Upstream /v1/chat/completions failed: {e}"),
                        ),
                    }
                }
                _ => jsonrpc_err(id, -32601, "Method not found"),
            }
        };
        writeln!(stdout, "{resp}")?;
        stdout.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_and_ping_return_jsonrpc_responses() {
        let init_req = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" });
        let init_resp = handle_local_method(&init_req).expect("initialize handled");
        assert_eq!(init_resp["jsonrpc"], "2.0");
        assert_eq!(init_resp["id"], 1);
        assert_eq!(init_resp["result"]["name"], "aegis-stdio-rpc");

        let ping_req = json!({ "jsonrpc": "2.0", "id": "p2", "method": "ping" });
        let ping_resp = handle_local_method(&ping_req).expect("ping handled");
        assert_eq!(ping_resp["id"], "p2");
        assert_eq!(ping_resp["result"]["pong"], true);

        let unknown = json!({ "jsonrpc": "2.0", "id": 3, "method": "models/list" });
        assert!(handle_local_method(&unknown).is_none());
    }
}
