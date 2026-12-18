use super::anticipatory::{format_db_datetime, normalize_text};
use super::TenantDB;
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

// ── CORE-470 (EPIC 70): Open Loops y utilidades del motor anticipatorio ──

const OPEN_LOOP_KINDS: &[&str] = &["user_promised", "waiting_on_person"];

impl TenantDB {
    pub(super) fn init_open_loops_schema(&self) -> Result<()> {
        self.connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS open_loops (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    kind TEXT NOT NULL,
                    person_hint TEXT NOT NULL DEFAULT '',
                    topic TEXT NOT NULL,
                    due_at DATETIME,
                    status TEXT NOT NULL DEFAULT 'open',
                    dedup_key TEXT NOT NULL UNIQUE,
                    signal_emitted_at DATETIME,
                    created_at DATETIME NOT NULL,
                    updated_at DATETIME NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_open_loops_status
                    ON open_loops(status, due_at);",
            )
            .map_err(|e| anyhow::anyhow!("Failed to initialize CORE-470 open_loops table: {}", e))
    }

    /// CORE-470: enriquece la señal puente `proposal:{id}` con entidades
    /// estructuradas y metadatos del productor (sin duplicar filas).
    pub fn enrich_proactive_signal_entities(
        &self,
        proposal_id: i64,
        entities: Value,
        urgency_hint: &str,
        trusted_level0: bool,
    ) -> Result<bool> {
        let dedup_key = format!("proposal:{}", proposal_id);
        let entities_json = if entities.is_object() {
            entities.to_string()
        } else {
            "{}".to_string()
        };
        let urgency = urgency_hint.trim().to_ascii_lowercase();
        let urgency = match urgency.as_str() {
            "low" | "high" | "critical" => urgency,
            _ => "normal".to_string(),
        };
        let changed = self.connection.execute(
            "UPDATE proactive_signals
             SET entities_json = ?2, urgency_hint = ?3, trusted_level0 = ?4
             WHERE dedup_key = ?1",
            rusqlite::params![dedup_key, entities_json, urgency, trusted_level0 as i64],
        )?;
        Ok(changed > 0)
    }

    pub fn mark_proactive_signal_processed_by_dedup(
        &self,
        dedup_key: &str,
        processed_at: DateTime<Utc>,
    ) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE proactive_signals SET processed_at = ?2
             WHERE dedup_key = ?1 AND processed_at IS NULL",
            rusqlite::params![dedup_key.trim(), format_db_datetime(processed_at)],
        )?;
        Ok(changed > 0)
    }

    pub fn upsert_open_loop(
        &self,
        kind: &str,
        person_hint: &str,
        topic: &str,
        due_at: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(i64, bool)> {
        let raw_kind = normalize_text(kind).to_lowercase();
        let kind = if OPEN_LOOP_KINDS.contains(&raw_kind.as_str()) {
            raw_kind
        } else {
            "user_promised".to_string()
        };
        let person = normalize_text(person_hint);
        let topic_clean = normalize_text(topic);
        if topic_clean.is_empty() {
            return Ok((0, false));
        }
        let due_norm = due_at.map(normalize_text).filter(|s| !s.is_empty());
        let dedup_key = crate::chronos::lookahead::sha256_hex(&format!(
            "{}|{}|{}|{}",
            kind,
            person.to_lowercase(),
            topic_clean.to_lowercase(),
            due_norm.as_deref().unwrap_or("")
        ));
        let now_s = format_db_datetime(now);
        let inserted = self.connection.execute(
            "INSERT OR IGNORE INTO open_loops
                (kind, person_hint, topic, due_at, status, dedup_key, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, ?6)",
            rusqlite::params![kind, person, topic_clean, due_norm, dedup_key, now_s],
        )?;
        let id = if inserted > 0 {
            self.connection.last_insert_rowid()
        } else {
            self.connection.query_row(
                "SELECT id FROM open_loops WHERE dedup_key = ?1",
                [&dedup_key],
                |row| row.get::<_, i64>(0),
            )?
        };
        Ok((id, inserted > 0))
    }

    /// CORE-471: revierte la creación de un Open Loop (Undo Nivel 3).
    pub fn delete_open_loop(&self, id: i64) -> Result<bool> {
        let changed = self
            .connection
            .execute("DELETE FROM open_loops WHERE id = ?1", [id])?;
        Ok(changed > 0)
    }

    pub fn list_open_loops(&self, limit: u32) -> Result<Vec<Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, kind, person_hint, topic, due_at, status, dedup_key,
                    signal_emitted_at, created_at
             FROM open_loops
             WHERE status = 'open'
             ORDER BY COALESCE(due_at, '9999-12-31') ASC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.clamp(1, 200)], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "kind": row.get::<_, String>(1)?,
                "person_hint": row.get::<_, String>(2)?,
                "topic": row.get::<_, String>(3)?,
                "due_at": row.get::<_, Option<String>>(4)?,
                "status": row.get::<_, String>(5)?,
                "dedup_key": row.get::<_, String>(6)?,
                "signal_emitted_at": row.get::<_, Option<String>>(7)?,
                "created_at": row.get::<_, String>(8)?,
            }))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn mark_open_loop_signal_emitted(&self, id: i64, now: DateTime<Utc>) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE open_loops SET signal_emitted_at = ?2, updated_at = ?2 WHERE id = ?1",
            rusqlite::params![id, format_db_datetime(now)],
        )?;
        Ok(changed > 0)
    }

    pub fn get_opportunity_by_dedup(&self, dedup_key: &str) -> Result<Option<i64>> {
        match self.connection.query_row(
            "SELECT id FROM proactive_opportunities WHERE dedup_key = ?1",
            [dedup_key.trim()],
            |row| row.get::<_, i64>(0),
        ) {
            Ok(id) => Ok(Some(id)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!(
                "Failed to read opportunity by dedup_key: {}",
                e
            )),
        }
    }

    pub fn update_proposal_payload(
        &self,
        proposal_id: i64,
        rationale: &str,
        payload_json: &str,
    ) -> Result<bool> {
        serde_json::from_str::<Value>(payload_json)
            .map_err(|e| anyhow::anyhow!("Proposal payload must be valid JSON: {}", e))?;
        let changed = self.connection.execute(
            "UPDATE proactive_proposals
             SET rationale = ?2, payload_json = ?3
             WHERE id = ?1 AND status = 'pending'",
            rusqlite::params![proposal_id, rationale.trim(), payload_json],
        )?;
        Ok(changed > 0)
    }

    pub fn update_opportunity_payload(
        &self,
        opportunity_id: i64,
        payload_json: &str,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        serde_json::from_str::<Value>(payload_json)
            .map_err(|e| anyhow::anyhow!("Opportunity payload must be valid JSON: {}", e))?;
        let changed = self.connection.execute(
            "UPDATE proactive_opportunities
             SET payload_json = ?2, updated_at = ?3
             WHERE id = ?1",
            rusqlite::params![opportunity_id, payload_json, format_db_datetime(now)],
        )?;
        Ok(changed > 0)
    }
}
