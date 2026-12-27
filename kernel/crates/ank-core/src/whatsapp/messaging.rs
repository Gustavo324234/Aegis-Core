use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SendLogEntry {
    ts: u64,
    to_jid: String,
    text_hash: String,
}

pub fn get_require_confirmation(db: &TenantDB) -> bool {
    match db.get_kv(KV_REQUIRE_CONFIRMATION) {
        Ok(Some(v)) => v.trim().to_lowercase() != "false",
        _ => true,
    }
}

pub fn set_require_confirmation(db: &TenantDB, enabled: bool) -> Result<()> {
    db.set_kv(
        KV_REQUIRE_CONFIRMATION,
        if enabled { "true" } else { "false" },
    )
}

pub fn get_rate_config(db: &TenantDB) -> WhatsAppRateConfig {
    db.get_kv(KV_RATE_CONFIG)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<WhatsAppRateConfig>(&raw).ok())
        .map(WhatsAppRateConfig::sanitize)
        .unwrap_or_default()
}

pub fn set_rate_config(db: &TenantDB, cfg: WhatsAppRateConfig) -> Result<WhatsAppRateConfig> {
    let sanitized = cfg.sanitize();
    let raw = serde_json::to_string(&sanitized)?;
    db.set_kv(KV_RATE_CONFIG, &raw)?;
    Ok(sanitized)
}

pub fn list_pending_messages(db: &TenantDB) -> Vec<PendingWhatsAppMessage> {
    let now = now_epoch();
    let list: Vec<PendingWhatsAppMessage> = db
        .get_kv(KV_PENDING_MESSAGES)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    let active: Vec<PendingWhatsAppMessage> = list
        .into_iter()
        .filter(|item| item.expires_at_epoch > now)
        .collect();

    active
}

fn save_pending_messages(db: &TenantDB, list: &[PendingWhatsAppMessage]) -> Result<()> {
    let json = serde_json::to_string(list)?;
    db.set_kv(KV_PENDING_MESSAGES, &json)?;
    Ok(())
}

pub fn queue_pending_message(
    db: &TenantDB,
    to_input: &str,
    to_jid: &str,
    recipient_label: &str,
    text: &str,
) -> Result<PendingWhatsAppMessage> {
    let now = now_epoch();
    let mut list = list_pending_messages(db);
    let short = &uuid::Uuid::new_v4().simple().to_string()[..6];
    let item = PendingWhatsAppMessage {
        id: format!("wa_{}", short),
        to_input: to_input.trim().to_string(),
        to_jid: to_jid.trim().to_string(),
        recipient_label: recipient_label.trim().to_string(),
        text: text.trim().to_string(),
        created_at_epoch: now,
        expires_at_epoch: now.saturating_add(PENDING_TTL_SECS),
    };
    list.push(item.clone());
    if list.len() > MAX_PENDING_ITEMS {
        let excess = list.len() - MAX_PENDING_ITEMS;
        list.drain(0..excess);
    }
    save_pending_messages(db, &list)?;
    Ok(item)
}

pub fn take_pending_message(
    db: &TenantDB,
    pending_id: Option<&str>,
) -> Result<PendingWhatsAppMessage> {
    let mut list = list_pending_messages(db);
    if list.is_empty() {
        return Err(anyhow!(
            "No hay ningún mensaje pendiente de confirmación para enviar."
        ));
    }

    let idx = match pending_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => list
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| anyhow!("No encontré un mensaje pendiente con id '{}'.", id))?,
        None => {
            if list.len() == 1 {
                0
            } else {
                // Default to most recent if only clear target, or ask to specify when multiple
                return Err(anyhow!(
                    "Hay {} mensajes pendientes de confirmación. Indicá cuál querés confirmar (id: {}).",
                    list.len(),
                    list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>().join(", ")
                ));
            }
        }
    };

    let item = list.remove(idx);
    save_pending_messages(db, &list)?;
    Ok(item)
}

pub fn cancel_pending_messages(db: &TenantDB, target: Option<&str>) -> Result<usize> {
    let mut list = list_pending_messages(db);
    if list.is_empty() {
        return Ok(0);
    }

    let t = target.map(str::trim).unwrap_or("");
    if t.eq_ignore_ascii_case("all")
        || t.eq_ignore_ascii_case("todos")
        || t == "*"
        || (t.is_empty() && list.len() == 1)
    {
        let count = list.len();
        save_pending_messages(db, &[])?;
        return Ok(count);
    }

    if t.is_empty() {
        // Cancel the newest draft when user says "cancelalo" without id
        list.pop();
        save_pending_messages(db, &list)?;
        return Ok(1);
    }

    let before = list.len();
    list.retain(|item| item.id != t);
    let removed = before.saturating_sub(list.len());
    if removed > 0 {
        save_pending_messages(db, &list)?;
    }
    Ok(removed)
}

fn load_send_log(db: &TenantDB, now: u64) -> Result<Vec<SendLogEntry>, String> {
    let cutoff = now.saturating_sub(86_400);
    let raw = db.get_kv(KV_SEND_LOG).map_err(|e| {
        format!(
            "No se pudo leer el historial de envíos (fail-closed): {}",
            e
        )
    })?;
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let parsed = serde_json::from_str::<Vec<SendLogEntry>>(&raw).map_err(|e| {
        format!(
            "Historial de envíos corrupto (fail-closed para proteger anti-spam): {}",
            e
        )
    })?;
    Ok(parsed.into_iter().filter(|e| e.ts >= cutoff).collect())
}

pub fn get_rate_usage(db: &TenantDB) -> RateUsageStats {
    let now = now_epoch();
    let log = load_send_log(db, now).unwrap_or_default();
    let config = get_rate_config(db);
    RateUsageStats {
        sent_last_minute: log.iter().filter(|e| now.saturating_sub(e.ts) < 60).count(),
        sent_last_hour: log
            .iter()
            .filter(|e| now.saturating_sub(e.ts) < 3600)
            .count(),
        sent_last_day: log.len(),
        config,
    }
}

pub fn check_rate_limit(db: &TenantDB, to_jid: &str, text: &str) -> Result<(), String> {
    check_rate_limit_at(db, to_jid, text, now_epoch())
}

pub(crate) fn check_rate_limit_at(
    db: &TenantDB,
    to_jid: &str,
    text: &str,
    now: u64,
) -> Result<(), String> {
    let cfg = get_rate_config(db);
    let log = load_send_log(db, now)?;
    let msg_hash = hash_message(to_jid, text);

    if let Some(last) = log.iter().max_by_key(|e| e.ts) {
        let elapsed = now.saturating_sub(last.ts);
        if elapsed < cfg.min_interval_secs {
            let wait = cfg.min_interval_secs - elapsed;
            return Err(format!(
                "Protección anti-spam activa: esperá {}s antes de enviar otro mensaje.",
                wait.max(1)
            ));
        }
    }

    if log.iter().any(|e| {
        e.to_jid == to_jid
            && e.text_hash == msg_hash
            && now.saturating_sub(e.ts) < cfg.dedup_window_secs
    }) {
        return Err(format!(
            "Protección anti-spam: ya enviaste ese mismo mensaje a {} hace menos de {}s.",
            to_jid, cfg.dedup_window_secs
        ));
    }

    let in_min: Vec<&SendLogEntry> = log
        .iter()
        .filter(|e| now.saturating_sub(e.ts) < 60)
        .collect();
    if in_min.len() >= cfg.max_per_minute {
        let oldest_ts = in_min.iter().map(|e| e.ts).min().unwrap_or(now);
        let wait = 60u64.saturating_sub(now.saturating_sub(oldest_ts)).max(1);
        return Err(format!(
            "Límite anti-spam alcanzado ({}/{} mensajes por minuto). Reintentá en ~{}s.",
            in_min.len(),
            cfg.max_per_minute,
            wait
        ));
    }

    let to_same_10m = log
        .iter()
        .filter(|e| e.to_jid == to_jid && now.saturating_sub(e.ts) < 600)
        .count();
    if to_same_10m >= cfg.max_per_recipient_10m {
        return Err(format!(
            "Límite anti-spam por contacto alcanzado ({}/{} mensajes en 10 minutos a {}).",
            to_same_10m, cfg.max_per_recipient_10m, to_jid
        ));
    }

    let in_hour = log
        .iter()
        .filter(|e| now.saturating_sub(e.ts) < 3600)
        .count();
    if in_hour >= cfg.max_per_hour {
        return Err(format!(
            "Límite anti-spam horario alcanzado ({}/{} mensajes en 1 hora).",
            in_hour, cfg.max_per_hour
        ));
    }

    if log.len() >= cfg.max_per_day {
        return Err(format!(
            "Límite anti-spam diario alcanzado ({}/{} mensajes en 24 horas).",
            log.len(),
            cfg.max_per_day
        ));
    }

    Ok(())
}

pub fn record_outbound_send(db: &TenantDB, to_jid: &str, text: &str) -> Result<()> {
    record_outbound_send_at(db, to_jid, text, now_epoch())
}

pub(crate) fn record_outbound_send_at(
    db: &TenantDB,
    to_jid: &str,
    text: &str,
    now: u64,
) -> Result<()> {
    let mut log = load_send_log(db, now).map_err(|e| anyhow!(e))?;
    log.push(SendLogEntry {
        ts: now,
        to_jid: to_jid.to_string(),
        text_hash: hash_message(to_jid, text),
    });
    if log.len() > 500 {
        let excess = log.len() - 500;
        log.drain(0..excess);
    }
    let json = serde_json::to_string(&log)?;
    db.set_kv(KV_SEND_LOG, &json)?;
    Ok(())
}
