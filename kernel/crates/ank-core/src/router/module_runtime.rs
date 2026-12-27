mod business;
mod creator;
mod dev;

use crate::enclave::TenantDB;
use chrono::Local;
use serde_json::{json, Value};
use uuid::Uuid;

fn now_iso() -> String {
    Local::now().format("%Y-%m-%d %H:%M").to_string()
}

fn new_short_id(prefix: &str) -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!("{}-{}", prefix, &raw[..8])
}

fn read_state(db: &TenantDB, module_id: &str, default_state: Value) -> Result<Value, String> {
    let key = format!("module_data:{}", module_id);
    match db
        .get_kv(&key)
        .map_err(|e| format!("DB read error: {}", e))?
    {
        Some(raw) if !raw.trim().is_empty() => {
            Ok(serde_json::from_str::<Value>(&raw).unwrap_or(default_state))
        }
        _ => Ok(default_state),
    }
}

fn write_state(db: &TenantDB, module_id: &str, state: &Value) -> Result<(), String> {
    let key = format!("module_data:{}", module_id);
    db.set_kv(&key, &state.to_string())
        .map_err(|e| format!("DB write error: {}", e))
}

fn find_item_index(
    items: &[Value],
    id_opt: Option<&str>,
    key_fields: &[&str],
    match_str: Option<&str>,
) -> Option<usize> {
    if let Some(id) = id_opt.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(pos) = items
            .iter()
            .position(|it| it.get("id").and_then(Value::as_str) == Some(id))
        {
            return Some(pos);
        }
    }
    if let Some(query) = match_str.map(str::trim).filter(|s| !s.is_empty()) {
        let q_lower = query.to_lowercase();
        for field in key_fields {
            if let Some(pos) = items.iter().position(|it| {
                it.get(*field)
                    .and_then(Value::as_str)
                    .map(|v| v.trim().to_lowercase() == q_lower)
                    .unwrap_or(false)
            }) {
                return Some(pos);
            }
        }
        for field in key_fields {
            let matches: Vec<usize> = items
                .iter()
                .enumerate()
                .filter_map(|(idx, it)| {
                    let val = it.get(*field).and_then(Value::as_str)?.to_lowercase();
                    if val.contains(&q_lower) {
                        Some(idx)
                    } else {
                        None
                    }
                })
                .collect();
            if matches.len() == 1 {
                return Some(matches[0]);
            }
        }
    }
    None
}

fn set_str_if_present(obj: &mut serde_json::Map<String, Value>, args: &Value, field: &str) {
    if let Some(v) = args.get(field).and_then(Value::as_str) {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            obj.insert(field.to_string(), json!(trimmed));
        }
    }
}

/// Returns `true` if `module_id` has an embedded native SQLCipher runtime in the kernel.
pub fn supports_native_runtime(module_id: &str) -> bool {
    matches!(
        module_id,
        "aegis.domain.creator"
            | "aegis.domain.video"
            | "aegis.domain.dev"
            | "aegis.domain.business"
    )
}

/// Executes a tool belonging to a native/built-in domain module inside the tenant's encrypted SQLCipher DB.
pub fn execute_native_module_tool(
    module_id: &str,
    tool_name: &str,
    args_json: &str,
    tenant_id: &str,
    session_key: &str,
) -> Result<String, String> {
    let args: Value = if args_json.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(args_json)
            .map_err(|e| format!("Invalid tool arguments JSON: {}", e))?
    };

    let db = TenantDB::open(tenant_id, session_key)
        .map_err(|e| format!("Failed to open TenantDB for module '{}': {}", module_id, e))?;

    let result = match module_id {
        "aegis.domain.creator" => creator::execute_creator_tool(&db, tool_name, &args)?,
        "aegis.domain.dev" => dev::execute_dev_tool(&db, tenant_id, tool_name, &args)?,
        "aegis.domain.business" => business::execute_business_tool(&db, tool_name, &args)?,
        _ => {
            return Err(format!(
                "Module '{}' does not have a native local runtime",
                module_id
            ));
        }
    };

    Ok(result.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn test_creator_dev_business_native_runtimes() -> anyhow::Result<()> {
        let _guard = crate::enclave::acquire_test_lock();
        let tenant = format!("mod_rt_{}", Uuid::new_v4().simple());
        let skey = "test_module_runtime_secret_key_32b!!";

        // 1. Creator Studio: idea -> script (auto-advances idea status) -> schedule -> overview
        let r_idea: Value = serde_json::from_str(&execute_native_module_tool(
            "aegis.domain.creator",
            "creator_manage_idea",
            r#"{"action":"add","title":"Demo Aegis 30s","platform":"tiktok_reels","hook":"Tu IA propia sin nube"}"#,
            &tenant,
            skey,
        ).map_err(anyhow::Error::msg)?)?;
        assert_eq!(r_idea["success"], true);
        let idea_id = r_idea["idea"]["id"]
            .as_str()
            .context("missing idea id")?
            .to_string();

        let script_args = json!({
            "action": "save",
            "idea_id": idea_id,
            "title": "Demo Aegis 30s",
            "platform": "tiktok_reels",
            "hook_0_3s": "Tu IA propia en tu PC",
            "body_script": "Mirá cómo corre Aegis con tu propio catálogo de módulos.",
            "cta": "Seguime para parte 2"
        });
        let r_script: Value = serde_json::from_str(
            &execute_native_module_tool(
                "aegis.domain.creator",
                "creator_manage_script",
                &script_args.to_string(),
                &tenant,
                skey,
            )
            .map_err(anyhow::Error::msg)?,
        )?;
        assert_eq!(r_script["success"], true);

        let r_cre_ov: Value = serde_json::from_str(
            &execute_native_module_tool(
                "aegis.domain.creator",
                "creator_get_overview",
                "{}",
                &tenant,
                skey,
            )
            .map_err(anyhow::Error::msg)?,
        )?;
        assert_eq!(r_cre_ov["ideas"][0]["status"], "scripting");
        assert_eq!(r_cre_ov["stats"]["total_scripts"], 1);

        // 2. Dev Studio: project + task + snippet
        let r_proj: Value = serde_json::from_str(
            &execute_native_module_tool(
                "aegis.domain.dev",
                "dev_manage_project",
                r#"{"action":"add","name":"Aegis-Core","stack":"Rust + React"}"#,
                &tenant,
                skey,
            )
            .map_err(anyhow::Error::msg)?,
        )?;
        assert_eq!(r_proj["success"], true);

        let r_task: Value = serde_json::from_str(
            &execute_native_module_tool(
                "aegis.domain.dev",
                "dev_manage_task",
                r#"{"action":"add","title":"Fix CORS header","kind":"bug","priority":"high"}"#,
                &tenant,
                skey,
            )
            .map_err(anyhow::Error::msg)?,
        )?;
        assert_eq!(r_task["task"]["kind"], "bug");

        let r_dev_ov: Value = serde_json::from_str(
            &execute_native_module_tool(
                "aegis.domain.dev",
                "dev_get_overview",
                "{}",
                &tenant,
                skey,
            )
            .map_err(anyhow::Error::msg)?,
        )?;
        assert_eq!(r_dev_ov["stats"]["bugs_count"], 1);

        // 3. Business & POS: add product -> update stock -> record sale
        let r_prod: Value = serde_json::from_str(
            &execute_native_module_tool(
                "aegis.domain.business",
                "biz_add_product",
                r#"{"name":"Filtro Secador","price":12500,"stock":10,"min_stock":3}"#,
                &tenant,
                skey,
            )
            .map_err(anyhow::Error::msg)?,
        )?;
        assert_eq!(r_prod["success"], true);

        let r_sale: Value = serde_json::from_str(
            &execute_native_module_tool(
                "aegis.domain.business",
                "biz_record_sale",
                r#"{"product_name":"Filtro Secador","quantity":2}"#,
                &tenant,
                skey,
            )
            .map_err(anyhow::Error::msg)?,
        )?;
        assert_eq!(r_sale["remaining_stock"], 8);
        assert_eq!(r_sale["sale"]["total"], 25000.0);

        let _ = std::fs::remove_dir_all(format!("./users/{}", tenant));
        Ok(())
    }
}
