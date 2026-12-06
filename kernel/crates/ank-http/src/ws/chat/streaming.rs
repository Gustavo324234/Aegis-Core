use crate::state::AppState;
use ank_core::agents::orchestrator::AgentOrchestrator;
use axum::extract::ws::{Message, WebSocket};
use futures::StreamExt;
use regex::Regex;
use serde_json::json;
use std::sync::LazyLock;
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tracing::warn;

#[allow(clippy::expect_used)]
static MUSIC_PLAY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[MUSIC_PLAY:(spotify|youtube):([A-Za-z0-9_:%-]{5,50})\]")
        .unwrap_or_else(|_| panic!("FATAL: music play regex is invalid"))
});

#[allow(clippy::expect_used)]
static MUSIC_CTRL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[(MUSIC_PAUSE|MUSIC_RESUME|MUSIC_STOP|MUSIC_VOLUME:(\d{1,3}))\]")
        .unwrap_or_else(|_| panic!("FATAL: music control regex is invalid"))
});

pub(super) async fn stream_task_events(
    socket: &mut WebSocket,
    pid: &str,
    state: &AppState,
    agent_event_rx: &mut tokio::sync::broadcast::Receiver<ank_core::agents::event::AgentEvent>,
    tenant_id: &str,
) {
    let receiver = {
        let mut broker = state.event_broker.write().await;
        let sender = broker.entry(pid.to_string()).or_insert_with(|| {
            let (tx, _) = tokio::sync::broadcast::channel(2048);
            tx
        });
        sender.subscribe()
    };
    stream_with_receiver(
        socket,
        receiver,
        agent_event_rx,
        tenant_id,
        &state.agent_orchestrator,
    )
    .await;
    state.event_broker.write().await.remove(pid);
}

pub(super) async fn stream_with_receiver(
    socket: &mut WebSocket,
    receiver: tokio::sync::broadcast::Receiver<ank_proto::v1::TaskEvent>,
    agent_event_rx: &mut tokio::sync::broadcast::Receiver<ank_core::agents::event::AgentEvent>,
    tenant_id: &str,
    orchestrator: &AgentOrchestrator,
) -> String {
    let mut full_output = String::new();
    let mut stream = BroadcastStream::new(receiver);

    loop {
        let proto_event = tokio::select! {
            task_next = stream.next() => match task_next {
                Some(Ok(ev)) => ev,
                // None (stream closed) or Err (broadcast lag): end streaming,
                // same semantics as the old `while let Some(Ok(_))`.
                _ => break,
            },
            // CORE-FIX (C): keep forwarding AgentEvents (SupervisorQuestion, tree
            // updates, …) WHILE a chat turn streams. Before this, agent events were
            // only drained by the idle select! in handle_chat, so a supervisor that
            // asked mid-turn stayed invisible until the turn ended — and if the turn
            // died (429 / empty output), the question was never surfaced to the user.
            agent_ev = agent_event_rx.recv() => {
                match agent_ev {
                    Ok(event) => {
                        // CORE-FIX (security): filter by tenant — global broadcast.
                        if orchestrator
                            .agent_event_belongs_to_tenant(&event, tenant_id)
                            .await
                        {
                            if let Ok(data) = serde_json::to_value(&event) {
                                let frame = json!({ "event": "agent_event", "data": data });
                                let _ = socket.send(Message::Text(frame.to_string())).await;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!(
                            "[ChatWS] tenant={} agent_event_rx lagged by {} during stream",
                            tenant_id, n
                        );
                    }
                    Err(_) => {}
                }
                continue;
            }
        };
        if let Some(ref payload) = proto_event.payload {
            if let ank_proto::v1::task_event::Payload::Output(ref text) = payload {
                // CORE-FIX (A2): meta-tokens emitted by the HAL — never reach the user.
                if text.starts_with("__TOOL_CALL__") {
                    continue;
                }
                if let Some(json_str) = text.strip_prefix("__MODEL_SELECTED__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "model_selected", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                // CORE-FIX (A3): VCM / build-time warnings forwarded as a non-blocking event.
                if let Some(json_str) = text.strip_prefix("__WARNING__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "warning", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                if let Some(json_str) = text.strip_prefix("__PROGRESS__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "tool_progress", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                if let Some(json_str) = text.strip_prefix("__MODEL_ERROR__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "error", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                if let Some(caps) = MUSIC_PLAY_RE.captures(text) {
                    let provider = caps[1].to_string();
                    let track_id = caps[2].to_string();

                    let data = if provider == "spotify" {
                        json!({
                            "provider": provider,
                            "track_uri": track_id,
                            "track_id": track_id
                        })
                    } else {
                        json!({
                            "provider": provider,
                            "video_id": track_id
                        })
                    };

                    let _ = socket
                        .send(Message::Text(
                            json!({
                                "event": "music_play",
                                "data": data
                            })
                            .to_string(),
                        ))
                        .await;
                    continue;
                }
                if let Some(caps) = MUSIC_CTRL_RE.captures(text) {
                    let tag = &caps[1];
                    let (action, value) = if tag.starts_with("MUSIC_VOLUME:") {
                        ("volume", caps.get(2).map(|m| m.as_str()).unwrap_or("70"))
                    } else {
                        (
                            match tag {
                                "MUSIC_PAUSE" => "pause",
                                "MUSIC_RESUME" => "resume",
                                "MUSIC_STOP" => "stop",
                                _ => "unknown",
                            },
                            "",
                        )
                    };
                    let _ = socket
                        .send(Message::Text(
                            json!({
                                "event": "music_control",
                                "data": { "action": action, "value": value }
                            })
                            .to_string(),
                        ))
                        .await;
                    continue;
                }
            }

            let data = match payload {
                ank_proto::v1::task_event::Payload::Thought(t) => {
                    json!({ "pid": proto_event.pid, "thought": t })
                }
                ank_proto::v1::task_event::Payload::Output(o) => {
                    full_output.push_str(o);
                    json!({ "pid": proto_event.pid, "output": o })
                }
                ank_proto::v1::task_event::Payload::StatusUpdate(s) => {
                    let state_str = match s.state {
                        0 => "STATE_NEW",
                        1 => "STATE_READY",
                        2 => "STATE_RUNNING",
                        3 => "STATE_WAITING_SYSCALL",
                        4 => "STATE_COMPLETED",
                        5 => "STATE_FAILED",
                        _ => "UNKNOWN",
                    };
                    json!({ "pid": proto_event.pid, "status_update": { "state": state_str } })
                }
                ank_proto::v1::task_event::Payload::Error(e) => {
                    json!({ "pid": proto_event.pid, "error": e })
                }
                ank_proto::v1::task_event::Payload::Syscall(s) => {
                    json!({ "pid": proto_event.pid, "syscall": s.name })
                }
            };

            let _ = socket
                .send(Message::Text(
                    json!({ "event": "kernel_event", "data": data }).to_string(),
                ))
                .await;

            if let ank_proto::v1::task_event::Payload::StatusUpdate(ref s) = payload {
                if s.state == 4 || s.state == 5 {
                    break;
                }
            }
        }
    }
    full_output
}
