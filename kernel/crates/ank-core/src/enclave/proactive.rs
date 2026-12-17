use super::TenantDB;
use anyhow::Result;

// ── CORE-440 (EPIC 67): propuestas proactivas, outbox, watchers y bóveda ────

const WEB_WATCHER_ROW_COLUMNS: &str = "id, name, url, instruction, interval_minutes, last_content_hash, last_summary, last_checked_at, status, created_at";

impl TenantDB {
    fn proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
        let payload_json: String = row.get(4)?;
        let payload = serde_json::from_str::<serde_json::Value>(&payload_json)
            .unwrap_or_else(|_| serde_json::json!({}));
        Ok(serde_json::json!({
            "id": row.get::<_, i64>(0)?,
            "kind": row.get::<_, String>(1)?,
            "title": row.get::<_, String>(2)?,
            "rationale": row.get::<_, String>(3)?,
            "payload_json": payload_json,
            "payload": payload,
            "confidence": row.get::<_, f64>(5)?,
            "source_sensor": row.get::<_, String>(6)?,
            "status": row.get::<_, String>(7)?,
            "snoozed_until": row.get::<_, Option<String>>(8)?,
            "expires_at": row.get::<_, Option<String>>(9)?,
            "created_at": row.get::<_, String>(10)?,
        }))
    }

    /// Inserta una propuesta accionable pendiente y devuelve su id.
    pub fn create_proactive_proposal(
        &self,
        kind: &str,
        title: &str,
        rationale: &str,
        payload_json: &str,
        confidence: f64,
        source_sensor: &str,
    ) -> Result<i64> {
        use anyhow::Context;
        let kind = kind.trim();
        let title = title.trim();
        if kind.is_empty() || title.is_empty() {
            anyhow::bail!("Proactive proposal requires non-empty kind and title");
        }
        // Validar que el payload sea JSON serializable antes de persistirlo.
        serde_json::from_str::<serde_json::Value>(payload_json)
            .context("Proactive proposal payload must be valid JSON")?;

        self.connection
            .execute(
                "INSERT INTO proactive_proposals
                    (kind, title, rationale, payload_json, confidence, source_sensor)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    kind,
                    title,
                    rationale,
                    payload_json,
                    confidence.clamp(0.0, 1.0),
                    source_sensor
                ],
            )
            .context("Failed to insert proactive proposal")?;
        let id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "id": id,
            "kind": kind,
            "title": title,
            "status": "pending",
            "source_sensor": source_sensor,
        });
        let _ = self.record_sync_log(
            "proactive_proposals",
            &id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );

        // CORE-469 (EPIC 70): puente transitorio Señal → Oportunidad. Mientras
        // CORE-470 invierte el flujo en los sensores, toda propuesta emitida
        // queda registrada en el bus unificado con un `dedup_key` estable.
        // `signal_ref` referencia la propuesta sin duplicar su payload crudo.
        let signal = crate::enclave::NewProactiveSignal {
            source_sensor: source_sensor.to_string(),
            signal_kind: kind.to_string(),
            signal_ref: format!("proposal:{}", id),
            entities: serde_json::json!({ "proposal_id": id }),
            summary_sandboxed: title.to_string(),
            urgency_hint: "normal".to_string(),
            trusted_level0: source_sensor == "android_notification",
            dedup_key: format!("proposal:{}", id),
            observed_at: None,
        };
        if let Err(err) = self.record_proactive_signal(&signal) {
            tracing::warn!(error = %err, proposal_id = id, "CORE-469: signal bridge failed");
        }

        Ok(id)
    }

    /// Devuelve propuestas `pending` no expiradas y no silenciadas.
    pub fn list_pending_proposals(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, kind, title, rationale, payload_json, confidence,
                    source_sensor, status, snoozed_until, expires_at, created_at
             FROM proactive_proposals
             WHERE status = 'pending'
               AND (snoozed_until IS NULL OR datetime(snoozed_until) <= CURRENT_TIMESTAMP)
               AND (expires_at IS NULL OR datetime(expires_at) > CURRENT_TIMESTAMP)
             ORDER BY confidence DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.clamp(1, 200)], Self::proposal_from_row)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn get_proposal(&self, id: i64) -> Result<Option<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, kind, title, rationale, payload_json, confidence,
                    source_sensor, status, snoozed_until, expires_at, created_at
             FROM proactive_proposals WHERE id = ?1",
        )?;
        match stmt.query_row([id], Self::proposal_from_row) {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read proposal: {}", e)),
        }
    }

    /// Atomically claims a `pending` proposal by transitioning it to `processing`
    /// so concurrent approve requests cannot execute the same action twice.
    pub fn claim_pending_proposal(&self, id: i64) -> Result<Option<serde_json::Value>> {
        let changed = self
            .connection
            .execute(
                "UPDATE proactive_proposals
                 SET status = 'processing'
                 WHERE id = ?1 AND status = 'pending'",
                [id],
            )
            .map_err(|e| anyhow::anyhow!("Failed to claim proposal: {}", e))?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_proposal(id)
    }

    /// Reverts a `processing` proposal back to `pending` if execution fails.
    pub fn release_processing_proposal(&self, id: i64) -> Result<bool> {
        let changed = self
            .connection
            .execute(
                "UPDATE proactive_proposals
                 SET status = 'pending'
                 WHERE id = ?1 AND status = 'processing'",
                [id],
            )
            .map_err(|e| anyhow::anyhow!("Failed to release processing proposal: {}", e))?;
        Ok(changed > 0)
    }

    /// Resuelve una propuesta (`approved` / `dismissed` / `pending` para snooze)
    /// y actualiza `proactive_feedback` cuando corresponde.
    pub fn resolve_proposal(
        &self,
        id: i64,
        new_status: &str,
        snoozed_until: Option<&str>,
    ) -> Result<Option<serde_json::Value>> {
        let status = new_status.trim();
        if !matches!(status, "pending" | "approved" | "dismissed" | "expired") {
            anyhow::bail!("Invalid proposal status: {}", status);
        }

        let changed = self
            .connection
            .execute(
                "UPDATE proactive_proposals
                 SET status = ?2, snoozed_until = ?3
                 WHERE id = ?1",
                rusqlite::params![id, status, snoozed_until],
            )
            .map_err(|e| anyhow::anyhow!("Failed to resolve proposal: {}", e))?;
        if changed == 0 {
            return Ok(None);
        }

        if matches!(status, "approved" | "dismissed") {
            if let Ok((kind, sensor)) = self.connection.query_row(
                "SELECT kind, source_sensor FROM proactive_proposals WHERE id = ?1",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            ) {
                let (approved, dismissed) = if status == "approved" {
                    (1_i64, 0_i64)
                } else {
                    (0_i64, 1_i64)
                };
                let _ = self.connection.execute(
                    "INSERT INTO proactive_feedback
                        (kind, source_sensor, approved_count, dismissed_count)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(kind, source_sensor) DO UPDATE SET
                        approved_count = proactive_feedback.approved_count + excluded.approved_count,
                        dismissed_count = proactive_feedback.dismissed_count + excluded.dismissed_count",
                    rusqlite::params![&kind, &sensor, approved, dismissed],
                );
                // CORE-471: evento de utilidad sin PII para guardrails y métricas.
                let event = if status == "approved" {
                    "approved"
                } else {
                    "dismissed"
                };
                let _ = self.record_feedback_event(&kind, event, chrono::Utc::now());
            }
            let data = serde_json::json!({ "id": id, "status": status });
            let _ = self.record_sync_log(
                "proactive_proposals",
                &id.to_string(),
                "UPDATE",
                Some(&data.to_string()),
            );
        }

        self.get_proposal(id)
    }

    pub fn get_proactive_feedback(&self, kind: &str, source_sensor: &str) -> Result<(i64, i64)> {
        match self.connection.query_row(
            "SELECT approved_count, dismissed_count
             FROM proactive_feedback
             WHERE kind = ?1 AND source_sensor = ?2",
            rusqlite::params![kind, source_sensor],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        ) {
            Ok(pair) => Ok(pair),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok((0, 0)),
            Err(e) => Err(anyhow::anyhow!("Failed to read proactive feedback: {}", e)),
        }
    }

    pub fn enqueue_proactive_outbox(
        &self,
        proposal_id: Option<i64>,
        message_text: &str,
        priority: &str,
    ) -> Result<i64> {
        let text = message_text.trim();
        if text.is_empty() {
            anyhow::bail!("Outbox message cannot be empty");
        }
        let priority = match priority.trim() {
            "high" | "critical" => priority.trim(),
            _ => "normal",
        };
        self.connection.execute(
            "INSERT INTO proactive_outbox (proposal_id, message_text, priority)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![proposal_id, text, priority],
        )?;
        let id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "id": id,
            "proposal_id": proposal_id,
            "priority": priority,
            "status": "queued",
        });
        let _ = self.record_sync_log(
            "proactive_outbox",
            &id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );
        Ok(id)
    }

    pub fn list_queued_outbox(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, proposal_id, message_text, priority, status, delivered_via,
                    created_at, delivered_at
             FROM proactive_outbox
             WHERE status = 'queued'
             ORDER BY CASE priority WHEN 'critical' THEN 0 WHEN 'high' THEN 1 ELSE 2 END,
                      id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.clamp(1, 200)], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "proposal_id": row.get::<_, Option<i64>>(1)?,
                "message_text": row.get::<_, String>(2)?,
                "priority": row.get::<_, String>(3)?,
                "status": row.get::<_, String>(4)?,
                "delivered_via": row.get::<_, Option<String>>(5)?,
                "created_at": row.get::<_, String>(6)?,
                "delivered_at": row.get::<_, Option<String>>(7)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Marca ítems de `proactive_outbox` como entregados. El sufijo de estado
    /// conserva la trazabilidad exigida por CORE-442 (`delivered_chat`).
    pub fn mark_outbox_delivered(&self, ids: &[i64], via: &str) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let status = match via {
            "chat_turn" => "delivered_chat",
            "ui_approve" | "ws_live" => "delivered_ui",
            _ => "delivered_channel",
        };
        let mut total = 0usize;
        for id in ids {
            total += self.connection.execute(
                "UPDATE proactive_outbox
                 SET status = ?2, delivered_via = ?3, delivered_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND status IN ('queued', 'failed')",
                rusqlite::params![id, status, via],
            )?;
        }
        Ok(total)
    }

    /// CORE-468: registra un fallo de entrega retryable. Incrementa `attempts`,
    /// guarda el motivo (sin PII) y, si `next_retry_at` es `Some`, deja el ítem
    /// en `failed` para que `drain_due_retries` lo reintente. Con `None` vuelve a
    /// `queued` para que el chat lo surface orgánicamente (fin de reintentos).
    pub fn mark_outbox_failed(
        &self,
        id: i64,
        reason: &str,
        next_retry_at: Option<&str>,
    ) -> Result<usize> {
        let status = if next_retry_at.is_some() {
            "failed"
        } else {
            "queued"
        };
        let changed = self.connection.execute(
            "UPDATE proactive_outbox
             SET status = ?2, attempts = attempts + 1, last_error = ?3, next_retry_at = ?4
             WHERE id = ?1 AND status IN ('queued', 'failed')",
            rusqlite::params![id, status, reason, next_retry_at],
        )?;
        Ok(changed)
    }

    /// CORE-468: persiste el `card_payload` original para que los reintentos
    /// emitan exactamente la misma tarjeta en vivo por WebSocket.
    pub fn set_outbox_card_payload(&self, id: i64, payload_json: &str) -> Result<usize> {
        let changed = self.connection.execute(
            "UPDATE proactive_outbox SET card_payload_json = ?2 WHERE id = ?1",
            rusqlite::params![id, payload_json],
        )?;
        Ok(changed)
    }

    /// CORE-468: lista ítems `failed` cuya ventana de backoff ya venció.
    pub fn list_due_outbox_retries(
        &self,
        now_iso: &str,
        max_attempts: u32,
        limit: u32,
    ) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, proposal_id, message_text, priority, attempts, last_error, card_payload_json
             FROM proactive_outbox
             WHERE status = 'failed'
               AND next_retry_at IS NOT NULL
               AND next_retry_at <= ?1
               AND attempts < ?2
             ORDER BY next_retry_at ASC, id ASC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            rusqlite::params![now_iso, max_attempts, limit.clamp(1, 50)],
            |row| {
                let payload_raw: Option<String> = row.get(6)?;
                let card_payload = payload_raw
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok());
                Ok(serde_json::json!({
                    "id": row.get::<_, i64>(0)?,
                    "proposal_id": row.get::<_, Option<i64>>(1)?,
                    "message_text": row.get::<_, String>(2)?,
                    "priority": row.get::<_, String>(3)?,
                    "attempts": row.get::<_, i64>(4)?,
                    "last_error": row.get::<_, Option<String>>(5)?,
                    "card_payload": card_payload,
                }))
            },
        )?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn mark_outbox_delivered_for_proposal(&self, proposal_id: i64, via: &str) -> Result<usize> {
        let ids: Vec<i64> = {
            let mut stmt = self.connection.prepare(
                "SELECT id FROM proactive_outbox WHERE proposal_id = ?1 AND status IN ('queued', 'failed')",
            )?;
            let mapped = stmt.query_map([proposal_id], |row| row.get(0))?;
            let collected: Vec<i64> = mapped.filter_map(|r| r.ok()).collect();
            collected
        };
        self.mark_outbox_delivered(&ids, via)
    }

    // ── Web watchers ────────────────────────────────────────────────────────

    pub fn create_web_watcher(
        &self,
        name: &str,
        url: &str,
        instruction: &str,
        interval_minutes: u32,
    ) -> Result<i64> {
        let name = name.trim();
        let url = url.trim();
        let instruction = instruction.trim();
        if name.is_empty() || url.is_empty() || instruction.is_empty() {
            anyhow::bail!("Web watcher requires name, url and instruction");
        }
        self.connection.execute(
            "INSERT INTO web_watchers (name, url, instruction, interval_minutes)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                name,
                url,
                instruction,
                interval_minutes.clamp(5, 10_080) as i64
            ],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn list_web_watchers(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let sql = format!(
            "SELECT {} FROM web_watchers ORDER BY id DESC LIMIT ?1",
            WEB_WATCHER_ROW_COLUMNS
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let rows = stmt.query_map([limit.clamp(1, 200)], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "name": row.get::<_, String>(1)?,
                "url": row.get::<_, String>(2)?,
                "instruction": row.get::<_, String>(3)?,
                "interval_minutes": row.get::<_, i64>(4)?,
                "last_content_hash": row.get::<_, Option<String>>(5)?,
                "last_summary": row.get::<_, Option<String>>(6)?,
                "last_checked_at": row.get::<_, Option<String>>(7)?,
                "status": row.get::<_, String>(8)?,
                "created_at": row.get::<_, String>(9)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn update_web_watcher_check(
        &self,
        id: i64,
        content_hash: Option<&str>,
        summary: Option<&str>,
    ) -> Result<bool> {
        let rows = self.connection.execute(
            "UPDATE web_watchers
             SET last_content_hash = COALESCE(?2, last_content_hash),
                 last_summary = COALESCE(?3, last_summary),
                 last_checked_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            rusqlite::params![id, content_hash, summary],
        )?;
        Ok(rows > 0)
    }

    pub fn set_web_watcher_status(&self, id: i64, status: &str) -> Result<bool> {
        let rows = self.connection.execute(
            "UPDATE web_watchers SET status = ?2 WHERE id = ?1",
            rusqlite::params![id, status.trim()],
        )?;
        Ok(rows > 0)
    }

    pub fn delete_web_watcher(&self, id: i64) -> Result<bool> {
        let rows = self
            .connection
            .execute("DELETE FROM web_watchers WHERE id = ?1", [id])?;
        Ok(rows > 0)
    }

    // ── Políticas de dominio del navegador ───────────────────────────────────

    pub fn set_browser_domain_policy(&self, domain: &str, trust_level: &str) -> Result<()> {
        let domain = domain.trim().to_lowercase();
        if domain.is_empty() {
            anyhow::bail!("Domain cannot be empty");
        }
        let trust = match trust_level.trim() {
            "ask_always" | "restricted" => "ask_always",
            "trusted_non_financial" | "trusted" => "trusted_non_financial",
            _ => "standard",
        };
        self.connection.execute(
            "INSERT INTO browser_domain_policies (domain, trust_level, updated_at)
             VALUES (?1, ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(domain) DO UPDATE SET
                trust_level = excluded.trust_level,
                updated_at = CURRENT_TIMESTAMP",
            rusqlite::params![domain, trust],
        )?;
        Ok(())
    }

    pub fn get_browser_domain_policy(&self, domain: &str) -> Result<Option<String>> {
        let domain = domain.trim().to_lowercase();
        match self.connection.query_row(
            "SELECT trust_level FROM browser_domain_policies WHERE domain = ?1",
            [domain],
            |row| row.get(0),
        ) {
            Ok(level) => Ok(Some(level)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("Failed to read domain policy: {}", e)),
        }
    }

    pub fn list_browser_domain_policies(&self) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT domain, trust_level, updated_at
             FROM browser_domain_policies ORDER BY domain ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(serde_json::json!({
                "domain": row.get::<_, String>(0)?,
                "trust_level": row.get::<_, String>(1)?,
                "updated_at": row.get::<_, String>(2)?,
            }))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }
}
