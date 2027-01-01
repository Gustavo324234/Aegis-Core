use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use ank_core::enclave::{parse_reminder_datetime, TenantDB};
use axum::{extract::State, response::IntoResponse, Json};
use chrono::{Duration as ChronoDuration, Local, Utc};
use serde_json::{json, Value};
use std::time::Duration;

/// Aggregates live daily assistant status (connected channels, upcoming 24h
/// Google Calendar events, reminder counts, and AutoDev 24/7 status).
pub(super) async fn get_daily_hub(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<impl IntoResponse, AegisHttpError> {
    let tid = auth.tenant_id.clone();
    let sk = auth.session_key_hash.clone();

    let is_master = auth.is_master;
    let (google_token, spotify_connected, settings, reminders) =
        TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            let google_token = db.get_valid_access_token("google").ok().flatten();
            let spotify_connected = db
                .get_valid_access_token("spotify")
                .ok()
                .flatten()
                .is_some();
            let settings =
                ank_core::workspace::config::WorkspaceConfig::load_all_for_tenant(db, is_master)
                    .ok();
            let reminders = db.get_reminders(50).unwrap_or_default();
            Ok((google_token, spotify_connected, settings, reminders))
        })
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    let google_connected = google_token.is_some();

    let whatsapp_connected = state
        .whatsapp
        .get_status(&auth.tenant_id, &auth.session_key_hash, false)
        .await
        .ok()
        .and_then(|snap| {
            snap.pointer("/connection/state")
                .and_then(Value::as_str)
                .map(|s| matches!(s, "connected" | "open" | "ready"))
                .or_else(|| snap.get("connected").and_then(Value::as_bool))
        })
        .unwrap_or(false);

    let now_local = Local::now();
    let today_date = now_local.date_naive();
    let now_naive = now_local.naive_local();
    let mut overdue_reminders_count = 0usize;
    let mut due_today_count = 0usize;
    for rem in &reminders {
        if rem.get("status").and_then(Value::as_str) != Some("pending") {
            continue;
        }
        let time_str = rem
            .get("remind_at")
            .or_else(|| rem.get("due_date"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if let Some(dt) = parse_reminder_datetime(time_str) {
            if dt < now_naive {
                overdue_reminders_count += 1;
            } else if dt.date() == today_date {
                due_today_count += 1;
            }
        }
    }

    let project_root = ank_core::chronos::night_shift::resolve_project_root_for_tenant(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
    );
    let github_repo = settings
        .as_ref()
        .and_then(|s| s.github_repo.clone())
        .or_else(|| {
            project_root
                .as_deref()
                .and_then(ank_core::workspace::config::detect_github_repo_from_git_config)
        });

    let (autodev_enabled, continuous_24_7, verification_branch, autodev_briefings) =
        if let Some(ref root) = project_root {
            let project_id = ank_core::chronos::night_shift::project_id_for_root(root);
            let persistence = ank_core::agents::persistence::AgentPersistence::from_env();
            if let Ok(ledger) =
                persistence.load_or_create_ledger(&auth.tenant_id, &project_id, &project_id)
            {
                let cfg = ledger.night_shift_config;
                let branch = if cfg.verification_branch.trim().is_empty() {
                    "aegis/autodev".to_string()
                } else {
                    cfg.verification_branch
                };
                let briefings: Vec<Value> = ledger
                    .morning_briefings
                    .into_iter()
                    .rev()
                    .take(3)
                    .map(|b| json!(b))
                    .collect();
                (cfg.enabled, cfg.continuous_24_7, branch, briefings)
            } else {
                (false, false, "aegis/autodev".to_string(), Vec::new())
            }
        } else {
            (false, false, "aegis/autodev".to_string(), Vec::new())
        };

    let compare_url = github_repo.as_deref().map(|repo| {
        format!("https://github.com/{repo}/compare/main...{verification_branch}?expand=1")
    });

    let mut calendar_events: Vec<Value> = Vec::new();
    if let Some(token) = google_token {
        let now_utc = Utc::now();
        let time_min = now_utc.to_rfc3339();
        let time_max = (now_utc + ChronoDuration::hours(24)).to_rfc3339();
        if let Ok(resp) = state
            .hal
            .http_client
            .get("https://www.googleapis.com/calendar/v3/calendars/primary/events")
            .query(&[
                ("timeMin", time_min.as_str()),
                ("timeMax", time_max.as_str()),
                ("singleEvents", "true"),
                ("orderBy", "startTime"),
                ("maxResults", "6"),
            ])
            .bearer_auth(&token)
            .timeout(Duration::from_millis(2500))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(body) = resp.json::<Value>().await {
                    if let Some(items) = body.get("items").and_then(Value::as_array) {
                        for item in items.iter().take(6) {
                            let id = item
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let title = item
                                .get("summary")
                                .and_then(Value::as_str)
                                .unwrap_or("(Sin título)")
                                .to_string();
                            let start = item
                                .pointer("/start/dateTime")
                                .or_else(|| item.pointer("/start/date"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let html_link = item
                                .get("htmlLink")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            calendar_events.push(json!({
                                "id": id,
                                "title": title,
                                "start": start,
                                "html_link": html_link,
                            }));
                        }
                    }
                }
            }
        }
    }

    Ok(Json(json!({
        "connections": {
            "google": { "connected": google_connected },
            "spotify": { "connected": spotify_connected },
            "whatsapp": { "connected": whatsapp_connected },
            "autodev": {
                "configured": project_root.is_some(),
                "repo": github_repo,
                "enabled": autodev_enabled,
                "continuous_24_7": continuous_24_7,
                "verification_branch": verification_branch,
                "compare_url": compare_url,
            }
        },
        "today": {
            "calendar_events": calendar_events,
            "overdue_reminders_count": overdue_reminders_count,
            "due_today_count": due_today_count,
            "autodev_briefings": autodev_briefings,
        }
    })))
}
