use crate::state::AppState;
use axum::{
    extract::{ws::WebSocketUpgrade, Path, State},
    http::HeaderMap,
    response::Response,
    routing::get,
    Router,
};
use regex::Regex;
use serde_json::json;
use std::sync::LazyLock;

mod handler;
mod history_traces;
mod onboarding;
mod streaming;

#[cfg(test)]
mod tests;

pub use onboarding::invalidate_onboarding_cache;

/// CORE-421 (QA-1): cuántos mensajes se inyectan al PCB. Antes era un `12`
/// fijo que hacía perder referencias dichas al principio de la conversación.
/// El historial persistido NUNCA se recorta; solo la ventana del prompt.
pub(super) const DEFAULT_CHAT_HISTORY_LIMIT: usize = 60;
pub(super) const MAX_CHAT_HISTORY_LIMIT: usize = 200;

pub(super) static CHAT_HISTORY_LIMIT: LazyLock<usize> = LazyLock::new(|| {
    std::env::var("AEGIS_CHAT_HISTORY_LIMIT")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(DEFAULT_CHAT_HISTORY_LIMIT)
        .clamp(1, MAX_CHAT_HISTORY_LIMIT)
});

/// CORE-423 (QA-5): agradecimientos sueltos se responden en el kernel, sin
/// llamar al router. Espejo de `shell/ui/src/utils/thanksReply.ts`; cualquier
/// contenido adicional ("gracias, hacé tal cosa") sigue el flujo normal.
#[allow(clippy::expect_used)]
static PURE_THANKS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:(?:muchas|muchisimas|muy|mil|un monton de|un millon de)\s+)*gracias(?:\s+por\s+(?:todo|todos|tu ayuda|la ayuda|la info|la informacion|el dato|los datos|ayudarme|avisarme|eso|ello|venir|contestar))?$",
    )
    .unwrap_or_else(|_| panic!("FATAL: pure thanks regex is invalid"))
});

#[allow(clippy::expect_used)]
static PURE_THANKS_EN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:thanks|thank you|thx|ty|cheers|many thanks|thanks a lot|thank you very much|thanks heaps|i appreciate it|appreciate it)$",
    )
    .unwrap_or_else(|_| panic!("FATAL: english thanks regex is invalid"))
});

fn normalize_thanks_text(raw: &str) -> String {
    // Sin unicode-normalization: plegamos los acentos del español directamente.
    let folded: String = raw
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            _ => c,
        })
        .collect();
    folded
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `chatSlice.ts` antepone `[CONTEXT: Currently playing "..."]` cuando hay
/// música; ese prefijo no debe convertir un "gracias" en un gasto de tokens.
#[allow(clippy::expect_used)]
static CONTEXT_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\[CONTEXT:[^\]\n]*\]\s*")
        .unwrap_or_else(|_| panic!("FATAL: context prefix regex is invalid"))
});

pub(super) fn is_pure_thanks(raw: &str) -> bool {
    let normalized = normalize_thanks_text(CONTEXT_PREFIX_RE.replace(raw, "").as_ref());
    !normalized.is_empty()
        && (PURE_THANKS_RE.is_match(&normalized) || PURE_THANKS_EN_RE.is_match(&normalized))
}

pub(super) fn thanks_reply(ui_lang: Option<&str>) -> &'static str {
    const ES: [&str; 4] = [
        "De nada 😊",
        "Con gusto",
        "No hay de qué",
        "Encantado de ayudarte",
    ];
    const EN: [&str; 4] = [
        "You're welcome 😊",
        "Happy to help",
        "No problem",
        "Anytime",
    ];
    let is_en = ui_lang
        .map(|l| l.trim().eq_ignore_ascii_case("en"))
        .unwrap_or(false);
    let replies = if is_en { &EN } else { &ES };
    let now = chrono::Local::now().timestamp_millis().max(0) as usize;
    replies[now % replies.len()]
}

pub fn router() -> Router<AppState> {
    Router::new().route("/:tenant_id", get(ws_chat_handler))
}

pub async fn ws_chat_handler(
    ws: WebSocketUpgrade,
    Path(tenant_id): Path<String>,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let (auth, protocol_header) =
        match crate::citadel::authenticate_ws_upgrade_full(&state, &tenant_id, &headers, "ChatWS")
            .await
        {
            Ok(res) => res,
            Err(resp) => return resp,
        };

    let ws = if let Some(proto) = protocol_header {
        ws.protocols([proto])
    } else {
        ws
    };

    ws.on_upgrade(move |socket| {
        handler::handle_chat(
            socket,
            tenant_id,
            auth.session_key_hash,
            auth.is_master,
            state,
        )
    })
}

/// CORE-FIX (A4): structured error event for the client. `code` is a stable
/// machine-readable identifier the UI can match on; `message` is in Spanish
/// and meant for end-users; `detail` is an optional technical detail kept
/// out of the user-facing message but available for debugging panels.
pub(super) fn error_event(code: &str, message: &str, detail: Option<&str>) -> String {
    json!({
        "event": "error",
        "data": {
            "code": code,
            "message": message,
            "detail": detail,
        }
    })
    .to_string()
}
