use crate::enclave::TenantDB;
use crate::pcb::ToolDefinition;
use anyhow::Result;
use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use serde_json::{json, Value};
use std::time::Duration;

/// CORE-470: allowlist estricta de herramientas de solo lectura del
/// `AnticipatoryPrepWorker`. Cualquier nombre fuera de esta lista se rechaza.
pub const READONLY_TOOL_NAMES: &[&str] = &[
    "calendar_free_slots",
    "person_context_lookup",
    "memory_l3_search",
    "recent_expenses_summary",
    "browser_readonly_snapshot",
];

/// Herramientas de escritura/envío/borrado que jamás deben estar disponibles
/// para el worker anticipatorio.
pub const FORBIDDEN_MUTATING_TOOLS: &[&str] = &[
    "write_file",
    "send_whatsapp",
    "send_telegram",
    "delete_expense",
    "log_expense",
    "manage_reminder",
    "manage_standing_order",
    "manage_people",
    "manage_whatsapp",
    "manage_google_calendar",
    "browser_interact",
    "browser_fill_saved_login",
    "execute_command",
    "manage_web_watcher",
    "approve_path",
];

/// Máximo de iteraciones de herramientas por preparación (Prioridad 1).
pub const MAX_TOOL_ITERATIONS: u32 = 3;

pub fn is_readonly_tool(name: &str) -> bool {
    READONLY_TOOL_NAMES.contains(&name.trim())
}

pub fn is_forbidden_tool(name: &str) -> bool {
    FORBIDDEN_MUTATING_TOOLS.contains(&name.trim())
}

pub fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::new(
            "calendar_free_slots",
            "Devuelve los próximos huecos libres reales (24-72h) cruzando agenda local y recordatorios pendientes. Solo lectura.",
            json!({
                "type": "object",
                "properties": {
                    "hours": { "type": "integer", "description": "Horizonte en horas (24-72)" }
                },
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "person_context_lookup",
            "Devuelve relación, notas, alias y open loops activos de una persona. Solo lectura.",
            json!({
                "type": "object",
                "properties": {
                    "person": { "type": "string", "description": "Nombre o alias de la persona" }
                },
                "required": ["person"],
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "memory_l3_search",
            "Búsqueda de solo lectura en memoria personal (personal_facts y fragmentos L3).",
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Consulta en lenguaje natural" }
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "recent_expenses_summary",
            "Compara monto/categoría contra los últimos 30/60 días en TenantDB. Solo lectura.",
            json!({
                "type": "object",
                "properties": {
                    "amount": { "type": "number" },
                    "category": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "browser_readonly_snapshot",
            "Lee un snapshot textual de una página vigilada con validación SSRF-safe, sin clicks mutantes ni form submit.",
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "URL http/https válida" }
                },
                "required": ["url"],
                "additionalProperties": false
            }),
        ),
    ]
}

#[derive(Debug, Clone)]
pub struct ReadOnlyToolSet {
    max_iterations: u32,
    calls_used: u32,
}

impl Default for ReadOnlyToolSet {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadOnlyToolSet {
    pub fn new() -> Self {
        Self {
            max_iterations: MAX_TOOL_ITERATIONS,
            calls_used: 0,
        }
    }

    pub fn calls_used(&self) -> u32 {
        self.calls_used
    }

    pub fn remaining(&self) -> u32 {
        self.max_iterations.saturating_sub(self.calls_used)
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        tool_definitions()
    }

    fn begin_call(&mut self, name: &str) -> Result<()> {
        if !is_readonly_tool(name) {
            anyhow::bail!("tool '{}' is not in ReadOnlyToolSet allowlist", name);
        }
        if self.calls_used >= self.max_iterations {
            anyhow::bail!(
                "ReadOnlyToolSet iteration cap ({}) reached",
                self.max_iterations
            );
        }
        self.calls_used = self.calls_used.saturating_add(1);
        Ok(())
    }

    /// Ejecuta herramientas locales determinísticas (0 tokens, sin red).
    pub fn execute_blocking(
        &mut self,
        db: &TenantDB,
        name: &str,
        args: &Value,
        now_local: DateTime<Local>,
    ) -> Result<Value> {
        self.begin_call(name)?;
        match name {
            "calendar_free_slots" => calendar_free_slots(db, args, now_local),
            "person_context_lookup" => person_context_lookup(db, args),
            "memory_l3_search" => memory_l3_search(db, args),
            "recent_expenses_summary" => recent_expenses_summary(db, args, now_local),
            "browser_readonly_snapshot" => {
                anyhow::bail!("browser_readonly_snapshot requires execute_async")
            }
            other => anyhow::bail!("tool '{}' is not in ReadOnlyToolSet allowlist", other),
        }
    }

    /// Ejecuta cualquier herramienta read-only, incluyendo snapshot HTTP SSRF-safe.
    pub async fn execute_async(
        &mut self,
        db: &TenantDB,
        name: &str,
        args: &Value,
        now_local: DateTime<Local>,
    ) -> Result<Value> {
        if name == "browser_readonly_snapshot" {
            self.begin_call(name)?;
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if url.is_empty() {
                anyhow::bail!("browser_readonly_snapshot requires 'url'");
            }
            let snapshot = fetch_readonly_snapshot(url).await?;
            return Ok(snapshot);
        }
        self.execute_blocking(db, name, args, now_local)
    }
}

fn calendar_free_slots(db: &TenantDB, args: &Value, now_local: DateTime<Local>) -> Result<Value> {
    let horizon_hours = args
        .get("hours")
        .and_then(|v| v.as_u64())
        .unwrap_or(48)
        .clamp(24, 72);
    let reminders = db.get_reminders(100)?;
    let mut busy = std::collections::HashSet::new();
    for rem in reminders {
        if rem.get("status").and_then(|v| v.as_str()) != Some("pending") {
            continue;
        }
        if let Some(remind_at) = rem.get("remind_at").and_then(|v| v.as_str()) {
            if let Some(bucket) = remind_at.get(..13) {
                busy.insert(bucket.to_string());
            }
        }
    }

    let mut cursor = (now_local + chrono::Duration::hours(1))
        .with_minute(0)
        .unwrap_or(now_local)
        .with_second(0)
        .unwrap_or(now_local)
        .with_nanosecond(0)
        .unwrap_or(now_local);
    let mut free_slots: Vec<String> = Vec::new();
    for _ in 0..horizon_hours {
        let hour = cursor.hour();
        let weekday = cursor.weekday().number_from_monday();
        let is_workday = weekday <= 5;
        let key = cursor.format("%Y-%m-%d %H").to_string();
        if is_workday && (9..=17).contains(&hour) && !busy.contains(&key) {
            free_slots.push(cursor.format("%Y-%m-%d %H:00").to_string());
            if free_slots.len() >= 5 {
                break;
            }
        }
        cursor += chrono::Duration::hours(1);
    }

    Ok(json!({
        "horizon_hours": horizon_hours,
        "free_slots": free_slots,
        "busy_hours_considered": busy.len(),
    }))
}

fn person_context_lookup(db: &TenantDB, args: &Value) -> Result<Value> {
    let query = args
        .get("person")
        .or_else(|| args.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if query.is_empty() {
        return Ok(json!({ "found": false, "error": "person argument required" }));
    }
    let person = db.get_person(query)?;
    let query_lower = query.to_lowercase();
    let loops: Vec<Value> = db
        .list_open_loops(50)?
        .into_iter()
        .filter(|l| {
            let hint = l
                .get("person_hint")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            !hint.is_empty() && (hint.contains(&query_lower) || query_lower.contains(&hint))
        })
        .collect();
    match person {
        Some(p) => Ok(json!({
            "found": true,
            "person": p.to_json(),
            "open_loops": loops,
        })),
        None => Ok(json!({
            "found": false,
            "person": Value::Null,
            "open_loops": loops,
        })),
    }
}

fn memory_l3_search(db: &TenantDB, args: &Value) -> Result<Value> {
    let query = args
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let query_tokens = crate::enclave::normalize_fact_topic_tokens(query);
    let facts = db.get_personal_facts(200)?;
    let mut scored: Vec<(usize, Value)> = Vec::new();
    for fact in facts {
        let text = fact
            .get("fact")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let fact_tokens = crate::enclave::normalize_fact_topic_tokens(text);
        let overlap = query_tokens
            .iter()
            .filter(|t| fact_tokens.contains(*t))
            .count();
        if overlap > 0 || query_tokens.is_empty() {
            scored.push((overlap, fact));
        }
    }
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let matches: Vec<Value> = scored.into_iter().take(5).map(|(_, f)| f).collect();
    Ok(json!({
        "query": query,
        "matches": matches,
        "read_only": true,
    }))
}

fn recent_expenses_summary(
    db: &TenantDB,
    args: &Value,
    now_local: DateTime<Local>,
) -> Result<Value> {
    let amount = args.get("amount").and_then(|v| v.as_f64());
    let category_filter = args
        .get("category")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let today = now_local.date_naive();
    let cutoff_30 = (today - chrono::Duration::days(30))
        .format("%Y-%m-%d")
        .to_string();
    let cutoff_60 = (today - chrono::Duration::days(60))
        .format("%Y-%m-%d")
        .to_string();

    let expenses = db.get_expenses(500)?;
    let mut count_30 = 0u64;
    let mut count_60 = 0u64;
    let mut total_30 = 0.0_f64;
    let mut total_60 = 0.0_f64;
    for exp in expenses {
        let cat = exp
            .get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("general")
            .to_lowercase();
        if let Some(ref wanted) = category_filter {
            if &cat != wanted {
                continue;
            }
        }
        let created = exp.get("created_at").and_then(|v| v.as_str()).unwrap_or("");
        if created >= cutoff_30.as_str() {
            count_30 += 1;
            total_30 += exp.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
        if created >= cutoff_60.as_str() {
            count_60 += 1;
            total_60 += exp.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
    }
    let average_60 = if count_60 > 0 {
        total_60 / count_60 as f64
    } else {
        0.0
    };
    let delta_vs_average = match amount {
        Some(a) if average_60 > 0.0 => a - average_60,
        _ => 0.0,
    };
    Ok(json!({
        "category": category_filter,
        "amount": amount,
        "count_30d": count_30,
        "total_30d": total_30,
        "count_60d": count_60,
        "total_60d": total_60,
        "average_60d": average_60,
        "delta_vs_average": delta_vs_average,
    }))
}

async fn fetch_readonly_snapshot(initial_url: &str) -> Result<Value> {
    let mut current_url = crate::browser::guards::validate_agent_navigation_url(initial_url, &[])
        .map_err(|e| anyhow::anyhow!("URL blocked by SSRF guard: {}", e))?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    for _ in 0..=3 {
        let resp = client
            .get(&current_url)
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("snapshot request failed: {}", e))?;
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| anyhow::anyhow!("redirect without Location header"))?;
            current_url = crate::browser::guards::resolve_ssrf_safe_redirect(&current_url, loc)
                .map_err(|e| anyhow::anyhow!("redirect blocked by SSRF guard: {}", e))?;
            continue;
        }
        if !resp.status().is_success() {
            anyhow::bail!("snapshot upstream status {}", resp.status());
        }
        let body = resp.text().await.map_err(|e| anyhow::anyhow!("{}", e))?;
        let normalized = crate::chronos::lookahead::normalize_web_text(&body);
        let snippet: String = normalized.chars().take(1500).collect();
        return Ok(json!({
            "url": current_url,
            "snippet": snippet,
            "content_hash": crate::chronos::lookahead::sha256_hex(&normalized),
            "read_only": true,
        }));
    }
    anyhow::bail!("snapshot exceeded redirect limit")
}

/// Utilidades para tests/worker: ahora UTC redondeado a día de trabajo.
pub fn business_hour_slot(now: DateTime<Utc>) -> String {
    let local = now.with_timezone(&Local);
    (local + chrono::Duration::hours(1))
        .format("%Y-%m-%d %H:00")
        .to_string()
}
