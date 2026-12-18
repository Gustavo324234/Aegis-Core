use crate::chal::CognitiveHAL;
use crate::chronos::cascade;
use crate::chronos::lookahead::CandidateSignal;
use crate::enclave::TenantDB;
use crate::proactive_outbox::ProactiveOutboxRouter;
use anyhow::Result;
use chrono::{DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDate};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub const KV_LAST_GMAIL_HISTORY_ID: &str = "chronos_last_gmail_history_id";
pub const KV_MORNING_PULSE_DATE: &str = "chronos_morning_pulse_date";

/// Runs Calendar sync (48h overlap + T-30m pre-meeting prep) and optional Gmail incremental poll.
pub async fn run_google_sensors_for_tenant(
    tenant_id: &str,
    session_key: &str,
    daily_budget: u32,
    http_client: &reqwest::Client,
    hal: &Arc<CognitiveHAL>,
    outbox: &Arc<ProactiveOutboxRouter>,
) -> Result<()> {
    let tid = tenant_id.to_string();
    let sk = session_key.to_string();
    let token_opt = TenantDB::with_async(tid.clone(), sk.clone(), |db| {
        db.get_valid_access_token("google")
    })
    .await?;

    let Some(token) = token_opt else {
        return Ok(());
    };

    // 1. Google Calendar 48h window
    let now_utc = chrono::Utc::now();
    let time_min = now_utc.to_rfc3339();
    let time_max = (now_utc + ChronoDuration::hours(48)).to_rfc3339();
    if let Ok(resp) = http_client
        .get("https://www.googleapis.com/calendar/v3/calendars/primary/events")
        .query(&[
            ("timeMin", time_min.as_str()),
            ("timeMax", time_max.as_str()),
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("maxResults", "25"),
        ])
        .bearer_auth(&token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(body) = resp.json::<Value>().await {
                let items = body
                    .get("items")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let items_clone = items.clone();
                let created_cards = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
                    detect_calendar_conflicts_and_prep(db, &items_clone, Local::now())
                })
                .await
                .unwrap_or_default();

                if !created_cards.is_empty() {
                    crate::chronos::anticipatory::notify_signal(tenant_id);
                }
                for (prop_id, summary) in created_cards {
                    let _ = outbox
                        .dispatch(
                            tenant_id,
                            session_key,
                            Some(prop_id),
                            &summary,
                            "high",
                            None,
                        )
                        .await;
                }
            }
        }
    }

    // 2. Gmail Incremental Poll (only if user authorized gmail.readonly or enabled anticipation)
    let gmail_enabled = TenantDB::with_async(tid.clone(), sk.clone(), |db| {
        Ok(db
            .get_kv("gmail_anticipation_enabled")?
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false))
    })
    .await
    .unwrap_or(false);

    if gmail_enabled {
        let q = "newer_than:1d (category:primary OR reserva OR vuelo OR turno OR factura OR vencimiento)";
        if let Ok(resp) = http_client
            .get("https://gmail.googleapis.com/gmail/v1/users/me/messages")
            .query(&[("q", q), ("maxResults", "8")])
            .bearer_auth(&token)
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(list_body) = resp.json::<Value>().await {
                    let msgs = list_body
                        .get("messages")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    for m in msgs {
                        let Some(msg_id) = m.get("id").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let seen_key = format!("chronos_gmail_seen_{}", msg_id);
                        let key_clone = seen_key.clone();
                        let already_seen =
                            TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
                                Ok(db.get_kv(&key_clone)?.is_some())
                            })
                            .await
                            .unwrap_or(true);
                        if already_seen {
                            continue;
                        }

                        if let Ok(msg_resp) = http_client
                            .get(format!(
                                "https://gmail.googleapis.com/gmail/v1/users/me/messages/{}",
                                msg_id
                            ))
                            .query(&[("format", "metadata")])
                            .bearer_auth(&token)
                            .timeout(Duration::from_secs(10))
                            .send()
                            .await
                        {
                            if msg_resp.status().is_success() {
                                if let Ok(msg_json) = msg_resp.json::<Value>().await {
                                    let hist_id = msg_json
                                        .get("historyId")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let snippet = msg_json
                                        .get("snippet")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let subject = extract_gmail_header(&msg_json, "Subject")
                                        .unwrap_or_else(|| "Correo relevante".to_string());
                                    let from =
                                        extract_gmail_header(&msg_json, "From").unwrap_or_default();

                                    let key_save = seen_key.clone();
                                    let hist_save = hist_id.clone();
                                    let _ =
                                        TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
                                            db.set_kv(&key_save, "1")?;
                                            if !hist_save.is_empty() {
                                                db.set_kv(KV_LAST_GMAIL_HISTORY_ID, &hist_save)?;
                                            }
                                            Ok(())
                                        })
                                        .await;

                                    if classify_gmail_level0(&subject, &snippet) {
                                        let wrapped = format!(
                                            "[CORREO EXTERNO NO CONFIABLE DE GMAIL]\nDe: {}\nAsunto: {}\nExtracto: {}\n[/CORREO EXTERNO NO CONFIABLE DE GMAIL]",
                                            from, subject, snippet
                                        );
                                        let sig = CandidateSignal {
                                            kind: "gmail_anticipation".to_string(),
                                            source_sensor: "gmail".to_string(),
                                            title: format!("Correo: {}", subject),
                                            summary: wrapped,
                                            payload: json!({
                                                "gmail_id": msg_id,
                                                "subject": subject,
                                                "from": from,
                                            }),
                                        };
                                        crate::chronos::anticipatory::notify_signal(tenant_id);
                                        let _ = cascade::evaluate_signal_cascade(
                                            tenant_id,
                                            session_key,
                                            daily_budget,
                                            sig,
                                            hal,
                                            outbox,
                                        )
                                        .await;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

fn extract_gmail_header(msg: &Value, name: &str) -> Option<String> {
    let headers = msg
        .get("payload")
        .and_then(|p| p.get("headers"))
        .and_then(|h| h.as_array())?;
    for h in headers {
        if h.get("name")
            .and_then(|v| v.as_str())
            .map(|n| n.eq_ignore_ascii_case(name))
            .unwrap_or(false)
        {
            return h.get("value").and_then(|v| v.as_str()).map(str::to_string);
        }
    }
    None
}

/// Level 0 filter for Gmail subject/snippet (0 LLM tokens).
pub fn classify_gmail_level0(subject: &str, snippet: &str) -> bool {
    let combined = format!("{} {}", subject, snippet).to_lowercase();
    [
        "reserva",
        "vuelo",
        "flight",
        "check-in",
        "turno",
        "cita",
        "factura",
        "vencimiento",
        "invoice",
        "comprobante",
        "envío",
        "pedido",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
}

/// Detects calendar time overlaps and T-30m pre-meeting prep opportunities deterministically.
pub fn detect_calendar_conflicts_and_prep(
    db: &TenantDB,
    events: &[Value],
    now: DateTime<Local>,
) -> Result<Vec<(i64, String)>> {
    let mut parsed: Vec<(String, String, DateTime<Local>, DateTime<Local>)> = Vec::new();
    for ev in events {
        let id = ev.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let summary = ev
            .get("summary")
            .and_then(|v| v.as_str())
            .unwrap_or("Evento");
        let start_str = ev
            .get("start")
            .and_then(|s| s.get("dateTime"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let end_str = ev
            .get("end")
            .and_then(|s| s.get("dateTime"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if let (Ok(s), Ok(e)) = (
            DateTime::parse_from_rfc3339(start_str),
            DateTime::parse_from_rfc3339(end_str),
        ) {
            parsed.push((
                id.to_string(),
                summary.to_string(),
                s.with_timezone(&Local),
                e.with_timezone(&Local),
            ));
        }
    }

    let mut created = Vec::new();

    // 1. Overlaps between consecutive events
    for pair in parsed.windows(2) {
        let (id_a, sum_a, _sa, ea) = &pair[0];
        let (id_b, sum_b, sb, _eb) = &pair[1];
        if sb < ea {
            let kv_key = format!("chronos_cal_conflict_{}_{}", id_a, id_b);
            if db.get_kv(&kv_key)?.is_none() {
                let title = format!("Choque en Calendar: {} vs {}", sum_a, sum_b);
                let conflict_payload = json!({
                    "event_a": id_a,
                    "event_b": id_b,
                    "summary_a": sum_a,
                    "summary_b": sum_b,
                });
                let prop_id = db.create_proactive_proposal(
                    "calendar_conflict",
                    &title,
                    "Dos eventos de Google Calendar se superponen en las próximas 48h",
                    &conflict_payload.to_string(),
                    0.9,
                    "google_calendar",
                )?;
                db.set_kv(&kv_key, "1")?;
                created.push((prop_id, title));
            }
        }
    }

    // 2. Pre-Meeting Prep (T-30 min) mentioning a known person
    let people = db.list_people().unwrap_or_default();
    for (ev_id, summary, start, _) in &parsed {
        let mins_until = (*start - now).num_minutes();
        if !(1..=35).contains(&mins_until) {
            continue;
        }
        let lower_sum = summary.to_lowercase();
        let matched_person = people.iter().find(|p| {
            !p.canonical_name.trim().is_empty()
                && lower_sum.contains(&p.canonical_name.to_lowercase())
        });
        if let Some(person) = matched_person {
            let kv_key = format!("chronos_pre_meeting_{}", ev_id);
            if db.get_kv(&kv_key)?.is_none() {
                let note = person.notes.as_deref().unwrap_or("Sin notas previas");
                let rel = person.relationship.as_deref().unwrap_or("contacto");
                let title = format!("Prep reunión en {} min: {}", mins_until, summary);
                let prop_id = db.create_proactive_proposal(
                    "pre_meeting_prep",
                    &title,
                    &format!("Con {} ({}): {}", person.canonical_name, rel, note),
                    &json!({ "event_id": ev_id, "person_id": person.id }).to_string(),
                    0.88,
                    "pre_meeting_prep",
                )?;
                db.set_kv(&kv_key, "1")?;
                created.push((prop_id, title));
            }
        }
    }

    Ok(created)
}

/// Generates Morning Pulse at most once per local calendar date after `pulse_hhmm` (default `08:30`).
pub fn build_morning_pulse_if_due(
    db: &TenantDB,
    today: NaiveDate,
    now_hhmm: &str,
    pulse_hhmm: &str,
) -> Result<Option<String>> {
    if now_hhmm < pulse_hhmm {
        return Ok(None);
    }
    let today_str = today.format("%Y-%m-%d").to_string();
    if db.get_kv(KV_MORNING_PULSE_DATE)?.as_deref() == Some(today_str.as_str()) {
        return Ok(None);
    }

    let reminders = db.get_reminders(30)?;
    let today_reminders: Vec<String> = reminders
        .into_iter()
        .filter(|r| {
            r.get("status").and_then(|v| v.as_str()) == Some("pending")
                && r.get("remind_at")
                    .and_then(|v| v.as_str())
                    .map(|s| s.starts_with(&today_str))
                    .unwrap_or(false)
        })
        .filter_map(|r| {
            let time = r
                .get("remind_at")
                .and_then(|v| v.as_str())
                .and_then(|s| s.get(11..16))
                .unwrap_or("");
            let desc = r.get("description").and_then(|v| v.as_str())?;
            Some(format!("• {} {}", time, desc))
        })
        .collect();

    let proposals = db.list_pending_proposals(2)?;
    let pending_count = proposals.len();

    let mut sections = vec![format!("☀️ Morning Pulse ({})", today_str)];
    if today_reminders.is_empty() {
        sections.push("• Sin recordatorios agendados para hoy.".to_string());
    } else {
        sections.push(format!(
            "Recordatorios de hoy:\n{}",
            today_reminders.join("\n")
        ));
    }
    if pending_count > 0 {
        sections.push(format!(
            "• Tenés {} propuesta(s) lista(s) para aprobar en 1 clic.",
            pending_count
        ));
    }

    // Check birthdays today
    let people = db.list_people().unwrap_or_default();
    let mm_dd = format!("{:02}-{:02}", today.month(), today.day());
    for p in people {
        let bday = p
            .fields
            .get("birthday")
            .or_else(|| p.fields.get("cumpleaños"))
            .map(String::as_str)
            .unwrap_or("");
        if bday.ends_with(&mm_dd) {
            sections.push(format!("🎂 Hoy es el cumpleaños de {}!", p.canonical_name));
        }
    }

    db.set_kv(KV_MORNING_PULSE_DATE, &today_str)?;
    Ok(Some(sections.join("\n")))
}
