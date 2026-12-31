use crate::{citadel::authenticate_ws_upgrade, state::AppState};
use ank_core::browser::{BrowserStreamEvent, ControlMode};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    http::HeaderMap,
    response::Response,
    routing::get,
    Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn router() -> Router<AppState> {
    Router::new().route("/:tenant_id", get(ws_browser_handler))
}

#[derive(Deserialize)]
#[serde(tag = "action")]
enum BrowserWsCommand {
    #[serde(rename = "take_control")]
    TakeControl,
    #[serde(rename = "release_control")]
    ReleaseControl,
    #[serde(rename = "navigate")]
    Navigate { url: String },
    #[serde(rename = "new_tab")]
    NewTab {
        #[serde(default)]
        url: Option<String>,
    },
    #[serde(rename = "close_tab")]
    CloseTab { tab_id: String },
    #[serde(rename = "switch_tab")]
    SwitchTab { tab_id: String },
    #[serde(rename = "mouse_event")]
    MouseEvent { params: Value },
    #[serde(rename = "key_event")]
    KeyEvent { params: Value },
    #[serde(rename = "scroll_event")]
    ScrollEvent { params: Value },
}

pub async fn ws_browser_handler(
    ws: WebSocketUpgrade,
    Path(tenant_id): Path<String>,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let (_session_key, protocol_header) =
        match authenticate_ws_upgrade(&state, &tenant_id, &headers, "BrowserWS").await {
            Ok(res) => res,
            Err(resp) => return resp,
        };

    let ws = if let Some(proto) = protocol_header {
        ws.protocols([proto])
    } else {
        ws
    };

    ws.on_upgrade(move |socket| handle_browser_stream(socket, tenant_id, state))
}

async fn handle_browser_stream(mut socket: WebSocket, tenant_id: String, state: AppState) {
    let mut rx = state.browser.subscribe();
    state.browser.start_screencast_if_needed(&tenant_id).await;
    state.browser.broadcast_state(&tenant_id).await;

    loop {
        tokio::select! {
            ev = rx.recv() => {
                match ev {
                    Ok(stream_ev) => {
                        let matches_tenant = match &stream_ev {
                            BrowserStreamEvent::State { tenant_id: t, .. }
                            | BrowserStreamEvent::ScreencastFrame { tenant_id: t, .. }
                            | BrowserStreamEvent::NetworkLog { tenant_id: t, .. } => t == &tenant_id,
                        };
                        if matches_tenant {
                            if let Ok(txt) = serde_json::to_string(&stream_ev) {
                                if socket.send(Message::Text(txt)).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
            ws_msg = socket.recv() => {
                let Some(Ok(msg)) = ws_msg else { break };
                let Message::Text(raw) = msg else { continue };
                let Ok(cmd) = serde_json::from_str::<BrowserWsCommand>(&raw) else {
                    continue;
                };
                match cmd {
                    BrowserWsCommand::TakeControl => {
                        state.browser.set_control_mode(&tenant_id, ControlMode::User).await;
                    }
                    BrowserWsCommand::ReleaseControl => {
                        state.browser.set_control_mode(&tenant_id, ControlMode::Agent).await;
                    }
                    BrowserWsCommand::Navigate { url } => {
                        if let Err(e) =
                            ank_core::browser::guards::validate_agent_navigation_url(&url, &[])
                        {
                            let _ = socket.send(Message::Text(json!({ "event": "browser_error", "data": e }).to_string())).await;
                            continue;
                        }
                        let res = state.browser.open_and_inspect(&tenant_id, &url, None, true).await;
                        if let Err(e) = res {
                            let _ = socket.send(Message::Text(json!({ "event": "browser_error", "data": e.to_string() }).to_string())).await;
                        }
                        state.browser.start_screencast_if_needed(&tenant_id).await;
                    }
                    BrowserWsCommand::NewTab { url } => {
                        if let Some(ref u) = url {
                            if let Err(e) =
                                ank_core::browser::guards::validate_agent_navigation_url(u, &[])
                            {
                                let _ = socket.send(Message::Text(json!({ "event": "browser_error", "data": e }).to_string())).await;
                                continue;
                            }
                        }
                        let _ = state.browser.new_tab(&tenant_id, url.as_deref()).await;
                        state.browser.start_screencast_if_needed(&tenant_id).await;
                    }
                    BrowserWsCommand::CloseTab { tab_id } => {
                        state.browser.close_tab(&tenant_id, &tab_id).await;
                    }
                    BrowserWsCommand::SwitchTab { tab_id } => {
                        state.browser.switch_tab(&tenant_id, &tab_id).await;
                    }
                    BrowserWsCommand::MouseEvent { params } => {
                        let _ = state.browser.dispatch_user_input(&tenant_id, "Input.dispatchMouseEvent", params).await;
                    }
                    BrowserWsCommand::KeyEvent { params } => {
                        let _ = state.browser.dispatch_user_input(&tenant_id, "Input.dispatchKeyEvent", params).await;
                    }
                    BrowserWsCommand::ScrollEvent { params } => {
                        let _ = state.browser.dispatch_user_input(&tenant_id, "Input.dispatchMouseEvent", params).await;
                    }
                }
            }
        }
    }
}
