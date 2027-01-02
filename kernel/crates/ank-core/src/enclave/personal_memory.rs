use super::TenantDB;
use anyhow::Result;

impl TenantDB {
    // --- CORE-375: PERSONAL ASSISTANT METHODS ---

    pub fn update_personal_fact(
        &self,
        id: i64,
        category: Option<&str>,
        fact: &str,
        source: &str,
    ) -> Result<bool> {
        use anyhow::Context;
        let trimmed_fact = fact.trim();
        if trimmed_fact.is_empty() {
            anyhow::bail!("El hecho a actualizar no puede estar vacío");
        }

        let existing_cat: Option<String> = self
            .connection
            .query_row(
                "SELECT category FROM personal_facts WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .ok();
        let Some(old_cat) = existing_cat else {
            return Ok(false);
        };

        let cat = category
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&old_cat);
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };

        let rows = self
            .connection
            .execute(
                "UPDATE personal_facts \
                 SET category = ?1, fact = ?2, source = ?3, created_at = CURRENT_TIMESTAMP \
                 WHERE id = ?4",
                rusqlite::params![cat, trimmed_fact, src, id],
            )
            .context("Failed to update personal fact")?;

        if rows > 0 {
            let data = serde_json::json!({
                "id": id,
                "category": cat,
                "fact": trimmed_fact,
                "source": src
            });
            let _ = self.record_sync_log(
                "personal_facts",
                &id.to_string(),
                "UPDATE",
                Some(&data.to_string()),
            );
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn deduplicate_personal_facts(&self) -> Result<usize> {
        let mut stmt = self
            .connection
            .prepare("SELECT id, category, fact FROM personal_facts ORDER BY id DESC")?;
        let rows: Vec<(i64, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let mut kept: Vec<(i64, String, String)> = Vec::new();
        let mut removed = 0usize;
        for (id, cat, fact) in rows {
            if kept
                .iter()
                .any(|(_, kc, kf)| facts_share_topic(&cat, &fact, kc, kf))
            {
                if self.delete_personal_fact(id).unwrap_or(false) {
                    removed += 1;
                }
            } else {
                kept.push((id, cat, fact));
            }
        }
        Ok(removed)
    }

    pub fn upsert_personal_fact(
        &self,
        target_id: Option<i64>,
        category: &str,
        fact: &str,
        source: &str,
    ) -> Result<PersonalFactUpsertOutcome> {
        use anyhow::Context;
        let trimmed_fact = fact.trim();
        if trimmed_fact.is_empty() {
            anyhow::bail!("El hecho a recordar no puede estar vacío");
        }

        let cat = if category.trim().is_empty() {
            "general"
        } else {
            category.trim()
        };
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };

        if let Some(tid) = target_id {
            let prev: Option<String> = self
                .connection
                .query_row(
                    "SELECT fact FROM personal_facts WHERE id = ?1",
                    [tid],
                    |row| row.get(0),
                )
                .ok();
            if let Some(previous_fact) = prev {
                self.update_personal_fact(tid, Some(cat), trimmed_fact, src)?;
                // Eliminar duplicados antiguos del mismo tópico si existieran
                let mut stmt = self
                    .connection
                    .prepare("SELECT id, category, fact FROM personal_facts WHERE id != ?1")?;
                let others: Vec<(i64, String, String)> = stmt
                    .query_map([tid], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                    .filter_map(|r| r.ok())
                    .collect();
                drop(stmt);
                for (oid, ocat, ofact) in others {
                    if facts_share_topic(cat, trimmed_fact, &ocat, &ofact) {
                        let _ = self.delete_personal_fact(oid);
                    }
                }
                return Ok(PersonalFactUpsertOutcome::Updated {
                    id: tid,
                    previous_fact,
                });
            }
        }

        let mut stmt = self
            .connection
            .prepare("SELECT id, category, fact FROM personal_facts ORDER BY id DESC")?;
        let existing_rows: Vec<(i64, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        if let Some((exact_id, _, _)) = existing_rows
            .iter()
            .find(|(_, _, ef)| ef.trim().eq_ignore_ascii_case(trimmed_fact))
        {
            let primary_id = *exact_id;
            for (oid, ocat, ofact) in &existing_rows {
                if *oid != primary_id && facts_share_topic(cat, trimmed_fact, ocat, ofact) {
                    let _ = self.delete_personal_fact(*oid);
                }
            }
            return Ok(PersonalFactUpsertOutcome::AlreadyKnown { id: primary_id });
        }

        let matching: Vec<(i64, String)> = existing_rows
            .iter()
            .filter(|(_, ecat, efact)| facts_share_topic(cat, trimmed_fact, ecat, efact))
            .map(|(eid, _, efact)| (*eid, efact.clone()))
            .collect();

        if let Some((primary_id, previous_fact)) = matching.first().cloned() {
            self.update_personal_fact(primary_id, Some(cat), trimmed_fact, src)?;
            for (dup_id, _) in matching.iter().skip(1) {
                let _ = self.delete_personal_fact(*dup_id);
            }
            return Ok(PersonalFactUpsertOutcome::Updated {
                id: primary_id,
                previous_fact,
            });
        }

        self.connection
            .execute(
                "INSERT INTO personal_facts (category, fact, source) VALUES (?1, ?2, ?3)",
                [cat, trimmed_fact, src],
            )
            .context("Failed to insert personal fact")?;

        let row_id = self.connection.last_insert_rowid();
        let data = serde_json::json!({
            "category": cat,
            "fact": trimmed_fact,
            "source": src
        });
        let _ = self.record_sync_log(
            "personal_facts",
            &row_id.to_string(),
            "INSERT",
            Some(&data.to_string()),
        );

        Ok(PersonalFactUpsertOutcome::Inserted { id: row_id })
    }

    pub fn add_personal_fact(&self, category: &str, fact: &str, source: &str) -> Result<bool> {
        let outcome = self.upsert_personal_fact(None, category, fact, source)?;
        Ok(matches!(
            outcome,
            PersonalFactUpsertOutcome::Inserted { .. } | PersonalFactUpsertOutcome::Updated { .. }
        ))
    }

    pub fn get_personal_facts(&self, limit: u32) -> Result<Vec<serde_json::Value>> {
        let _ = self.deduplicate_personal_facts();
        let mut stmt = self.connection.prepare(
            "SELECT id, category, fact, source, created_at FROM personal_facts ORDER BY id DESC LIMIT ?1"
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "category": row.get::<_, String>(1)?,
                "fact": row.get::<_, String>(2)?,
                "source": row.get::<_, String>(3)?,
                "created_at": row.get::<_, String>(4)?,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Lexical token-scored search over `personal_facts` inside SQLCipher.
    /// Falls back to most-recent facts when `query` is empty.
    pub fn search_personal_facts(&self, query: &str, limit: u32) -> Result<Vec<serde_json::Value>> {
        let trimmed = query.trim().to_lowercase();
        if trimmed.is_empty() {
            return self.get_personal_facts(limit);
        }
        let tokens: Vec<&str> = trimmed
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| t.len() >= 2)
            .collect();
        let all = self.get_personal_facts(200)?;
        let mut scored: Vec<(usize, serde_json::Value)> = all
            .into_iter()
            .filter_map(|item| {
                let hay = format!(
                    "{} {}",
                    item.get("category").and_then(|v| v.as_str()).unwrap_or(""),
                    item.get("fact").and_then(|v| v.as_str()).unwrap_or("")
                )
                .to_lowercase();
                let hits = if tokens.is_empty() {
                    usize::from(hay.contains(&trimmed))
                } else {
                    tokens.iter().filter(|t| hay.contains(**t)).count()
                };
                if hits > 0 {
                    Some((hits, item))
                } else {
                    None
                }
            })
            .collect();
        scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        Ok(scored
            .into_iter()
            .take(limit as usize)
            .map(|(_, v)| v)
            .collect())
    }

    pub fn delete_personal_fact(&self, id: i64) -> Result<bool> {
        let rows = self
            .connection
            .execute("DELETE FROM personal_facts WHERE id = ?1", [id])?;
        if rows > 0 {
            let _ = self.record_sync_log("personal_facts", &id.to_string(), "DELETE", None);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn build_personal_memory_prompt_block(&self) -> Result<String> {
        let facts = self.get_personal_facts(30)?;
        let expenses = self.query_expenses_summary(None)?;
        let mut rem_stmt = self.connection.prepare(
            "SELECT id, remind_at, description, COALESCE(recurrence, '')
             FROM reminders
             WHERE status = 'pending'
             ORDER BY remind_at ASC, id ASC
             LIMIT 10",
        )?;
        let pending_reminders: Vec<(i64, String, String, String)> = rem_stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();

        let mut block = self
            .build_people_directory_block("directorio de personas")
            .unwrap_or_default();
        block.push_str("\n[MEMORIA A LARGO PLAZO DEL USUARIO]\n");
        if facts.is_empty() {
            block.push_str("- Sin hechos registrados aún.\n");
        } else {
            for f in facts {
                let fact_id = f.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                let fact_text = f.get("fact").and_then(|v| v.as_str()).unwrap_or_default();
                let category = f
                    .get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                block.push_str(&format!("- [#{}] [{}] {}\n", fact_id, category, fact_text));
            }
        }

        block.push_str("\n[RESUMEN FINANCIERO Y RECORDATORIOS]\n");
        let total = expenses
            .get("total")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        block.push_str(&format!("- Gastos totales acumulados: ${:.2}\n", total));
        if let Some(by_cat) = expenses
            .get("totals_by_category")
            .and_then(|v| v.as_object())
        {
            if !by_cat.is_empty() {
                let cat_strs: Vec<String> = by_cat
                    .iter()
                    .map(|(k, v)| format!("{}: ${:.0}", k, v.as_f64().unwrap_or(0.0)))
                    .collect();
                block.push_str(&format!("- Desglose: {}\n", cat_strs.join(", ")));
            }
        }

        if pending_reminders.is_empty() {
            block.push_str("- Recordatorios pendientes: ninguno.\n");
        } else {
            block.push_str("- Recordatorios pendientes:\n");
            for (id, remind_at, desc, recurrence) in pending_reminders {
                if recurrence.is_empty() {
                    block.push_str(&format!("  * [#{}] {} ({})\n", id, desc, remind_at));
                } else {
                    block.push_str(&format!(
                        "  * [#{}] {} ({}, recurrente: {})\n",
                        id, desc, remind_at, recurrence
                    ));
                }
            }
        }

        Ok(block)
    }

    /// CORE-408: Context-aware personal memory block for chat turns.
    /// Injects financial totals and reminder lists only when the query touches
    /// those domains (or when a reminder is due soon), and ranks long-term
    /// facts by lexical relevance when the tenant has > 8 facts.
    pub fn build_contextual_personal_memory_block(&self, query: &str) -> Result<String> {
        let lower = fold_spanish_lowercase(query);
        let wants_finance = [
            "$",
            "gast",
            "compr",
            "pag",
            "cobr",
            "sueldo",
            "ingres",
            "plata",
            "dinero",
            "presupuesto",
            "finanz",
            "super",
            "nafta",
            "alquiler",
            "ledger",
            "resumen",
            "cuanto llev",
            "cuanto gast",
        ]
        .iter()
        .any(|kw| lower.contains(kw));

        let wants_reminders = [
            "recorda",
            "alarma",
            "avis",
            "agenda",
            "pendiente",
            "turno",
            "cita",
            "clase",
            "horario",
            "reunion",
            "hoy",
            "manana",
            "semana",
            "viernes",
            "lunes",
            "martes",
            "miercoles",
            "jueves",
            "sabado",
            "domingo",
        ]
        .iter()
        .any(|kw| lower.contains(kw));

        let wants_all_facts = [
            "que sabes de mi",
            "que recordas",
            "mi memoria",
            "mis datos",
            "mis notas",
            "sobre mi",
            "olvid",
            "actualiza",
        ]
        .iter()
        .any(|kw| lower.contains(kw));

        let all_facts = self.get_personal_facts(30)?;
        let selected_facts: Vec<serde_json::Value> = if all_facts.len() <= 8 || wants_all_facts {
            all_facts
        } else {
            let q_tokens = normalize_fact_topic_tokens(query);
            let mut scored: Vec<(usize, usize, serde_json::Value)> = all_facts
                .into_iter()
                .enumerate()
                .map(|(idx, f)| {
                    let fact_txt = f.get("fact").and_then(|v| v.as_str()).unwrap_or_default();
                    let cat = f
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("general");
                    let f_tokens = normalize_fact_topic_tokens(fact_txt);
                    let overlap = q_tokens.iter().filter(|t| f_tokens.contains(*t)).count();
                    let cat_bonus = if matches!(cat, "preferencias" | "salud") {
                        1
                    } else {
                        0
                    };
                    (overlap * 3 + cat_bonus, usize::MAX - idx, f)
                })
                .collect();
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
            scored.into_iter().take(8).map(|(_, _, f)| f).collect()
        };

        let mut block = self.build_people_directory_block(query).unwrap_or_default();
        if !selected_facts.is_empty() {
            block.push_str("\n[MEMORIA A LARGO PLAZO DEL USUARIO]\n");
            for f in &selected_facts {
                let fact_id = f.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                let fact_text = f.get("fact").and_then(|v| v.as_str()).unwrap_or_default();
                let category = f
                    .get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                block.push_str(&format!("- [#{}] [{}] {}\n", fact_id, category, fact_text));
            }
        }

        if wants_finance {
            let expenses = self.query_expenses_summary(None)?;
            let total = expenses
                .get("total")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            block.push_str("\n[RESUMEN FINANCIERO]\n");
            block.push_str(&format!("- Gastos acumulados: ${:.2}\n", total));
            if let Some(by_cat) = expenses
                .get("totals_by_category")
                .and_then(|v| v.as_object())
            {
                if !by_cat.is_empty() {
                    let cat_strs: Vec<String> = by_cat
                        .iter()
                        .map(|(k, v)| format!("{}: ${:.0}", k, v.as_f64().unwrap_or(0.0)))
                        .collect();
                    block.push_str(&format!("- Desglose: {}\n", cat_strs.join(", ")));
                }
            }
        }

        if wants_reminders {
            let mut rem_stmt = self.connection.prepare(
                "SELECT id, remind_at, description, COALESCE(recurrence, '')
                 FROM reminders
                 WHERE status = 'pending'
                 ORDER BY remind_at ASC, id ASC
                 LIMIT 8",
            )?;
            let pending_reminders: Vec<(i64, String, String, String)> = rem_stmt
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .filter_map(|r| r.ok())
                .collect();

            if !pending_reminders.is_empty() {
                block.push_str("\n[RECORDATORIOS PENDIENTES]\n");
                for (id, remind_at, desc, recurrence) in pending_reminders {
                    if recurrence.is_empty() {
                        block.push_str(&format!("* [#{}] {} ({})\n", id, desc, remind_at));
                    } else {
                        block.push_str(&format!(
                            "* [#{}] {} ({}, recurrente: {})\n",
                            id, desc, remind_at, recurrence
                        ));
                    }
                }
            }
        }

        Ok(block)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonalFactUpsertOutcome {
    Inserted { id: i64 },
    Updated { id: i64, previous_fact: String },
    AlreadyKnown { id: i64 },
}

pub(super) fn fold_spanish_lowercase(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.trim().to_lowercase().chars() {
        let mapped = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            _ => ch,
        };
        out.push(mapped);
    }
    out
}

fn stem_spanish_token(tok: &str) -> String {
    if tok.len() > 6 {
        if let Some(stem) = tok.strip_suffix("ciones") {
            return format!("{}cion", stem);
        }
    }
    if tok.len() > 4 {
        if let Some(stem) = tok.strip_suffix("ces") {
            return format!("{}z", stem);
        }
        if let Some(stem) = tok.strip_suffix("es") {
            if matches!(
                stem.chars().last(),
                Some('r' | 'n' | 'l' | 'd' | 'j' | 's' | 'z')
            ) {
                return stem.to_string();
            }
        }
    }
    if tok.len() > 3 {
        if let Some(stem) = tok.strip_suffix('s') {
            return stem.to_string();
        }
    }
    tok.to_string()
}

pub fn normalize_fact_topic_tokens(fact: &str) -> Vec<String> {
    const STOP_AND_QUANTIFIERS: &[&str] = &[
        "un",
        "uno",
        "una",
        "unos",
        "unas",
        "dos",
        "tres",
        "cuatro",
        "cinco",
        "seis",
        "siete",
        "ocho",
        "nueve",
        "diez",
        "primer",
        "primero",
        "segunda",
        "segundo",
        "tercer",
        "tercera",
        "tercero",
        "otro",
        "otra",
        "otros",
        "otras",
        "mas",
        "menos",
        "varios",
        "varias",
        "solo",
        "solamente",
        "actualmente",
        "ahora",
        "hoy",
        "el",
        "la",
        "los",
        "las",
        "de",
        "del",
        "al",
        "a",
        "en",
        "con",
        "por",
        "para",
        "sin",
        "sobre",
        "es",
        "soy",
        "sos",
        "son",
        "fue",
        "era",
        "ser",
        "esta",
        "estoy",
        "estan",
        "estar",
        "tiene",
        "tengo",
        "tenes",
        "tienes",
        "tener",
        "hay",
        "hace",
        "hacer",
        "da",
        "doy",
        "dar",
        "dicta",
        "dicto",
        "dictar",
        "trabaja",
        "trabajo",
        "trabajar",
        "usuario",
        "persona",
        "que",
        "como",
        "cuando",
        "donde",
        "y",
        "e",
        "o",
        "u",
        "pero",
        "tambien",
        "ademas",
        "su",
        "sus",
        "mi",
        "mis",
        "tu",
        "tus",
        "me",
        "te",
        "se",
        "le",
        "les",
        "lo",
        "nos",
    ];

    let folded = fold_spanish_lowercase(fact);
    let mut tokens: Vec<String> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .filter(|t| !t.chars().all(|c| c.is_ascii_digit()))
        .filter(|t| !STOP_AND_QUANTIFIERS.contains(t))
        .map(stem_spanish_token)
        .filter(|t| t.chars().count() >= 3)
        .collect();

    tokens.sort();
    tokens.dedup();
    tokens
}

pub fn facts_share_topic(cat_a: &str, fact_a: &str, cat_b: &str, fact_b: &str) -> bool {
    let clean_a = fact_a.trim();
    let clean_b = fact_b.trim();
    if clean_a.eq_ignore_ascii_case(clean_b) {
        return true;
    }

    let tokens_a = normalize_fact_topic_tokens(clean_a);
    let tokens_b = normalize_fact_topic_tokens(clean_b);
    if tokens_a.is_empty() || tokens_b.is_empty() {
        return false;
    }

    if tokens_a == tokens_b {
        return true;
    }

    let intersection = tokens_a.iter().filter(|t| tokens_b.contains(*t)).count();
    if intersection < 2 {
        return false;
    }

    let union = tokens_a.len() + tokens_b.len() - intersection;
    let min_len = tokens_a.len().min(tokens_b.len());
    let jaccard = intersection as f64 / union as f64;
    let containment = intersection as f64 / min_len as f64;

    let ca = cat_a.trim().to_lowercase();
    let cb = cat_b.trim().to_lowercase();
    let same_or_general = ca == cb || ca == "general" || cb == "general";

    if same_or_general {
        jaccard >= 0.60 || containment >= 0.80
    } else {
        jaccard >= 0.75 || (containment >= 0.99 && min_len >= 2)
    }
}
