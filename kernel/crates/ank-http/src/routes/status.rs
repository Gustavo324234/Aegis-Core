use crate::{
    citadel::{CitadelAuthenticated, CitadelError},
    error::AegisHttpError,
    state::AppState,
};
use ank_core::SchedulerEvent;
use axum::{
    extract::{ConnectInfo, FromRequestParts, State},
    http::{request::Parts, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use std::convert::Infallible;
use std::net::SocketAddr;
use utoipa::ToSchema;

static PROCESS_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static CLOUDFLARED_INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub struct OptionalPeerAddr(pub Option<SocketAddr>);

#[axum::async_trait]
impl<S: Send + Sync> FromRequestParts<S> for OptionalPeerAddr {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let addr = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0);
        Ok(OptionalPeerAddr(addr))
    }
}

#[derive(serde::Serialize, ToSchema)]
pub struct SystemStatusResponse {
    pub cpu_load: f32,
    pub vram_allocated_mb: u64,
    pub vram_total_mb: u64,
    pub hw_profile: String,
    pub state: String,
    pub total_processes: u32,
    pub active_workers: u32,
    pub tokens_per_second: f64,
    pub total_tokens_session: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_cost_usd: Option<f64>,
}

#[derive(serde::Serialize, ToSchema)]
pub struct ConnectionInfoResponse {
    pub local_url: String,
    pub tunnel_url: Option<String>,
    pub tunnel_status: String,
    /// CORE-424: motivo por el que el túnel no es realmente alcanzable (si aplica).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_message: Option<String>,
    pub qr_url: String,
}

#[derive(serde::Serialize, ToSchema)]
pub struct PublicSystemStateResponse {
    pub state: String,
}

#[derive(serde::Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(get_system_status))
        .route("/health", get(health_check))
}

pub fn system_router() -> Router<AppState> {
    Router::new()
        .route("/state", get(get_public_system_state))
        .route("/sync_version", get(get_sync_version))
        .route("/update-status", get(get_update_status))
        .route("/connection-info", get(get_connection_info))
        .route("/apk", get(get_local_apk))
        .route("/apk/status", get(get_local_apk_status))
        .route("/hw_profile", post(crate::routes::engine::set_hw_profile))
        .route("/client-log", post(post_client_log))
        .route("/service/status", get(get_service_status))
        .route("/service/restart", post(service_restart))
        .route("/service/stop", post(service_stop))
        .route("/service/logs", get(get_service_logs))
        .route("/diagnostics/report", post(submit_diagnostics_report))
        .route("/diagnostics/reports", get(list_diagnostics_reports))
}

#[derive(serde::Serialize, ToSchema)]
pub struct ServiceStatusResponse {
    pub status: String,
    pub uptime_secs: u64,
    pub pid: u32,
}

async fn require_service_master_auth(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(), AegisHttpError> {
    crate::citadel::authenticate_master_headers(state, headers)
        .await
        .map(|_| ())
        .map_err(AegisHttpError::Citadel)
}

#[utoipa::path(
    get,
    path = "/api/system/service/status",
    tag = "status",
    responses(
        (status = 200, description = "Service status", body = ServiceStatusResponse),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin key (plaintext)")
    )
)]
pub async fn get_service_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ServiceStatusResponse>, AegisHttpError> {
    require_service_master_auth(&state, &headers).await?;

    let uptime_secs = PROCESS_START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs();

    Ok(Json(ServiceStatusResponse {
        status: "running".to_string(),
        uptime_secs,
        pid: std::process::id(),
    }))
}

#[utoipa::path(
    post,
    path = "/api/system/service/restart",
    tag = "status",
    responses(
        (status = 202, description = "Restart scheduled"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin key (plaintext)")
    )
)]
pub async fn service_restart(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, AegisHttpError> {
    require_service_master_auth(&state, &headers).await?;

    tracing::warn!(
        "CORE-256: service restart requested by master admin — triggering graceful shutdown"
    );
    let shutdown_tx = state.shutdown_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let _ = shutdown_tx.send(true);
    });

    Ok(StatusCode::ACCEPTED)
}

#[utoipa::path(
    post,
    path = "/api/system/service/stop",
    tag = "status",
    responses(
        (status = 202, description = "Stop scheduled"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin key (plaintext)")
    )
)]
pub async fn service_stop(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, AegisHttpError> {
    require_service_master_auth(&state, &headers).await?;

    tracing::warn!(
        "CORE-256: service stop requested by master admin — triggering graceful shutdown"
    );
    let shutdown_tx = state.shutdown_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let _ = shutdown_tx.send(true);
    });

    Ok(StatusCode::ACCEPTED)
}

#[utoipa::path(
    get,
    path = "/api/status",
    tag = "status",
    responses(
        (status = 200, description = "System status", body = SystemStatusResponse),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
pub async fn get_system_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<SystemStatusResponse>, AegisHttpError> {
    crate::citadel::authenticate_headers(&state, &headers)
        .await
        .map_err(|e| match e {
            CitadelError::MissingTenant | CitadelError::MissingKey => AegisHttpError::Citadel(e),
            _ => AegisHttpError::Citadel(CitadelError::Unauthorized),
        })?;

    let hw_profile = state.hw_profile.read().await.clone();
    let hw_profile_name = match hw_profile.as_str() {
        "1" => "cloud",
        "2" => "local",
        "3" => "hybrid",
        _ => "cloud",
    };

    let (cpu_load, vram_allocated_mb, vram_total_mb) = {
        let mut monitor = state.hal.hardware.lock().await;
        let status = monitor.get_status();
        (status.cpu_usage, status.used_mem_mb, status.total_mem_mb)
    };

    let metrics = state.telemetry.metrics().await;

    // CORE-154: Query live scheduler stats
    let (total_processes, active_workers) = {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if state
            .scheduler_tx
            .send(SchedulerEvent::GetStats(tx))
            .await
            .is_ok()
        {
            if let Ok(stats) = rx.await {
                (stats.total_processes, stats.active_workers)
            } else {
                (0, 0)
            }
        } else {
            (0, 0)
        }
    };

    Ok(Json(SystemStatusResponse {
        cpu_load,
        vram_allocated_mb,
        vram_total_mb,
        hw_profile: hw_profile_name.to_string(),
        state: "STATE_OPERATIONAL".to_string(),
        total_processes,
        active_workers,
        tokens_per_second: metrics.tokens_per_second,
        total_tokens_session: metrics.total_tokens_session,
        estimated_cost_usd: metrics.estimated_cost_usd,
    }))
}

#[utoipa::path(
    get,
    path = "/api/system/state",
    tag = "status",
    responses(
        (status = 200, description = "Public system state", body = PublicSystemStateResponse)
    )
)]
pub async fn get_public_system_state(
    State(state): State<AppState>,
) -> Json<PublicSystemStateResponse> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let exists = enclave.admin_exists().await.unwrap_or(false);
    Json(PublicSystemStateResponse {
        state: if exists {
            "STATE_OPERATIONAL".to_string()
        } else {
            "STATE_INITIALIZING".to_string()
        },
    })
}

#[utoipa::path(
    get,
    path = "/api/system/sync_version",
    tag = "status",
    responses(
        (status = 200, description = "Sync version")
    )
)]
pub async fn get_sync_version() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateStatusResponse {
    pub current_version: String,
    pub latest_tag: Option<String>,
    pub update_available: bool,
    pub checked_at: String,
}

static UPDATE_STATUS_CACHE: std::sync::LazyLock<
    tokio::sync::RwLock<Option<(std::time::Instant, UpdateStatusResponse)>>,
> = std::sync::LazyLock::new(|| tokio::sync::RwLock::new(None));

fn parse_semver_triplet(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches('v').split('-').next()?;
    let mut parts = cleaned.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub(crate) fn is_newer_release_tag(current: &str, candidate_tag: &str) -> bool {
    match (
        parse_semver_triplet(current),
        parse_semver_triplet(candidate_tag),
    ) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

async fn get_update_status(
    auth: CitadelAuthenticated,
) -> Result<Json<UpdateStatusResponse>, AegisHttpError> {
    if !auth.is_master {
        return Err(AegisHttpError::Forbidden(
            "Only the server owner can check update status.".into(),
        ));
    }

    const CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(6 * 3600);
    {
        let cached = UPDATE_STATUS_CACHE.read().await;
        if let Some((stamped_at, ref payload)) = *cached {
            if stamped_at.elapsed() < CACHE_TTL {
                return Ok(Json(payload.clone()));
            }
        }
    }

    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent("aegis-os-update-check")
        .build()
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    let latest_tag = match client
        .get("https://api.github.com/repos/Gustavo324234/Aegis-Core/releases?per_page=100")
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => resp
            .json::<Vec<serde_json::Value>>()
            .await
            .ok()
            .and_then(|list| {
                list.into_iter().find_map(|rel| {
                    let is_pre = rel
                        .get("prerelease")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let tag = rel.get("tag_name").and_then(|v| v.as_str())?;
                    if !is_pre && tag.starts_with('v') {
                        Some(tag.to_string())
                    } else {
                        None
                    }
                })
            }),
        _ => None,
    };

    let update_available = latest_tag
        .as_deref()
        .is_some_and(|tag| is_newer_release_tag(&current_version, tag));
    let payload = UpdateStatusResponse {
        current_version,
        latest_tag,
        update_available,
        checked_at: chrono::Utc::now().to_rfc3339(),
    };

    let mut cache = UPDATE_STATUS_CACHE.write().await;
    *cache = Some((std::time::Instant::now(), payload.clone()));
    Ok(Json(payload))
}

#[utoipa::path(
    get,
    path = "/health",
    tag = "status",
    responses(
        (status = 200, description = "Health check", body = HealthResponse)
    )
)]
pub async fn health_check() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "Online".to_string(),
    })
}

fn is_cloudflared_installed() -> bool {
    *CLOUDFLARED_INSTALLED.get_or_init(|| {
        let bin = if cfg!(windows) {
            "cloudflared.exe"
        } else {
            "cloudflared"
        };
        std::process::Command::new(bin)
            .arg("--version")
            .output()
            .is_ok()
    })
}

pub(crate) fn has_proxy_headers(headers: &HeaderMap) -> bool {
    const PROXY_HEADERS: [&str; 10] = [
        "cf-connecting-ip",
        "cf-ray",
        "x-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-proto",
        "x-real-ip",
        "forwarded",
        "via",
        "true-client-ip",
        "fly-client-ip",
    ];
    PROXY_HEADERS.iter().any(|h| headers.contains_key(*h))
}

pub(crate) fn has_browser_origin_headers(headers: &HeaderMap) -> bool {
    const BROWSER_HEADERS: [&str; 4] = [
        "origin",
        "sec-fetch-site",
        "sec-fetch-mode",
        "sec-fetch-dest",
    ];
    BROWSER_HEADERS.iter().any(|h| headers.contains_key(*h))
}

/// CORE-425: el APK compilado en esta sesión se sirve desde `data_dir`
/// para poder instalarlo desde el celular sin depender del nightly de GitHub.
fn local_apk_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("aegis-android.apk")
}

/// GET /api/system/apk/status — disponibilidad del build local.
pub async fn get_local_apk_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let meta = tokio::fs::metadata(local_apk_path(&state.config.data_dir))
        .await
        .ok();
    Json(serde_json::json!({
        "available": meta.is_some(),
        "bytes": meta.as_ref().map(|m| m.len()),
        "filename": "aegis-android.apk",
    }))
}

/// GET /api/system/apk — descarga directa del APK local.
pub async fn get_local_apk(State(state): State<AppState>) -> axum::response::Response {
    match tokio::fs::read(local_apk_path(&state.config.data_dir)).await {
        Ok(bytes) => axum::response::Response::builder()
            .status(axum::http::StatusCode::OK)
            .header("Content-Type", "application/vnd.android.package-archive")
            .header(
                "Content-Disposition",
                "attachment; filename=\"aegis-android.apk\"",
            )
            .header("Content-Length", bytes.len().to_string())
            .body(axum::body::Body::from(bytes))
            .unwrap_or_else(|_| axum::response::Response::new(axum::body::Body::empty())),
        Err(_) => axum::response::Response::builder()
            .status(axum::http::StatusCode::NOT_FOUND)
            .body(axum::body::Body::from("APK local no disponible"))
            .unwrap_or_else(|_| axum::response::Response::new(axum::body::Body::empty())),
    }
}

pub(crate) fn is_direct_local_cli_probe(
    peer_addr: Option<SocketAddr>,
    headers: &HeaderMap,
) -> bool {
    let Some(addr) = peer_addr else {
        return false;
    };
    if !addr.ip().is_loopback() {
        return false;
    }

    // Reject requests forwarded through cloudflared, reverse proxies, aegis-connect-relay,
    // or originating from browser contexts (`Origin` / Fetch Metadata headers).
    if has_proxy_headers(headers) || has_browser_origin_headers(headers) {
        return false;
    }

    let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let host_only = host
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.split(']').next())
        .unwrap_or_else(|| host.trim().split(':').next().unwrap_or(""))
        .to_ascii_lowercase();

    matches!(host_only.as_str(), "localhost" | "127.0.0.1" | "::1")
}

/// CORE-424: un relay en loopback puede estar "conectado" pero es inalcanzable
/// desde el celular: para ese dispositivo 127.0.0.1 es el propio teléfono.
/// Acepta URLs http/https/ws/wss, con o sin esquema, puerto, usuario y ruta.
fn relay_target_is_loopback(raw: &str) -> bool {
    let authority = raw.split_once("://").map(|(_, rest)| rest).unwrap_or(raw);
    let authority = authority.split(['/', '?', '#']).next().unwrap_or(authority);
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(authority);
    let host = if let Some(inside_brackets) = host_port.strip_prefix('[') {
        inside_brackets.split(']').next().unwrap_or(inside_brackets)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };

    let host = host.trim().trim_matches('"').to_ascii_lowercase();
    let is_ipv4_loopback = host
        .strip_prefix("127.")
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.'));
    host == "localhost" || host == "::1" || host == "0.0.0.0" || is_ipv4_loopback
}

#[derive(serde::Deserialize, Default)]
struct ConnectIdentityConfig {
    #[serde(default)]
    tenant: Option<String>,
    #[serde(default)]
    node_id: Option<String>,
}

/// CORE-467: lee tenant local y `node_id` (si existe) de `aegis_connect.json`.
fn read_connect_identity(data_dir: &std::path::Path) -> Option<ConnectIdentityConfig> {
    let raw = std::fs::read_to_string(data_dir.join("aegis_connect.json")).ok()?;
    serde_json::from_str::<ConnectIdentityConfig>(&raw).ok()
}

fn encode_query_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

/// CORE-467: el QR remoto publica `/u/<node_id>` y agrega `?tenant=<local_tenant>`
/// para que la app autocomplete el tenant local. Sin `node_id` devuelve la URL igual.
fn build_remote_qr_url(tunnel_url: &str, node_id: Option<&str>, tenant: &str) -> String {
    let Some(node_id) = node_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return tunnel_url.to_string();
    };
    let tenant = tenant.trim();
    if tenant.is_empty() || node_id == tenant {
        return tunnel_url.to_string();
    }
    let separator = if tunnel_url.contains('?') { '&' } else { '?' };
    format!(
        "{}{}tenant={}",
        tunnel_url,
        separator,
        encode_query_value(tenant)
    )
}

pub async fn get_connection_info(
    State(state): State<AppState>,
    headers: HeaderMap,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
) -> Result<Json<ConnectionInfoResponse>, AegisHttpError> {
    // CORE-368 / CORE-402: Allow authenticated Citadel sessions (`cst_*` tokens or legacy keys)
    // from any origin, or direct non-proxied loopback probes used by `aegis status` on localhost.
    let has_citadel_creds = headers.contains_key("x-citadel-token")
        || headers.contains_key("authorization")
        || (headers.contains_key("x-citadel-tenant") && headers.contains_key("x-citadel-key"));

    let authorized = if has_citadel_creds {
        crate::citadel::authenticate_headers(&state, &headers)
            .await
            .is_ok()
    } else {
        is_direct_local_cli_probe(peer_addr, &headers)
    };

    if !authorized {
        return Err(AegisHttpError::Citadel(CitadelError::Unauthorized));
    }

    let tunnel_url = state.tunnel_url.read().await.clone();
    let tunnel_is_loopback = tunnel_url.as_deref().is_some_and(relay_target_is_loopback);

    // Determine tunnel status without spawning a subprocess per HTTP request (CORE-368).
    // CORE-424: never advertise a loopback relay as a working remote tunnel.
    let (tunnel_status, tunnel_message) = if tunnel_is_loopback {
        (
            "local_only".to_string(),
            Some(
                "El relay del túnel apunta a 127.0.0.1 (loopback): funciona en esta PC pero no es alcanzable desde el celular. Usá la IP de la misma Wi-Fi o configurá un relay público (wss://).".to_string(),
            ),
        )
    } else if tunnel_url.is_some() {
        ("active".to_string(), None)
    } else if is_cloudflared_installed() {
        ("connecting".to_string(), None)
    } else {
        (
            "disabled".to_string(),
            Some(
                "No hay túnel público configurado. El acceso remoto requiere un relay público; mientras tanto usá la IP de la misma Wi-Fi.".to_string(),
            ),
        )
    };

    // Get local IP
    let local_ip = get_local_ip().unwrap_or_else(|| {
        tracing::warn!("Failed to detect local IP, falling back to localhost");
        "localhost".to_string()
    });

    let protocol = if std::env::var("AEGIS_TLS_CERT").is_ok() {
        "https"
    } else {
        "http"
    };
    let local_url = format!("{}://{}:{}", protocol, local_ip, state.config.port);

    // CORE-424: when the relay is loopback the QR must point at the LAN address,
    // never at 127.0.0.1 (which on the phone is the phone itself).
    // CORE-467: with a public node_id QR carries `?tenant=<local_tenant>`.
    let connect_identity = read_connect_identity(&state.config.data_dir);
    let node_id = connect_identity
        .as_ref()
        .and_then(|c| c.node_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let local_tenant = connect_identity
        .as_ref()
        .and_then(|c| c.tenant.as_deref())
        .unwrap_or("");
    let qr_url = if tunnel_is_loopback {
        local_url.clone()
    } else {
        let base = tunnel_url.clone().unwrap_or_else(|| local_url.clone());
        if tunnel_url.is_some() {
            build_remote_qr_url(&base, node_id, local_tenant)
        } else {
            base
        }
    };

    tracing::info!(
        local = %local_url,
        tunnel = ?tunnel_url,
        status = %tunnel_status,
        "System connection info requested"
    );

    Ok(Json(ConnectionInfoResponse {
        local_url,
        tunnel_url,
        tunnel_status,
        tunnel_message,
        qr_url,
    }))
}

fn get_local_ip() -> Option<String> {
    use std::net::UdpSocket;
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    socket.local_addr().ok().map(|addr| addr.ip().to_string())
}

#[derive(serde::Deserialize, ToSchema)]
pub struct LogsQuery {
    pub lines: Option<usize>,
}

#[derive(serde::Serialize, ToSchema)]
pub struct LogsResponse {
    pub logs: String,
}

const MAX_LOG_LINES: usize = 2_000;
const MAX_LOG_TAIL_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CLIENT_LOG_BYTES: u64 = 5 * 1024 * 1024;

#[derive(serde::Deserialize)]
pub struct ClientLogPayload {
    pub level: Option<String>,
    pub source: Option<String>,
    pub message: String,
    pub path: Option<String>,
    pub stack: Option<String>,
    pub meta: Option<String>,
}

/// Redacta secretos conocidos en campos enviados por el frontend delegando en
/// el helper centralizado de `ank_core` (CORE-499).
pub(crate) fn sanitize_client_field(raw: &str, max_chars: usize) -> String {
    let truncated: String = raw
        .chars()
        .take(max_chars)
        .filter(|&c| c != '\r' && c != '\0')
        .collect();

    ank_core::chal::autocorrect::redact_secrets(&truncated)
}

pub(crate) fn is_loopback_non_proxied(peer_addr: Option<SocketAddr>, headers: &HeaderMap) -> bool {
    peer_addr.is_some_and(|addr| addr.ip().is_loopback()) && !has_proxy_headers(headers)
}

pub(crate) fn append_client_log_entry(
    data_dir: &std::path::Path,
    payload: &ClientLogPayload,
) -> std::io::Result<serde_json::Value> {
    use std::io::Write;
    static CLIENT_LOG_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _write_guard = CLIENT_LOG_WRITE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let raw_level = payload
        .level
        .as_deref()
        .unwrap_or("error")
        .trim()
        .to_ascii_lowercase();
    let level = match raw_level.as_str() {
        "warn" | "warning" => "warn",
        "info" => "info",
        _ => "error",
    };

    let source = sanitize_client_field(payload.source.as_deref().unwrap_or("ui"), 120);
    let message = sanitize_client_field(&payload.message, 2_000);
    let path = payload
        .path
        .as_deref()
        .map(|s| sanitize_client_field(s, 300))
        .filter(|s| !s.is_empty());
    let stack = payload
        .stack
        .as_deref()
        .map(|s| sanitize_client_field(s, 4_000))
        .filter(|s| !s.is_empty());
    let meta = payload
        .meta
        .as_deref()
        .map(|s| sanitize_client_field(s, 2_000))
        .filter(|s| !s.is_empty());

    let entry = serde_json::json!({
        "ts": chrono::Utc::now().to_rfc3339(),
        "level": level,
        "source": source,
        "path": path,
        "message": message,
        "stack": stack,
        "meta": meta,
    });

    let logs_dir = data_dir.join("logs");
    std::fs::create_dir_all(&logs_dir)?;
    let log_path = logs_dir.join("ui_client.log");
    if let Ok(metadata) = std::fs::metadata(&log_path) {
        if metadata.len() >= MAX_CLIENT_LOG_BYTES {
            let prev_path = logs_dir.join("ui_client.log.prev");
            let _ = std::fs::remove_file(&prev_path);
            let _ = std::fs::rename(&log_path, &prev_path);
        }
    }

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    writeln!(file, "{}", entry)?;

    Ok(entry)
}

pub async fn post_client_log(
    State(state): State<AppState>,
    headers: HeaderMap,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
    Json(payload): Json<ClientLogPayload>,
) -> Result<StatusCode, AegisHttpError> {
    let authorized = state.config.dev_mode
        || is_loopback_non_proxied(peer_addr, &headers)
        || crate::citadel::authenticate_headers(&state, &headers)
            .await
            .is_ok();

    if !authorized {
        return Err(AegisHttpError::Citadel(CitadelError::Unauthorized));
    }

    let data_dir = state.config.data_dir.clone();
    let entry = tokio::task::spawn_blocking(move || append_client_log_entry(&data_dir, &payload))
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Client log join error: {}", e)))?
        .map_err(|e| AegisHttpError::Kernel(format!("Failed to write client log: {}", e)))?;

    let level = entry
        .get("level")
        .and_then(|v| v.as_str())
        .unwrap_or("error");
    let source = entry.get("source").and_then(|v| v.as_str()).unwrap_or("ui");
    let path = entry.get("path").and_then(|v| v.as_str()).unwrap_or("-");
    let message = entry.get("message").and_then(|v| v.as_str()).unwrap_or("");

    if level == "error" {
        tracing::error!(target: "ui_client", %source, %path, %message, "UI client error");
    } else {
        tracing::warn!(target: "ui_client", %source, %path, %message, "UI client warning");
    }

    Ok(StatusCode::NO_CONTENT)
}

fn read_tail_lines(
    path: &std::path::Path,
    max_lines: usize,
    max_bytes: u64,
) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};

    if max_lines == 0 || max_bytes == 0 {
        return Ok(String::new());
    }

    let mut file = std::fs::File::open(path)?;
    let file_len = file.metadata()?.len();
    if file_len == 0 {
        return Ok(String::new());
    }

    let bytes_to_read = file_len.min(max_bytes);
    let start_offset = file_len.saturating_sub(bytes_to_read);
    file.seek(SeekFrom::Start(start_offset))?;

    let cap = usize::try_from(bytes_to_read).unwrap_or(usize::MAX);
    let mut buf = Vec::with_capacity(cap);
    file.take(bytes_to_read).read_to_end(&mut buf)?;

    let slice = if start_offset > 0 {
        if let Some(first_nl) = buf.iter().position(|&b| b == b'\n') {
            &buf[first_nl + 1..]
        } else {
            &buf[..]
        }
    } else {
        &buf[..]
    };

    let text = String::from_utf8_lossy(slice);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    Ok(lines[start..].join("\n"))
}

#[utoipa::path(
    get,
    path = "/api/system/service/logs",
    tag = "status",
    responses(
        (status = 200, description = "Service logs", body = LogsResponse),
        (status = 401, description = "Unauthorized"),
        (status = 500, description = "Internal Server Error")
    ),
    params(
        ("lines" = Option<usize>, Query, description = "Number of lines to return"),
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin key (plaintext)")
    )
)]
pub async fn get_service_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<LogsQuery>,
) -> Result<Json<LogsResponse>, AegisHttpError> {
    require_service_master_auth(&state, &headers).await?;

    let lines_to_read = query.lines.unwrap_or(100).clamp(1, MAX_LOG_LINES);
    let logs_dir = state.config.data_dir.join("logs");

    let logs_content = tokio::task::spawn_blocking(move || -> Result<String, AegisHttpError> {
        if !logs_dir.exists() {
            return Ok("[System Logs] Logs directory does not exist yet.".to_string());
        }

        let mut entries = std::fs::read_dir(&logs_dir)
            .map_err(|e| AegisHttpError::Kernel(format!("Failed to read logs directory: {}", e)))?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("ank.log"))
            .collect::<Vec<_>>();

        entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());

        let latest = match entries.last() {
            Some(e) => e,
            None => return Ok("[System Logs] No active log files found.".to_string()),
        };

        read_tail_lines(&latest.path(), lines_to_read, MAX_LOG_TAIL_BYTES)
            .map_err(|e| AegisHttpError::Kernel(format!("Failed to read log file: {}", e)))
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Log reader join error: {}", e)))??;

    Ok(Json(LogsResponse { logs: logs_content }))
}

fn default_true_diag() -> bool {
    true
}

#[derive(Debug, serde::Deserialize)]
pub struct DiagnosticsReportRequest {
    pub category: String,
    pub description: String,
    pub current_view: Option<String>,
    pub user_agent: Option<String>,
    #[serde(default)]
    pub client_errors: Vec<String>,
    #[serde(default = "default_true_diag")]
    pub include_server_logs: bool,
}

fn sanitize_diagnostics_text(raw: &str, max_chars: usize) -> String {
    let first = sanitize_client_field(raw, max_chars);
    let masked = ank_core::chal::CognitiveHAL::mask_api_keys_in_text(&first);
    masked.chars().take(max_chars).collect()
}

pub async fn submit_diagnostics_report(
    State(state): State<AppState>,
    auth: crate::citadel::CitadelAuthenticated,
    Json(req): Json<DiagnosticsReportRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let category = sanitize_diagnostics_text(&req.category, 40);
    let description = sanitize_diagnostics_text(&req.description, 2_000);
    let current_view = req
        .current_view
        .as_deref()
        .map(|v| sanitize_diagnostics_text(v, 64))
        .unwrap_or_default();
    let user_agent = req
        .user_agent
        .as_deref()
        .map(|v| sanitize_diagnostics_text(v, 200))
        .unwrap_or_default();
    let client_errors: Vec<String> = req
        .client_errors
        .iter()
        .take(50)
        .map(|e| sanitize_diagnostics_text(e, 400))
        .collect();

    let short_id: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(8)
        .collect();
    let report_id = format!("rep_{short_id}");
    let created_at = chrono::Utc::now();
    let logs_dir = state.config.data_dir.join("logs");
    let reports_dir = state.config.data_dir.join("diagnostics_reports");
    let include_logs = req.include_server_logs;
    let tenant_id = auth.tenant_id.clone();
    let report_id_for_fs = report_id.clone();
    let ts_slug = created_at.format("%Y%m%d-%H%M%S").to_string();

    let bundle =
        tokio::task::spawn_blocking(move || -> Result<serde_json::Value, AegisHttpError> {
            let server_logs = if include_logs && logs_dir.exists() {
                let mut entries = std::fs::read_dir(&logs_dir)
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_name().to_string_lossy().starts_with("ank.log"))
                    .collect::<Vec<_>>();
                entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
                match entries.last() {
                    Some(latest) => read_tail_lines(&latest.path(), 250, MAX_LOG_TAIL_BYTES)
                        .unwrap_or_default()
                        .lines()
                        .map(|l| sanitize_diagnostics_text(l, 500))
                        .collect::<Vec<_>>(),
                    None => Vec::new(),
                }
            } else {
                Vec::new()
            };

            let bundle = serde_json::json!({
                "report_id": report_id_for_fs,
                "created_at": created_at.to_rfc3339(),
                "tenant_id": tenant_id,
                "app_version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS,
                "category": category,
                "description": description,
                "current_view": current_view,
                "user_agent": user_agent,
                "client_errors": client_errors,
                "server_logs": server_logs,
            });

            std::fs::create_dir_all(&reports_dir).map_err(|e| {
                AegisHttpError::Kernel(format!("Failed to create diagnostics directory: {e}"))
            })?;
            let filename = format!("report-{ts_slug}-{report_id_for_fs}.json");
            let serialized = serde_json::to_string_pretty(&bundle)
                .map_err(|e| AegisHttpError::Kernel(format!("Failed to serialize report: {e}")))?;
            std::fs::write(reports_dir.join(filename), serialized).map_err(|e| {
                AegisHttpError::Kernel(format!("Failed to write diagnostics report: {e}"))
            })?;
            Ok(bundle)
        })
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Diagnostics join error: {e}")))??;

    let webhook_url = std::env::var("AEGIS_DIAGNOSTICS_WEBHOOK_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("https://") || s.starts_with("http://"));
    let will_forward = webhook_url.is_some();
    if let Some(url) = webhook_url {
        let http = state.hal.http_client.clone();
        let payload = bundle.clone();
        let token = std::env::var("AEGIS_DIAGNOSTICS_WEBHOOK_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        tokio::spawn(async move {
            let mut req_builder = http.post(&url).json(&payload);
            if let Some(tok) = token {
                req_builder = req_builder.bearer_auth(tok);
            }
            if let Err(e) = req_builder.send().await {
                tracing::warn!("Diagnostics webhook forwarding failed: {e}");
            }
        });
    }

    let mut issue_url: Option<String> = None;
    let gh_repo = std::env::var("AEGIS_DIAGNOSTICS_GITHUB_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(repo) = gh_repo {
        let gh_token = std::env::var("AEGIS_DIAGNOSTICS_GITHUB_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(ank_core::workspace::config::resolve_github_token_fallback);
        if let Some(token) = gh_token {
            match create_diagnostics_github_issue(&state.hal.http_client, &repo, &token, &bundle)
                .await
            {
                Ok(url) => {
                    tracing::info!(
                        report_id = %report_id,
                        repo = %repo,
                        issue_url = %url,
                        "Diagnostics report opened as GitHub issue"
                    );
                    issue_url = Some(url);
                }
                Err(e) => {
                    tracing::warn!(
                        report_id = %report_id,
                        repo = %repo,
                        "Diagnostics GitHub issue creation failed: {e}"
                    );
                }
            }
        }
    }

    Ok(Json(serde_json::json!({
        "report_id": report_id,
        "saved_locally": true,
        "forwarded": will_forward,
        "issue_url": issue_url,
        "bundle": bundle,
    })))
}

fn build_diagnostics_github_issue(bundle: &serde_json::Value) -> (String, String, Vec<String>) {
    let report_id = bundle["report_id"].as_str().unwrap_or("rep_unknown");
    let category = bundle["category"].as_str().unwrap_or("other").trim();
    let description = bundle["description"].as_str().unwrap_or("").trim();
    let app_version = bundle["app_version"].as_str().unwrap_or("unknown");
    let os = bundle["os"].as_str().unwrap_or("unknown");
    let current_view = bundle["current_view"].as_str().unwrap_or("unknown");
    let created_at = bundle["created_at"].as_str().unwrap_or("");

    let first_line = description.lines().next().unwrap_or("").trim();
    let summary = if first_line.is_empty() {
        format!("Bug report {report_id}")
    } else {
        first_line.to_string()
    };
    let title: String = format!("[{category}] {summary}").chars().take(80).collect();

    let safe_cat: String = category
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let mut labels = vec!["tester-report".to_string()];
    if !safe_cat.is_empty() {
        labels.push(format!("area:{safe_cat}"));
    }

    let mut body = format!(
        "| Field | Value |\n|---|---|\n| Report ID | `{report_id}` |\n| Version | `{app_version}` |\n| OS | `{os}` |\n| View | `{current_view}` |\n| Category | `{category}` |\n| Created At | `{created_at}` |\n\n## Description\n{description}\n"
    );

    if let Some(errors) = bundle["client_errors"].as_array() {
        let lines: Vec<&str> = errors.iter().filter_map(|v| v.as_str()).collect();
        if !lines.is_empty() {
            let joined: String = lines.join("\n").chars().take(4_000).collect();
            body.push_str(&format!(
                "\n<details><summary>Client Errors ({})</summary>\n\n```text\n{joined}\n```\n</details>\n",
                lines.len()
            ));
        }
    }

    if let Some(logs) = bundle["server_logs"].as_array() {
        let lines: Vec<&str> = logs.iter().filter_map(|v| v.as_str()).collect();
        if !lines.is_empty() {
            let raw = lines.join("\n");
            let total_chars = raw.chars().count();
            let tail: String = if total_chars > 12_000 {
                raw.chars().skip(total_chars - 12_000).collect()
            } else {
                raw
            };
            body.push_str(&format!(
                "\n<details><summary>Server Logs Tail ({} lines, sanitized)</summary>\n\n```text\n{tail}\n```\n</details>\n",
                lines.len()
            ));
        }
    }

    (title, body, labels)
}

async fn create_diagnostics_github_issue(
    http: &reqwest::Client,
    repo_slug: &str,
    token: &str,
    bundle: &serde_json::Value,
) -> anyhow::Result<String> {
    let (owner, repo) = repo_slug
        .split_once('/')
        .ok_or_else(|| anyhow::anyhow!("Invalid AEGIS_DIAGNOSTICS_GITHUB_REPO format"))?;
    let is_safe = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !is_safe(owner) || !is_safe(repo) {
        anyhow::bail!("Unsafe repository slug in AEGIS_DIAGNOSTICS_GITHUB_REPO");
    }

    let (title, body, labels) = build_diagnostics_github_issue(bundle);
    let url = format!("https://api.github.com/repos/{owner}/{repo}/issues");
    let send_issue = |with_labels: bool| {
        let payload = if with_labels {
            serde_json::json!({ "title": &title, "body": &body, "labels": &labels })
        } else {
            serde_json::json!({ "title": &title, "body": &body })
        };
        http.post(&url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "AegisOS/1.0")
            .timeout(std::time::Duration::from_secs(10))
            .json(&payload)
            .send()
    };

    let resp = send_issue(true).await?;
    let resp = if resp.status() == reqwest::StatusCode::UNPROCESSABLE_ENTITY
        || resp.status() == reqwest::StatusCode::FORBIDDEN
    {
        send_issue(false).await?
    } else {
        resp
    };
    if !resp.status().is_success() {
        let status = resp.status();
        let detail = resp.text().await.unwrap_or_default();
        anyhow::bail!("GitHub issue API returned {status}: {detail}");
    }
    let json = resp.json::<serde_json::Value>().await?;
    json["html_url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("GitHub issue response missing html_url"))
}

pub async fn list_diagnostics_reports(
    State(state): State<AppState>,
    auth: crate::citadel::CitadelAuthenticated,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    if !auth.is_master {
        return Err(AegisHttpError::Citadel(
            crate::citadel::CitadelError::Unauthorized,
        ));
    }

    let reports_dir = state.config.data_dir.join("diagnostics_reports");
    let reports = tokio::task::spawn_blocking(move || -> Vec<serde_json::Value> {
        if !reports_dir.exists() {
            return Vec::new();
        }
        let mut entries: Vec<_> = std::fs::read_dir(&reports_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
        entries
            .into_iter()
            .take(50)
            .filter_map(|entry| {
                let filename = entry.file_name().to_string_lossy().to_string();
                let raw = std::fs::read_to_string(entry.path()).ok()?;
                let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
                Some(serde_json::json!({
                    "filename": filename,
                    "report_id": val.get("report_id").cloned().unwrap_or(serde_json::Value::Null),
                    "created_at": val.get("created_at").cloned().unwrap_or(serde_json::Value::Null),
                    "tenant_id": val.get("tenant_id").cloned().unwrap_or(serde_json::Value::Null),
                    "category": val.get("category").cloned().unwrap_or(serde_json::Value::Null),
                    "description": val.get("description").cloned().unwrap_or(serde_json::Value::Null),
                }))
            })
            .collect()
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Diagnostics list join error: {e}")))?;

    Ok(Json(serde_json::json!({ "reports": reports })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn sanitize_client_field_redacts_all_secret_formats() {
        let raw = "setup_token=abc123&next cst_Ab9_x- sk-ABCDEFGH sk-short";
        assert_eq!(
            sanitize_client_field(raw, 2_000),
            "setup_token=[REDACTED]&next cst_[REDACTED] sk-[REDACTED] sk-short"
        );
    }

    #[test]
    fn sanitize_client_field_respects_delimiters_and_truncation() {
        let raw = "x setup_token=abc\"tail cst_ sk-1234567";
        assert_eq!(
            sanitize_client_field(raw, 2_000),
            "x setup_token=[REDACTED]\"tail cst_ sk-1234567"
        );
        assert_eq!(sanitize_client_field("abcdef", 3), "abc");
    }

    #[test]
    fn direct_local_cli_probe_accepts_loopback_localhost() {
        let mut headers = HeaderMap::new();
        headers.insert("host", HeaderValue::from_static("localhost:8000"));
        let peer = Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51234));
        assert!(is_direct_local_cli_probe(peer, &headers));
    }

    #[test]
    fn direct_local_cli_probe_rejects_proxied_or_public_host() {
        let peer = Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51234));

        // Forwarded via cloudflared / reverse proxy
        let mut cf_headers = HeaderMap::new();
        cf_headers.insert("host", HeaderValue::from_static("localhost:8000"));
        cf_headers.insert("cf-connecting-ip", HeaderValue::from_static("203.0.113.42"));
        assert!(!is_direct_local_cli_probe(peer, &cf_headers));

        // Forwarded via aegis-connect-relay with public Host header
        let mut relay_headers = HeaderMap::new();
        relay_headers.insert("host", HeaderValue::from_static("node1.relay.aegis-os.com"));
        assert!(!is_direct_local_cli_probe(peer, &relay_headers));

        // Non-loopback LAN client without Citadel headers
        let lan_peer = Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)),
            51234,
        ));
        let mut lan_headers = HeaderMap::new();
        lan_headers.insert("host", HeaderValue::from_static("192.168.1.10:8000"));
        assert!(!is_direct_local_cli_probe(lan_peer, &lan_headers));

        // Additional proxy headers
        for hdr in ["x-forwarded-host", "via"] {
            let mut h = HeaderMap::new();
            h.insert("host", HeaderValue::from_static("localhost:8000"));
            h.insert(hdr, HeaderValue::from_static("proxy.internal"));
            assert!(!is_direct_local_cli_probe(peer, &h));
        }

        // Browser origin / Fetch Metadata headers must be rejected even from loopback
        for (hdr, val) in [
            ("origin", "https://evil.example"),
            ("origin", "http://localhost:8000"),
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-site", "same-origin"),
            ("sec-fetch-mode", "no-cors"),
            ("sec-fetch-dest", "empty"),
        ] {
            let mut browser_headers = HeaderMap::new();
            browser_headers.insert("host", HeaderValue::from_static("localhost:8000"));
            browser_headers.insert(hdr, HeaderValue::from_static(val));
            assert!(
                !is_direct_local_cli_probe(peer, &browser_headers),
                "Expected browser header {hdr}={val} to be rejected"
            );
        }
    }

    #[test]
    fn read_tail_lines_caps_bytes_and_lines() {
        let mut path = std::env::temp_dir();
        path.push(format!("aegis_tail_test_{}.log", std::process::id()));

        let content: String = (1..=50).map(|i| format!("linea número {}\n", i)).collect();
        let write_res = std::fs::write(&path, content.as_bytes());
        assert!(write_res.is_ok());

        // 1. Cap by max_lines within full file
        let tail5 = read_tail_lines(&path, 5, 64 * 1024);
        assert!(tail5.is_ok());
        let tail5 = tail5.unwrap_or_default();
        assert_eq!(
            tail5,
            "linea número 46\nlinea número 47\nlinea número 48\nlinea número 49\nlinea número 50"
        );

        // 2. Cap by max_bytes smaller than file size -> drops partial first line cleanly
        let tail_bytes = read_tail_lines(&path, 100, 60);
        assert!(tail_bytes.is_ok());
        let tail_bytes = tail_bytes.unwrap_or_default();
        assert!(tail_bytes.ends_with("linea número 50"));
        assert!(!tail_bytes.contains("linea número 1\n"));
        for line in tail_bytes.lines() {
            assert!(
                line.starts_with("linea número "),
                "Partial truncated line leaked: {:?}",
                line
            );
        }

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn client_log_sanitizes_tokens_and_writes_bounded_jsonl() {
        let mut temp_dir = std::env::temp_dir();
        temp_dir.push(format!("aegis_client_log_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);

        let payload = ClientLogPayload {
            level: Some("error".to_string()),
            source: Some("api_client".to_string()),
            message: "Failed with setup_token=secret123 and cst_abcDEF_12345".to_string(),
            path: Some("/?setup_token=secret123".to_string()),
            stack: Some("Error: boom\n  at render".to_string()),
            meta: Some("key=sk-1234567890abcdef".to_string()),
        };

        let written = append_client_log_entry(&temp_dir, &payload);
        assert!(written.is_ok());

        let log_file = temp_dir.join("logs").join("ui_client.log");
        assert!(log_file.exists());
        let content = std::fs::read_to_string(&log_file).unwrap_or_default();
        assert!(!content.contains("secret123"));
        assert!(!content.contains("cst_abcDEF_12345"));
        assert!(!content.contains("sk-1234567890abcdef"));
        assert!(content.contains("setup_token=[REDACTED]"));
        assert!(content.contains("cst_[REDACTED]"));
        assert!(content.contains("sk-[REDACTED]"));

        let parsed: serde_json::Value =
            serde_json::from_str(content.lines().next().unwrap_or("")).unwrap_or_default();
        assert_eq!(parsed["level"], "error");
        assert_eq!(parsed["source"], "api_client");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn client_log_loopback_guard_rejects_proxied_unauthenticated() {
        let loopback = Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51234));
        let clean_headers = HeaderMap::new();
        assert!(is_loopback_non_proxied(loopback, &clean_headers));

        let mut proxied_headers = HeaderMap::new();
        proxied_headers.insert("cf-connecting-ip", HeaderValue::from_static("203.0.113.10"));
        assert!(!is_loopback_non_proxied(loopback, &proxied_headers));

        let remote_peer = Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 12)),
            51234,
        ));
        assert!(!is_loopback_non_proxied(remote_peer, &clean_headers));
    }

    #[test]
    fn node_id_remote_qr_includes_local_tenant_query() {
        assert_eq!(
            build_remote_qr_url(
                "https://connect.orioncrea.com/u/nd_7f3a9c2b",
                Some("nd_7f3a9c2b"),
                "tavo"
            ),
            "https://connect.orioncrea.com/u/nd_7f3a9c2b?tenant=tavo"
        );
        // Sin node_id (legacy): la URL no cambia.
        assert_eq!(
            build_remote_qr_url("https://connect.orioncrea.com/u/tavo", None, "tavo"),
            "https://connect.orioncrea.com/u/tavo"
        );
        // Con query existente usa & y codifica el tenant.
        assert_eq!(
            build_remote_qr_url(
                "https://connect.orioncrea.com/u/nd_aaa?lang=es",
                Some("nd_aaa"),
                "tavo dev"
            ),
            "https://connect.orioncrea.com/u/nd_aaa?lang=es&tenant=tavo%20dev"
        );
    }

    #[test]
    fn relay_target_is_loopback_detects_local_relays_only() {
        for url in [
            "ws://127.0.0.1:8083/ws/connect",
            "http://127.0.0.1:8083/u/tavo",
            "https://localhost:8443/u/tavo?setup_token=x",
            "[::1]:8083/u/tavo",
            "wss://user:pass@[::1]:8083/ws/connect",
            "0.0.0.0:8090",
        ] {
            assert!(
                relay_target_is_loopback(url),
                "Expected loopback relay: {url}"
            );
        }

        for url in [
            "wss://relay.example.com/ws/connect",
            "https://aegistest.orioncrea.com/u/tavo",
            "http://192.168.1.8:8090",
            "https://127.0.0.1.evil.example/u/tavo",
            "",
        ] {
            assert!(
                !relay_target_is_loopback(url),
                "Expected non-loopback relay: {url}"
            );
        }
    }

    #[test]
    fn sanitize_diagnostics_text_redacts_tokens_and_api_keys() {
        let raw = "key=gsk_abcdefghijklmnopqrstuvwxyz1234 setup_token=secret999";
        let cleaned = sanitize_diagnostics_text(raw, 200);
        assert!(!cleaned.contains("gsk_abcdefghijklmnopqrstuvwxyz1234"));
        assert!(!cleaned.contains("secret999"));
    }

    #[test]
    fn build_diagnostics_github_issue_formats_clean_markdown_without_tenant_id() {
        let bundle = serde_json::json!({
            "report_id": "rep_deadbeef",
            "created_at": "2026-12-30T22:00:00Z",
            "tenant_id": "private_tenant_should_not_leak",
            "app_version": "0.1.110",
            "os": "windows",
            "category": "chat",
            "description": "Message got stuck on streaming\nSecond line details",
            "current_view": "chat",
            "client_errors": ["TypeError: boom"],
            "server_logs": ["INFO ok", "WARN retry"]
        });
        let (title, body, labels) = build_diagnostics_github_issue(&bundle);
        assert_eq!(title, "[chat] Message got stuck on streaming");
        assert!(labels.contains(&"tester-report".to_string()));
        assert!(labels.contains(&"area:chat".to_string()));
        assert!(body.contains("rep_deadbeef"));
        assert!(body.contains("Client Errors (1)"));
        assert!(body.contains("Server Logs Tail (2 lines, sanitized)"));
        assert!(!body.contains("private_tenant_should_not_leak"));
    }

    #[test]
    fn is_newer_release_tag_compares_semver_triplets() {
        assert!(super::is_newer_release_tag("0.1.122", "v0.4.0"));
        assert!(super::is_newer_release_tag("v0.4.0", "v0.4.1"));
        assert!(!super::is_newer_release_tag("0.4.0", "v0.4.0"));
        assert!(!super::is_newer_release_tag("0.4.1", "v0.4.0"));
        assert!(!super::is_newer_release_tag("0.4.0", "shell-ui-v1.47.0"));
    }
}
