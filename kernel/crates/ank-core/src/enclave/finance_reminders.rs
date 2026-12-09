use super::TenantDB;
use anyhow::Result;

impl TenantDB {
    // --- LEDGER METHODS ---
    /// CORE-469: devuelve el id insertado para poder registrar su reversibilidad
    /// en `proactive_undo_log`.
    pub fn add_expense(
        &self,
        amount: f64,
        description: &str,
        category: Option<&str>,
    ) -> Result<i64> {
        use anyhow::Context;
        self.connection
            .execute(
                "INSERT INTO expenses (amount, description, category) VALUES (?1, ?2, ?3)",
                (amount, description, category),
            )
            .context("Failed to insert expense")?;

        let row_id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "amount": amount,
            "description": description,
            "category": category
        });
        let _ = self.record_sync_log(
            "expenses",
            &row_id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );

        Ok(row_id)
    }

    pub fn get_expenses(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, amount, description, category, created_at FROM expenses ORDER BY created_at DESC LIMIT ?1"
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "amount": row.get::<_, f64>(1)?,
                "description": row.get::<_, String>(2)?,
                "category": row.get::<_, Option<String>>(3)?,
                "created_at": row.get::<_, String>(4)?,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn delete_expense(&self, id: i64) -> Result<bool> {
        let affected = self
            .connection
            .execute("DELETE FROM expenses WHERE id = ?1", [id])?;
        if affected > 0 {
            let _ = self.record_sync_log("expenses", &id.to_string(), "DELETE", None);
        }
        Ok(affected > 0)
    }

    // --- CHRONOS METHODS ---
    pub fn add_reminder(&self, remind_at: &str, description: &str) -> Result<()> {
        self.add_reminder_with_recurrence(remind_at, description, None)?;
        Ok(())
    }

    pub fn add_reminder_with_recurrence(
        &self,
        remind_at: &str,
        description: &str,
        recurrence: Option<&str>,
    ) -> Result<i64> {
        use anyhow::Context;
        let rec = recurrence.map(normalize_recurrence).unwrap_or_default();
        self.connection
            .execute(
                "INSERT INTO reminders (remind_at, description, recurrence) VALUES (?1, ?2, ?3)",
                rusqlite::params![remind_at, description, rec],
            )
            .context("Failed to insert reminder")?;

        let row_id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "id": row_id,
            "remind_at": remind_at,
            "description": description,
            "status": "pending",
            "recurrence": rec
        });
        let _ = self.record_sync_log(
            "reminders",
            &row_id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );

        Ok(row_id)
    }

    /// CORE-469: snapshot previo de un recordatorio para poder restaurarlo
    /// determinísticamente desde `proactive_undo_log`.
    pub fn get_reminder_snapshot(&self, id: i64) -> Result<Option<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, remind_at, description, status, COALESCE(recurrence, ''), created_at
             FROM reminders WHERE id = ?1",
        )?;
        let mut rows = stmt.query([id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "remind_at": row.get::<_, String>(1)?,
                "description": row.get::<_, String>(2)?,
                "status": row.get::<_, String>(3)?,
                "recurrence": row.get::<_, String>(4)?,
                "created_at": row.get::<_, String>(5)?,
            })))
        } else {
            Ok(None)
        }
    }

    /// CORE-469: restaura un recordatorio a un snapshot previo tras un Undo.
    pub fn restore_reminder_snapshot(
        &self,
        id: i64,
        remind_at: &str,
        description: &str,
        status: &str,
        recurrence: &str,
    ) -> Result<bool> {
        let updated = self.connection.execute(
            "UPDATE reminders
             SET remind_at = ?2, description = ?3, status = ?4, recurrence = ?5
             WHERE id = ?1",
            rusqlite::params![id, remind_at, description, status, recurrence],
        )?;
        if updated > 0 {
            let data = serde_json::json!({
                "id": id,
                "remind_at": remind_at,
                "description": description,
                "status": status,
                "recurrence": recurrence,
                "restored_by": "proactive_undo",
            });
            let _ = self.record_sync_log(
                "reminders",
                &id.to_string(),
                "UPDATE",
                Some(&data.to_string()),
            );
        }
        Ok(updated > 0)
    }

    /// CORE-469: borra un recordatorio por id exacto (Undo de `create_reminder`).
    pub fn delete_reminder_by_id(&self, id: i64) -> Result<bool> {
        let deleted = self
            .connection
            .execute("DELETE FROM reminders WHERE id = ?1", [id])?;
        if deleted > 0 {
            let _ = self.record_sync_log("reminders", &id.to_string(), "DELETE", None);
        }
        Ok(deleted > 0)
    }

    pub fn get_reminders(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, remind_at, description, status, COALESCE(recurrence, ''), created_at
             FROM reminders
             ORDER BY CASE WHEN status = 'pending' THEN 0 ELSE 1 END, remind_at ASC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "remind_at": row.get::<_, String>(1)?,
                "description": row.get::<_, String>(2)?,
                "status": row.get::<_, String>(3)?,
                "recurrence": row.get::<_, String>(4)?,
                "created_at": row.get::<_, String>(5)?,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    fn resolve_reminder_ids(&self, id_or_match: &str, only_pending: bool) -> Result<Vec<i64>> {
        let trimmed = id_or_match.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let id_candidate = trimmed.trim_start_matches('#').trim();
        let status_clause = if only_pending {
            "status != 'completed' AND "
        } else {
            ""
        };
        if let Ok(id) = id_candidate.parse::<i64>() {
            let sql = format!("SELECT id FROM reminders WHERE {}id = ?1", status_clause);
            let mut stmt = self.connection.prepare(&sql)?;
            let ids: Vec<i64> = stmt
                .query_map([id], |row| row.get(0))?
                .filter_map(|r| r.ok())
                .collect();
            return Ok(ids);
        }

        let pattern = format!("%{}%", trimmed.to_lowercase());
        let sql = format!(
            "SELECT id FROM reminders WHERE {}LOWER(description) LIKE ?1 ORDER BY id ASC",
            status_clause
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let ids: Vec<i64> = stmt
            .query_map([pattern], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    pub fn update_reminder(
        &self,
        id_or_match: &str,
        new_remind_at: Option<&str>,
        new_description: Option<&str>,
        new_recurrence: Option<&str>,
    ) -> Result<usize> {
        let ids = self.resolve_reminder_ids(id_or_match, false)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let norm_rec = new_recurrence.map(normalize_recurrence);
        let mut updated = 0usize;
        for id in ids {
            let mut count = 0usize;
            if let Some(remind_at) = new_remind_at.filter(|s| !s.trim().is_empty()) {
                count += self.connection.execute(
                    "UPDATE reminders SET remind_at = ?1, status = 'pending' WHERE id = ?2",
                    rusqlite::params![remind_at.trim(), id],
                )?;
            }
            if let Some(desc) = new_description.filter(|s| !s.trim().is_empty()) {
                let c = self.connection.execute(
                    "UPDATE reminders SET description = ?1 WHERE id = ?2",
                    rusqlite::params![desc.trim(), id],
                )?;
                count = count.max(c);
            }
            if let Some(ref rec) = norm_rec {
                let c = self.connection.execute(
                    "UPDATE reminders SET recurrence = ?1, status = 'pending' WHERE id = ?2",
                    rusqlite::params![rec, id],
                )?;
                count = count.max(c);
            }
            if count > 0 {
                updated += 1;
                let data = serde_json::json!({
                    "id": id,
                    "remind_at": new_remind_at,
                    "description": new_description,
                    "recurrence": norm_rec,
                });
                let _ = self.record_sync_log(
                    "reminders",
                    &id.to_string(),
                    "UPDATE",
                    Some(&data.to_string()),
                );
            }
        }
        Ok(updated)
    }

    pub fn delete_reminder(&self, id_or_match: &str) -> Result<usize> {
        let ids = self.resolve_reminder_ids(id_or_match, false)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let mut deleted = 0usize;
        for id in ids {
            let n = self
                .connection
                .execute("DELETE FROM reminders WHERE id = ?1", [id])?;
            if n > 0 {
                deleted += n;
                let _ = self.record_sync_log("reminders", &id.to_string(), "DELETE", None);
            }
        }
        Ok(deleted)
    }

    pub fn fire_due_reminders(
        &self,
        now_local: chrono::DateTime<chrono::Local>,
    ) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, remind_at, description, COALESCE(recurrence, '')
             FROM reminders
             WHERE status = 'pending'
             ORDER BY remind_at ASC, id ASC",
        )?;
        let rows: Vec<(i64, String, String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();

        let now_naive = now_local.naive_local();
        let mut fired = Vec::new();

        for (id, remind_at, desc, recurrence) in rows {
            let Some(scheduled) = parse_reminder_datetime(&remind_at) else {
                continue;
            };
            if scheduled > now_naive {
                continue;
            }

            let norm_rec = normalize_recurrence(&recurrence);
            if let Some(mut next_dt) = compute_next_occurrence(scheduled, &norm_rec) {
                while next_dt <= now_naive {
                    match compute_next_occurrence(next_dt, &norm_rec) {
                        Some(step) => next_dt = step,
                        None => break,
                    }
                }
                let next_str = next_dt.format("%Y-%m-%d %H:%M").to_string();
                let changed = self.connection.execute(
                    "UPDATE reminders SET remind_at = ?1 WHERE id = ?2 AND remind_at = ?3 AND status = 'pending'",
                    rusqlite::params![next_str, id, remind_at],
                )?;
                if changed > 0 {
                    fired.push(serde_json::json!({
                        "id": id,
                        "description": desc,
                        "remind_at": remind_at,
                        "next_remind_at": next_str,
                        "recurrence": norm_rec,
                    }));
                }
            } else {
                let changed = self.connection.execute(
                    "UPDATE reminders SET status = 'completed' WHERE id = ?1 AND status = 'pending'",
                    [id],
                )?;
                if changed > 0 {
                    fired.push(serde_json::json!({
                        "id": id,
                        "description": desc,
                        "remind_at": remind_at,
                        "next_remind_at": serde_json::Value::Null,
                        "recurrence": "",
                    }));
                }
            }
        }

        Ok(fired)
    }

    pub fn query_expenses_summary(
        &self,
        category_filter: Option<&str>,
    ) -> Result<serde_json::Value> {
        let filter = category_filter
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && *s != "all" && *s != "todos" && *s != "todas");

        let mut stmt = self.connection.prepare(
            "SELECT id, amount, description, category, created_at FROM expenses ORDER BY id ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?
                    .unwrap_or_else(|| "general".to_string()),
                row.get::<_, String>(4)?,
            ))
        })?;

        let mut all_entries = Vec::new();
        for r in rows {
            let (id, amount, desc, cat, created_at) = r?;
            all_entries.push((id, amount, desc, cat, created_at));
        }

        let filtered: Vec<_> = if let Some(cat_f) = filter {
            let cat_lower = cat_f.to_lowercase();
            all_entries
                .into_iter()
                .filter(|(_, _, _, cat, _)| cat.to_lowercase() == cat_lower)
                .collect()
        } else {
            all_entries
        };

        let mut total = 0.0;
        let mut by_cat: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        for (_, amount, _, cat, _) in &filtered {
            total += amount;
            *by_cat.entry(cat.clone()).or_insert(0.0) += amount;
        }

        let start_idx = if filtered.len() > 15 {
            filtered.len() - 15
        } else {
            0
        };
        let mut recent_entries = Vec::new();
        for (id, amount, desc, cat, created_at) in filtered[start_idx..].iter().rev() {
            recent_entries.push(serde_json::json!({
                "id": id,
                "amount": amount,
                "description": desc,
                "category": cat,
                "created_at": created_at,
            }));
        }

        Ok(serde_json::json!({
            "total": total,
            "totals_by_category": by_cat,
            "recent_entries": recent_entries
        }))
    }

    pub fn complete_reminder(&self, match_text: &str) -> Result<usize> {
        let ids = self.resolve_reminder_ids(match_text, true)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let mut updated = 0usize;
        for id in ids {
            let n = self.connection.execute(
                "UPDATE reminders SET status = 'completed' WHERE id = ?1 AND status != 'completed'",
                [id],
            )?;
            if n > 0 {
                updated += n;
                let data = serde_json::json!({ "id": id, "status": "completed" });
                let _ = self.record_sync_log(
                    "reminders",
                    &id.to_string(),
                    "UPDATE",
                    Some(&data.to_string()),
                );
            }
        }
        Ok(updated)
    }
}

const WEEKDAY_SPECS: &[(&[&str], &str, chrono::Weekday)] = &[
    (
        &["weekly:mon", "lunes", "monday", "lun"],
        "weekly:mon",
        chrono::Weekday::Mon,
    ),
    (
        &["weekly:tue", "martes", "tuesday", "mar"],
        "weekly:tue",
        chrono::Weekday::Tue,
    ),
    (
        &[
            "weekly:wed",
            "miercoles",
            "miércoles",
            "wednesday",
            "mie",
            "mié",
        ],
        "weekly:wed",
        chrono::Weekday::Wed,
    ),
    (
        &["weekly:thu", "jueves", "thursday", "jue"],
        "weekly:thu",
        chrono::Weekday::Thu,
    ),
    (
        &["weekly:fri", "viernes", "friday", "vie"],
        "weekly:fri",
        chrono::Weekday::Fri,
    ),
    (
        &["weekly:sat", "sabado", "sábado", "saturday", "sab", "sáb"],
        "weekly:sat",
        chrono::Weekday::Sat,
    ),
    (
        &["weekly:sun", "domingo", "sunday", "dom"],
        "weekly:sun",
        chrono::Weekday::Sun,
    ),
];

fn match_weekday(text: &str) -> Option<(&'static str, chrono::Weekday)> {
    let lower = text.to_lowercase();
    for (aliases, canonical, wd) in WEEKDAY_SPECS {
        if aliases
            .iter()
            .any(|a| lower.contains(a) && (a.starts_with("weekly:") || has_token(&lower, a)))
        {
            return Some((*canonical, *wd));
        }
    }
    None
}

fn has_token(haystack_lower: &str, needle: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_alphanumeric() && c != ':')
        .any(|tok| tok == needle)
}

/// Normaliza una descripción de recurrencia libre en un identificador canónico.
pub fn normalize_recurrence(raw: &str) -> String {
    let lower = raw.trim().to_lowercase();
    if lower.is_empty()
        || matches!(
            lower.as_str(),
            "none" | "once" | "unico" | "único" | "ninguna" | "ninguno" | "no"
        )
    {
        return String::new();
    }
    if lower == "weekdays"
        || lower.contains("lunes a viernes")
        || lower.contains("dias habiles")
        || lower.contains("días hábiles")
    {
        return "weekdays".to_string();
    }
    if lower == "daily"
        || lower.contains("todos los dias")
        || lower.contains("todos los días")
        || lower.contains("cada dia")
        || lower.contains("cada día")
        || lower == "diario"
        || lower == "diariamente"
    {
        return "daily".to_string();
    }
    if lower == "monthly" || lower.contains("cada mes") || lower.contains("mensual") {
        return "monthly".to_string();
    }
    if let Some((canonical, _)) = match_weekday(&lower) {
        return canonical.to_string();
    }
    if lower == "weekly" || lower.contains("semanal") || lower.contains("cada semana") {
        return "weekly".to_string();
    }
    lower
}

/// Extrae `(hora, minuto)` de referencias horarias como `"17hs"`, `"17:30"`, `"a las 9"`.
fn extract_time_hm(text: &str) -> Option<(u32, u32)> {
    let lower = text.trim().to_lowercase();
    for raw_tok in lower.split_whitespace() {
        let tok = raw_tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
        if let Some((h_str, rest)) = tok.split_once(':') {
            let m_digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !h_str.is_empty()
                && h_str.len() <= 2
                && h_str.chars().all(|c| c.is_ascii_digit())
                && m_digits.len() == 2
            {
                if let (Ok(h), Ok(m)) = (h_str.parse::<u32>(), m_digits.parse::<u32>()) {
                    if h < 24 && m < 60 {
                        return Some((h, m));
                    }
                }
            }
        }
        if let Some(num_str) = tok
            .strip_suffix("hs")
            .or_else(|| tok.strip_suffix('h'))
            .filter(|s| !s.is_empty() && s.len() <= 2 && s.chars().all(|c| c.is_ascii_digit()))
        {
            if let Ok(h) = num_str.parse::<u32>() {
                if h < 24 {
                    return Some((h, 0));
                }
            }
        }
    }

    let words: Vec<&str> = lower.split_whitespace().collect();
    for pair in words.windows(2) {
        if let Ok(h) = pair[0].parse::<u32>() {
            if h < 24 && matches!(pair[1].trim_end_matches('.'), "hs" | "h" | "horas") {
                return Some((h, 0));
            }
        }
        if pair[0] == "las" {
            let num_part = pair[1].trim_matches(|c: char| !c.is_ascii_digit());
            if !num_part.is_empty() && num_part.len() <= 2 {
                if let Ok(h) = num_part.parse::<u32>() {
                    if h < 24 {
                        return Some((h, 0));
                    }
                }
            }
        }
    }
    None
}

/// Parsea `remind_at` en `NaiveDateTime` si incluye fecha y hora concretas.
pub fn parse_reminder_datetime(remind_at: &str) -> Option<chrono::NaiveDateTime> {
    let trimmed = remind_at.trim();
    for fmt in [
        "%Y-%m-%d %H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Some(dt);
        }
    }
    None
}

/// Convierte una referencia temporal natural (`"hoy 17hs"`, `"mañana 10:00"`, etc.) a `YYYY-MM-DD HH:MM`.
pub fn normalize_remind_at(
    time_hint: &str,
    recurrence: &str,
    now_local: chrono::DateTime<chrono::Local>,
) -> String {
    let trimmed = time_hint.trim();
    if let Some(dt) = parse_reminder_datetime(trimmed) {
        return dt.format("%Y-%m-%d %H:%M").to_string();
    }
    if chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").is_ok() {
        return trimmed.to_string();
    }

    let lower = trimmed.to_lowercase();
    let hm = extract_time_hm(&lower);
    let today = now_local.date_naive();

    let mut date_opt: Option<chrono::NaiveDate> = None;
    for tok in lower.split_whitespace() {
        let clean = tok.trim_matches(|c: char| !c.is_ascii_digit() && c != '-');
        if clean.len() == 10 {
            if let Ok(d) = chrono::NaiveDate::parse_from_str(clean, "%Y-%m-%d") {
                date_opt = Some(d);
                break;
            }
        }
    }

    if date_opt.is_none() {
        if lower.contains("pasado mañana") || lower.contains("pasado manana") {
            date_opt = today.checked_add_days(chrono::Days::new(2));
        } else if lower.contains("mañana") || lower.contains("manana") || lower.contains("tomorrow")
        {
            date_opt = today.checked_add_days(chrono::Days::new(1));
        } else if has_token(&lower, "hoy") || has_token(&lower, "today") {
            date_opt = Some(today);
        } else if let Some((_, target_wd)) =
            match_weekday(recurrence).or_else(|| match_weekday(&lower))
        {
            use chrono::Datelike;
            let mut days_ahead = (target_wd.num_days_from_monday() as i64
                - today.weekday().num_days_from_monday() as i64)
                .rem_euclid(7);
            if days_ahead == 0 {
                let explicit_next = lower.contains("próximo")
                    || lower.contains("proximo")
                    || lower.contains("que viene");
                let time_passed = hm
                    .and_then(|(h, m)| chrono::NaiveTime::from_hms_opt(h, m, 0))
                    .map(|t| t <= now_local.time())
                    .unwrap_or(false);
                if explicit_next || time_passed {
                    days_ahead = 7;
                }
            }
            date_opt = today.checked_add_days(chrono::Days::new(days_ahead as u64));
        } else if let Some((h, m)) = hm {
            if let Some(t) = chrono::NaiveTime::from_hms_opt(h, m, 0) {
                date_opt = if t > now_local.time() {
                    Some(today)
                } else {
                    today.checked_add_days(chrono::Days::new(1))
                };
            }
        }
    }

    match (date_opt, hm) {
        (Some(d), Some((h, m))) => format!("{} {:02}:{:02}", d.format("%Y-%m-%d"), h, m),
        (Some(d), None) => d.format("%Y-%m-%d").to_string(),
        _ if trimmed.is_empty() => "pendiente".to_string(),
        _ => trimmed.to_string(),
    }
}

/// Calcula la próxima ocurrencia futura para un recordatorio recurrente.
pub fn compute_next_occurrence(
    current: chrono::NaiveDateTime,
    recurrence: &str,
) -> Option<chrono::NaiveDateTime> {
    use chrono::Datelike;
    let rec = normalize_recurrence(recurrence);
    if rec.is_empty() {
        return None;
    }
    match rec.as_str() {
        "daily" => Some(current + chrono::Duration::days(1)),
        "weekdays" => {
            let mut next = current + chrono::Duration::days(1);
            while matches!(next.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun) {
                next += chrono::Duration::days(1);
            }
            Some(next)
        }
        "weekly" => Some(current + chrono::Duration::days(7)),
        "monthly" => current
            .date()
            .checked_add_months(chrono::Months::new(1))
            .map(|d| chrono::NaiveDateTime::new(d, current.time())),
        other => {
            if let Some((_, target_wd)) = match_weekday(other) {
                let mut days = (target_wd.num_days_from_monday() as i64
                    - current.weekday().num_days_from_monday() as i64)
                    .rem_euclid(7);
                if days == 0 {
                    days = 7;
                }
                Some(current + chrono::Duration::days(days))
            } else {
                None
            }
        }
    }
}

/// CORE-375: Normalización semántica de categorías de gastos
pub fn normalize_expense_category(raw_category: &str, description: &str) -> String {
    let combined = format!(
        "{} {}",
        raw_category.to_lowercase(),
        description.to_lowercase()
    );

    let comida_keywords = [
        "super",
        "súper",
        "supermercado",
        "carniceria",
        "carnicería",
        "verduleria",
        "verdulería",
        "almacen",
        "almacén",
        "restaurante",
        "comida",
        "delivery",
        "panaderia",
    ];
    for kw in &comida_keywords {
        if combined.contains(kw) {
            return "comida".to_string();
        }
    }

    let transporte_keywords = [
        "nafta",
        "combustible",
        "uber",
        "cabify",
        "taxi",
        "sube",
        "colectivo",
        "peaje",
        "estacionamiento",
    ];
    for kw in &transporte_keywords {
        if combined.contains(kw) {
            return "transporte".to_string();
        }
    }

    let hogar_keywords = ["luz", "gas", "agua", "internet", "alquiler", "expensas"];
    for kw in &hogar_keywords {
        if combined.contains(kw) {
            return "hogar".to_string();
        }
    }

    let salud_keywords = ["farmacia", "medico", "médico", "dentista", "gimnasio"];
    for kw in &salud_keywords {
        if combined.contains(kw) {
            return "salud".to_string();
        }
    }

    let trimmed = raw_category.trim();
    if !trimmed.is_empty() {
        trimmed.to_lowercase()
    } else {
        "general".to_string()
    }
}
