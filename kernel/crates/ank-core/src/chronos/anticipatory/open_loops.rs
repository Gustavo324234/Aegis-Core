use crate::chronos::anticipatory::open_loop_signal;
use crate::enclave::{parse_db_datetime, TenantDB};
use anyhow::Result;
use chrono::{DateTime, Utc};

/// CORE-470: ventana previa a `due_at` para emitir la señal de seguimiento.
pub const OPEN_LOOP_DUE_WINDOW_HOURS: i64 = 4;
/// CORE-470: horas sin interacción para `waiting_on_person`.
pub const WAITING_ON_PERSON_HOURS: i64 = 48;

/// Escanea los Open Loops abiertos y emite señales anticipatorias idempotentes:
/// - `user_promised`: faltan `< 4h` para `due_at` (o ya venció).
/// - `waiting_on_person`: pasaron `48h` sin interacción (o vence en `< 4h`).
///
/// Devuelve la cantidad de señales nuevas insertadas.
pub fn scan_due_open_loops(db: &TenantDB, now: DateTime<Utc>) -> Result<usize> {
    let loops = db.list_open_loops(100)?;
    let mut emitted = 0usize;
    for item in loops {
        let already_emitted = item
            .get("signal_emitted_at")
            .and_then(|v| v.as_str())
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if already_emitted {
            continue;
        }
        let Some(id) = item.get("id").and_then(|v| v.as_i64()) else {
            continue;
        };
        if id <= 0 {
            continue;
        }
        let kind = item
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("user_promised");
        let due_raw = item
            .get("due_at")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let due_dt = due_raw.and_then(parse_db_datetime);
        let created_dt = item
            .get("created_at")
            .and_then(|v| v.as_str())
            .and_then(parse_db_datetime);

        let due_soon = due_dt
            .map(|d| d <= now + chrono::Duration::hours(OPEN_LOOP_DUE_WINDOW_HOURS))
            .unwrap_or(false);
        let waiting_stale = kind == "waiting_on_person"
            && created_dt
                .map(|c| now >= c + chrono::Duration::hours(WAITING_ON_PERSON_HOURS))
                .unwrap_or(false);
        if !due_soon && !waiting_stale {
            continue;
        }

        let person = item
            .get("person_hint")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let topic = item.get("topic").and_then(|v| v.as_str()).unwrap_or("");
        let urgency = due_dt
            .map(|d| d <= now + chrono::Duration::hours(1))
            .unwrap_or(false);
        let urgency_hint = if urgency { "high" } else { "normal" };
        let signal = open_loop_signal(id, kind, person, topic, due_raw, urgency_hint, now);
        let (_signal_id, created) = db.record_proactive_signal(&signal)?;
        if created {
            emitted += 1;
        }
        db.mark_open_loop_signal_emitted(id, now)?;
    }
    Ok(emitted)
}
