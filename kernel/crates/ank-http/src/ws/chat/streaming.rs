use crate::state::AppState;
use ank_core::agents::orchestrator::AgentOrchestrator;
use ank_core::scheduler::SchedulerEvent;
use axum::extract::ws::{Message, WebSocket};
use futures::StreamExt;
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::sync::LazyLock;
use tokio::sync::{broadcast, mpsc};
use tokio_stream::wrappers::BroadcastStream;
use tracing::warn;

#[derive(Debug, Default)]
pub(super) struct StreamOutcome {
    pub full_output: String,
    pub cancelled: bool,
    pub redirect_prompt: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StreamControlMsg {
    action: String,
    #[serde(default)]
    prompt: Option<String>,
}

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
    let _ = stream_with_receiver(
        socket,
        pid,
        &state.scheduler_tx,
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
    pid: &str,
    scheduler_tx: &mpsc::Sender<SchedulerEvent>,
    receiver: tokio::sync::broadcast::Receiver<ank_proto::v1::TaskEvent>,
    agent_event_rx: &mut tokio::sync::broadcast::Receiver<ank_core::agents::event::AgentEvent>,
    tenant_id: &str,
    orchestrator: &AgentOrchestrator,
) -> StreamOutcome {
    let mut outcome = StreamOutcome::default();
    let mut stream = BroadcastStream::new(receiver);
    let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(30));
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        let proto_event = tokio::select! {
            task_next = stream.next() => match task_next {
                Some(Ok(ev)) => ev,
                // None (stream closed) or Err (broadcast lag): end streaming,
                // same semantics as the old `while let Some(Ok(_))`.
                _ => break,
            },
            // Keepalive ping during long-running generations so reverse proxies
            // do not drop active WebSocket streams at ~60s idle thresholds.
            _ = ping_interval.tick() => {
                if socket.send(Message::Ping(vec![])).await.is_err() {
                    let _ = scheduler_tx.try_send(SchedulerEvent::TerminateProcess(pid.to_string()));
                    outcome.cancelled = true;
                    break;
                }
                continue;
            }
            // Listen for user stop / hot-redirect control frames while streaming.
            ws_next = socket.recv() => {
                match ws_next {
                    Some(Ok(Message::Pong(_))) => continue,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                        let _ = scheduler_tx.try_send(SchedulerEvent::TerminateProcess(pid.to_string()));
                        outcome.cancelled = true;
                        break;
                    }
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(ctrl) = serde_json::from_str::<StreamControlMsg>(&txt) {
                            match ctrl.action.as_str() {
                                "cancel" | "stop" => {
                                    let _ = scheduler_tx.try_send(SchedulerEvent::TerminateProcess(pid.to_string()));
                                    let _ = socket
                                        .send(Message::Text(
                                            json!({
                                                "event": "stream_cancelled",
                                                "data": { "pid": pid, "redirected": false }
                                            })
                                            .to_string(),
                                        ))
                                        .await;
                                    outcome.cancelled = true;
                                    break;
                                }
                                "redirect" => {
                                    if let Some(trimmed) = ctrl
                                        .prompt
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_string)
                                    {
                                        let _ = scheduler_tx.try_send(SchedulerEvent::TerminateProcess(pid.to_string()));
                                        let _ = socket
                                            .send(Message::Text(
                                                json!({
                                                    "event": "stream_cancelled",
                                                    "data": { "pid": pid, "redirected": true }
                                                })
                                                .to_string(),
                                            ))
                                            .await;
                                        outcome.cancelled = true;
                                        outcome.redirect_prompt = Some(trimmed);
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                        continue;
                    }
                    _ => continue,
                }
            }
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
                    outcome.full_output.push_str(o);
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
    outcome
}

#[cfg(test)]
mod tests {
    use super::StreamControlMsg;

    #[test]
    fn parses_stream_control_actions() {
        let cancel: StreamControlMsg = match serde_json::from_str(r#"{"action":"cancel"}"#) {
            Ok(msg) => msg,
            Err(e) => panic!("failed to parse cancel control message: {e}"),
        };
        assert_eq!(cancel.action, "cancel");
        assert!(cancel.prompt.is_none());

        let stop: StreamControlMsg = match serde_json::from_str(r#"{"action":"stop"}"#) {
            Ok(msg) => msg,
            Err(e) => panic!("failed to parse stop control message: {e}"),
        };
        assert_eq!(stop.action, "stop");

        let redirect: StreamControlMsg =
            match serde_json::from_str(r#"{"action":"redirect","prompt":"Answer shorter"}"#) {
                Ok(msg) => msg,
                Err(e) => panic!("failed to parse redirect control message: {e}"),
            };
        assert_eq!(redirect.action, "redirect");
        assert_eq!(redirect.prompt.as_deref(), Some("Answer shorter"));
    }
}
