use super::super::types::CreatorScriptSummary;
use crate::enclave::TenantDB;
use serde_json::Value;

const CREATOR_STATE_KEY: &str = "module_data:aegis.domain.creator";

pub fn list_creator_scripts(db: &TenantDB) -> Vec<CreatorScriptSummary> {
    let Ok(Some(raw)) = db.get_kv(CREATOR_STATE_KEY) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(arr) = val.get("scripts").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_str()?.to_string();
            let title = item.get("title")?.as_str()?.to_string();
            Some(CreatorScriptSummary {
                id,
                title,
                platform: item
                    .get("platform")
                    .and_then(Value::as_str)
                    .unwrap_or("tiktok_reels")
                    .to_string(),
                hook_0_3s: item
                    .get("hook_0_3s")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                body_script: item
                    .get("body_script")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                b_roll_notes: item
                    .get("b_roll_notes")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                cta: item
                    .get("cta")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect()
}

pub fn find_creator_script(db: &TenantDB, script_id: &str) -> Option<CreatorScriptSummary> {
    list_creator_scripts(db)
        .into_iter()
        .find(|s| s.id == script_id.trim())
}
