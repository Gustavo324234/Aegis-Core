use super::super::CognitiveHAL;
use crate::pcb::PCB;

impl CognitiveHAL {
    pub(super) async fn exec_browser_panel_tool(
        &self,
        name: &str,
        args: serde_json::Value,
        _pid: &str,
        pcb: &PCB,
    ) -> String {
        match name {
            "browser_open_and_inspect" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let url = args["url"].as_str().unwrap_or("").trim();
                let wait_ms = args["wait_ms"].as_u64();
                let browser = self.browser.read().await.clone();
                let Some(mgr) = browser else {
                    return "{\"error\":\"browser_not_configured\"}".to_string();
                };
                match mgr.open_and_inspect(&tenant_id, url, wait_ms, false).await {
                    Ok(snapshot) => {
                        mgr.start_screencast_if_needed(&tenant_id).await;
                        snapshot
                    }
                    Err(e) => serde_json::json!({
                        "error": "browser_navigation_failed",
                        "detail": e.to_string()
                    })
                    .to_string(),
                }
            }

            "browser_interact" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let session_key = Self::valid_pcb_session_key(pcb).unwrap_or("");
                let action = args["action"].as_str().unwrap_or("").trim();
                let ref_id = args["ref_id"].as_u64().map(|n| n as usize);
                let text = args["text"].as_str();
                let key = args["key"].as_str();
                let browser = self.browser.read().await.clone();
                let Some(mgr) = browser else {
                    return "{\"error\":\"browser_not_configured\"}".to_string();
                };
                match mgr
                    .interact(&tenant_id, session_key, action, ref_id, text, key)
                    .await
                {
                    Ok(snapshot) => snapshot,
                    Err(e) => serde_json::json!({
                        "error": "browser_interact_blocked",
                        "detail": e.to_string()
                    })
                    .to_string(),
                }
            }

            "browser_fill_saved_login" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                let domain = args["domain"].as_str().unwrap_or("").trim();
                let browser = self.browser.read().await.clone();
                let Some(mgr) = browser else {
                    return "{\"error\":\"browser_not_configured\"}".to_string();
                };
                match mgr
                    .fill_saved_credential(&tenant_id, session_key, domain)
                    .await
                {
                    Ok(res) => res.to_string(),
                    Err(e) => serde_json::json!({
                        "error": "browser_fill_failed",
                        "detail": e.to_string()
                    })
                    .to_string(),
                }
            }

            "manage_web_watcher" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => execute_manage_web_watcher(&db, &args),
                    Err(e) => serde_json::json!({
                        "error": "db_open_failed",
                        "detail": e.to_string()
                    })
                    .to_string(),
                }
            }

            "manage_dashboard_panel" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => execute_manage_dashboard_panel(&db, &args),
                    Err(e) => serde_json::json!({
                        "error": "db_open_failed",
                        "detail": e.to_string()
                    })
                    .to_string(),
                }
            }

            _ => format!("{{\"error\":\"Unknown tool: {}\"}}", name),
        }
    }
}

pub(crate) fn execute_manage_web_watcher(
    db: &crate::enclave::TenantDB,
    args: &serde_json::Value,
) -> String {
    let action = args["action"]
        .as_str()
        .unwrap_or("list")
        .trim()
        .to_lowercase();
    match action.as_str() {
        "create" => {
            let name = args["name"].as_str().unwrap_or("").trim();
            let raw_url = args["url"].as_str().unwrap_or("").trim();
            let instruction = args["instruction"].as_str().unwrap_or("").trim();
            let interval = args["interval_minutes"].as_i64().unwrap_or(120).max(15);

            let safe_url = match crate::browser::guards::validate_agent_navigation_url(raw_url, &[])
            {
                Ok(u) => u,
                Err(reason) => {
                    return serde_json::json!({
                        "error": "ssrf_blocked",
                        "detail": reason
                    })
                    .to_string();
                }
            };

            match db.create_web_watcher(
                name,
                &safe_url,
                instruction,
                interval.clamp(15, 10_080) as u32,
            ) {
                Ok(id) => serde_json::json!({
                    "status": "created",
                    "id": id,
                    "interval_minutes": interval,
                    "url": safe_url
                })
                .to_string(),
                Err(e) => serde_json::json!({
                    "error": "create_watcher_failed",
                    "detail": e.to_string()
                })
                .to_string(),
            }
        }
        "list" => match db.list_web_watchers(50) {
            Ok(watchers) => serde_json::json!({ "watchers": watchers }).to_string(),
            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
        },
        "pause" | "resume" => {
            let Some(id) = args["id"].as_i64() else {
                return "{\"error\":\"missing_id\"}".to_string();
            };
            let new_status = if action == "pause" {
                "paused"
            } else {
                "active"
            };
            match db.set_web_watcher_status(id, new_status) {
                Ok(updated) => {
                    serde_json::json!({ "updated": updated, "status": new_status }).to_string()
                }
                Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
            }
        }
        "delete" => {
            let Some(id) = args["id"].as_i64() else {
                return "{\"error\":\"missing_id\"}".to_string();
            };
            match db.delete_web_watcher(id) {
                Ok(deleted) => serde_json::json!({ "deleted": deleted }).to_string(),
                Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
            }
        }
        _ => "{\"error\":\"invalid_action\"}".to_string(),
    }
}

pub(crate) fn execute_manage_dashboard_panel(
    db: &crate::enclave::TenantDB,
    args: &serde_json::Value,
) -> String {
    let action = args["action"]
        .as_str()
        .unwrap_or("list")
        .trim()
        .to_lowercase();
    match action.as_str() {
        "create" => {
            let title = args["title"].as_str().unwrap_or("").trim();
            let icon = args["icon"].as_str().unwrap_or("Sparkles").trim();
            let spec = &args["spec"];
            match db.create_dashboard_panel(title, icon, spec) {
                Ok(id) => serde_json::json!({ "status": "created", "id": id }).to_string(),
                Err(e) => serde_json::json!({
                    "error": "invalid_panel_spec",
                    "detail": e.to_string()
                })
                .to_string(),
            }
        }
        "update" => {
            let Some(id) = args["id"].as_i64() else {
                return "{\"error\":\"missing_id\"}".to_string();
            };
            let title = args["title"].as_str();
            let icon = args["icon"].as_str();
            let spec = if args.get("spec").is_some() && !args["spec"].is_null() {
                Some(&args["spec"])
            } else {
                None
            };
            match db.update_dashboard_panel(id, title, icon, spec) {
                Ok(updated) => serde_json::json!({ "updated": updated }).to_string(),
                Err(e) => serde_json::json!({
                    "error": "invalid_panel_spec",
                    "detail": e.to_string()
                })
                .to_string(),
            }
        }
        "list" => match db.list_hydrated_dashboard_panels() {
            Ok(panels) => serde_json::json!({ "panels": panels }).to_string(),
            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
        },
        "delete" => {
            let Some(id) = args["id"].as_i64() else {
                return "{\"error\":\"missing_id\"}".to_string();
            };
            match db.delete_dashboard_panel(id) {
                Ok(deleted) => serde_json::json!({ "deleted": deleted }).to_string(),
                Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
            }
        }
        _ => "{\"error\":\"invalid_action\"}".to_string(),
    }
}

#[cfg(test)]
mod browser_watcher_tests {
    #[test]
    fn manage_web_watcher_validates_ssrf_and_min_interval() {
        let dir = std::env::temp_dir().join(format!("aegis_watcher_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("AEGIS_DATA_DIR", &dir);
        let db = crate::enclave::TenantDB::open("test_watcher", "test_key_watcher").unwrap();

        let blocked = super::execute_manage_web_watcher(
            &db,
            &serde_json::json!({
                "action": "create",
                "name": "Local",
                "url": "http://127.0.0.1:8080/secret",
                "instruction": "test"
            }),
        );
        assert!(blocked.contains("ssrf_blocked"));

        let created = super::execute_manage_web_watcher(
            &db,
            &serde_json::json!({
                "action": "create",
                "name": "Vuelos",
                "url": "https://example.com/vuelos",
                "instruction": "Avisar si baja de $500",
                "interval_minutes": 5
            }),
        );
        let parsed: serde_json::Value = serde_json::from_str(&created).unwrap();
        assert_eq!(parsed["status"], "created");
        assert_eq!(parsed["interval_minutes"], 15);

        let _ = std::fs::remove_dir_all(dir);
    }
}
