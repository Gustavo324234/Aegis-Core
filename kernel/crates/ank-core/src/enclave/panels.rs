use super::TenantDB;
use anyhow::Result;

impl TenantDB {
    // ── CORE-449: Paneles Dinámicos Declarativos del Dashboard ───────────────

    pub fn validate_dashboard_panel_spec(spec: &serde_json::Value) -> Result<()> {
        let blocks = spec
            .get("blocks")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                anyhow::anyhow!("spec_json debe incluir un arreglo 'blocks' no vacío")
            })?;
        if blocks.is_empty() || blocks.len() > 12 {
            anyhow::bail!("'blocks' debe tener entre 1 y 12 bloques declarativos");
        }

        const ALLOWED_KPI_SOURCES: &[&str] = &[
            "ledger_category_month_total",
            "ledger_month_total",
            "pending_reminders_count",
            "active_watchers_count",
            "pending_proposals_count",
        ];

        for (idx, block) in blocks.iter().enumerate() {
            let kind = block
                .get("type")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .ok_or_else(|| anyhow::anyhow!("Bloque #{} sin campo 'type'", idx))?;

            match kind {
                "kpi_stat" => {
                    let source = block.get("source").and_then(|v| v.as_str()).unwrap_or("");
                    if !ALLOWED_KPI_SOURCES.contains(&source) {
                        anyhow::bail!(
                            "Bloque #{} kpi_stat: 'source' inválido '{}'. Permitidos: {:?}",
                            idx,
                            source,
                            ALLOWED_KPI_SOURCES
                        );
                    }
                }
                "budget_progress" => {
                    let limit = block
                        .get("limit_amount")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    if !limit.is_finite() || limit <= 0.0 {
                        anyhow::bail!(
                            "Bloque #{} budget_progress requiere 'limit_amount' > 0",
                            idx
                        );
                    }
                }
                "watcher_status_list" | "upcoming_agenda" => {}
                "checklist" => {
                    let items = block
                        .get("items")
                        .and_then(|v| v.as_array())
                        .ok_or_else(|| {
                            anyhow::anyhow!("Bloque #{} checklist requiere 'items'", idx)
                        })?;
                    for (j, item) in items.iter().enumerate() {
                        let label = item.get("label").and_then(|v| v.as_str()).unwrap_or("");
                        if label.trim().is_empty() {
                            anyhow::bail!("Checklist bloque #{} item #{} sin 'label'", idx, j);
                        }
                    }
                }
                other => {
                    anyhow::bail!(
                        "Tipo de bloque desconocido '{}'. Permitidos: kpi_stat, budget_progress, watcher_status_list, upcoming_agenda, checklist",
                        other
                    );
                }
            }
        }
        Ok(())
    }

    pub fn create_dashboard_panel(
        &self,
        title: &str,
        icon: &str,
        spec: &serde_json::Value,
    ) -> Result<i64> {
        let title = title.trim();
        if title.is_empty() {
            anyhow::bail!("El título del panel no puede estar vacío");
        }
        Self::validate_dashboard_panel_spec(spec)?;
        let icon = if icon.trim().is_empty() {
            "Sparkles"
        } else {
            icon.trim()
        };
        let next_pos: i64 = self
            .connection
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM dashboard_panels",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let spec_str = serde_json::to_string(spec)?;
        self.connection.execute(
            "INSERT INTO dashboard_panels (title, icon, spec_json, position)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![title, icon, spec_str, next_pos],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn update_dashboard_panel(
        &self,
        id: i64,
        title: Option<&str>,
        icon: Option<&str>,
        spec: Option<&serde_json::Value>,
    ) -> Result<bool> {
        if let Some(s) = spec {
            Self::validate_dashboard_panel_spec(s)?;
        }
        let spec_str = spec.map(serde_json::to_string).transpose()?;
        let changed = self.connection.execute(
            "UPDATE dashboard_panels
             SET title = COALESCE(?2, title),
                 icon = COALESCE(?3, icon),
                 spec_json = COALESCE(?4, spec_json),
                 updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            rusqlite::params![id, title, icon, spec_str],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_dashboard_panel(&self, id: i64) -> Result<bool> {
        let changed = self
            .connection
            .execute("DELETE FROM dashboard_panels WHERE id = ?1", [id])?;
        Ok(changed > 0)
    }

    pub fn toggle_dashboard_panel_checklist(
        &self,
        panel_id: i64,
        item_id: &str,
        done: bool,
    ) -> Result<bool> {
        let spec_raw: String = match self.connection.query_row(
            "SELECT spec_json FROM dashboard_panels WHERE id = ?1",
            [panel_id],
            |row| row.get(0),
        ) {
            Ok(s) => s,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        let mut spec: serde_json::Value = serde_json::from_str(&spec_raw)?;
        let mut found = false;
        if let Some(blocks) = spec.get_mut("blocks").and_then(|v| v.as_array_mut()) {
            for block in blocks {
                if block.get("type").and_then(|v| v.as_str()) == Some("checklist") {
                    if let Some(items) = block.get_mut("items").and_then(|v| v.as_array_mut()) {
                        for item in items {
                            if item.get("id").and_then(|v| v.as_str()) == Some(item_id) {
                                item["done"] = serde_json::Value::Bool(done);
                                found = true;
                            }
                        }
                    }
                }
            }
        }
        if !found {
            return Ok(false);
        }
        self.update_dashboard_panel(panel_id, None, None, Some(&spec))
    }

    fn month_expense_total(&self, category: Option<&str>) -> Result<f64> {
        let month_prefix = chrono::Local::now().format("%Y-%m").to_string();
        let pattern = format!("{}%", month_prefix);
        let total: f64 = match category.map(str::trim).filter(|c| !c.is_empty()) {
            Some(cat) => self.connection.query_row(
                "SELECT COALESCE(SUM(amount), 0.0)
                 FROM expenses
                 WHERE LOWER(category) = LOWER(?1) AND created_at LIKE ?2",
                rusqlite::params![cat, pattern],
                |row| row.get(0),
            )?,
            None => self.connection.query_row(
                "SELECT COALESCE(SUM(amount), 0.0)
                 FROM expenses
                 WHERE created_at LIKE ?1",
                [pattern],
                |row| row.get(0),
            )?,
        };
        Ok(total)
    }

    pub fn list_hydrated_dashboard_panels(&self) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, title, icon, spec_json, position, updated_at
             FROM dashboard_panels
             ORDER BY position ASC, id ASC",
        )?;
        let raw_rows: Vec<(i64, String, String, String, i64, String)> = stmt
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let all_watchers = self.list_web_watchers(20).unwrap_or_default();
        let all_reminders = self.get_reminders(30).unwrap_or_default();
        let pending_proposals = self.list_pending_proposals(20).unwrap_or_default();

        let mut panels = Vec::with_capacity(raw_rows.len());
        for (id, title, icon, spec_raw, position, updated_at) in raw_rows {
            let mut spec: serde_json::Value = serde_json::from_str(&spec_raw)
                .unwrap_or_else(|_| serde_json::json!({ "blocks": [] }));

            if let Some(blocks) = spec.get_mut("blocks").and_then(|v| v.as_array_mut()) {
                for block in blocks {
                    let kind = block
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    match kind.as_str() {
                        "kpi_stat" => {
                            let source = block.get("source").and_then(|v| v.as_str()).unwrap_or("");
                            let cat = block.get("category").and_then(|v| v.as_str());
                            let value: serde_json::Value = match source {
                                "ledger_category_month_total" | "ledger_month_total" => {
                                    serde_json::json!(self.month_expense_total(cat).unwrap_or(0.0))
                                }
                                "pending_reminders_count" => serde_json::json!(all_reminders
                                    .iter()
                                    .filter(|r| r.get("status").and_then(|v| v.as_str())
                                        == Some("pending"))
                                    .count()),
                                "active_watchers_count" => serde_json::json!(all_watchers
                                    .iter()
                                    .filter(|w| w.get("status").and_then(|v| v.as_str())
                                        == Some("active"))
                                    .count()),
                                "pending_proposals_count" => {
                                    serde_json::json!(pending_proposals.len())
                                }
                                _ => serde_json::json!(0),
                            };
                            block["value"] = value;
                        }
                        "budget_progress" => {
                            let cat = block.get("category").and_then(|v| v.as_str());
                            let spent = self.month_expense_total(cat).unwrap_or(0.0);
                            block["spent_amount"] = serde_json::json!(spent);
                        }
                        "watcher_status_list" => {
                            let lim =
                                block.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                            let items: Vec<_> = all_watchers.iter().take(lim).cloned().collect();
                            block["watchers"] = serde_json::Value::Array(items);
                        }
                        "upcoming_agenda" => {
                            let lim =
                                block.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                            let kw = block
                                .get("keyword")
                                .and_then(|v| v.as_str())
                                .map(|s| s.trim().to_lowercase())
                                .unwrap_or_default();
                            let items: Vec<_> = all_reminders
                                .iter()
                                .filter(|r| {
                                    r.get("status").and_then(|v| v.as_str()) == Some("pending")
                                        && (kw.is_empty()
                                            || r.get("description")
                                                .and_then(|v| v.as_str())
                                                .map(|d| d.to_lowercase().contains(&kw))
                                                .unwrap_or(false))
                                })
                                .take(lim)
                                .cloned()
                                .collect();
                            block["items"] = serde_json::Value::Array(items);
                        }
                        _ => {}
                    }
                }
            }

            panels.push(serde_json::json!({
                "id": id,
                "title": title,
                "icon": icon,
                "spec": spec,
                "position": position,
                "updated_at": updated_at,
            }));
        }
        Ok(panels)
    }
}
