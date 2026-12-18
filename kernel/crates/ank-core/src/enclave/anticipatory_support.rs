use super::anticipatory::{
    format_db_datetime, normalize_text, NewUndoEntry, PurgeStats, UNDO_STATUSES,
};
use super::TenantDB;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

// ── CORE-469 (EPIC 70): reversibilidad, presupuesto y mantenimiento ─────────
//
// Extraído de `anticipatory.rs` para mantener ambos submódulos por debajo del
// umbral de modularidad de EPIC 68. Aquí vive el `proactive_undo_log`, el
// presupuesto de atención, el feedback suave y las tareas de backfill/purga.

fn undo_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let reverse_op_json: String = row.get(5)?;
    let reverse_op = serde_json::from_str::<Value>(&reverse_op_json).unwrap_or_else(|_| json!({}));
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "opportunity_id": row.get::<_, Option<i64>>(1)?,
        "action_kind": row.get::<_, String>(2)?,
        "target_table": row.get::<_, String>(3)?,
        "target_record_id": row.get::<_, String>(4)?,
        "reverse_op_json": reverse_op_json,
        "reverse_op": reverse_op,
        "status": row.get::<_, String>(6)?,
        "expires_at": row.get::<_, String>(7)?,
        "created_at": row.get::<_, String>(8)?,
    }))
}

impl TenantDB {
    pub fn create_undo_entry(&self, input: &NewUndoEntry, now: DateTime<Utc>) -> Result<i64> {
        let action_kind = normalize_text(&input.action_kind);
        let target_table = normalize_text(&input.target_table);
        let target_record_id = normalize_text(&input.target_record_id);
        if action_kind.is_empty() || target_table.is_empty() || target_record_id.is_empty() {
            anyhow::bail!("Undo entry requires action_kind, target_table and target_record_id");
        }
        let reverse_op = if input.reverse_op.is_object() {
            input.reverse_op.clone()
        } else {
            anyhow::bail!("Undo reverse_op must be a JSON object");
        };
        let expires_at = input
            .expires_at
            .as_deref()
            .map(normalize_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format_db_datetime(now + chrono::Duration::hours(24)));

        self.connection.execute(
            "INSERT INTO proactive_undo_log
                (opportunity_id, action_kind, target_table, target_record_id, reverse_op_json,
                 expires_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                input.opportunity_id,
                action_kind,
                target_table,
                target_record_id,
                reverse_op.to_string(),
                expires_at,
                format_db_datetime(now)
            ],
        )?;
        let id = self.connection.last_insert_rowid();
        let data = json!({
            "id": id,
            "opportunity_id": input.opportunity_id,
            "action_kind": action_kind,
            "status": "available",
        });
        let _ = self.record_sync_log(
            "proactive_undo_log",
            &id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );
        Ok(id)
    }

    /// CORE-471: borra una clave de `kv_store` (Undo de `prepare_briefing`).
    pub fn delete_kv_key(&self, key: &str) -> Result<bool> {
        let changed = self
            .connection
            .execute("DELETE FROM kv_store WHERE key = ?1", [key.trim()])?;
        Ok(changed > 0)
    }

    /// Enlaza la última entrada de undo con la oportunidad que la originó.
    pub fn attach_undo_to_opportunity(&self, opportunity_id: i64, undo_id: i64) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE proactive_opportunities SET undo_id = ?2, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            rusqlite::params![opportunity_id, undo_id],
        )?;
        Ok(changed > 0)
    }

    pub fn get_undo_entry(&self, id: i64) -> Result<Option<Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, opportunity_id, action_kind, target_table, target_record_id,
                    reverse_op_json, status, expires_at, created_at
             FROM proactive_undo_log WHERE id = ?1",
        )?;
        match stmt.query_row([id], undo_from_row) {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read undo entry: {}", e)),
        }
    }

    /// Carga varias entradas de undo en una sola consulta (evita N+1).
    pub fn get_undo_entries(&self, ids: &[i64]) -> Result<Vec<Value>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, opportunity_id, action_kind, target_table, target_record_id,
                    reverse_op_json, status, expires_at, created_at
             FROM proactive_undo_log WHERE id IN ({})",
            placeholders
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let params: Vec<rusqlite::types::Value> = ids
            .iter()
            .map(|id| rusqlite::types::Value::Integer(*id))
            .collect();
        let rows = stmt.query_map(rusqlite::params_from_iter(params), undo_from_row)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn mark_undo_status(&self, id: i64, status: &str, _now: DateTime<Utc>) -> Result<bool> {
        let status = status.trim();
        if !UNDO_STATUSES.contains(&status) {
            anyhow::bail!("Invalid undo status: {}", status);
        }
        let changed = self.connection.execute(
            "UPDATE proactive_undo_log SET status = ?2 WHERE id = ?1",
            rusqlite::params![id, status],
        )?;
        if changed > 0 {
            let data = json!({ "id": id, "status": status });
            let _ = self.record_sync_log(
                "proactive_undo_log",
                &id.to_string(),
                "UPDATE",
                Some(&data.to_string()),
            );
        }
        Ok(changed > 0)
    }

    pub fn list_undo_since(&self, since_epoch_ms: i64, limit: u32) -> Result<Vec<Value>> {
        let since_secs = (since_epoch_ms.max(0)) / 1000;
        let mut stmt = self.connection.prepare(
            "SELECT id, opportunity_id, action_kind, target_table, target_record_id,
                    reverse_op_json, status, expires_at, created_at
             FROM proactive_undo_log
             WHERE status = 'available'
                OR CAST(strftime('%s', created_at) AS INTEGER) >= ?1
             ORDER BY id DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            rusqlite::params![since_secs, limit.clamp(1, 200)],
            undo_from_row,
        )?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Feedback suave sin PII para el aprendizaje de utilidad (CORE-471).
    pub fn bump_proactive_feedback(
        &self,
        kind: &str,
        source_sensor: &str,
        approved_delta: i64,
        dismissed_delta: i64,
    ) -> Result<()> {
        let kind = normalize_text(kind);
        let sensor = normalize_text(source_sensor);
        if kind.is_empty() || sensor.is_empty() {
            return Ok(());
        }
        self.connection.execute(
            "INSERT INTO proactive_feedback
                (kind, source_sensor, approved_count, dismissed_count)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(kind, source_sensor) DO UPDATE SET
                approved_count = proactive_feedback.approved_count + excluded.approved_count,
                dismissed_count = proactive_feedback.dismissed_count + excluded.dismissed_count",
            rusqlite::params![kind, sensor, approved_delta.max(0), dismissed_delta.max(0)],
        )?;
        Ok(())
    }

    /// Upsert del presupuesto de atención diario (`proactive_attention_budget`).
    pub fn bump_attention_budget(&self, kind: &str, day: &str, delta: i64) -> Result<i64> {
        let kind = normalize_text(kind);
        let day = normalize_text(day);
        if kind.is_empty() || day.is_empty() {
            anyhow::bail!("Attention budget requires kind and day");
        }
        self.connection.execute(
            "INSERT INTO proactive_attention_budget (tenant_id, kind, day, used)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(tenant_id, kind, day) DO UPDATE SET
                used = proactive_attention_budget.used + excluded.used",
            rusqlite::params![self.tenant_id(), kind, day, delta.max(0)],
        )?;
        let used = self.connection.query_row(
            "SELECT used FROM proactive_attention_budget
             WHERE tenant_id = ?1 AND kind = ?2 AND day = ?3",
            rusqlite::params![self.tenant_id(), kind, day],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(used)
    }

    pub fn get_attention_usage(&self, kind: &str, day: &str) -> Result<i64> {
        match self.connection.query_row(
            "SELECT used FROM proactive_attention_budget
             WHERE tenant_id = ?1 AND kind = ?2 AND day = ?3",
            rusqlite::params![self.tenant_id(), kind.trim(), day.trim()],
            |row| row.get::<_, i64>(0),
        ) {
            Ok(used) => Ok(used),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(0),
            Err(e) => Err(anyhow::anyhow!("Failed to read attention budget: {}", e)),
        }
    }

    /// Backfill idempotente y no destructivo: enlaza propuestas existentes con
    /// oportunidades conservando `proposal_id`. Correrlo N veces no duplica.
    pub fn backfill_opportunities_from_proposals(&self) -> Result<usize> {
        let changed = self
            .connection
            .execute(
                "INSERT OR IGNORE INTO proactive_opportunities
                    (tenant_id, kind, title, rationale, payload_json, confidence, urgency,
                     impact, relevance, fatigue_cost, score, delivery_tier, not_before,
                     expires_at, dedup_key, correlation_id, proposal_id, undo_id, status,
                     created_at, updated_at)
                 SELECT ?1, p.kind, p.title, p.rationale, p.payload_json, p.confidence,
                        0.0, 0.0, p.confidence, 0.0, p.confidence,
                        CASE p.status
                            WHEN 'pending' THEN 'contextual_chat'
                            WHEN 'processing' THEN 'observing'
                            ELSE 'observing'
                        END,
                        NULL, p.expires_at, 'backfill:proposal:' || p.id, NULL, p.id, NULL,
                        CASE p.status
                            WHEN 'pending' THEN 'prepared'
                            WHEN 'processing' THEN 'prepared'
                            WHEN 'approved' THEN 'executed'
                            WHEN 'dismissed' THEN 'dismissed'
                            WHEN 'expired' THEN 'expired'
                            ELSE 'observing'
                        END,
                        p.created_at, p.created_at
                 FROM proactive_proposals p
                 WHERE NOT EXISTS (
                     SELECT 1 FROM proactive_opportunities o WHERE o.proposal_id = p.id
                 )",
                rusqlite::params![self.tenant_id()],
            )
            .context("Failed to backfill anticipatory opportunities")?;
        Ok(changed)
    }

    /// Purga acotada por retención: señales procesadas, oportunidades terminales
    /// sin undo vigente y entradas de undo expiradas.
    pub fn purge_stale_anticipatory_records(
        &self,
        now: DateTime<Utc>,
        retention_days: i64,
    ) -> Result<PurgeStats> {
        let days = retention_days.max(1);
        let cutoff = format_db_datetime(now - chrono::Duration::days(days));
        let now_s = format_db_datetime(now);

        let signals = self.connection.execute(
            "DELETE FROM proactive_signals
             WHERE processed_at IS NOT NULL AND observed_at < ?1",
            [&cutoff],
        )?;

        let stale_ids: Vec<i64> = {
            let mut stmt = self.connection.prepare(
                "SELECT id FROM proactive_opportunities
                 WHERE status IN ('executed', 'undone', 'dismissed', 'expired')
                   AND updated_at < ?1
                   AND id NOT IN (
                       SELECT opportunity_id FROM proactive_undo_log
                       WHERE opportunity_id IS NOT NULL AND status = 'available'
                   )",
            )?;
            let rows = stmt.query_map([&cutoff], |row| row.get::<_, i64>(0))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        for id in &stale_ids {
            let _ = self.connection.execute(
                "DELETE FROM opportunity_signals WHERE opportunity_id = ?1",
                [id],
            );
            let _ = self.connection.execute(
                "DELETE FROM opportunity_transitions WHERE opportunity_id = ?1",
                [id],
            );
        }
        let opportunities = self.connection.execute(
            "DELETE FROM proactive_opportunities
             WHERE status IN ('executed', 'undone', 'dismissed', 'expired')
               AND updated_at < ?1
               AND id NOT IN (
                   SELECT opportunity_id FROM proactive_undo_log
                   WHERE opportunity_id IS NOT NULL AND status = 'available'
               )",
            [&cutoff],
        )?;

        let undo_entries = self.connection.execute(
            "DELETE FROM proactive_undo_log
             WHERE (status = 'available' AND expires_at < ?1)
                OR (status IN ('undone', 'expired') AND created_at < ?2)",
            rusqlite::params![now_s, cutoff],
        )?;
        let attention_budget = self.connection.execute(
            "DELETE FROM proactive_attention_budget WHERE day < date(?1)",
            [&cutoff],
        )?;
        Ok(PurgeStats {
            signals,
            opportunities,
            undo_entries,
            attention_budget,
        })
    }
}
