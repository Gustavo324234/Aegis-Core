use super::google::{GoogleCallbackQuery, GoogleClientConfigBody, GoogleStartBody};
use super::{
    fetch_provider_email, now_epoch, render_callback_for_flow, render_callback_html_for,
    resolve_oauth_redirect_and_state, PendingOAuthFlow, OAUTH_FLOW_TTL_SECS,
};
use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use ank_core::enclave::TenantDB;
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::Html,
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::json;
use sha2::{Digest, Sha256};

pub async fn get_spotify_access_token(
    auth: CitadelAuthenticated,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let http = std::sync::Arc::new(reqwest::Client::new());
    let token = ank_core::oauth::get_or_refresh_token_for_tenant(
        &http,
        &auth.tenant_id,
        &auth.session_key_hash,
        "spotify",
        false,
    )
    .await
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;

    Ok(Json(json!({ "access_token": token })))
}

pub async fn save_spotify_config(
    auth: CitadelAuthenticated,
    Json(body): Json<GoogleClientConfigBody>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    if body.clear {
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
            db.clear_oauth_client_config("spotify")
        })
        .await
        .map_err(AegisHttpError::Internal)?;
        return Ok(Json(json!({ "success": true, "cleared": true })));
    }

    let trimmed_id = body.client_id.trim().to_string();
    if trimmed_id.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "El Client ID de Spotify es obligatorio".into(),
        ));
    }

    if let Some(ref uri) = body.redirect_uri {
        let u = uri.trim();
        if !u.is_empty() && !u.starts_with("http://") && !u.starts_with("https://") {
            return Err(AegisHttpError::BadRequest(
                "La Redirect URI debe comenzar con http:// o https://".into(),
            ));
        }
    }

    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.set_oauth_client_config(
            "spotify",
            &trimmed_id,
            body.client_secret.as_deref(),
            body.redirect_uri.as_deref(),
        )
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    Ok(Json(json!({ "success": true })))
}

pub async fn start_spotify_oauth(
    State(state): State<crate::AppState>,
    auth: CitadelAuthenticated,
    headers: HeaderMap,
    Json(body): Json<GoogleStartBody>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let creds = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        |db| Ok(ank_core::oauth::resolve_client_credentials(db, "spotify")),
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    let client_id = creds
        .client_id
        .unwrap_or_else(|| ank_core::oauth::DEFAULT_SPOTIFY_CLIENT_ID.to_string());

    let tunnel_url = state.tunnel_url.read().await.clone();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let (redirect_uri, oauth_state) = resolve_oauth_redirect_and_state(
        tunnel_url.as_deref(),
        &headers,
        creds.redirect_uri,
        body.redirect_uri,
        "spotify",
        &auth.tenant_id,
        &nonce,
    );
    let client_mode = if body.client.as_deref() == Some("mobile") {
        "mobile".to_string()
    } else {
        "web".to_string()
    };
    let scopes = [
        "user-read-playback-state",
        "user-modify-playback-state",
        "user-read-currently-playing",
        "streaming",
        "playlist-read-private",
        "user-read-email",
    ];
    let scope_str = scopes.join(" ");

    let code_verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let challenge_hash = Sha256::digest(code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(challenge_hash);

    let now = now_epoch();
    state
        .pending_oauth_flows
        .retain(|_, v| now.saturating_sub(v.created_at) <= OAUTH_FLOW_TTL_SECS);
    state.pending_oauth_flows.insert(
        oauth_state.clone(),
        PendingOAuthFlow {
            tenant_id: auth.tenant_id,
            session_key_hash: auth.session_key_hash,
            code_verifier,
            redirect_uri: redirect_uri.clone(),
            client_id: client_id.clone(),
            client_secret: creds.client_secret,
            client_mode,
            created_at: now,
        },
    );

    let auth_url = reqwest::Url::parse_with_params(
        "https://accounts.spotify.com/authorize",
        &[
            ("client_id", client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", scope_str.as_str()),
            ("state", oauth_state.as_str()),
            ("code_challenge", code_challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("show_dialog", "true"),
        ],
    )
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("URL build error: {}", e)))?;

    Ok(Json(json!({
        "auth_url": auth_url.as_str(),
        "redirect_uri": redirect_uri,
        "scopes": scopes,
    })))
}

pub async fn spotify_oauth_callback(
    State(state): State<crate::AppState>,
    Query(query): Query<GoogleCallbackQuery>,
) -> (StatusCode, Html<String>) {
    if let Some(err) = query.error {
        let desc = query
            .error_description
            .unwrap_or_else(|| "Autorización rechazada o cancelada.".to_string());
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html_for(
                "spotify",
                false,
                "Autorización de Spotify cancelada",
                &format!("Spotify devolvió '{}': {}", err, desc),
                None,
            ),
        );
    }

    let Some(state_key) = query.state.as_deref().filter(|s| !s.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html_for(
                "spotify",
                false,
                "Solicitud inválida",
                "Falta el parámetro `state` en la respuesta de Spotify.",
                None,
            ),
        );
    };

    let Some((_, flow)) = state.pending_oauth_flows.remove(state_key) else {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html_for(
                "spotify",
                false,
                "Sesión OAuth expirada",
                "No se encontró un flujo OAuth activo para este código (expira a los 10 minutos). Intentá conectar de nuevo.",
                None,
            ),
        );
    };

    if now_epoch().saturating_sub(flow.created_at) > OAUTH_FLOW_TTL_SECS {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html_for(
                "spotify",
                false,
                "Sesión OAuth expirada",
                "El flujo OAuth expiró (10 minutos). Intentá conectar de nuevo.",
                None,
            ),
        );
    }

    let Some(code) = query.code.as_deref().filter(|s| !s.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html_for(
                "spotify",
                false,
                "Falta código OAuth",
                "Spotify no envió el parámetro `code`.",
                None,
            ),
        );
    };

    let mut form_params: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", &flow.redirect_uri),
        ("client_id", &flow.client_id),
        ("code_verifier", &flow.code_verifier),
    ];
    if let Some(ref secret) = flow.client_secret {
        form_params.push(("client_secret", secret));
    }

    let client = reqwest::Client::new();
    let token_res = match client
        .post("https://accounts.spotify.com/api/token")
        .form(&form_params)
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                render_callback_html_for(
                    "spotify",
                    false,
                    "Error al contactar Spotify",
                    &format!("No se pudo conectar con accounts.spotify.com: {}", e),
                    None,
                ),
            );
        }
    };

    let status_code = token_res.status();
    let token_json: serde_json::Value = match token_res.json().await {
        Ok(j) => j,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                render_callback_html_for(
                    "spotify",
                    false,
                    "Respuesta inválida de Spotify",
                    &ank_core::chal::autocorrect::redact_secrets(&format!(
                        "No se pudo leer el JSON del token: {}",
                        e
                    )),
                    None,
                ),
            );
        }
    };

    let Some(access_token) = token_json["access_token"].as_str() else {
        let err = token_json["error_description"]
            .as_str()
            .or_else(|| token_json["error"].as_str())
            .unwrap_or("Spotify no devolvió access_token (revisá Client ID y Redirect URI).");
        let safe_err = ank_core::chal::autocorrect::redact_secrets(err);
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html_for(
                "spotify",
                false,
                &format!("Error OAuth ({})", status_code),
                &safe_err,
                None,
            ),
        );
    };

    let refresh_token = token_json["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from);
    let expires_in = token_json["expires_in"].as_u64().unwrap_or(3600);
    let scope = token_json["scope"].as_str().unwrap_or("").to_string();
    let email = fetch_provider_email("spotify", access_token).await;

    let access_token_owned = access_token.to_string();
    let refresh_token_owned = refresh_token.clone();
    let scope_owned = scope.clone();
    let email_owned = email.clone();
    let save_res = TenantDB::with_async(
        flow.tenant_id.clone(),
        flow.session_key_hash.clone(),
        move |db| {
            let existing_rt = db.get_refresh_token("spotify").ok().flatten();
            let effective_rt = refresh_token_owned.as_deref().or(existing_rt.as_deref());
            db.set_oauth_token(
                "spotify",
                &access_token_owned,
                effective_rt,
                expires_in,
                &scope_owned,
            )?;
            if let Some(ref em) = email_owned {
                db.set_oauth_email("spotify", em)?;
            }
            Ok(())
        },
    )
    .await;

    if let Err(e) = save_res {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            render_callback_html_for(
                "spotify",
                false,
                "Error guardando credenciales",
                &format!("No se pudo guardar el token en TenantDB: {}", e),
                None,
            ),
        );
    }

    let summary = match email.as_deref() {
        Some(em) => format!("Cuenta {} conectada correctamente a Aegis OS.", em),
        None => "Spotify conectado correctamente a Aegis OS.".to_string(),
    };

    (
        StatusCode::OK,
        render_callback_for_flow(
            &flow.client_mode,
            "spotify",
            true,
            "Spotify conectado",
            &summary,
            email.as_deref(),
        ),
    )
}
