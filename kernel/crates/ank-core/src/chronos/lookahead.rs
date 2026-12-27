use crate::enclave::TenantDB;
use anyhow::Result;
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct CandidateSignal {
    pub kind: String,
    pub source_sensor: String,
    pub title: String,
    pub summary: String,
    pub payload: Value,
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Normalizes dynamic whitespace so benign formatting shifts don't trigger false diffs.
pub fn normalize_web_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Level 0 (0 LLM tokens): scans `people` for birthdays within the next `3` days.
pub fn scan_upcoming_birthdays(db: &TenantDB, today: NaiveDate) -> Result<Vec<(i64, String)>> {
    let people = db.list_people()?;
    let year = today.year();
    let mut created = Vec::new();

    for person in people {
        let raw_bday = person
            .fields
            .get("birthday")
            .or_else(|| person.fields.get("cumpleaños"))
            .or_else(|| person.fields.get("cumpleanos"))
            .map(String::as_str)
            .map(str::trim);
        let Some(bday_str) = raw_bday.filter(|s| !s.is_empty()) else {
            continue;
        };

        let Some((month, day)) = parse_month_day(bday_str) else {
            continue;
        };
        let Some(this_year_bday) = NaiveDate::from_ymd_opt(year, month, day) else {
            continue;
        };
        let delta = (this_year_bday - today).num_days();
        if !(0..=3).contains(&delta) {
            continue;
        }

        let kv_key = format!("chronos_bday_notified_{}_{}", year, person.id);
        if db.get_kv(&kv_key)?.is_some() {
            continue;
        }

        let when_label = match delta {
            0 => "hoy".to_string(),
            1 => "mañana".to_string(),
            n => format!("en {} días", n),
        };
        let title = format!("Cumpleaños de {} ({})", person.canonical_name, when_label);
        let prop_id = db.create_proactive_proposal(
            "create_reminder",
            &title,
            "Detectado automáticamente en tu directorio de personas",
            &json!({
                "description": format!("Saludar a {} por su cumpleaños", person.canonical_name),
                "remind_at": format!("{} 09:00", this_year_bday.format("%Y-%m-%d")),
                "person_id": person.id,
            })
            .to_string(),
            0.9,
            "chronos_lookahead",
        )?;
        db.set_kv(&kv_key, "1")?;
        created.push((prop_id, title));
    }
    if !created.is_empty() {
        crate::chronos::anticipatory::notify_signal(db.tenant_id());
    }

    Ok(created)
}

fn parse_month_day(raw: &str) -> Option<(u32, u32)> {
    let parts: Vec<&str> = raw.split('-').collect();
    match parts.as_slice() {
        [_, m, d] => Some((m.parse().ok()?, d.parse().ok()?)),
        [m, d] => Some((m.parse().ok()?, d.parse().ok()?)),
        _ => None,
    }
}

/// Level 0 (0 LLM tokens): detects exact hour collisions among tomorrow's pending reminders.
pub fn scan_reminder_overlaps(db: &TenantDB, today: NaiveDate) -> Result<Vec<(i64, String)>> {
    let tomorrow = today + chrono::Duration::days(1);
    let tomorrow_prefix = tomorrow.format("%Y-%m-%d").to_string();
    let reminders = db.get_reminders(50)?;
    let mut by_hour: HashMap<String, Vec<(i64, String)>> = HashMap::new();

    for rem in reminders {
        let status = rem.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if status != "pending" {
            continue;
        }
        let remind_at = rem.get("remind_at").and_then(|v| v.as_str()).unwrap_or("");
        if !remind_at.starts_with(&tomorrow_prefix) || remind_at.len() < 13 {
            continue;
        }
        let Some(hour_bucket) = remind_at.get(..13).map(str::to_string) else {
            continue;
        };
        let id = rem.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let desc = rem
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if id > 0 {
            by_hour.entry(hour_bucket).or_default().push((id, desc));
        }
    }

    let mut created = Vec::new();
    for (bucket, items) in by_hour {
        if items.len() < 2 {
            continue;
        }
        let kv_key = format!("chronos_overlap_notified_{}", bucket.replace(' ', "_"));
        if db.get_kv(&kv_key)?.is_some() {
            continue;
        }
        let names: Vec<String> = items.iter().map(|(_, d)| d.clone()).collect();
        let base_str = format!("{}:00:00", bucket);
        let shifted_remind_at = NaiveDateTime::parse_from_str(&base_str, "%Y-%m-%d %H:%M:%S")
            .map(|dt| {
                (dt + chrono::Duration::hours(1))
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|_| format!("{}:30", bucket));
        let hour_part = bucket.get(11..13).unwrap_or("00");
        let title = format!("Choque de agenda mañana ({}:00)", hour_part);
        let prop_id = db.create_proactive_proposal(
            "reschedule_reminder",
            &title,
            &format!(
                "Tenés {} recordatorios a la misma hora: {}",
                items.len(),
                names.join(" / ")
            ),
            &json!({
                "reminder_id": items[1].0,
                "remind_at": shifted_remind_at,
                "description": items[1].1,
            })
            .to_string(),
            0.85,
            "chronos_lookahead",
        )?;
        db.set_kv(&kv_key, "1")?;
        created.push((prop_id, title));
    }
    if !created.is_empty() {
        crate::chronos::anticipatory::notify_signal(db.tenant_id());
    }

    Ok(created)
}

async fn fetch_watcher_body_ssrf_safe(
    client: &reqwest::Client,
    initial_url: &str,
) -> Option<String> {
    let mut current_url =
        crate::browser::guards::validate_agent_navigation_url(initial_url, &[]).ok()?;

    for _ in 0..=3 {
        let resp = client.get(&current_url).send().await.ok()?;
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())?;
            current_url =
                crate::browser::guards::resolve_ssrf_safe_redirect(&current_url, loc).ok()?;
            continue;
        }
        if resp.status().is_success() {
            return resp.text().await.ok();
        }
        return None;
    }

    None
}

/// Checks due `web_watchers` using SHA-256 content hashing. Returns candidate signals
/// ONLY for watchers whose content hash actually changed (0 LLM tokens otherwise).
pub async fn check_due_web_watchers(
    tenant_id: &str,
    session_key: &str,
    _http_client: &reqwest::Client,
) -> Result<Vec<CandidateSignal>> {
    let tid = tenant_id.to_string();
    let sk = session_key.to_string();
    let watchers =
        TenantDB::with_async(tid.clone(), sk.clone(), |db| db.list_web_watchers(20)).await?;
    let watcher_client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?;
    let now = chrono::Utc::now().naive_utc();
    let mut signals = Vec::new();

    for w in watchers {
        let status = w.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if status != "active" {
            continue;
        }
        let id = w.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let url = w
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let name = w
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let instruction = w
            .get("instruction")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let interval_mins = w
            .get("interval_minutes")
            .and_then(|v| v.as_i64())
            .unwrap_or(120)
            .max(5);
        let last_hash = w
            .get("last_content_hash")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let last_checked_at = w
            .get("last_checked_at")
            .and_then(|v| v.as_str())
            .and_then(|s| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok());

        if let Some(last_dt) = last_checked_at {
            if (now - last_dt).num_minutes() < interval_mins {
                continue;
            }
        }
        if id <= 0 || url.is_empty() {
            continue;
        }

        let Some(body) = fetch_watcher_body_ssrf_safe(&watcher_client, &url).await else {
            continue;
        };
        let normalized = normalize_web_text(&body);
        let new_hash = sha256_hex(&normalized);

        let unchanged = last_hash.as_deref() == Some(new_hash.as_str());
        let hash_clone = new_hash.clone();
        let _ = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
            db.update_web_watcher_check(id, Some(&hash_clone), None)
        })
        .await;

        if unchanged {
            continue;
        }

        let snippet: String = normalized.chars().take(1500).collect();
        signals.push(CandidateSignal {
            kind: "web_watcher_change".to_string(),
            source_sensor: "web_watcher".to_string(),
            title: format!("Cambio detectado en {}", name),
            summary: format!(
                "URL: {}\nInstrucción: {}\nExtracto: {}",
                url, instruction, snippet
            ),
            payload: json!({
                "watcher_id": id,
                "url": url,
                "name": name,
                "instruction": instruction,
                "content_hash": new_hash,
            }),
        });
    }

    Ok(signals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminder_overlap_proposes_plus_one_hour_shift() -> Result<()> {
        let _env = crate::enclave::ScopedTestDataDir::new()?;
        let db = TenantDB::open("t_lookahead_overlap", "key_lookahead_123")?;
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).ok_or_else(|| anyhow::anyhow!("date"))?;
        db.add_reminder_with_recurrence("2026-12-05 10:00", "Dentista", None)?;
        db.add_reminder_with_recurrence("2026-12-05 10:15", "Reunión cliente", None)?;

        let created = scan_reminder_overlaps(&db, today)?;
        assert_eq!(created.len(), 1);
        let prop = db
            .get_proposal(created[0].0)?
            .ok_or_else(|| anyhow::anyhow!("missing proposal"))?;
        assert_eq!(prop["payload"]["remind_at"], "2026-12-05 11:00");
        Ok(())
    }
}
