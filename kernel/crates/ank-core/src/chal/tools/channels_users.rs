use super::super::CognitiveHAL;
use crate::pcb::PCB;

impl CognitiveHAL {
    pub(super) async fn exec_channel_user_tool(
        &self,
        name: &str,
        args: serde_json::Value,
        _pid: &str,
        pcb: &PCB,
    ) -> String {
        match name {
            "manage_google_calendar" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                let action = args["action"]
                    .as_str()
                    .unwrap_or("list")
                    .trim()
                    .to_lowercase();

                if action == "status" {
                    return match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => {
                            let connected = db.is_oauth_connected("google").unwrap_or(false);
                            let email = db.get_oauth_email("google").ok().flatten();
                            let scope = db.get_oauth_scope("google").ok().flatten();
                            let creds = crate::oauth::resolve_client_credentials(&db, "google");
                            serde_json::json!({
                                "status": "ok",
                                "connected": connected,
                                "email": email,
                                "scope": scope,
                                "client_configured": creds.client_id.is_some(),
                            })
                            .to_string()
                        }
                        Err(e) => serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string()
                        })
                        .to_string(),
                    };
                }

                let connected = crate::enclave::TenantDB::open(&tenant_id, session_key)
                    .map(|db| db.is_oauth_connected("google").unwrap_or(false))
                    .unwrap_or(false);
                if !connected {
                    return serde_json::json!({
                        "error": "google_not_connected",
                        "detail": "La cuenta de Google no está vinculada. El usuario debe conectarla en Settings → Cuentas Conectadas."
                    })
                    .to_string();
                }

                let res = match action.as_str() {
                    "list" => {
                        let days = args["days"].as_u64().unwrap_or(7).clamp(1, 60) as u8;
                        let max_results =
                            args["max_results"].as_u64().unwrap_or(20).clamp(1, 50) as u8;
                        let query = args["query"].as_str();
                        crate::oauth::google_calendar::list_events(
                            &self.http_client,
                            &tenant_id,
                            session_key,
                            days,
                            max_results,
                            query,
                        )
                        .await
                    }
                    "create" => {
                        let summary = args["summary"].as_str().unwrap_or("").to_string();
                        let start = args["start"].as_str().unwrap_or("").to_string();
                        let end = args["end"].as_str().map(String::from);
                        let description = args["description"].as_str().map(String::from);
                        let location = args["location"].as_str().map(String::from);
                        let all_day = args["all_day"].as_bool();
                        let attendees = args["attendees"].as_array().map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect::<Vec<_>>()
                        });
                        crate::oauth::google_calendar::create_event(
                            &self.http_client,
                            &tenant_id,
                            session_key,
                            crate::oauth::google_calendar::CalendarEventInput {
                                summary,
                                start,
                                end,
                                description,
                                location,
                                attendees,
                                all_day,
                            },
                        )
                        .await
                    }
                    "update" => {
                        let event_id = args["event_id"].as_str().unwrap_or("");
                        crate::oauth::google_calendar::update_event(
                            &self.http_client,
                            &tenant_id,
                            session_key,
                            event_id,
                            args["summary"].as_str(),
                            args["start"].as_str(),
                            args["end"].as_str(),
                            args["description"].as_str(),
                            args["location"].as_str(),
                        )
                        .await
                    }
                    "delete" => {
                        let event_id = args["event_id"].as_str().unwrap_or("");
                        crate::oauth::google_calendar::delete_event(
                            &self.http_client,
                            &tenant_id,
                            session_key,
                            event_id,
                        )
                        .await
                    }
                    _ => Err(anyhow::anyhow!(
                        "Acción de calendario desconocida: {}",
                        action
                    )),
                };

                match res {
                    Ok(val) => val.to_string(),
                    Err(e) => serde_json::json!({
                        "error": "google_calendar_failed",
                        "detail": e.to_string()
                    })
                    .to_string(),
                }
            }

            "play_music" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                let action = args["action"]
                    .as_str()
                    .unwrap_or("play")
                    .trim()
                    .to_lowercase();

                match action.as_str() {
                    "pause" => {
                        return serde_json::json!({
                            "status": "ok",
                            "action": "pause",
                            "tag": "[MUSIC_PAUSE]",
                            "instruction": "Incluí exactamente [MUSIC_PAUSE] al final de tu respuesta."
                        })
                        .to_string();
                    }
                    "resume" => {
                        return serde_json::json!({
                            "status": "ok",
                            "action": "resume",
                            "tag": "[MUSIC_RESUME]",
                            "instruction": "Incluí exactamente [MUSIC_RESUME] al final de tu respuesta."
                        })
                        .to_string();
                    }
                    "stop" => {
                        return serde_json::json!({
                            "status": "ok",
                            "action": "stop",
                            "tag": "[MUSIC_STOP]",
                            "instruction": "Incluí exactamente [MUSIC_STOP] al final de tu respuesta."
                        })
                        .to_string();
                    }
                    "volume" => {
                        let vol = args["volume"].as_u64().unwrap_or(70).clamp(0, 100);
                        let tag = format!("[MUSIC_VOLUME:{}]", vol);
                        return serde_json::json!({
                            "status": "ok",
                            "action": "volume",
                            "volume": vol,
                            "tag": tag,
                            "instruction": format!("Incluí exactamente {} al final de tu respuesta.", tag)
                        })
                        .to_string();
                    }
                    _ => {}
                }

                let query = args["query"].as_str().unwrap_or("").trim().to_string();
                if query.is_empty() {
                    return "{\"error\":\"missing_query\"}".to_string();
                }
                let preferred = args["provider"]
                    .as_str()
                    .unwrap_or("auto")
                    .trim()
                    .to_lowercase();

                let (has_spotify, has_google) =
                    match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => (
                            db.is_oauth_connected("spotify").unwrap_or(false),
                            db.is_oauth_connected("google").unwrap_or(false),
                        ),
                        Err(_) => (false, false),
                    };

                if !has_spotify && !has_google {
                    return serde_json::json!({
                        "error": "no_music_provider",
                        "message": "No hay Spotify ni Google conectado. Pedile al usuario que conecte uno en Settings → Cuentas."
                    })
                    .to_string();
                }

                // 1. Try Spotify when requested or available in auto mode
                if has_spotify && preferred != "youtube" {
                    if let Ok(token) = crate::oauth::get_or_refresh_token_for_tenant(
                        &self.http_client,
                        &tenant_id,
                        session_key,
                        "spotify",
                        false,
                    )
                    .await
                    {
                        let url = format!(
                            "https://api.spotify.com/v1/search?q={}&type=track&limit=5",
                            urlencoding::encode(&query)
                        );
                        if let Ok(resp) = self
                            .http_client
                            .get(&url)
                            .bearer_auth(&token)
                            .timeout(std::time::Duration::from_secs(6))
                            .send()
                            .await
                        {
                            if resp.status().is_success() {
                                if let Ok(data) = resp.json::<serde_json::Value>().await {
                                    let items = data["tracks"]["items"]
                                        .as_array()
                                        .cloned()
                                        .unwrap_or_default();
                                    if let Some(first) = items.first() {
                                        let track_id =
                                            first["id"].as_str().unwrap_or("").to_string();
                                        let track_uri =
                                            first["uri"].as_str().unwrap_or("").to_string();
                                        let title =
                                            first["name"].as_str().unwrap_or("").to_string();
                                        let artist = first["artists"][0]["name"]
                                            .as_str()
                                            .unwrap_or("")
                                            .to_string();

                                        if action == "play" && !track_uri.is_empty() {
                                            // Best-effort trigger on active Spotify Connect device
                                            let _ = self
                                                .http_client
                                                .put("https://api.spotify.com/v1/me/player/play")
                                                .bearer_auth(&token)
                                                .json(&serde_json::json!({ "uris": [track_uri] }))
                                                .timeout(std::time::Duration::from_secs(4))
                                                .send()
                                                .await;
                                        }

                                        let results: Vec<serde_json::Value> = items
                                            .iter()
                                            .map(|t| {
                                                serde_json::json!({
                                                    "track_id": t["id"].as_str().unwrap_or(""),
                                                    "title": t["name"].as_str().unwrap_or(""),
                                                    "artist": t["artists"][0]["name"].as_str().unwrap_or(""),
                                                    "album": t["album"]["name"].as_str().unwrap_or(""),
                                                })
                                            })
                                            .collect();

                                        let tag = format!("[MUSIC_PLAY:spotify:{}]", track_id);
                                        return serde_json::json!({
                                            "status": "ok",
                                            "provider": "spotify",
                                            "track_id": track_id,
                                            "title": title,
                                            "artist": artist,
                                            "tag": tag,
                                            "instruction": format!("Incluí exactamente {} al final de tu respuesta.", tag),
                                            "results": results,
                                        })
                                        .to_string();
                                    }
                                }
                            }
                        }
                    }
                }

                // 2. Fallback to YouTube via Google OAuth
                if has_google && preferred != "spotify" {
                    if let Ok(token) = crate::oauth::get_or_refresh_token_for_tenant(
                        &self.http_client,
                        &tenant_id,
                        session_key,
                        "google",
                        false,
                    )
                    .await
                    {
                        let url = format!(
                            "https://www.googleapis.com/youtube/v3/search?part=snippet&type=video&videoCategoryId=10&q={}&maxResults=5",
                            urlencoding::encode(&query)
                        );
                        if let Ok(resp) = self
                            .http_client
                            .get(&url)
                            .bearer_auth(&token)
                            .timeout(std::time::Duration::from_secs(6))
                            .send()
                            .await
                        {
                            if resp.status().is_success() {
                                if let Ok(data) = resp.json::<serde_json::Value>().await {
                                    let items =
                                        data["items"].as_array().cloned().unwrap_or_default();
                                    if let Some(first) = items.first() {
                                        let video_id = first["id"]["videoId"]
                                            .as_str()
                                            .unwrap_or("")
                                            .to_string();
                                        let title = first["snippet"]["title"]
                                            .as_str()
                                            .unwrap_or("")
                                            .to_string();
                                        let channel = first["snippet"]["channelTitle"]
                                            .as_str()
                                            .unwrap_or("")
                                            .to_string();
                                        let results: Vec<serde_json::Value> = items
                                            .iter()
                                            .map(|item| {
                                                serde_json::json!({
                                                    "video_id": item["id"]["videoId"].as_str().unwrap_or(""),
                                                    "title": item["snippet"]["title"].as_str().unwrap_or(""),
                                                    "channel": item["snippet"]["channelTitle"].as_str().unwrap_or(""),
                                                })
                                            })
                                            .collect();
                                        let tag = format!("[MUSIC_PLAY:youtube:{}]", video_id);
                                        return serde_json::json!({
                                            "status": "ok",
                                            "provider": "youtube",
                                            "video_id": video_id,
                                            "title": title,
                                            "channel": channel,
                                            "tag": tag,
                                            "instruction": format!("Incluí exactamente {} al final de tu respuesta.", tag),
                                            "results": results,
                                        })
                                        .to_string();
                                    }
                                }
                            }
                        }
                    }
                }

                serde_json::json!({
                    "error": "music_search_failed",
                    "message": "No se encontraron resultados o faltan permisos en Spotify/YouTube."
                })
                .to_string()
            }

            "manage_whatsapp" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                let action = args["action"]
                    .as_str()
                    .unwrap_or("status")
                    .trim()
                    .to_lowercase();

                if action == "set_confirmation" {
                    let enabled = args["require_confirmation"].as_bool().unwrap_or(true);
                    return match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => {
                            if let Err(e) = crate::whatsapp::set_require_confirmation(&db, enabled)
                            {
                                serde_json::json!({
                                    "error": "whatsapp_settings_failed",
                                    "detail": e.to_string()
                                })
                                .to_string()
                            } else {
                                serde_json::json!({
                                    "status": "updated",
                                    "require_confirmation": enabled,
                                    "message": if enabled {
                                        "Confirmación previa ACTIVADA: voy a pedirte OK antes de enviar cada mensaje."
                                    } else {
                                        "Confirmación previa DESACTIVADA: enviaré los mensajes directamente (siempre bajo el limitador anti-spam) hasta que me digas que vuelva a confirmar."
                                    }
                                })
                                .to_string()
                            }
                        }
                        Err(e) => serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string()
                        })
                        .to_string(),
                    };
                }

                if action == "list_pending" {
                    return match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => {
                            let pending = crate::whatsapp::list_pending_messages(&db);
                            serde_json::json!({
                                "status": "ok",
                                "count": pending.len(),
                                "pending": pending,
                            })
                            .to_string()
                        }
                        Err(e) => serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string()
                        })
                        .to_string(),
                    };
                }

                if action == "cancel_pending" {
                    let target = args["pending_id"].as_str();
                    return match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => match crate::whatsapp::cancel_pending_messages(&db, target) {
                            Ok(removed) => serde_json::json!({
                                "status": "cancelled",
                                "removed_count": removed,
                                "remaining": crate::whatsapp::list_pending_messages(&db),
                            })
                            .to_string(),
                            Err(e) => serde_json::json!({
                                "error": "cancel_failed",
                                "detail": e.to_string()
                            })
                            .to_string(),
                        },
                        Err(e) => serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string()
                        })
                        .to_string(),
                    };
                }

                if action == "save_contact" {
                    let alias = args["alias"]
                        .as_str()
                        .or_else(|| args["name"].as_str())
                        .or_else(|| args["search"].as_str())
                        .unwrap_or("");
                    let target = args["to"]
                        .as_str()
                        .or_else(|| args["phone"].as_str())
                        .or_else(|| args["chat"].as_str())
                        .unwrap_or("");
                    let note = args["note"].as_str().or_else(|| args["message"].as_str());
                    return match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => {
                            match crate::whatsapp::save_contact_alias(&db, alias, target, note) {
                                Ok(entry) => {
                                    // CORE-420: el contacto guardado también queda en el
                                    // directorio de personas. Si la ficha falla, el alias
                                    // de WhatsApp ya quedó guardado (degradación graceful).
                                    let relationship = entry
                                        .note
                                        .as_deref()
                                        .and_then(crate::enclave::extract_person_relationship);
                                    let fields =
                                        serde_json::json!({ "phone": entry.target.clone() });
                                    if let Err(err) = db.upsert_person(
                                        &entry.alias,
                                        relationship.as_deref(),
                                        &[],
                                        &fields,
                                        entry.note.as_deref(),
                                        Some(&entry.alias),
                                        "chat",
                                    ) {
                                        tracing::warn!(
                                            error = %err,
                                            "CORE-420: could not mirror WhatsApp contact into people directory"
                                        );
                                    }
                                    serde_json::json!({
                                    "status": "saved",
                                    "contact": entry,
                                    "total_aliases": crate::whatsapp::list_contact_aliases(&db).len(),
                                })
                                .to_string()
                                }
                                Err(e) => serde_json::json!({
                                    "error": "save_contact_failed",
                                    "detail": e.to_string(),
                                })
                                .to_string(),
                            }
                        }
                        Err(e) => serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string(),
                        })
                        .to_string(),
                    };
                }

                if action == "list_contacts" {
                    let search = args["search"].as_str();
                    let limit = args["limit"].as_u64().unwrap_or(50) as usize;
                    let wa_opt = self.whatsapp.read().await.clone();
                    if let Some(wa) = wa_opt {
                        return match wa
                            .list_contacts(&tenant_id, session_key, search, limit)
                            .await
                        {
                            Ok(val) => val.to_string(),
                            Err(e) => serde_json::json!({
                                "error": "whatsapp_failed",
                                "detail": e.to_string(),
                            })
                            .to_string(),
                        };
                    }
                    return match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => serde_json::json!({
                            "saved_aliases": crate::whatsapp::list_contact_aliases(&db),
                            "bridge_connected": false,
                            "bridge_contacts": [],
                        })
                        .to_string(),
                        Err(e) => serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string(),
                        })
                        .to_string(),
                    };
                }

                let wa_opt = self.whatsapp.read().await.clone();
                let Some(wa) = wa_opt else {
                    return "{\"error\":\"whatsapp_manager_unavailable\",\"detail\":\"El gestor de WhatsApp no está inicializado en el kernel.\"}".to_string();
                };

                let res = match action.as_str() {
                    "status" => wa.get_status(&tenant_id, session_key, true).await,
                    "list_chats" => {
                        let search = args["search"].as_str();
                        let limit = args["limit"].as_u64().unwrap_or(20) as usize;
                        wa.list_chats(&tenant_id, search, limit).await
                    }
                    "read_messages" => {
                        let chat = args["chat"]
                            .as_str()
                            .or_else(|| args["to"].as_str())
                            .unwrap_or("");
                        let limit = args["limit"].as_u64().unwrap_or(20) as usize;
                        wa.read_messages_with_aliases(&tenant_id, session_key, chat, limit)
                            .await
                    }
                    "send_message" => {
                        let to = args["to"].as_str().unwrap_or("");
                        let msg = args["message"].as_str().unwrap_or("");
                        wa.send_or_queue_message(&tenant_id, session_key, to, msg)
                            .await
                    }
                    "confirm_send" => {
                        let pid = args["pending_id"].as_str();
                        wa.confirm_pending_and_send(&tenant_id, session_key, pid)
                            .await
                    }
                    _ => Err(anyhow::anyhow!(
                        "Acción de WhatsApp desconocida: {}",
                        action
                    )),
                };

                match res {
                    Ok(val) => val.to_string(),
                    Err(e) => {
                        tracing::warn!(
                            tenant = %tenant_id,
                            action = %action,
                            error = %e,
                            "manage_whatsapp failed"
                        );
                        serde_json::json!({
                            "error": "whatsapp_failed",
                            "detail": e.to_string()
                        })
                        .to_string()
                    }
                }
            }

            "manage_users" => {
                let caller = match &pcb.tenant_id {
                    Some(t) => t.as_str(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let enclave_opt = self.master_enclave.read().await.clone();
                let Some(enclave) = enclave_opt else {
                    return "{\"error\":\"master_enclave_unavailable\",\"message\":\"La administración de usuarios no está disponible en este contexto.\"}".to_string();
                };

                if !enclave.is_owner_or_master(caller).await.unwrap_or(false) {
                    return serde_json::json!({
                        "error": "forbidden",
                        "message": "Only the primary Owner account can manage sub-users."
                    })
                    .to_string();
                }

                let action = args["action"]
                    .as_str()
                    .unwrap_or("list")
                    .trim()
                    .to_lowercase();
                let raw_username = args["username"].as_str().unwrap_or("").trim();
                let username_lc = raw_username.to_ascii_lowercase();
                let password = args["password"].as_str().unwrap_or("");
                let permissions = args["permissions"].as_str().unwrap_or("").trim();

                let validate_subuser = |name: &str| -> Result<(), String> {
                    if name.is_empty() || name.len() > 64 {
                        return Err(
                            "El nombre de usuario debe tener entre 1 y 64 caracteres.".to_string()
                        );
                    }
                    if !name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    {
                        return Err(
                            "El usuario solo puede usar letras ASCII, dígitos, '_' y '-'."
                                .to_string(),
                        );
                    }
                    if matches!(name, "admin" | "root" | "default" | "system") {
                        return Err("Ese nombre de usuario está reservado.".to_string());
                    }
                    Ok(())
                };

                match action.as_str() {
                    "list" => match enclave.list_tenants().await {
                        Ok(tenants) => {
                            let mut users = Vec::with_capacity(tenants.len());
                            for t in tenants {
                                let perms = enclave
                                    .get_config(&format!("subuser_perms:{}", t.tenant_id))
                                    .await
                                    .ok()
                                    .flatten();
                                users.push(serde_json::json!({
                                    "username": t.tenant_id,
                                    "role": t.role,
                                    "created_at": t.created_at,
                                    "permissions": perms,
                                }));
                            }
                            serde_json::json!({ "status": "ok", "users": users }).to_string()
                        }
                        Err(e) => serde_json::json!({
                            "error": "list_users_failed",
                            "detail": e.to_string()
                        })
                        .to_string(),
                    },
                    "create" => {
                        if let Err(msg) = validate_subuser(&username_lc) {
                            return serde_json::json!({ "error": "invalid_username", "message": msg })
                                .to_string();
                        }
                        if password.is_empty() {
                            match enclave.create_tenant(&username_lc).await {
                                Ok((port, temp_pass)) => {
                                    if !permissions.is_empty() {
                                        let _ = enclave
                                            .set_config(
                                                &format!("subuser_perms:{}", username_lc),
                                                permissions,
                                            )
                                            .await;
                                    }
                                    serde_json::json!({
                                        "status": "created",
                                        "username": username_lc,
                                        "temporary_password": temp_pass,
                                        "password_must_change": true,
                                        "port": port,
                                        "permissions": (!permissions.is_empty()).then_some(permissions),
                                        "note": "Share temporary_password with the user so they can sign in and set their own password, or generate a 1-click invite link in Admin Dashboard.",
                                    })
                                    .to_string()
                                }
                                Err(e) => serde_json::json!({
                                    "error": "create_user_failed",
                                    "detail": e.to_string()
                                })
                                .to_string(),
                            }
                        } else if password.chars().count() < 6 {
                            serde_json::json!({
                                "error": "weak_password",
                                "message": "La contraseña debe tener al menos 6 caracteres."
                            })
                            .to_string()
                        } else {
                            use sha2::{Digest, Sha256};
                            let sha256_pass = format!("{:x}", Sha256::digest(password.as_bytes()));
                            match enclave
                                .create_personal_tenant(&username_lc, &sha256_pass)
                                .await
                            {
                                Ok(port) => {
                                    if !permissions.is_empty() {
                                        let _ = enclave
                                            .set_config(
                                                &format!("subuser_perms:{}", username_lc),
                                                permissions,
                                            )
                                            .await;
                                    }
                                    serde_json::json!({
                                        "status": "created",
                                        "username": username_lc,
                                        "password_must_change": false,
                                        "port": port,
                                        "permissions": (!permissions.is_empty()).then_some(permissions),
                                    })
                                    .to_string()
                                }
                                Err(e) => serde_json::json!({
                                    "error": "create_user_failed",
                                    "detail": e.to_string()
                                })
                                .to_string(),
                            }
                        }
                    }
                    "reset_password" => {
                        if let Err(msg) = validate_subuser(&username_lc) {
                            return serde_json::json!({ "error": "invalid_username", "message": msg })
                                .to_string();
                        }
                        if password.chars().count() < 6 {
                            return serde_json::json!({
                                "error": "weak_password",
                                "message": "Indicá una nueva contraseña de al menos 6 caracteres."
                            })
                            .to_string();
                        }
                        use sha2::{Digest, Sha256};
                        let sha256_pass = format!("{:x}", Sha256::digest(password.as_bytes()));
                        match enclave
                            .reset_tenant_password(&username_lc, &sha256_pass)
                            .await
                        {
                            Ok(()) => {
                                crate::enclave::TenantDB::evict_tenant(&username_lc);
                                serde_json::json!({
                                    "status": "password_reset",
                                    "username": username_lc
                                })
                                .to_string()
                            }
                            Err(e) => serde_json::json!({
                                "error": "reset_password_failed",
                                "detail": e.to_string()
                            })
                            .to_string(),
                        }
                    }
                    "set_permissions" => {
                        if let Err(msg) = validate_subuser(&username_lc) {
                            return serde_json::json!({ "error": "invalid_username", "message": msg })
                                .to_string();
                        }
                        match enclave.get_tenant_role(&username_lc).await {
                            Ok(Some(_)) => {
                                match enclave
                                    .set_config(
                                        &format!("subuser_perms:{}", username_lc),
                                        permissions,
                                    )
                                    .await
                                {
                                    Ok(()) => serde_json::json!({
                                        "status": "permissions_updated",
                                        "username": username_lc,
                                        "permissions": permissions
                                    })
                                    .to_string(),
                                    Err(e) => serde_json::json!({
                                        "error": "set_permissions_failed",
                                        "detail": e.to_string()
                                    })
                                    .to_string(),
                                }
                            }
                            _ => serde_json::json!({
                                "error": "user_not_found",
                                "username": username_lc
                            })
                            .to_string(),
                        }
                    }
                    "delete" => {
                        if username_lc.is_empty() {
                            return "{\"error\":\"missing_username\"}".to_string();
                        }
                        if username_lc == caller.to_ascii_lowercase() {
                            return serde_json::json!({
                                "error": "forbidden",
                                "message": "No podés eliminar tu propia cuenta Owner."
                            })
                            .to_string();
                        }
                        if enclave
                            .get_tenant_role(&username_lc)
                            .await
                            .ok()
                            .flatten()
                            .as_deref()
                            == Some("owner")
                        {
                            return serde_json::json!({
                                "error": "forbidden",
                                "message": "No se puede eliminar una cuenta Owner."
                            })
                            .to_string();
                        }
                        match enclave.delete_tenant(&username_lc).await {
                            Ok(()) => serde_json::json!({
                                "status": "deleted",
                                "username": username_lc
                            })
                            .to_string(),
                            Err(e) => serde_json::json!({
                                "error": "delete_user_failed",
                                "detail": e.to_string()
                            })
                            .to_string(),
                        }
                    }
                    _ => "{\"error\":\"invalid_action\"}".to_string(),
                }
            }

            _ => format!("{{\"error\":\"Unknown tool: {}\"}}", name),
        }
    }
}
