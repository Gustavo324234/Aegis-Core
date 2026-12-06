use axum::{
    http::HeaderMap,
    routing::{delete, get, post},
    Router,
};
use dashmap::DashMap;
use std::sync::OnceLock;

mod config_voice;
mod daemon;
mod enrollment;
mod neural_tts;
mod utterance;
mod webrtc;

#[cfg(test)]
mod tests;

pub use config_voice::{SirenConfigBody, VoiceSettingsUpdateBody};
pub use daemon::DaemonInstallerBody;
pub use enrollment::{EnrollBody, MultiEnrollBody, VerifyTestBody, VoiceGateBody};
pub use neural_tts::NeuralTtsBody;
pub use utterance::UtteranceBody;
pub use webrtc::{WebRtcAnswer, WebRtcOffer};

use crate::state::AppState;

pub(super) const SECRET_MASK_PREFIX: &str = "••••••••";
pub(super) const MAX_ENROLL_B64_BYTES: usize = 8 * 1024 * 1024;
const DAEMON_HEARTBEAT_TTL_SECS: u64 = 45;

static DAEMON_HEARTBEATS: OnceLock<DashMap<String, std::time::Instant>> = OnceLock::new();

fn daemon_heartbeats() -> &'static DashMap<String, std::time::Instant> {
    DAEMON_HEARTBEATS.get_or_init(DashMap::new)
}

pub(super) fn record_daemon_heartbeat(tenant_id: &str) {
    daemon_heartbeats().insert(tenant_id.to_string(), std::time::Instant::now());
}

pub(super) fn is_daemon_connected(tenant_id: &str) -> bool {
    daemon_heartbeats()
        .get(tenant_id)
        .map(|ts| ts.elapsed().as_secs() <= DAEMON_HEARTBEAT_TTL_SECS)
        .unwrap_or(false)
}

pub(super) fn is_daemon_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-aegis-voice-client")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("daemon"))
        .unwrap_or(false)
}

pub(super) fn mask_secret(secret: &str) -> String {
    if secret.is_empty() {
        return String::new();
    }
    let char_count = secret.chars().count();
    if char_count <= 4 {
        return SECRET_MASK_PREFIX.to_string();
    }
    let tail: String = secret
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{}{}", SECRET_MASK_PREFIX, tail)
}

pub(super) fn resolve_secret_input(incoming: &str, existing: &str) -> String {
    if incoming.starts_with("••••") {
        existing.to_string()
    } else {
        incoming.to_string()
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/config", get(config_voice::get_siren_config))
        .route("/config", post(config_voice::set_siren_config))
        .route("/voice-settings", get(config_voice::get_voice_settings))
        .route("/voice-settings", post(config_voice::update_voice_settings))
        .route(
            "/desktop-daemon/script",
            get(daemon::download_desktop_daemon_script),
        )
        .route(
            "/desktop-daemon/installer",
            post(daemon::generate_desktop_daemon_installer),
        )
        .route("/voices", get(neural_tts::list_siren_voices))
        .route("/neural-voices", get(neural_tts::list_neural_voices))
        .route("/tts", post(neural_tts::synthesize_neural_tts))
        .route("/enroll", post(enrollment::enroll_speaker))
        .route("/enroll", delete(enrollment::delete_enrollment))
        .route("/enroll/status", get(enrollment::enrollment_status))
        .route("/voices/enrolled", get(enrollment::list_enrolled_voices))
        .route("/voices/enroll", post(enrollment::enroll_multi_speaker))
        .route(
            "/voices/enrolled/:id",
            delete(enrollment::delete_enrolled_voice),
        )
        .route("/voices/gate", post(enrollment::set_voice_gate))
        .route("/voices/verify-test", post(enrollment::verify_speaker_test))
        .route("/utterance", post(utterance::process_utterance))
        .route(
            "/webrtc/offer/:tenant_id",
            post(webrtc::webrtc_offer_handler),
        )
}
