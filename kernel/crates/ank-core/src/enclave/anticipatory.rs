use super::TenantDB;
use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// ── CORE-469 (EPIC 70): dominio anticipatorio persistente ──────────────────
//
// Este submódulo concentra el esquema y la lógica determinística del bus de
// señales, la entidad `Opportunity`, su máquina de estados auditable y el
// registro de reversibilidad (`proactive_undo_log`). No ejecuta acciones ni
// llama al LLM: sólo persiste y valida.

/// Transiciones legales de `Opportunity`. `executed -> undone` se admite como
/// salvaguarda explícita para el botón `[Deshacer]` sobre una acción aprobada
/// manualmente; el resto respeta la tabla de EPIC 70.
pub const OPPORTUNITY_TRANSITIONS: &[(&str, &[&str])] = &[
    ("observing", &["predicted", "expired"]),
    (
        "predicted",
        &["prepared", "auto_executed", "dismissed", "expired"],
    ),
    (
        "prepared",
        &["approved", "snoozed", "dismissed", "expired", "failed"],
    ),
    ("snoozed", &["prepared", "dismissed", "expired"]),
    ("approved", &["executed", "failed"]),
    ("auto_executed", &["undone", "executed"]),
    ("executed", &["undone"]),
    ("failed", &["prepared"]),
];

pub const TERMINAL_OPPORTUNITY_STATUSES: &[&str] = &["executed", "undone", "dismissed", "expired"];
pub const OPPORTUNITY_DELIVERY_TIERS: &[&str] = &[
    "observing",
    "ambient_radar",
    "contextual_chat",
    "active_push",
    "auto_execute",
];
pub const UNDO_STATUSES: &[&str] = &["available", "undone", "expired"];

/// Error tipado de la máquina de estados. Se transporta dentro de `anyhow` para
/// que los handlers HTTP puedan distinguir una transición inválida (400/409) de
/// una oportunidad expirada (410).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpportunityTransitionError {
    #[error("opportunity {id} not found")]
    NotFound { id: i64 },
    #[error("illegal opportunity transition {from} -> {to}")]
    InvalidTransition { from: String, to: String },
    #[error("opportunity {id} expired before {target}")]
    Expired { id: i64, target: String },
}

impl OpportunityTransitionError {
    pub fn into_anyhow(self) -> anyhow::Error {
        anyhow::Error::new(self)
    }
}

pub fn can_transition(from: &str, to: &str) -> bool {
    if from == to {
        return false;
    }
    OPPORTUNITY_TRANSITIONS
        .iter()
        .any(|(source, targets)| *source == from && targets.contains(&to))
}

pub fn is_terminal_status(status: &str) -> bool {
    TERMINAL_OPPORTUNITY_STATUSES.contains(&status)
}

/// Score conservador de EPIC 70 §3.5:
/// `base = 0.35*relevancia + 0.30*confianza + 0.20*urgencia + 0.15*impacto`
/// `score = clamp01(base - 0.20*fatiga)`
pub fn compute_opportunity_score(
    relevance: f64,
    confidence: f64,
    urgency: f64,
    impact: f64,
    fatigue_cost: f64,
) -> f64 {
    let base = 0.35 * relevance.clamp(0.0, 1.0)
        + 0.30 * confidence.clamp(0.0, 1.0)
        + 0.20 * urgency.clamp(0.0, 1.0)
        + 0.15 * impact.clamp(0.0, 1.0);
    (base - 0.20 * fatigue_cost.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

pub fn format_db_datetime(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn format_db_date(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d").to_string()
}

/// Acepta tanto el formato de SQLite (`YYYY-MM-DD HH:MM:SS`) como RFC 3339.
pub fn parse_db_datetime(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    None
}

fn empty_object() -> Value {
    json!({})
}

fn default_urgency() -> String {
    "normal".to_string()
}

fn default_confidence() -> f64 {
    0.5
}

fn default_delivery_tier() -> String {
    "observing".to_string()
}

pub(super) fn normalize_text(value: &str) -> String {
    value.trim().to_string()
}

fn normalize_urgency_hint(value: &str) -> &'static str {
    match value.trim().to_ascii_lowercase().as_str() {
        "low" => "low",
        "high" => "high",
        "critical" => "critical",
        _ => "normal",
    }
}

// ── Señales ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewProactiveSignal {
    pub source_sensor: String,
    pub signal_kind: String,
    #[serde(default)]
    pub signal_ref: String,
    #[serde(default = "empty_object")]
    pub entities: Value,
    #[serde(default)]
    pub summary_sandboxed: String,
    #[serde(default = "default_urgency")]
    pub urgency_hint: String,
    #[serde(default)]
    pub trusted_level0: bool,
    pub dedup_key: String,
    #[serde(default)]
    pub observed_at: Option<String>,
}

// ── Oportunidades ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewOpportunity {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub rationale: String,
    #[serde(default = "empty_object")]
    pub payload: Value,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    #[serde(default)]
    pub urgency: f64,
    #[serde(default)]
    pub impact: f64,
    #[serde(default)]
    pub relevance: f64,
    #[serde(default)]
    pub fatigue_cost: f64,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default = "default_delivery_tier")]
    pub delivery_tier: String,
    #[serde(default)]
    pub not_before: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    pub dedup_key: String,
    #[serde(default)]
    pub correlation_id: Option<String>,
    #[serde(default)]
    pub proposal_id: Option<i64>,
}

// ── Undo ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewUndoEntry {
    #[serde(default)]
    pub opportunity_id: Option<i64>,
    pub action_kind: String,
    pub target_table: String,
    pub target_record_id: String,
    pub reverse_op: Value,
    #[serde(default)]
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgeStats {
    pub signals: usize,
    pub opportunities: usize,
    pub undo_entries: usize,
    pub attention_budget: usize,
}

fn opportunity_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let payload_json: String = row.get(5)?;
    let payload = serde_json::from_str::<Value>(&payload_json).unwrap_or_else(|_| json!({}));
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "tenant_id": row.get::<_, String>(1)?,
        "kind": row.get::<_, String>(2)?,
        "title": row.get::<_, String>(3)?,
        "rationale": row.get::<_, String>(4)?,
        "payload_json": payload_json,
        "payload": payload,
        "confidence": row.get::<_, f64>(6)?,
        "urgency": row.get::<_, f64>(7)?,
        "impact": row.get::<_, f64>(8)?,
        "relevance": row.get::<_, f64>(9)?,
        "fatigue_cost": row.get::<_, f64>(10)?,
        "score": row.get::<_, f64>(11)?,
        "delivery_tier": row.get::<_, String>(12)?,
        "not_before": row.get::<_, Option<String>>(13)?,
        "expires_at": row.get::<_, Option<String>>(14)?,
        "dedup_key": row.get::<_, String>(15)?,
        "correlation_id": row.get::<_, Option<String>>(16)?,
        "proposal_id": row.get::<_, Option<i64>>(17)?,
        "undo_id": row.get::<_, Option<i64>>(18)?,
        "status": row.get::<_, String>(19)?,
        "created_at": row.get::<_, String>(20)?,
        "updated_at": row.get::<_, String>(21)?,
    }))
}

const OPPORTUNITY_COLUMNS: &str =
    "id, tenant_id, kind, title, rationale, payload_json, confidence, \
     urgency, impact, relevance, fatigue_cost, score, delivery_tier, not_before, expires_at, \
     dedup_key, correlation_id, proposal_id, undo_id, status, created_at, updated_at";

impl TenantDB {
    pub(super) fn init_anticipatory_schema(&self) -> Result<()> {
        self.connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS proactive_signals (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source_sensor TEXT NOT NULL,
                    signal_kind TEXT NOT NULL,
                    signal_ref TEXT NOT NULL,
                    entities_json TEXT NOT NULL DEFAULT '{}',
                    summary_sandboxed TEXT NOT NULL,
                    urgency_hint TEXT NOT NULL DEFAULT 'normal',
                    trusted_level0 INTEGER NOT NULL DEFAULT 0,
                    dedup_key TEXT NOT NULL,
                    observed_at DATETIME NOT NULL,
                    processed_at DATETIME
                );
                CREATE UNIQUE INDEX IF NOT EXISTS idx_proactive_signals_dedup
                    ON proactive_signals(dedup_key);
                CREATE INDEX IF NOT EXISTS idx_proactive_signals_pending
                    ON proactive_signals(processed_at, observed_at);

                CREATE TABLE IF NOT EXISTS proactive_opportunities (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    tenant_id TEXT NOT NULL DEFAULT '',
                    kind TEXT NOT NULL,
                    title TEXT NOT NULL,
                    rationale TEXT NOT NULL DEFAULT '',
                    payload_json TEXT NOT NULL DEFAULT '{}',
                    confidence REAL NOT NULL DEFAULT 0.5,
                    urgency REAL NOT NULL DEFAULT 0.0,
                    impact REAL NOT NULL DEFAULT 0.0,
                    relevance REAL NOT NULL DEFAULT 0.0,
                    fatigue_cost REAL NOT NULL DEFAULT 0.0,
                    score REAL NOT NULL DEFAULT 0.0,
                    delivery_tier TEXT NOT NULL DEFAULT 'observing',
                    not_before DATETIME,
                    expires_at DATETIME,
                    dedup_key TEXT NOT NULL,
                    correlation_id TEXT,
                    proposal_id INTEGER,
                    undo_id INTEGER,
                    status TEXT NOT NULL DEFAULT 'observing',
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE(dedup_key)
                );
                CREATE INDEX IF NOT EXISTS idx_proactive_opportunities_status
                    ON proactive_opportunities(status, expires_at);
                CREATE INDEX IF NOT EXISTS idx_proactive_opportunities_proposal
                    ON proactive_opportunities(proposal_id);

                CREATE TABLE IF NOT EXISTS opportunity_signals (
                    opportunity_id INTEGER NOT NULL,
                    signal_id INTEGER NOT NULL,
                    source_sensor TEXT NOT NULL,
                    signal_ref TEXT NOT NULL,
                    weight REAL NOT NULL DEFAULT 1.0,
                    PRIMARY KEY (opportunity_id, signal_id)
                );

                CREATE TABLE IF NOT EXISTS opportunity_transitions (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    opportunity_id INTEGER NOT NULL,
                    from_status TEXT NOT NULL,
                    to_status TEXT NOT NULL,
                    reason TEXT NOT NULL DEFAULT '',
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );
                CREATE INDEX IF NOT EXISTS idx_opportunity_transitions_opp
                    ON opportunity_transitions(opportunity_id, id);

                CREATE TABLE IF NOT EXISTS proactive_attention_budget (
                    tenant_id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    day TEXT NOT NULL,
                    used INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY (tenant_id, kind, day)
                );

                CREATE TABLE IF NOT EXISTS proactive_undo_log (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    opportunity_id INTEGER,
                    action_kind TEXT NOT NULL,
                    target_table TEXT NOT NULL,
                    target_record_id TEXT NOT NULL,
                    reverse_op_json TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'available',
                    expires_at DATETIME NOT NULL,
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
                );
                CREATE INDEX IF NOT EXISTS idx_proactive_undo_log_status
                    ON proactive_undo_log(status, expires_at);",
            )
            .context("Failed to initialize CORE-469 anticipatory tables")
    }

    pub fn tenant_id(&self) -> &str {
        &self.tenant_id
    }

    /// Inserta una señal normalizada deduplicada por `dedup_key`.
    /// Devuelve `(id, created)`; `created == false` cuando la señal ya existía.
    pub fn record_proactive_signal(&self, input: &NewProactiveSignal) -> Result<(i64, bool)> {
        let source = normalize_text(&input.source_sensor);
        let kind = normalize_text(&input.signal_kind);
        let dedup_key = normalize_text(&input.dedup_key);
        if source.is_empty() || kind.is_empty() || dedup_key.is_empty() {
            anyhow::bail!("Proactive signal requires source_sensor, signal_kind and dedup_key");
        }
        let entities_json = if input.entities.is_object() {
            input.entities.to_string()
        } else {
            "{}".to_string()
        };
        let summary = input.summary_sandboxed.trim();
        let observed_at = input
            .observed_at
            .as_deref()
            .map(normalize_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format_db_datetime(Utc::now()));
        let urgency = normalize_urgency_hint(&input.urgency_hint);

        let inserted = self
            .connection
            .execute(
                "INSERT OR IGNORE INTO proactive_signals
                    (source_sensor, signal_kind, signal_ref, entities_json, summary_sandboxed,
                     urgency_hint, trusted_level0, dedup_key, observed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                rusqlite::params![
                    source,
                    kind,
                    input.signal_ref.trim(),
                    entities_json,
                    summary,
                    urgency,
                    input.trusted_level0 as i64,
                    dedup_key,
                    observed_at
                ],
            )
            .context("Failed to insert proactive signal")?;

        if inserted > 0 {
            return Ok((self.connection.last_insert_rowid(), true));
        }
        let id = self
            .connection
            .query_row(
                "SELECT id FROM proactive_signals WHERE dedup_key = ?1",
                [dedup_key],
                |row| row.get::<_, i64>(0),
            )
            .context("Failed to read deduplicated proactive signal")?;
        Ok((id, false))
    }

    pub fn mark_proactive_signal_processed(
        &self,
        id: i64,
        processed_at: DateTime<Utc>,
    ) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE proactive_signals SET processed_at = ?2 WHERE id = ?1",
            rusqlite::params![id, format_db_datetime(processed_at)],
        )?;
        Ok(changed > 0)
    }

    pub fn list_unprocessed_signals(&self, limit: u32) -> Result<Vec<Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, source_sensor, signal_kind, signal_ref, entities_json,
                    summary_sandboxed, urgency_hint, trusted_level0, dedup_key, observed_at
             FROM proactive_signals
             WHERE processed_at IS NULL
             ORDER BY observed_at ASC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.clamp(1, 200)], |row| {
            let entities_json: String = row.get(4)?;
            let entities =
                serde_json::from_str::<Value>(&entities_json).unwrap_or_else(|_| json!({}));
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "source_sensor": row.get::<_, String>(1)?,
                "signal_kind": row.get::<_, String>(2)?,
                "signal_ref": row.get::<_, String>(3)?,
                "entities_json": entities_json,
                "entities": entities,
                "summary_sandboxed": row.get::<_, String>(5)?,
                "urgency_hint": row.get::<_, String>(6)?,
                "trusted_level0": row.get::<_, i64>(7)? != 0,
                "dedup_key": row.get::<_, String>(8)?,
                "observed_at": row.get::<_, String>(9)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Crea (o devuelve) una oportunidad por `dedup_key`.
    pub fn create_opportunity(
        &self,
        input: &NewOpportunity,
        now: DateTime<Utc>,
    ) -> Result<(i64, bool)> {
        let kind = normalize_text(&input.kind);
        let title = normalize_text(&input.title);
        let dedup_key = normalize_text(&input.dedup_key);
        if kind.is_empty() || title.is_empty() || dedup_key.is_empty() {
            anyhow::bail!("Opportunity requires kind, title and dedup_key");
        }
        let tier = input.delivery_tier.trim();
        let delivery_tier = if OPPORTUNITY_DELIVERY_TIERS.contains(&tier) {
            tier
        } else {
            "observing"
        };
        let payload = if input.payload.is_null() {
            json!({})
        } else {
            input.payload.clone()
        };
        if !payload.is_object() {
            anyhow::bail!("Opportunity payload must be a JSON object");
        }
        let score = input
            .score
            .unwrap_or_else(|| {
                compute_opportunity_score(
                    input.relevance,
                    input.confidence,
                    input.urgency,
                    input.impact,
                    input.fatigue_cost,
                )
            })
            .clamp(0.0, 1.0);
        let now_s = format_db_datetime(now);

        let inserted = self
            .connection
            .execute(
                "INSERT OR IGNORE INTO proactive_opportunities
                    (tenant_id, kind, title, rationale, payload_json, confidence, urgency,
                     impact, relevance, fatigue_cost, score, delivery_tier, not_before,
                     expires_at, dedup_key, correlation_id, proposal_id, status, created_at,
                     updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                         ?16, ?17, 'observing', ?18, ?18)",
                rusqlite::params![
                    self.tenant_id(),
                    kind,
                    title,
                    input.rationale.trim(),
                    payload.to_string(),
                    input.confidence.clamp(0.0, 1.0),
                    input.urgency.clamp(0.0, 1.0),
                    input.impact.clamp(0.0, 1.0),
                    input.relevance.clamp(0.0, 1.0),
                    input.fatigue_cost.clamp(0.0, 1.0),
                    score,
                    delivery_tier,
                    input
                        .not_before
                        .as_deref()
                        .map(normalize_text)
                        .filter(|s| !s.is_empty()),
                    input
                        .expires_at
                        .as_deref()
                        .map(normalize_text)
                        .filter(|s| !s.is_empty()),
                    dedup_key,
                    input
                        .correlation_id
                        .as_deref()
                        .map(normalize_text)
                        .filter(|s| !s.is_empty()),
                    input.proposal_id,
                    now_s
                ],
            )
            .context("Failed to insert opportunity")?;

        if inserted == 0 {
            let id = self
                .connection
                .query_row(
                    "SELECT id FROM proactive_opportunities WHERE dedup_key = ?1",
                    [dedup_key],
                    |row| row.get::<_, i64>(0),
                )
                .context("Failed to read deduplicated opportunity")?;
            return Ok((id, false));
        }

        let id = self.connection.last_insert_rowid();
        self.record_opportunity_transition(id, "", "observing", "created", now)?;
        let data = json!({ "id": id, "kind": kind, "status": "observing" });
        let _ = self.record_sync_log(
            "proactive_opportunities",
            &id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );
        Ok((id, true))
    }

    pub fn get_opportunity(&self, id: i64) -> Result<Option<Value>> {
        let sql = format!(
            "SELECT {} FROM proactive_opportunities WHERE id = ?1",
            OPPORTUNITY_COLUMNS
        );
        let mut stmt = self.connection.prepare(&sql)?;
        match stmt.query_row([id], opportunity_from_row) {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read opportunity: {}", e)),
        }
    }

    pub fn find_opportunity_id_for_proposal(&self, proposal_id: i64) -> Result<Option<i64>> {
        match self.connection.query_row(
            "SELECT id FROM proactive_opportunities
             WHERE proposal_id = ?1
             ORDER BY id DESC LIMIT 1",
            [proposal_id],
            |row| row.get::<_, i64>(0),
        ) {
            Ok(id) => Ok(Some(id)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!(
                "Failed to read opportunity by proposal: {}",
                e
            )),
        }
    }

    /// Transiciona una oportunidad validando la tabla legal, la expiración y
    /// auditando el cambio en `opportunity_transitions` + `sync_log`.
    pub fn transition_opportunity(
        &self,
        id: i64,
        to_status: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<Value> {
        let target = to_status.trim();
        if target.is_empty() {
            anyhow::bail!("Opportunity target status cannot be empty");
        }
        let (from, expires_raw): (String, Option<String>) = match self.connection.query_row(
            "SELECT status, expires_at FROM proactive_opportunities WHERE id = ?1",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        ) {
            Ok(pair) => pair,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return Err(OpportunityTransitionError::NotFound { id }.into_anyhow())
            }
            Err(e) => return Err(anyhow::anyhow!("Failed to read opportunity status: {}", e)),
        };

        let expired = expires_raw
            .as_deref()
            .and_then(parse_db_datetime)
            .map(|expires_at| expires_at <= now)
            .unwrap_or(false);
        let executable = matches!(target, "approved" | "auto_executed" | "executed");
        if expired && executable {
            if from != "expired" {
                let _ = self.force_expire_opportunity(id, &from, reason, now);
            }
            return Err(OpportunityTransitionError::Expired {
                id,
                target: target.to_string(),
            }
            .into_anyhow());
        }

        if !can_transition(&from, target) {
            return Err(OpportunityTransitionError::InvalidTransition {
                from,
                to: target.to_string(),
            }
            .into_anyhow());
        }

        let changed = self.connection.execute(
            "UPDATE proactive_opportunities
             SET status = ?2, updated_at = ?3
             WHERE id = ?1 AND status = ?4",
            rusqlite::params![id, target, format_db_datetime(now), from],
        )?;
        if changed == 0 {
            let current: String = self
                .connection
                .query_row(
                    "SELECT status FROM proactive_opportunities WHERE id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .unwrap_or_else(|_| from.clone());
            return Err(OpportunityTransitionError::InvalidTransition {
                from: current,
                to: target.to_string(),
            }
            .into_anyhow());
        }

        self.record_opportunity_transition(id, &from, target, reason, now)?;
        self.get_opportunity(id)?
            .ok_or_else(|| OpportunityTransitionError::NotFound { id }.into_anyhow())
    }

    fn force_expire_opportunity(
        &self,
        id: i64,
        from: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE proactive_opportunities
             SET status = 'expired', updated_at = ?2
             WHERE id = ?1 AND status = ?3",
            rusqlite::params![id, format_db_datetime(now), from],
        )?;
        if changed > 0 {
            let audit_reason = if reason.trim().is_empty() {
                "expired".to_string()
            } else {
                format!("expired: {}", reason.trim())
            };
            self.record_opportunity_transition(id, from, "expired", &audit_reason, now)?;
        }
        Ok(())
    }

    fn record_opportunity_transition(
        &self,
        id: i64,
        from: &str,
        to: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO opportunity_transitions
                (opportunity_id, from_status, to_status, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![id, from, to, reason.trim(), format_db_datetime(now)],
        )?;
        let data = json!({
            "id": id,
            "from_status": from,
            "to_status": to,
            "reason": reason.trim(),
        });
        let _ = self.record_sync_log(
            "proactive_opportunities",
            &id.to_string(),
            "UPDATE",
            Some(&data.to_string()),
        );
        Ok(())
    }

    pub fn list_opportunities_since(&self, since_epoch_ms: i64, limit: u32) -> Result<Vec<Value>> {
        let since_secs = (since_epoch_ms.max(0)) / 1000;
        let sql = format!(
            "SELECT {} FROM proactive_opportunities
             WHERE status NOT IN ('executed', 'undone', 'dismissed', 'expired')
                OR CAST(strftime('%s', updated_at) AS INTEGER) >= ?1
             ORDER BY updated_at DESC, id DESC
             LIMIT ?2",
            OPPORTUNITY_COLUMNS
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params![since_secs, limit.clamp(1, 200)],
            opportunity_from_row,
        )?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }
}
