use super::anticipatory::{format_db_datetime, normalize_text, parse_db_datetime};
use super::TenantDB;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// ── CORE-471 (EPIC 70): Standing Orders, umbrales, modo y utilidad ──────────
//
// Persistencia determinística de las Órdenes Permanentes Nivel 3, los umbrales
// configurables por tenant con pisos duros de seguridad, los eventos de
// utilidad (sin PII) y el estado de entrega contextual. No ejecuta acciones.

pub const STANDING_ORDER_MODES: &[&str] = &["auto_execute_with_undo", "always_prepare", "never"];
pub const FEEDBACK_EVENTS: &[&str] = &[
    "approved",
    "dismissed",
    "snoozed",
    "undone",
    "expired_ignored",
];

pub const MIN_AMBIENT_FLOOR: f64 = 0.35;
pub const MIN_CONTEXTUAL_FLOOR: f64 = 0.55;
pub const MIN_PUSH_FLOOR: f64 = 0.70;
const MAX_THRESHOLD: f64 = 0.99;

pub const KV_ANTICIPATORY_MODE: &str = "anticipatory_mode";
pub const KV_ANTICIPATORY_THRESHOLDS: &str = "anticipatory_thresholds_json";

/// CORE-471: rollout controlado por tenant (`off | shadow | active`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnticipatoryMode {
    Off,
    Shadow,
    #[default]
    Active,
}

impl AnticipatoryMode {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Self::Off,
            "shadow" => Self::Shadow,
            _ => Self::Active,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Shadow => "shadow",
            Self::Active => "active",
        }
    }
}

/// CORE-471: umbrales por tenant con pisos duros de seguridad.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnticipatoryThresholds {
    #[serde(default = "default_min_ambient")]
    pub min_ambient_score: f64,
    #[serde(default = "default_min_contextual")]
    pub min_contextual_score: f64,
    #[serde(default = "default_min_push")]
    pub min_push_score: f64,
}

fn default_min_ambient() -> f64 {
    0.45
}

fn default_min_contextual() -> f64 {
    0.65
}

fn default_min_push() -> f64 {
    0.80
}

impl Default for AnticipatoryThresholds {
    fn default() -> Self {
        Self {
            min_ambient_score: default_min_ambient(),
            min_contextual_score: default_min_contextual(),
            min_push_score: default_min_push(),
        }
    }
}

impl AnticipatoryThresholds {
    /// Aplica pisos duros y garantiza el orden ambient <= contextual <= push.
    pub fn with_safety_floors(self) -> Self {
        let push = if self.min_push_score.is_finite() {
            self.min_push_score.clamp(MIN_PUSH_FLOOR, MAX_THRESHOLD)
        } else {
            default_min_push()
        };
        let contextual = if self.min_contextual_score.is_finite() {
            self.min_contextual_score.clamp(MIN_CONTEXTUAL_FLOOR, push)
        } else {
            default_min_contextual().clamp(MIN_CONTEXTUAL_FLOOR, push)
        };
        let ambient = if self.min_ambient_score.is_finite() {
            self.min_ambient_score.clamp(MIN_AMBIENT_FLOOR, contextual)
        } else {
            default_min_ambient().clamp(MIN_AMBIENT_FLOOR, contextual)
        };
        Self {
            min_ambient_score: ambient,
            min_contextual_score: contextual,
            min_push_score: push,
        }
    }

    /// Guardrail de utilidad: eleva el umbral de un `kind` con alta tasa de
    /// descarte, siempre por encima de los pisos de seguridad.
    pub fn raised_for_guardrail(self) -> Self {
        Self {
            min_ambient_score: (self.min_ambient_score + 0.05).min(self.min_contextual_score),
            min_contextual_score: self.min_push_score,
            min_push_score: (self.min_push_score + 0.05).min(MAX_THRESHOLD),
        }
        .with_safety_floors()
    }
}

/// CORE-471: totales acumulados de eventos de utilidad (sin PII).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackTotals {
    pub approved: i64,
    pub dismissed: i64,
    pub snoozed: i64,
    pub undone: i64,
    pub expired_ignored: i64,
}

/// CORE-471: configuración leída por el ciclo anticipatorio.
#[derive(Debug, Clone, PartialEq)]
pub struct AnticipatorySettings {
    pub mode: AnticipatoryMode,
    pub thresholds: AnticipatoryThresholds,
}

fn standing_order_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let conditions_json: String = row.get(3)?;
    let conditions = serde_json::from_str::<Value>(&conditions_json).unwrap_or_else(|_| json!({}));
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "name": row.get::<_, String>(1)?,
        "trigger_kind": row.get::<_, String>(2)?,
        "conditions_json": conditions_json,
        "conditions": conditions,
        "mode": row.get::<_, String>(4)?,
        "enabled": row.get::<_, i64>(5)? != 0,
        "consecutive_undos": row.get::<_, i64>(6)?,
        "paused_reason": row.get::<_, Option<String>>(7)?,
        "created_at": row.get::<_, String>(8)?,
        "updated_at": row.get::<_, String>(9)?,
    }))
}

const STANDING_ORDER_COLUMNS: &str = "id, name, trigger_kind, conditions_json, mode, enabled, \
    consecutive_undos, paused_reason, created_at, updated_at";

impl TenantDB {
    pub(super) fn init_standing_orders_schema(&self) -> Result<()> {
        self.connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS proactive_standing_orders (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    trigger_kind TEXT NOT NULL,
                    conditions_json TEXT NOT NULL DEFAULT '{}',
                    mode TEXT NOT NULL DEFAULT 'auto_execute_with_undo',
                    enabled INTEGER NOT NULL DEFAULT 1,
                    consecutive_undos INTEGER NOT NULL DEFAULT 0,
                    paused_reason TEXT,
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );
                CREATE INDEX IF NOT EXISTS idx_proactive_standing_orders_trigger
                    ON proactive_standing_orders(trigger_kind, enabled);

                CREATE TABLE IF NOT EXISTS proactive_feedback_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    kind TEXT NOT NULL,
                    event TEXT NOT NULL,
                    created_at DATETIME NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_proactive_feedback_events_kind
                    ON proactive_feedback_events(kind, created_at);",
            )
            .context("Failed to initialize CORE-471 standing orders tables")?;

        if let Err(e) = self.connection.execute(
            "ALTER TABLE proactive_opportunities ADD COLUMN delivered_via TEXT",
            [],
        ) {
            let msg = e.to_string().to_lowercase();
            if !msg.contains("duplicate column") {
                return Err(anyhow::anyhow!(
                    "Failed to migrate proactive_opportunities.delivered_via: {}",
                    e
                ));
            }
        }
        Ok(())
    }

    /// CORE-471: cierra la propuesta tras una auto-ejecución Nivel 3 sin
    /// contar como aprobación humana en `proactive_feedback`.
    pub fn mark_proposal_auto_executed(&self, proposal_id: i64) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE proactive_proposals SET status = 'approved'
             WHERE id = ?1 AND status = 'pending'",
            [proposal_id],
        )?;
        Ok(changed > 0)
    }

    // ── Modo y umbrales ────────────────────────────────────────────────────

    pub fn get_anticipatory_settings(&self) -> Result<AnticipatorySettings> {
        let mode = self
            .get_kv(KV_ANTICIPATORY_MODE)?
            .map(|raw| AnticipatoryMode::from_str_lossy(&raw))
            .unwrap_or_default();
        let thresholds = self
            .get_kv(KV_ANTICIPATORY_THRESHOLDS)?
            .and_then(|raw| serde_json::from_str::<AnticipatoryThresholds>(&raw).ok())
            .unwrap_or_default()
            .with_safety_floors();
        Ok(AnticipatorySettings { mode, thresholds })
    }

    pub fn set_anticipatory_settings(
        &self,
        mode: AnticipatoryMode,
        thresholds: &AnticipatoryThresholds,
    ) -> Result<()> {
        self.set_kv(KV_ANTICIPATORY_MODE, mode.as_str())?;
        let safe = thresholds.with_safety_floors();
        let encoded = serde_json::to_string(&safe)
            .map_err(|e| anyhow::anyhow!("Failed to encode thresholds: {}", e))?;
        self.set_kv(KV_ANTICIPATORY_THRESHOLDS, &encoded)?;
        Ok(())
    }

    // ── Standing Orders CRUD ───────────────────────────────────────────────

    pub fn create_standing_order(
        &self,
        name: &str,
        trigger_kind: &str,
        conditions: &Value,
        mode: &str,
        enabled: bool,
        now: DateTime<Utc>,
    ) -> Result<i64> {
        let name = normalize_text(name);
        let trigger = normalize_text(trigger_kind).to_lowercase();
        let mode_norm = mode.trim().to_lowercase();
        if name.is_empty() || trigger.is_empty() {
            anyhow::bail!("Standing order requires name and trigger_kind");
        }
        if !STANDING_ORDER_MODES.contains(&mode_norm.as_str()) {
            anyhow::bail!("Invalid standing order mode: {}", mode_norm);
        }
        let conditions_json = if conditions.is_object() {
            conditions.to_string()
        } else {
            "{}".to_string()
        };
        let now_s = format_db_datetime(now);
        self.connection.execute(
            "INSERT INTO proactive_standing_orders
                (name, trigger_kind, conditions_json, mode, enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            rusqlite::params![
                name,
                trigger,
                conditions_json,
                mode_norm,
                enabled as i64,
                now_s
            ],
        )?;
        let id = self.connection.last_insert_rowid();
        let data = json!({
            "id": id,
            "trigger_kind": trigger,
            "mode": mode_norm,
            "enabled": enabled,
        });
        let _ = self.record_sync_log(
            "proactive_standing_orders",
            &id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );
        Ok(id)
    }

    pub fn list_standing_orders(&self, include_disabled: bool) -> Result<Vec<Value>> {
        let sql = format!(
            "SELECT {} FROM proactive_standing_orders {} ORDER BY id DESC",
            STANDING_ORDER_COLUMNS,
            if include_disabled {
                ""
            } else {
                "WHERE enabled = 1"
            }
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let rows = stmt.query_map([], standing_order_from_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_standing_order(&self, id: i64) -> Result<Option<Value>> {
        let sql = format!(
            "SELECT {} FROM proactive_standing_orders WHERE id = ?1",
            STANDING_ORDER_COLUMNS
        );
        let mut stmt = self.connection.prepare(&sql)?;
        match stmt.query_row([id], standing_order_from_row) {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read standing order: {}", e)),
        }
    }

    pub fn set_standing_order_enabled(
        &self,
        id: i64,
        enabled: bool,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE proactive_standing_orders
             SET enabled = ?2, consecutive_undos = 0, paused_reason = NULL, updated_at = ?3
             WHERE id = ?1",
            rusqlite::params![id, enabled as i64, format_db_datetime(now)],
        )?;
        if changed > 0 {
            let data = json!({ "id": id, "enabled": enabled });
            let _ = self.record_sync_log(
                "proactive_standing_orders",
                &id.to_string(),
                "UPDATE",
                Some(&data.to_string()),
            );
        }
        Ok(changed > 0)
    }

    pub fn delete_standing_order(&self, id: i64) -> Result<bool> {
        let changed = self
            .connection
            .execute("DELETE FROM proactive_standing_orders WHERE id = ?1", [id])?;
        if changed > 0 {
            let data = json!({ "id": id });
            let _ = self.record_sync_log(
                "proactive_standing_orders",
                &id.to_string(),
                "DELETE",
                Some(&data.to_string()),
            );
        }
        Ok(changed > 0)
    }

    /// Devuelve la primera orden habilitada para un `trigger_kind`.
    pub fn find_enabled_standing_order(&self, trigger_kind: &str) -> Result<Option<Value>> {
        let sql = format!(
            "SELECT {} FROM proactive_standing_orders
             WHERE trigger_kind = ?1 AND enabled = 1
             ORDER BY id ASC LIMIT 1",
            STANDING_ORDER_COLUMNS
        );
        let mut stmt = self.connection.prepare(&sql)?;
        match stmt.query_row(
            [trigger_kind.trim().to_lowercase()],
            standing_order_from_row,
        ) {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to find standing order: {}", e)),
        }
    }

    /// Guardrail: dos `undo` consecutivos pausan automáticamente la orden.
    /// Devuelve el `id` de la orden si quedó pausada por esta llamada.
    pub fn record_standing_order_undo_for_opportunity(
        &self,
        opportunity_id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<i64>> {
        let row: Option<(String, String)> = match self.connection.query_row(
            "SELECT kind, payload_json FROM proactive_opportunities WHERE id = ?1",
            [opportunity_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ) {
            Ok(pair) => Some(pair),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(anyhow::anyhow!("Failed to read opportunity: {}", e)),
        };
        let Some((kind, payload_raw)) = row else {
            return Ok(None);
        };
        self.record_feedback_event(&kind, "undone", now)?;
        let payload = serde_json::from_str::<Value>(&payload_raw).unwrap_or_else(|_| json!({}));
        let Some(order_id) = payload.get("standing_order_id").and_then(|v| v.as_i64()) else {
            return Ok(None);
        };
        let now_s = format_db_datetime(now);
        let updated = self.connection.execute(
            "UPDATE proactive_standing_orders
             SET consecutive_undos = consecutive_undos + 1, updated_at = ?2
             WHERE id = ?1",
            rusqlite::params![order_id, now_s],
        )?;
        if updated == 0 {
            return Ok(None);
        }
        let streak: i64 = self
            .connection
            .query_row(
                "SELECT consecutive_undos FROM proactive_standing_orders WHERE id = ?1",
                [order_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if streak >= 2 {
            let paused = self.connection.execute(
                "UPDATE proactive_standing_orders
                 SET enabled = 0, paused_reason = 'consecutive_undos', updated_at = ?2
                 WHERE id = ?1 AND enabled = 1",
                rusqlite::params![order_id, now_s],
            )?;
            if paused > 0 {
                let data = json!({ "id": order_id, "enabled": false, "paused_reason": "consecutive_undos" });
                let _ = self.record_sync_log(
                    "proactive_standing_orders",
                    &order_id.to_string(),
                    "UPDATE",
                    Some(&data.to_string()),
                );
                return Ok(Some(order_id));
            }
        }
        Ok(None)
    }

    /// Al aprobar manualmente una orden, se reinicia la racha de `undo`.
    pub fn reset_standing_order_undo_streak(
        &self,
        order_id: i64,
        now: DateTime<Utc>,
    ) -> Result<()> {
        let _ = self.connection.execute(
            "UPDATE proactive_standing_orders
             SET consecutive_undos = 0, updated_at = ?2
             WHERE id = ?1",
            rusqlite::params![order_id, format_db_datetime(now)],
        )?;
        Ok(())
    }

    // ── Eventos de utilidad (sin PII) ──────────────────────────────────────

    pub fn record_feedback_event(&self, kind: &str, event: &str, now: DateTime<Utc>) -> Result<()> {
        let kind = normalize_text(kind);
        let event = event.trim().to_lowercase();
        if kind.is_empty() || !FEEDBACK_EVENTS.contains(&event.as_str()) {
            return Ok(());
        }
        self.connection.execute(
            "INSERT INTO proactive_feedback_events (kind, event, created_at)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![kind, event, format_db_datetime(now)],
        )?;
        Ok(())
    }

    pub fn feedback_event_totals(&self) -> Result<FeedbackTotals> {
        let mut stmt = self
            .connection
            .prepare("SELECT event, COUNT(*) FROM proactive_feedback_events GROUP BY event")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut totals = FeedbackTotals::default();
        for row in rows {
            let (event, count) = row?;
            match event.as_str() {
                "approved" => totals.approved = count,
                "dismissed" => totals.dismissed = count,
                "snoozed" => totals.snoozed = count,
                "undone" => totals.undone = count,
                "expired_ignored" => totals.expired_ignored = count,
                _ => {}
            }
        }
        Ok(totals)
    }

    /// Guardrail de utilidad: alta tasa de descarte reciente para un `kind`.
    pub fn kind_needs_raised_threshold(&self, kind: &str, window_days: i64) -> Result<bool> {
        let kind = normalize_text(kind);
        if kind.is_empty() {
            return Ok(false);
        }
        let cutoff = format_db_datetime(Utc::now() - chrono::Duration::days(window_days.max(1)));
        let mut stmt = self.connection.prepare(
            "SELECT event, COUNT(*) FROM proactive_feedback_events
             WHERE kind = ?1 AND created_at >= ?2 AND event IN ('approved', 'dismissed')
             GROUP BY event",
        )?;
        let rows = stmt.query_map(rusqlite::params![kind, cutoff], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut approved = 0_i64;
        let mut dismissed = 0_i64;
        for row in rows {
            let (event, count) = row?;
            if event == "approved" {
                approved = count;
            } else if event == "dismissed" {
                dismissed = count;
            }
        }
        let total = approved + dismissed;
        Ok(dismissed >= 5 && (approved == 0 || dismissed * 2 >= total))
    }

    /// Marca oportunidades vencidas como `expired` y registra el evento
    /// `expired_ignored` (sin PII). Devuelve la cantidad expirada.
    pub fn expire_overdue_opportunities(&self, now: DateTime<Utc>) -> Result<usize> {
        let now_s = format_db_datetime(now);
        let stale: Vec<(i64, String, String)> = {
            let mut stmt = self.connection.prepare(
                "SELECT id, kind, expires_at FROM proactive_opportunities
                 WHERE status IN ('observing', 'predicted', 'prepared', 'snoozed')
                   AND expires_at IS NOT NULL AND expires_at != ''
                   AND expires_at <= ?1",
            )?;
            let rows = stmt.query_map([&now_s], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut expired = 0usize;
        for (id, kind, raw) in stale {
            if parse_db_datetime(&raw).map(|dt| dt <= now).unwrap_or(true)
                && self
                    .transition_opportunity(id, "expired", "ttl_expired", now)
                    .is_ok()
            {
                self.record_feedback_event(&kind, "expired_ignored", now)?;
                expired += 1;
            }
        }
        Ok(expired)
    }

    // ── Entrega contextual (Piggyback) ─────────────────────────────────────

    pub fn list_undelivered_contextual_opportunities(&self, limit: u32) -> Result<Vec<Value>> {
        let now_s = format_db_datetime(Utc::now());
        let mut stmt = self.connection.prepare(
            "SELECT id, kind, title, rationale, payload_json, score, delivery_tier
             FROM proactive_opportunities
             WHERE delivery_tier = 'contextual_chat'
               AND status = 'prepared'
               AND delivered_via IS NULL
               AND (expires_at IS NULL OR expires_at = '' OR expires_at > ?1)
             ORDER BY score DESC, id DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![now_s, limit.clamp(1, 50)], |row| {
            let payload_json: String = row.get(4)?;
            let payload =
                serde_json::from_str::<Value>(&payload_json).unwrap_or_else(|_| json!({}));
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "kind": row.get::<_, String>(1)?,
                "title": row.get::<_, String>(2)?,
                "rationale": row.get::<_, String>(3)?,
                "payload": payload,
                "score": row.get::<_, f64>(5)?,
                "delivery_tier": row.get::<_, String>(6)?,
            }))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn mark_opportunity_delivered_via(
        &self,
        opportunity_id: i64,
        via: &str,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        let via = normalize_text(via);
        if via.is_empty() {
            anyhow::bail!("delivered_via cannot be empty");
        }
        let changed = self.connection.execute(
            "UPDATE proactive_opportunities
             SET delivered_via = ?2, updated_at = ?3
             WHERE id = ?1",
            rusqlite::params![opportunity_id, via, format_db_datetime(now)],
        )?;
        Ok(changed > 0)
    }
}
