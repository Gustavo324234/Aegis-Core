use super::{
    now_epoch, render_callback_for_flow, render_callback_html, resolve_oauth_redirect_and_state,
    PendingOAuthFlow, OAUTH_FLOW_TTL_SECS,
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
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
pub struct GoogleClientConfigBody {
    #[serde(default)]
    pub(super) client_id: String,
    #[serde(default)]
    pub(super) client_secret: Option<String>,
    #[serde(default)]
    pub(super) redirect_uri: Option<String>,
    #[serde(default)]
    pub(super) clear: bool,
}

#[derive(Deserialize, Default)]
pub struct GoogleStartBody {
    #[serde(default)]
    pub(super) redirect_uri: Option<String>,
    #[serde(default)]
    pub(super) include_extra_scopes: bool,
    #[serde(default)]
    pub(super) include_gmail: bool,
    #[serde(default)]
    pub(super) client: Option<String>,
}

#[derive(Deserialize)]
pub struct GoogleCallbackQuery {
    #[serde(default)]
    pub(super) code: Option<String>,
    #[serde(default)]
    pub(super) state: Option<String>,
    #[serde(default)]
    pub(super) error: Option<String>,
    #[serde(default)]
    pub(super) error_description: Option<String>,
}

pub async fn save_google_config(
    State(_state): State<crate::AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<GoogleClientConfigBody>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    if body.clear {
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
            db.clear_oauth_client_config("google")
        })
        .await
        .map_err(AegisHttpError::Internal)?;
        return Ok(Json(json!({ "success": true, "cleared": true })));
    }

    let trimmed_id = body.client_id.trim().to_string();
    if trimmed_id.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "El Client ID de Google es obligatorio".into(),
        ));
    }

    if let Some(ref uri) = body.redirect_uri {
        let u = uri.trim();
        if !u.is_empty() {
            let parsed = reqwest::Url::parse(u)
                .map_err(|_| AegisHttpError::BadRequest("Redirect URI inválida".into()))?;
            let host = parsed.host_str().unwrap_or("");
            let is_loopback = matches!(host, "127.0.0.1" | "localhost" | "::1");
            if parsed.scheme() != "https" && !(parsed.scheme() == "http" && is_loopback) {
                return Err(AegisHttpError::BadRequest(
                    "La Redirect URI debe usar https:// (o http:// solo en localhost)".into(),
                ));
            }
        }
    }

    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.set_oauth_client_config(
            "google",
            &trimmed_id,
            body.client_secret.as_deref(),
            body.redirect_uri.as_deref(),
        )
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    Ok(Json(json!({ "success": true })))
}

pub async fn start_google_oauth(
    State(state): State<crate::AppState>,
    auth: CitadelAuthenticated,
    headers: HeaderMap,
    Json(body): Json<GoogleStartBody>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let creds = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        |db| Ok(ank_core::oauth::resolve_client_credentials(db, "google")),
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    let client_id = creds
        .client_id
        .unwrap_or_else(|| ank_core::oauth::DEFAULT_GOOGLE_CLIENT_ID.to_string());

    let tunnel_url = state.tunnel_url.read().await.clone();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let (redirect_uri, oauth_state) = resolve_oauth_redirect_and_state(
        tunnel_url.as_deref(),
        &headers,
        creds.redirect_uri,
        body.redirect_uri,
        "google",
        &auth.tenant_id,
        &nonce,
    );
    let client_mode = if body.client.as_deref() == Some("mobile") {
        "mobile".to_string()
    } else {
        "web".to_string()
    };
    let mut scopes = vec![
        "https://www.googleapis.com/auth/calendar",
        "https://www.googleapis.com/auth/userinfo.email",
        "https://www.googleapis.com/auth/userinfo.profile",
    ];
    if body.include_extra_scopes {
        scopes.extend([
            "https://www.googleapis.com/auth/youtube.readonly",
            "https://www.googleapis.com/auth/drive.readonly",
            "https://www.googleapis.com/auth/gmail.readonly",
        ]);
    } else if body.include_gmail {
        scopes.push("https://www.googleapis.com/auth/gmail.readonly");
    }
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
        "https://accounts.google.com/o/oauth2/v2/auth",
        &[
            ("client_id", client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", scope_str.as_str()),
            ("state", oauth_state.as_str()),
            ("code_challenge", code_challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("include_granted_scopes", "true"),
        ],
    )
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("URL build error: {}", e)))?;

    Ok(Json(json!({
        "auth_url": auth_url.as_str(),
        "redirect_uri": redirect_uri,
        "scopes": scopes,
    })))
}

pub async fn google_oauth_callback(
    State(state): State<crate::AppState>,
    Query(query): Query<GoogleCallbackQuery>,
) -> (StatusCode, Html<String>) {
    if let Some(err) = query.error {
        let desc = query
            .error_description
            .unwrap_or_else(|| "Autorización rechazada o cancelada.".to_string());
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html(
                false,
                "Autorización de Google cancelada",
                &format!("Google devolvió '{}': {}", err, desc),
                None,
            ),
        );
    }

    let Some(oauth_state) = query.state.as_deref().filter(|s| !s.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html(
                false,
                "Falta parámetro state",
                "Solicitud OAuth inválida.",
                None,
            ),
        );
    };

    let Some((_, flow)) = state.pending_oauth_flows.remove(oauth_state) else {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html(
                false,
                "Sesión OAuth expirada",
                "El enlace de autorización expiró o ya fue usado. Volvé a Settings y tocá Conectar Google.",
                None,
            ),
        );
    };

    if now_epoch().saturating_sub(flow.created_at) > OAUTH_FLOW_TTL_SECS {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html(
                false,
                "Sesión OAuth expirada",
                "Pasaron más de 10 minutos. Reintentá desde Settings → Cuentas Conectadas.",
                None,
            ),
        );
    }

    let Some(code) = query.code.as_deref().filter(|s| !s.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html(
                false,
                "Falta código OAuth",
                "Google no envió el parámetro `code`.",
                None,
            ),
        );
    };

    let client = reqwest::Client::new();
    let token_resp_res = if flow.client_secret.is_none() {
        let db_orion_token = TenantDB::with_async(
            flow.tenant_id.clone(),
            flow.session_key_hash.clone(),
            |db| Ok(db.workspace_config_get("orion_id_token").ok().flatten()),
        )
        .await
        .ok()
        .flatten();

        if let Some((orion_tok, relay_hint)) = ank_core::oauth::resolve_orion_connect_credentials(
            Some(&state.config.data_dir),
            db_orion_token.as_deref(),
        ) {
            let tunnel_hint = state.tunnel_url.read().await.clone();
            let relay_origin = ank_core::oauth::resolve_relay_http_origin(
                tunnel_hint
                    .as_deref()
                    .or(relay_hint.as_deref())
                    .or(Some(flow.redirect_uri.as_str())),
            );
            ank_core::oauth::post_google_token_via_relay(
                &client,
                &relay_origin,
                &flow.tenant_id,
                &orion_tok,
                json!({
                    "grant_type": "authorization_code",
                    "client_id": flow.client_id,
                    "code": code,
                    "redirect_uri": flow.redirect_uri,
                    "code_verifier": flow.code_verifier,
                }),
            )
            .await
        } else {
            let form_params: Vec<(&str, &str)> = vec![
                ("grant_type", "authorization_code"),
                ("code", code),
                ("client_id", &flow.client_id),
                ("redirect_uri", &flow.redirect_uri),
                ("code_verifier", &flow.code_verifier),
            ];
            client
                .post("https://oauth2.googleapis.com/token")
                .form(&form_params)
                .timeout(std::time::Duration::from_secs(12))
                .send()
                .await
        }
    } else {
        let mut form_params: Vec<(&str, &str)> = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &flow.client_id),
            ("redirect_uri", &flow.redirect_uri),
            ("code_verifier", &flow.code_verifier),
        ];
        if let Some(ref secret) = flow.client_secret {
            form_params.push(("client_secret", secret));
        }
        client
            .post("https://oauth2.googleapis.com/token")
            .form(&form_params)
            .timeout(std::time::Duration::from_secs(12))
            .send()
            .await
    };

    let token_res = match token_resp_res {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                render_callback_html(
                    false,
                    "Error al contactar Google",
                    &format!("No se pudo conectar con oauth2.googleapis.com: {}", e),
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
                render_callback_html(
                    false,
                    "Respuesta inválida de Google",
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
            .unwrap_or("Google no devolvió access_token (revisá Client Secret y Redirect URI).");
        let safe_err = ank_core::chal::autocorrect::redact_secrets(err);
        return (
            StatusCode::BAD_REQUEST,
            render_callback_html(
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

    // Fetch user email best-effort so the UI clearly shows which Google account is connected.
    let email = match client
        .get("https://www.googleapis.com/oauth2/v2/userinfo")
        .bearer_auth(access_token)
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v["email"].as_str().map(String::from)),
        _ => None,
    };

    let access_token_owned = access_token.to_string();
    let refresh_token_owned = refresh_token.clone();
    let scope_owned = scope.clone();
    let email_owned = email.clone();
    let save_res = TenantDB::with_async(
        flow.tenant_id.clone(),
        flow.session_key_hash.clone(),
        move |db| {
            let existing_rt = db.get_refresh_token("google").ok().flatten();
            let effective_rt = refresh_token_owned.as_deref().or(existing_rt.as_deref());
            db.set_oauth_token(
                "google",
                &access_token_owned,
                effective_rt,
                expires_in,
                &scope_owned,
            )?;
            if let Some(ref addr) = email_owned {
                db.set_oauth_email("google", addr)?;
            }
            Ok(())
        },
    )
    .await;

    if let Err(e) = save_res {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            render_callback_html(
                false,
                "Error al guardar tokens en Citadel",
                &e.to_string(),
                None,
            ),
        );
    }

    tracing::info!(
        tenant = %flow.tenant_id,
        email = ?email,
        "Google Web OAuth completed cleanly"
    );

    let msg = match email.as_deref() {
        Some(addr) => format!(
            "Cuenta {} vinculada correctamente. Ya podés consultar y crear eventos en Google Calendar desde Aegis.",
            addr
        ),
        None => "Cuenta de Google vinculada correctamente. Ya podés usar Google Calendar desde Aegis."
            .to_string(),
    };

    (
        StatusCode::OK,
        render_callback_for_flow(
            &flow.client_mode,
            "google",
            true,
            "Google Calendar conectado",
            &msg,
            email.as_deref(),
        ),
    )
}
