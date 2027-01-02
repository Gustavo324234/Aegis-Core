use crate::{
    citadel::{extract_session_token, hash_passphrase, CitadelError},
    error::AegisHttpError,
    rate_limiter::{AuthRateLimiter, RateLimitOutcome},
    routes::status::OptionalPeerAddr,
    state::AppState,
};
use ank_core::enclave::MasterEnclave;
use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
use serde::Deserialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use utoipa::ToSchema;

const MIN_PASSPHRASE_CHARS: usize = 6;
const BOOTSTRAP_RATE_BUCKET: &str = "__bootstrap_setup__";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/bootstrap-status", axum::routing::get(bootstrap_status))
        .route("/session", axum::routing::get(resume_session))
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/setup", post(setup))
        .route("/setup-token", post(setup_token))
        .route("/change_password", post(change_password))
        .route("/quick-personal-setup", post(quick_personal_setup))
        .route("/invite/:token", axum::routing::get(get_invite_status))
        .route("/invite/:token/accept", post(accept_invite))
}

#[derive(serde::Serialize)]
pub struct InviteStatusResponse {
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily_global_quota: Option<u32>,
}

#[derive(Deserialize)]
pub struct AcceptInviteRequest {
    pub username: String,
    pub passphrase: String,
}

async fn get_invite_status(
    State(state): State<AppState>,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Result<Json<InviteStatusResponse>, AegisHttpError> {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Ok(Json(InviteStatusResponse {
            valid: false,
            expires_at: None,
            daily_global_quota: None,
        }));
    }
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    match enclave.get_invite_status(trimmed).await {
        Ok(Some((expires_at, daily_global_quota))) => Ok(Json(InviteStatusResponse {
            valid: true,
            expires_at: Some(expires_at),
            daily_global_quota,
        })),
        Ok(None) => Ok(Json(InviteStatusResponse {
            valid: false,
            expires_at: None,
            daily_global_quota: None,
        })),
        Err(e) => Err(AegisHttpError::Kernel(e.to_string())),
    }
}

async fn accept_invite(
    State(state): State<AppState>,
    OptionalPeerAddr(peer): OptionalPeerAddr,
    axum::extract::Path(token): axum::extract::Path<String>,
    Json(body): Json<AcceptInviteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let ip = peer
        .map(|a| a.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    if let RateLimitOutcome::Blocked { retry_after_secs } = state
        .auth_rate_limiter
        .check_and_record_failed(ip, "__invite_accept__")
    {
        return Err(AegisHttpError::RateLimitExceeded(retry_after_secs));
    }

    let username = body.username.trim().to_ascii_lowercase();
    if username.len() < 2
        || username.len() > 32
        || !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(AegisHttpError::BadRequest(
            "Username must be 2–32 chars (letters, numbers, '_' or '-')".into(),
        ));
    }
    if body.passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(AegisHttpError::BadRequest(format!(
            "Password must be at least {MIN_PASSPHRASE_CHARS} characters long"
        )));
    }

    let pw_hash = hash_passphrase(&body.passphrase);
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let (_port, daily_quota) = enclave
        .accept_invite(token.trim(), &username, &pw_hash)
        .await
        .map_err(|e| {
            let msg = e.to_string();
            if msg.contains("INVITE_INVALID_OR_EXPIRED") {
                AegisHttpError::BadRequest(
                    "Invite link is invalid, expired, or already used".into(),
                )
            } else {
                AegisHttpError::BadRequest(msg)
            }
        })?;

    if let Some(q) = daily_quota {
        state
            .router
            .read()
            .await
            .fair_share
            .set_tenant_daily_limit(&username, q as usize)
            .await;
    }

    state.auth_rate_limiter.reset(ip, "__invite_accept__");
    Ok(Json(serde_json::json!({
        "status": "created",
        "tenant_id": username,
        "daily_global_quota": daily_quota,
        "message": "Account created successfully. You can sign in now."
    })))
}

#[derive(Deserialize, ToSchema)]
pub struct AuthRequest {
    #[schema(example = "admin")]
    pub tenant_id: String,
    #[schema(format = "password")]
    pub session_key: String,
}

#[derive(Deserialize, ToSchema)]
pub struct AdminSetupRequest {
    #[schema(example = "admin")]
    pub username: String,
    #[schema(format = "password")]
    pub passphrase: String,
    /// CORE-371: Setup token is mandatory across all bootstrap endpoints.
    #[serde(default)]
    #[schema(example = "SETUP-XXXX-XXXX")]
    pub setup_token: String,
}

#[derive(Deserialize, ToSchema)]
pub struct SetupTokenRequest {
    #[schema(example = "admin")]
    pub username: String,
    #[schema(format = "password")]
    pub password: String,
    #[schema(example = "SETUP-XXXX-XXXX")]
    pub setup_token: String,
}

#[derive(Deserialize, ToSchema)]
pub struct ChangePasswordRequest {
    #[schema(example = "tenant_001")]
    pub tenant_id: String,
    #[schema(format = "password")]
    pub current_password: String,
    #[schema(format = "password")]
    pub new_password: String,
}

#[derive(serde::Serialize, ToSchema)]
pub struct LoginResponse {
    pub message: String,
    pub status: String,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in_secs: Option<u64>,
}

#[derive(serde::Serialize, ToSchema)]
pub struct LogoutResponse {
    pub revoked: bool,
}

#[derive(serde::Serialize, ToSchema)]
pub struct SetupResponse {
    pub status: String,
    pub message: String,
    pub factory_reset_applied: bool,
}

#[derive(serde::Serialize, ToSchema)]
pub struct SetupTokenResponse {
    pub success: bool,
    pub factory_reset_applied: bool,
}

#[derive(serde::Serialize, ToSchema)]
pub struct ChangePasswordResponse {
    pub success: bool,
    pub message: String,
}

#[derive(Deserialize, ToSchema)]
pub struct ExtraSetupKey {
    #[schema(example = "groq")]
    pub provider: String,
    #[schema(format = "password", example = "gsk_...")]
    pub api_key: String,
}

#[derive(Deserialize, ToSchema)]
pub struct QuickPersonalSetupRequest {
    #[schema(example = "alex")]
    pub username: String,
    #[schema(format = "password", example = "MiClaveSegura123")]
    pub passphrase: String,
    #[schema(example = "gemini")]
    pub provider: String,
    #[schema(format = "password", example = "AIzaSy...")]
    pub api_key: Option<String>,
    #[schema(example = "gemini-2.5-flash")]
    pub model_name: Option<String>,
    #[schema(example = "SETUP-XXXX-XXXX")]
    pub setup_token: Option<String>,
    #[serde(default)]
    pub extra_keys: Vec<ExtraSetupKey>,
}

#[derive(serde::Serialize, ToSchema)]
pub struct QuickPersonalSetupResponse {
    pub status: String,
    pub tenant_id: String,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in_secs: Option<u64>,
}

#[derive(serde::Serialize, ToSchema)]
pub struct BootstrapStatusResponse {
    pub initialized: bool,
    pub requires_setup_token: bool,
}

fn is_loopback_host_str(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let bare = if let Some(bracketed) = h.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        h.rsplit_once(':')
            .map(|(left, _)| left)
            .unwrap_or(h.as_str())
    };
    matches!(bare, "localhost" | "127.0.0.1" | "::1")
}

/// Returns true only when the bootstrap request originates directly from the
/// local loopback interface without reverse-proxy headers or external origins.
fn is_local_trusted_bootstrap(peer_addr: Option<SocketAddr>, headers: &HeaderMap) -> bool {
    if !crate::routes::status::is_loopback_non_proxied(peer_addr, headers) {
        return false;
    }
    if let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) {
        let Ok(url) = reqwest::Url::parse(origin.trim()) else {
            return false;
        };
        let Some(host) = url.host_str() else {
            return false;
        };
        if !is_loopback_host_str(host) {
            return false;
        }
    }
    if let Some(host_hdr) = headers.get("host").and_then(|v| v.to_str().ok()) {
        if !is_loopback_host_str(host_hdr) {
            return false;
        }
    }
    true
}

pub async fn bootstrap_status(
    State(state): State<AppState>,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
    headers: HeaderMap,
) -> Result<Json<BootstrapStatusResponse>, AegisHttpError> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let initialized = enclave
        .admin_exists()
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
    let local_trusted = is_local_trusted_bootstrap(peer_addr, &headers);
    Ok(Json(BootstrapStatusResponse {
        initialized,
        requires_setup_token: !initialized && !local_trusted,
    }))
}

pub(crate) fn client_ip(peer_addr: Option<SocketAddr>, headers: &HeaderMap) -> IpAddr {
    let Some(addr) = peer_addr else {
        return IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    };
    let peer_ip = addr.ip();
    if !peer_ip.is_loopback() {
        return peer_ip;
    }

    if let Some(cf_ip) = headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
    {
        return cf_ip;
    }

    if let Some(real_ip) = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
    {
        return real_ip;
    }

    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        let mut last_valid: Option<IpAddr> = None;
        for part in xff.rsplit(',') {
            if let Ok(parsed) = part.trim().parse::<IpAddr>() {
                if !parsed.is_loopback() {
                    return parsed;
                }
                if last_valid.is_none() {
                    last_valid = Some(parsed);
                }
            }
        }
        if let Some(valid) = last_valid {
            return valid;
        }
    }

    peer_ip
}

fn validate_new_passphrase(raw: &str) -> Result<(), AegisHttpError> {
    if raw.trim().is_empty() || raw.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(AegisHttpError::BadRequest(format!(
            "Passphrase must be at least {} characters long",
            MIN_PASSPHRASE_CHARS
        )));
    }
    Ok(())
}

/// CORE-371: Atomic, rate-limited Master Admin bootstrap enforcing a valid `setup_token`.
async fn bootstrap_master_with_token(
    enclave: &MasterEnclave,
    rate_limiter: &AuthRateLimiter,
    ip: IpAddr,
    username: &str,
    raw_password: &str,
    setup_token: &str,
) -> Result<(), AegisHttpError> {
    match rate_limiter.check_and_record_failed(ip, BOOTSTRAP_RATE_BUCKET) {
        RateLimitOutcome::Blocked { retry_after_secs } => {
            return Err(AegisHttpError::RateLimitExceeded(retry_after_secs));
        }
        RateLimitOutcome::Allowed { .. } => {}
    }

    let trimmed_user = username.trim();
    if trimmed_user.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "Username cannot be empty".to_string(),
        ));
    }
    validate_new_passphrase(raw_password)?;

    let trimmed_token = setup_token.trim();
    if trimmed_token.is_empty() {
        return Err(AegisHttpError::Citadel(CitadelError::Unauthorized));
    }

    if enclave
        .admin_exists()
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?
    {
        return Err(AegisHttpError::Forbidden(
            "Master Admin is already initialized".to_string(),
        ));
    }

    let valid = enclave
        .validate_setup_token_only(trimmed_token)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    if !valid {
        return Err(AegisHttpError::Citadel(CitadelError::Unauthorized));
    }

    let hash = hash_passphrase(raw_password);
    enclave
        .initialize_master(trimmed_user, &hash)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    enclave
        .consume_setup_token(trimmed_token)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    rate_limiter.reset(ip, BOOTSTRAP_RATE_BUCKET);
    Ok(())
}

pub async fn resume_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Json<serde_json::Value> {
    let token = crate::citadel::extract_session_token(&headers)
        .or_else(|| crate::citadel::extract_session_cookie(&headers));
    let Some(tok) = token else {
        return Json(serde_json::json!({ "authenticated": false }));
    };
    match state.session_store.resolve(&tok, None) {
        Ok(auth) => Json(serde_json::json!({
            "authenticated": true,
            "tenant_id": auth.tenant_id,
            "role": if auth.is_master { "owner" } else { "tenant" },
            "session_token": tok,
        })),
        Err(_) => Json(serde_json::json!({ "authenticated": false })),
    }
}

fn attach_session_cookie(
    mut resp: axum::response::Response,
    headers: &HeaderMap,
    token: &str,
    ttl_secs: u64,
) -> axum::response::Response {
    let cookie = crate::citadel::build_session_cookie(token, ttl_secs, headers);
    if let Ok(val) = axum::http::HeaderValue::from_str(&cookie) {
        resp.headers_mut()
            .insert(axum::http::header::SET_COOKIE, val);
    }
    resp
}

#[utoipa::path(
    post,
    path = "/api/auth/login",
    tag = "auth",
    request_body = AuthRequest,
    responses(
        (status = 200, description = "Authentication successful", body = LoginResponse),
        (status = 401, description = "Invalid credentials"),
        (status = 429, description = "Rate limit exceeded")
    )
)]
pub async fn login(
    State(state): State<AppState>,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
    headers: HeaderMap,
    Json(body): Json<AuthRequest>,
) -> Result<axum::response::Response, AegisHttpError> {
    use axum::response::IntoResponse;
    let ip = client_ip(peer_addr, &headers);

    match state
        .auth_rate_limiter
        .check_and_record_failed(ip, &body.tenant_id)
    {
        RateLimitOutcome::Blocked { retry_after_secs } => {
            return Err(AegisHttpError::RateLimitExceeded(retry_after_secs));
        }
        RateLimitOutcome::Allowed {
            remaining,
            reset_in_secs: _,
        } => {
            tracing::warn!(
                ip = %ip,
                tenant_id = %body.tenant_id,
                remaining_attempts = remaining,
                "Auth attempt recorded"
            );
        }
    }

    let hash = hash_passphrase(&body.session_key);
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };

    match enclave.authenticate_tenant(&body.tenant_id, &hash).await {
        Ok(true) => {
            state.auth_rate_limiter.reset(ip, &body.tenant_id);
            let tenant_role = enclave
                .get_tenant_role(&body.tenant_id)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| "tenant".to_string());
            let is_owner = tenant_role == "owner"
                || enclave
                    .authenticate_master(&body.tenant_id, &hash)
                    .await
                    .unwrap_or(false);
            let role_label = if is_owner { "owner" } else { "tenant" };
            let (token, ttl) = state.session_store.issue(&body.tenant_id, &hash, is_owner);
            let resp = Json(LoginResponse {
                message: "Citadel Handshake Successful".to_string(),
                status: "authenticated".to_string(),
                role: role_label.to_string(),
                session_token: Some(token.clone()),
                expires_in_secs: Some(ttl),
            })
            .into_response();
            return Ok(attach_session_cookie(resp, &headers, &token, ttl));
        }
        Err(e) if e.to_string().contains("PASSWORD_MUST_CHANGE") => {
            state.auth_rate_limiter.reset(ip, &body.tenant_id);
            return Ok(Json(LoginResponse {
                message: "Password rotation required".to_string(),
                status: "password_must_change".to_string(),
                role: "tenant".to_string(),
                session_token: None,
                expires_in_secs: None,
            })
            .into_response());
        }
        _ => {}
    }

    let is_master = enclave
        .authenticate_master(&body.tenant_id, &hash)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    if is_master {
        state.auth_rate_limiter.reset(ip, &body.tenant_id);
        let (token, ttl) = state.session_store.issue(&body.tenant_id, &hash, true);
        let resp = Json(LoginResponse {
            message: "Citadel Handshake Successful".to_string(),
            status: "authenticated".to_string(),
            role: "admin".to_string(),
            session_token: Some(token.clone()),
            expires_in_secs: Some(ttl),
        })
        .into_response();
        return Ok(attach_session_cookie(resp, &headers, &token, ttl));
    }

    Err(AegisHttpError::Citadel(CitadelError::Unauthorized))
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> axum::response::Response {
    use axum::response::IntoResponse;
    let revoked = extract_session_token(&headers)
        .or_else(|| crate::citadel::extract_session_cookie(&headers))
        .map(|tok| state.session_store.revoke_token(&tok))
        .unwrap_or(false);
    let mut resp = Json(LogoutResponse { revoked }).into_response();
    let clear = crate::citadel::build_clear_session_cookie(&headers);
    if let Ok(val) = axum::http::HeaderValue::from_str(&clear) {
        resp.headers_mut()
            .insert(axum::http::header::SET_COOKIE, val);
    }
    resp
}

#[utoipa::path(
    post,
    path = "/api/auth/setup",
    tag = "auth",
    request_body = AdminSetupRequest,
    responses(
        (status = 200, description = "Master admin initialized", body = SetupResponse),
        (status = 401, description = "Missing, invalid, or expired setup token"),
        (status = 403, description = "Already initialized"),
        (status = 429, description = "Rate limit exceeded")
    )
)]
pub async fn setup(
    State(state): State<AppState>,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
    headers: HeaderMap,
    Json(body): Json<AdminSetupRequest>,
) -> Result<Json<SetupResponse>, AegisHttpError> {
    let ip = client_ip(peer_addr, &headers);
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    bootstrap_master_with_token(
        &enclave,
        &state.auth_rate_limiter,
        ip,
        &body.username,
        &body.passphrase,
        &body.setup_token,
    )
    .await?;

    let _ = std::fs::remove_file(state.config.data_dir.join("setup_url.txt"));

    Ok(Json(SetupResponse {
        status: "success".to_string(),
        message: "Master Admin initialized".to_string(),
        factory_reset_applied: true,
    }))
}

#[utoipa::path(
    post,
    path = "/api/auth/setup-token",
    tag = "auth",
    request_body = SetupTokenRequest,
    responses(
        (status = 200, description = "Setup completed", body = SetupTokenResponse),
        (status = 401, description = "Invalid or expired setup token"),
        (status = 403, description = "Already initialized"),
        (status = 429, description = "Rate limit exceeded")
    )
)]
pub async fn setup_token(
    State(state): State<AppState>,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
    headers: HeaderMap,
    Json(body): Json<SetupTokenRequest>,
) -> Result<Json<SetupTokenResponse>, AegisHttpError> {
    let ip = client_ip(peer_addr, &headers);
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    bootstrap_master_with_token(
        &enclave,
        &state.auth_rate_limiter,
        ip,
        &body.username,
        &body.password,
        &body.setup_token,
    )
    .await?;

    let _ = std::fs::remove_file(state.config.data_dir.join("setup_url.txt"));

    Ok(Json(SetupTokenResponse {
        success: true,
        factory_reset_applied: true,
    }))
}

#[utoipa::path(
    post,
    path = "/api/auth/change_password",
    tag = "auth",
    request_body = ChangePasswordRequest,
    responses(
        (status = 200, description = "Password changed", body = ChangePasswordResponse),
        (status = 400, description = "Weak new password"),
        (status = 401, description = "Invalid current password"),
        (status = 429, description = "Rate limit exceeded")
    )
)]
pub async fn change_password(
    State(state): State<AppState>,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordRequest>,
) -> Result<Json<ChangePasswordResponse>, AegisHttpError> {
    let ip = client_ip(peer_addr, &headers);

    match state
        .auth_rate_limiter
        .check_and_record_failed(ip, &body.tenant_id)
    {
        RateLimitOutcome::Blocked { retry_after_secs } => {
            return Err(AegisHttpError::RateLimitExceeded(retry_after_secs));
        }
        RateLimitOutcome::Allowed { .. } => {}
    }

    validate_new_passphrase(&body.new_password)?;
    if body.new_password == body.current_password {
        return Err(AegisHttpError::BadRequest(
            "New password must differ from current password".to_string(),
        ));
    }

    let current_hash = hash_passphrase(&body.current_password);
    let new_hash = hash_passphrase(&body.new_password);

    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };

    let is_master = enclave
        .authenticate_master(&body.tenant_id, &current_hash)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    if is_master {
        enclave
            .reset_master_password(&body.tenant_id, &new_hash)
            .await
            .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
        if enclave
            .get_tenant_role(&body.tenant_id)
            .await
            .ok()
            .flatten()
            .is_some()
        {
            enclave
                .reset_tenant_password(&body.tenant_id, &new_hash)
                .await
                .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
            ank_core::enclave::TenantDB::evict_tenant(&body.tenant_id);
        }
        state.session_store.revoke_tenant(&body.tenant_id);
        state.auth_rate_limiter.reset(ip, &body.tenant_id);
        return Ok(Json(ChangePasswordResponse {
            success: true,
            message: "Password updated successfully".to_string(),
        }));
    }

    // Verificar la contraseña actual usando authenticate_tenant
    // Ignoramos PASSWORD_MUST_CHANGE — el usuario está intentando cambiarla ahora mismo
    let current_valid = match enclave
        .authenticate_tenant(&body.tenant_id, &current_hash)
        .await
    {
        Ok(valid) => valid,
        Err(e) if e.to_string().contains("PASSWORD_MUST_CHANGE") => true,
        Err(_) => false,
    };

    if !current_valid {
        return Err(AegisHttpError::Citadel(CitadelError::Unauthorized));
    }

    enclave
        .reset_tenant_password(&body.tenant_id, &new_hash)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    state.session_store.revoke_tenant(&body.tenant_id);
    ank_core::enclave::TenantDB::evict_tenant(&body.tenant_id);
    state.auth_rate_limiter.reset(ip, &body.tenant_id);

    Ok(Json(ChangePasswordResponse {
        success: true,
        message: "Password updated successfully".to_string(),
    }))
}

#[allow(clippy::too_many_arguments)]
async fn execute_quick_personal_bootstrap(
    enclave: &MasterEnclave,
    rate_limiter: &AuthRateLimiter,
    peer_addr: Option<SocketAddr>,
    headers: &HeaderMap,
    raw_username: &str,
    raw_passphrase: &str,
    setup_token: Option<&str>,
) -> Result<(String, IpAddr), AegisHttpError> {
    let ip = client_ip(peer_addr, headers);

    match rate_limiter.check_and_record_failed(ip, BOOTSTRAP_RATE_BUCKET) {
        RateLimitOutcome::Blocked { retry_after_secs } => {
            return Err(AegisHttpError::RateLimitExceeded(retry_after_secs));
        }
        RateLimitOutcome::Allowed { .. } => {}
    }

    let username = raw_username.trim().to_lowercase();
    if username.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "Username cannot be empty".to_string(),
        ));
    }
    if matches!(username.as_str(), "admin" | "root" | "default" | "system") {
        return Err(AegisHttpError::BadRequest(
            "Username is reserved".to_string(),
        ));
    }

    if raw_passphrase.chars().count() < 8 {
        return Err(AegisHttpError::BadRequest(
            "Passphrase must be at least 8 characters long".to_string(),
        ));
    }

    if enclave
        .admin_exists()
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?
    {
        return Err(AegisHttpError::Forbidden(
            "Master Admin is already initialized".to_string(),
        ));
    }

    // CORE-419: Direct non-proxied loopback installations skip manual setup_token;
    // remote, proxied, or cross-origin requests still enforce a valid setup_token.
    let provided_tok = setup_token.map(str::trim).filter(|s| !s.is_empty());
    let consumed_tok = if let Some(tok) = provided_tok {
        let valid = enclave
            .validate_setup_token_only(tok)
            .await
            .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
        if !valid {
            return Err(AegisHttpError::Citadel(CitadelError::Unauthorized));
        }
        Some(tok)
    } else if is_local_trusted_bootstrap(peer_addr, headers) {
        None
    } else {
        return Err(AegisHttpError::Citadel(CitadelError::Unauthorized));
    };

    let hash = hash_passphrase(raw_passphrase);

    enclave
        .initialize_master(&username, &hash)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    enclave
        .create_owner_tenant(&username, &hash)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    if let Some(tok) = consumed_tok {
        enclave
            .consume_setup_token(tok)
            .await
            .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
    }

    rate_limiter.reset(ip, BOOTSTRAP_RATE_BUCKET);
    Ok((username, ip))
}

fn provider_endpoint_and_default_model(canonical: &str) -> (&'static str, &'static str) {
    match canonical {
        "ollama" => ("http://localhost:11434/v1/chat/completions", "llama3.2"),
        "gemini" => (
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            "gemini-2.5-flash",
        ),
        "openrouter" => (
            "https://openrouter.ai/api/v1/chat/completions",
            "openrouter/free",
        ),
        "groq" => (
            "https://api.groq.com/openai/v1/chat/completions",
            "openai/gpt-oss-120b",
        ),
        "cerebras" => (
            "https://api.cerebras.ai/v1/chat/completions",
            "llama-3.3-70b",
        ),
        "sambanova" => (
            "https://api.sambanova.ai/v1/chat/completions",
            "Meta-Llama-3.3-70B-Instruct",
        ),
        "github" => (
            "https://models.inference.ai.azure.com/chat/completions",
            "gpt-4o-mini",
        ),
        "mistral" => (
            "https://api.mistral.ai/v1/chat/completions",
            "mistral-small-latest",
        ),
        "cohere" => (
            "https://api.cohere.com/compatibility/v1/chat/completions",
            "command-r-plus",
        ),
        "nvidia" => (
            "https://integrate.api.nvidia.com/v1/chat/completions",
            "meta/llama-3.3-70b-instruct",
        ),
        "fireworks" => (
            "https://api.fireworks.ai/inference/v1/chat/completions",
            "accounts/fireworks/models/llama-v3p3-70b-instruct",
        ),
        "together" => (
            "https://api.together.xyz/v1/chat/completions",
            "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        ),
        "deepseek" => (
            "https://api.deepseek.com/v1/chat/completions",
            "deepseek-chat",
        ),
        "anthropic" => (
            "https://openrouter.ai/api/v1/chat/completions",
            "anthropic/claude-sonnet-4-6",
        ),
        "openai" => (
            "https://api.openai.com/v1/chat/completions",
            "openai/gpt-4o-mini",
        ),
        "lm_studio" => ("http://localhost:1234/v1/chat/completions", "local-model"),
        "llama_cpp" => ("http://localhost:8080/v1/chat/completions", "local-model"),
        "vllm" => ("http://localhost:8001/v1/chat/completions", "local-model"),
        "mlx" => ("http://localhost:8080/v1/chat/completions", "local-model"),
        _ => (
            "https://openrouter.ai/api/v1/chat/completions",
            "openrouter/free",
        ),
    }
}

#[utoipa::path(
    post,
    path = "/api/auth/quick-personal-setup",
    tag = "auth",
    request_body = QuickPersonalSetupRequest,
    responses(
        (status = 200, description = "Quick personal setup successful", body = QuickPersonalSetupResponse),
        (status = 400, description = "Invalid request or weak passphrase"),
        (status = 401, description = "Unauthorized: setup token required"),
        (status = 403, description = "Admin already exists"),
        (status = 429, description = "Rate limit exceeded")
    )
)]
pub async fn quick_personal_setup(
    State(state): State<AppState>,
    OptionalPeerAddr(peer_addr): OptionalPeerAddr,
    headers: HeaderMap,
    Json(body): Json<QuickPersonalSetupRequest>,
) -> Result<axum::response::Response, AegisHttpError> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let (username, _ip) = execute_quick_personal_bootstrap(
        &enclave,
        &state.auth_rate_limiter,
        peer_addr,
        &headers,
        &body.username,
        &body.passphrase,
        body.setup_token.as_deref(),
    )
    .await?;

    let _ = std::fs::remove_file(state.config.data_dir.join("setup_url.txt"));

    let hash = hash_passphrase(&body.passphrase);
    let (session_token, expires_in_secs) = state.session_store.issue(&username, &hash, true);

    let canonical_provider = ank_core::router::normalize_provider_id(&body.provider);
    let has_key = body
        .api_key
        .as_deref()
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);

    let is_local_keyless = matches!(
        canonical_provider.as_str(),
        "ollama" | "lm_studio" | "llama_cpp" | "vllm" | "mlx"
    );
    if has_key || is_local_keyless {
        let (api_url_s, default_model_s) = provider_endpoint_and_default_model(&canonical_provider);
        let api_url = api_url_s.to_string();
        let default_model = default_model_s.to_string();

        let raw_model = body.model_name.unwrap_or(default_model);
        let model = match raw_model.trim() {
            "gemini-1.5-flash" | "gemini-1.5-pro" => "gemini-2.5-flash".to_string(),
            other => other.to_string(),
        };
        let key_str = body
            .api_key
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| canonical_provider.clone());

        let bare_hal_model = ank_core::router::bare_model_id(&model, &canonical_provider);

        state
            .hal
            .update_cloud_credentials(api_url.clone(), bare_hal_model, key_str.clone())
            .await;

        let config_to_save = serde_json::json!({
            "configured": true,
            "provider": canonical_provider,
            "api_url": api_url,
            "model_name": model,
            "configured_by": username,
        });

        if let Ok(config_json) = serde_json::to_string_pretty(&config_to_save) {
            let config_path = state.config.data_dir.join("engine_config.json");
            let _ = tokio::fs::write(&config_path, config_json).await;
        }

        let entry = ank_core::router::key_pool::ApiKeyEntry {
            key_id: uuid::Uuid::new_v4().to_string(),
            provider: canonical_provider,
            api_key: key_str,
            api_url: Some(api_url),
            label: Some("Quick Setup Key".to_string()),
            is_active: true,
            rate_limited_until: None,
            active_models: Some(vec![model]),
            is_free_tier: false,
        };

        let router = state.router.read().await;
        let _ = router.add_tenant_key(&username, entry.clone()).await;
        let _ = router.add_global_key(entry).await;

        for extra in body.extra_keys.into_iter().take(5) {
            let trimmed_key = extra.api_key.trim().to_string();
            if trimmed_key.is_empty() {
                continue;
            }
            let extra_provider = ank_core::router::normalize_provider_id(&extra.provider);
            let (extra_url, extra_model) = provider_endpoint_and_default_model(&extra_provider);
            let extra_entry = ank_core::router::key_pool::ApiKeyEntry {
                key_id: uuid::Uuid::new_v4().to_string(),
                provider: extra_provider,
                api_key: trimmed_key,
                api_url: Some(extra_url.to_string()),
                label: Some("Quick Setup Backup Key".to_string()),
                is_active: true,
                rate_limited_until: None,
                active_models: Some(vec![extra_model.to_string()]),
                is_free_tier: false,
            };
            let _ = router.add_tenant_key(&username, extra_entry.clone()).await;
            let _ = router.add_global_key(extra_entry).await;
        }
        router.invalidate_all_sticky().await;
    }

    let resp = {
        use axum::response::IntoResponse;
        Json(QuickPersonalSetupResponse {
            status: "READY".to_string(),
            tenant_id: username,
            role: "owner".to_string(),
            session_token: Some(session_token.clone()),
            expires_in_secs: Some(expires_in_secs),
        })
        .into_response()
    };
    Ok(attach_session_cookie(
        resp,
        &headers,
        &session_token,
        expires_in_secs,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_bootstrap_rejects_missing_or_invalid_setup_token() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        enclave.store_setup_token("SETUP-VALID-TOKEN", 15).await?;
        let limiter = AuthRateLimiter::new(crate::rate_limiter::RateLimitConfig::default());
        let ip = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10));

        // Empty setup_token (legacy /api/auth/setup bypass attempt) must fail with 401
        let empty_err =
            bootstrap_master_with_token(&enclave, &limiter, ip, "admin", "strongpass123", "").await;
        assert!(matches!(
            empty_err,
            Err(AegisHttpError::Citadel(CitadelError::Unauthorized))
        ));
        assert!(!enclave.admin_exists().await?);

        // Wrong setup_token must fail with 401
        let wrong_err = bootstrap_master_with_token(
            &enclave,
            &limiter,
            ip,
            "admin",
            "strongpass123",
            "SETUP-WRONG",
        )
        .await;
        assert!(matches!(
            wrong_err,
            Err(AegisHttpError::Citadel(CitadelError::Unauthorized))
        ));
        assert!(!enclave.admin_exists().await?);

        // Valid setup_token initializes Master Admin and consumes the token
        bootstrap_master_with_token(
            &enclave,
            &limiter,
            ip,
            "admin",
            "strongpass123",
            "SETUP-VALID-TOKEN",
        )
        .await?;
        assert!(enclave.admin_exists().await?);
        assert!(
            enclave
                .authenticate_master("admin", &hash_passphrase("strongpass123"))
                .await?
        );

        // Second bootstrap attempt must fail with 403 Forbidden
        let replay_err = bootstrap_master_with_token(
            &enclave,
            &limiter,
            ip,
            "attacker",
            "strongpass123",
            "SETUP-VALID-TOKEN",
        )
        .await;
        assert!(matches!(replay_err, Err(AegisHttpError::Forbidden(_))));

        Ok(())
    }

    #[tokio::test]
    async fn test_bootstrap_rate_limits_token_bruteforce() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        enclave.store_setup_token("SETUP-REAL-SECRET", 15).await?;
        let limiter = AuthRateLimiter::new(crate::rate_limiter::RateLimitConfig::default());
        let ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 42));

        for _ in 0..5 {
            let _ = bootstrap_master_with_token(
                &enclave,
                &limiter,
                ip,
                "admin",
                "strongpass123",
                "SETUP-GUESS",
            )
            .await;
        }

        // 6th attempt must be blocked with 429 even if token were valid
        let blocked = bootstrap_master_with_token(
            &enclave,
            &limiter,
            ip,
            "admin",
            "strongpass123",
            "SETUP-REAL-SECRET",
        )
        .await;
        assert!(matches!(blocked, Err(AegisHttpError::RateLimitExceeded(_))));
        assert!(!enclave.admin_exists().await?);
        Ok(())
    }

    #[tokio::test]
    async fn test_quick_personal_setup_flow() -> anyhow::Result<()> {
        let enclave = MasterEnclave::new_in_memory().await?;
        assert!(!enclave.admin_exists().await?);

        let hash = hash_passphrase("mypassword123");
        enclave.initialize_master("admin", &hash).await?;
        enclave.create_personal_tenant("alex", &hash).await?;

        assert!(enclave.admin_exists().await?);
        assert!(enclave.authenticate_master("admin", &hash).await?);
        // Tenant is authenticated and does NOT require password change
        assert!(enclave.authenticate_tenant("alex", &hash).await?);

        Ok(())
    }

    #[test]
    fn test_client_ip_resolves_proxied_and_blocks_spoofing() -> anyhow::Result<()> {
        use axum::http::HeaderValue;

        let empty_headers = HeaderMap::new();
        assert_eq!(
            client_ip(None, &empty_headers),
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        );

        let loopback_peer = Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40000));
        let public_peer = Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10)),
            40000,
        ));

        let mut cf_headers = HeaderMap::new();
        cf_headers.insert("cf-connecting-ip", HeaderValue::from_static("203.0.113.55"));
        assert_eq!(
            client_ip(loopback_peer, &cf_headers),
            "203.0.113.55".parse::<IpAddr>()?
        );

        let mut xff_headers = HeaderMap::new();
        xff_headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("10.0.0.1, 203.0.113.77"),
        );
        assert_eq!(
            client_ip(loopback_peer, &xff_headers),
            "203.0.113.77".parse::<IpAddr>()?
        );

        // Non-loopback peers cannot spoof client IP via proxy headers
        assert_eq!(
            client_ip(public_peer, &xff_headers),
            "198.51.100.10".parse::<IpAddr>()?
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_quick_personal_setup_loopback_zero_token_and_remote_enforcement(
    ) -> anyhow::Result<()> {
        use axum::http::HeaderValue;

        let enclave = MasterEnclave::new_in_memory().await?;
        enclave.store_setup_token("SETUP-QUICK-VALID", 15).await?;
        let limiter = AuthRateLimiter::new(crate::rate_limiter::RateLimitConfig::default());
        let loopback = Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 50000));
        let empty = HeaderMap::new();

        // Cross-origin request from loopback must be rejected when setup_token is omitted
        let mut cross_origin = HeaderMap::new();
        cross_origin.insert("origin", HeaderValue::from_static("https://evil.example"));
        let cross_err = execute_quick_personal_bootstrap(
            &enclave,
            &limiter,
            loopback,
            &cross_origin,
            "alex",
            "strongpass123",
            None,
        )
        .await;
        assert!(matches!(
            cross_err,
            Err(AegisHttpError::Citadel(CitadelError::Unauthorized))
        ));
        assert!(!enclave.admin_exists().await?);

        // Loopback with proxy headers without setup_token must fail with 401
        // and account rate-limit against the forwarded IP, not 127.0.0.1.
        let mut proxy_hdrs = HeaderMap::new();
        proxy_hdrs.insert("x-forwarded-for", HeaderValue::from_static("198.51.100.88"));
        for _ in 0..5 {
            let err = execute_quick_personal_bootstrap(
                &enclave,
                &limiter,
                loopback,
                &proxy_hdrs,
                "alex",
                "strongpass123",
                Some(""),
            )
            .await;
            assert!(matches!(
                err,
                Err(AegisHttpError::Citadel(CitadelError::Unauthorized))
            ));
        }
        let proxied_blocked = execute_quick_personal_bootstrap(
            &enclave,
            &limiter,
            loopback,
            &proxy_hdrs,
            "alex",
            "strongpass123",
            Some("SETUP-QUICK-VALID"),
        )
        .await;
        assert!(matches!(
            proxied_blocked,
            Err(AegisHttpError::RateLimitExceeded(_))
        ));

        // Direct non-proxied loopback without setup_token succeeds and creates unified Owner
        let (created_user, used_ip) = execute_quick_personal_bootstrap(
            &enclave,
            &limiter,
            loopback,
            &empty,
            "Alex",
            "strongpass123",
            None,
        )
        .await?;
        assert_eq!(created_user, "alex");
        assert_eq!(used_ip, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert!(enclave.admin_exists().await?);
        let hash = hash_passphrase("strongpass123");
        assert!(enclave.authenticate_master("alex", &hash).await?);
        assert!(enclave.authenticate_tenant("alex", &hash).await?);
        assert_eq!(
            enclave.get_tenant_role("alex").await?.as_deref(),
            Some("owner")
        );

        // Second bootstrap attempt fails with 403 Admin already initialized
        let replay = execute_quick_personal_bootstrap(
            &enclave,
            &limiter,
            loopback,
            &empty,
            "bob",
            "strongpass123",
            Some("SETUP-QUICK-VALID"),
        )
        .await;
        assert!(matches!(replay, Err(AegisHttpError::Forbidden(_))));
        Ok(())
    }

    #[test]
    fn provider_endpoint_resolves_extended_free_and_hybrid_catalog() {
        let cases = [
            ("cerebras", "api.cerebras.ai"),
            ("sambanova", "api.sambanova.ai"),
            ("github", "models.inference.ai.azure.com"),
            ("mistral", "api.mistral.ai"),
            ("groq", "api.groq.com"),
            ("gemini", "generativelanguage.googleapis.com"),
            ("openrouter", "openrouter.ai"),
            ("ollama", "localhost:11434"),
            ("cohere", "api.cohere.com"),
            ("nvidia", "integrate.api.nvidia.com"),
            ("fireworks", "api.fireworks.ai"),
            ("together", "api.together.xyz"),
            ("lm_studio", "localhost:1234"),
            ("llama_cpp", "localhost:8080"),
            ("vllm", "localhost:8001"),
            ("mlx", "localhost:8080"),
        ];
        for (provider, expected_host) in cases {
            let (url, model) = provider_endpoint_and_default_model(provider);
            assert!(
                url.contains(expected_host),
                "provider {provider} mapped to unexpected url {url}"
            );
            assert!(!model.is_empty(), "provider {provider} missing model");
        }
    }
}
