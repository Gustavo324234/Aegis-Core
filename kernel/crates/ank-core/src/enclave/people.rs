use super::people_parsing::{
    extract_birthday_from_text, extract_name_from_fact, extract_phone_from_text,
    extract_relationship, json_value_to_text, json_value_to_text_opt, normalize_birthday,
    normalize_phone_e164, relationship_variants,
};
use super::personal_memory::fold_spanish_lowercase;
use super::TenantDB;
use anyhow::Result;

type PersonRow = (
    String,
    Option<String>,
    Option<String>,
    String,
    String,
    String,
);

const PEOPLE_BACKFILL_MARKER_KEY: &str = "people_backfill_v1";
const WA_CONTACT_ALIASES_KEY: &str = "wa_contact_aliases";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonResolution {
    Found(i64),
    NotFound,
    /// Nunca adivinar: el llamador debe preguntar cuál de estas fichas usar.
    Ambiguous(Vec<i64>),
}

#[derive(Debug, Clone)]
pub struct PersonRecord {
    pub id: i64,
    pub canonical_name: String,
    pub relationship: Option<String>,
    pub notes: Option<String>,
    pub source: String,
    pub aliases: Vec<String>,
    pub fields: std::collections::BTreeMap<String, String>,
    pub linked_facts: Vec<serde_json::Value>,
    pub created_at: String,
    pub updated_at: String,
}

impl PersonRecord {
    pub fn to_json(&self) -> serde_json::Value {
        let aliases: Vec<serde_json::Value> = self
            .aliases
            .iter()
            .map(|a| serde_json::Value::String(a.clone()))
            .collect();
        let fields: serde_json::Map<String, serde_json::Value> = self
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
            .collect();
        serde_json::json!({
            "id": self.id,
            "name": self.canonical_name,
            "canonical_name": self.canonical_name,
            "relationship": self.relationship,
            "notes": self.notes,
            "source": self.source,
            "aliases": aliases,
            "fields": fields,
            "linked_facts": self.linked_facts,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        })
    }
}

impl TenantDB {
    fn load_person_record(&self, id: i64) -> Result<Option<PersonRecord>> {
        let row: Option<PersonRow> = self
            .connection
            .query_row(
                "SELECT canonical_name, relationship, notes, source,
                        COALESCE(created_at, ''), COALESCE(updated_at, '')
                 FROM persons WHERE id = ?1",
                [id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .ok();
        let Some((name, relationship, notes, source, created_at, updated_at)) = row else {
            return Ok(None);
        };

        let mut alias_stmt = self
            .connection
            .prepare("SELECT alias FROM person_aliases WHERE person_id = ?1 ORDER BY alias ASC")?;
        let aliases: Vec<String> = alias_stmt
            .query_map([id], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        drop(alias_stmt);

        let mut field_stmt = self.connection.prepare(
            "SELECT field, value FROM person_fields WHERE person_id = ?1 ORDER BY field ASC",
        )?;
        let fields: std::collections::BTreeMap<String, String> = field_stmt
            .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(field_stmt);

        // Graceful: si una DB vieja no tiene la columna, seguimos sin hechos vinculados.
        let mut linked_facts = Vec::new();
        if let Ok(mut fact_stmt) = self.connection.prepare(
            "SELECT id, category, fact, source FROM personal_facts \
             WHERE person_id = ?1 ORDER BY id DESC LIMIT 20",
        ) {
            linked_facts = fact_stmt
                .query_map([id], |row| {
                    Ok(serde_json::json!({
                        "id": row.get::<_, i64>(0)?,
                        "category": row.get::<_, String>(1)?,
                        "fact": row.get::<_, String>(2)?,
                        "source": row.get::<_, String>(3)?,
                    }))
                })?
                .filter_map(|r| r.ok())
                .collect();
        }

        Ok(Some(PersonRecord {
            id,
            canonical_name: name,
            relationship,
            notes,
            source,
            aliases,
            fields,
            linked_facts,
            created_at,
            updated_at,
        }))
    }

    /// Resolución determinística: alias exacto → vínculo exacto → coincidencia
    /// parcial única. AnteMultiple matches devuelve `Ambiguous` para preguntar.
    pub fn resolve_person(&self, query: &str) -> Result<PersonResolution> {
        // Resolución explícita por id (usada por la API `/api/people/:id`).
        if let Some(raw_id) = query.trim().strip_prefix("id:") {
            if let Ok(id) = raw_id.trim().parse::<i64>() {
                let exists = self
                    .connection
                    .query_row("SELECT 1 FROM persons WHERE id = ?1", [id], |_| Ok(true))
                    .unwrap_or(false);
                return Ok(if exists {
                    PersonResolution::Found(id)
                } else {
                    PersonResolution::NotFound
                });
            }
        }

        let q = crate::whatsapp::normalize_alias_key(query);
        if q.is_empty() {
            return Ok(PersonResolution::NotFound);
        }

        let mut stmt = self.connection.prepare(
            "SELECT p.id, p.canonical_name, p.relationship, a.alias
             FROM persons p
             LEFT JOIN person_aliases a ON a.person_id = p.id
             ORDER BY p.id ASC",
        )?;
        let rows: Vec<(i64, String, Option<String>, Option<String>)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let mut entries: Vec<(i64, Vec<String>)> = Vec::new();
        for (id, name, relationship, alias) in rows {
            let mut keys = vec![crate::whatsapp::normalize_alias_key(&name)];
            if let Some(a) = alias.filter(|a| !a.trim().is_empty()) {
                keys.push(crate::whatsapp::normalize_alias_key(&a));
            }
            if let Some(rel) = relationship {
                for variant in relationship_variants(&rel) {
                    keys.push(crate::whatsapp::normalize_alias_key(&variant));
                }
            }
            match entries.iter().position(|(pid, _)| *pid == id) {
                Some(pos) => entries[pos].1.extend(keys),
                None => entries.push((id, keys)),
            }
        }

        let unique = |ids: Vec<i64>| -> PersonResolution {
            let mut ids = ids;
            ids.sort_unstable();
            ids.dedup();
            if ids.len() == 1 {
                PersonResolution::Found(ids[0])
            } else if ids.is_empty() {
                PersonResolution::NotFound
            } else {
                PersonResolution::Ambiguous(ids)
            }
        };

        let exact: Vec<i64> = entries
            .iter()
            .filter(|(_, keys)| keys.iter().any(|k| k == &q))
            .map(|(id, _)| *id)
            .collect();
        let exact = unique(exact);
        if exact != PersonResolution::NotFound {
            return Ok(exact);
        }

        if q.len() >= 3 {
            let partial: Vec<i64> = entries
                .iter()
                .filter(|(_, keys)| {
                    keys.iter()
                        .any(|k| k.contains(&q) || (!k.is_empty() && q.contains(k)))
                })
                .map(|(id, _)| *id)
                .collect();
            return Ok(unique(partial));
        }

        Ok(PersonResolution::NotFound)
    }

    pub fn get_person(&self, query: &str) -> Result<Option<PersonRecord>> {
        match self.resolve_person(query)? {
            PersonResolution::Found(id) => self.load_person_record(id),
            PersonResolution::NotFound | PersonResolution::Ambiguous(_) => Ok(None),
        }
    }

    pub fn get_person_by_id(&self, id: i64) -> Result<Option<PersonRecord>> {
        self.load_person_record(id)
    }

    pub fn list_people(&self) -> Result<Vec<PersonRecord>> {
        let mut stmt = self
            .connection
            .prepare("SELECT id FROM persons ORDER BY canonical_name ASC, id ASC")?;
        let ids: Vec<i64> = stmt
            .query_map([], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(person) = self.load_person_record(id)? {
                out.push(person);
            }
        }
        Ok(out)
    }

    /// Crea o fusiona una ficha. `merge_by` fuerza la resolución por
    /// alias/vínculo/nombre; sin él se intenta resolver por aliases, nombre y
    /// vínculo. Nunca fusiona dos personas distintas de forma silenciosa.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_person(
        &self,
        name: &str,
        relationship: Option<&str>,
        aliases: &[String],
        fields: &serde_json::Value,
        notes: Option<&str>,
        merge_by: Option<&str>,
        source: &str,
    ) -> Result<PersonRecord> {
        let clean_name = name.trim().to_string();
        let clean_relationship = relationship
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_start_matches("mi ").trim().to_lowercase());
        let clean_notes = notes.map(str::trim).filter(|s| !s.is_empty());
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };

        let merge_hint = merge_by
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                aliases
                    .iter()
                    .find(|a| !a.trim().is_empty())
                    .map(|a| a.trim())
            })
            .or_else(|| (!clean_name.is_empty()).then_some(clean_name.as_str()))
            .or(clean_relationship.as_deref());

        let target = match merge_hint {
            Some(hint) => self.resolve_person(hint)?,
            None => PersonResolution::NotFound,
        };
        let id = match target {
            PersonResolution::Found(id) => id,
            PersonResolution::Ambiguous(ids) => {
                anyhow::bail!(
                    "Encontré {} fichas que coinciden (ids: {}). Decime cuál es la persona correcta antes de guardar.",
                    ids.len(),
                    ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
                )
            }
            PersonResolution::NotFound => {
                if clean_name.is_empty() && clean_relationship.is_none() {
                    anyhow::bail!(
                        "Indicá un nombre o un vínculo para crear la ficha de la persona."
                    );
                }
                let stored_name = if clean_name.is_empty() {
                    clean_relationship
                        .clone()
                        .unwrap_or_else(|| "Sin nombre".to_string())
                } else {
                    clean_name.clone()
                };
                self.connection.execute(
                    "INSERT INTO persons (canonical_name, relationship, notes, source) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![stored_name, clean_relationship, clean_notes, src],
                )?;
                self.connection.last_insert_rowid()
            }
        };

        // Actualización conservativa: solo sobrescribe lo que llegó con valor.
        if !clean_name.is_empty() || clean_relationship.is_some() || clean_notes.is_some() {
            let current: Option<(String, Option<String>, Option<String>, String)> = self
                .connection
                .query_row(
                    "SELECT canonical_name, relationship, notes, source FROM persons WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .ok();
            if let Some((old_name, old_rel, old_notes, old_source)) = current {
                let next_name = if clean_name.is_empty() {
                    old_name
                } else {
                    clean_name.clone()
                };
                let next_rel = clean_relationship.clone().or(old_rel);
                let next_notes = clean_notes.map(str::to_string).or(old_notes);
                // No degradar una ficha real a "migrated" al reimportar.
                let next_source = if src == "migrated" && old_source == "chat" {
                    old_source
                } else {
                    src.to_string()
                };
                self.connection.execute(
                    "UPDATE persons SET canonical_name = ?1, relationship = ?2, notes = ?3, \
                     source = ?4, updated_at = CURRENT_TIMESTAMP WHERE id = ?5",
                    rusqlite::params![next_name, next_rel, next_notes, next_source, id],
                )?;
            }
        }

        let mut alias_values: Vec<String> = aliases
            .iter()
            .map(|a| crate::whatsapp::normalize_alias_key(a))
            .filter(|a| !a.is_empty())
            .collect();
        alias_values.push(crate::whatsapp::normalize_alias_key(&clean_name));
        if let Some(rel) = &clean_relationship {
            for variant in relationship_variants(rel) {
                alias_values.push(crate::whatsapp::normalize_alias_key(&variant));
            }
        }
        alias_values.sort();
        alias_values.dedup();
        for alias in alias_values {
            self.connection.execute(
                "INSERT OR IGNORE INTO person_aliases (person_id, alias) VALUES (?1, ?2)",
                rusqlite::params![id, alias],
            )?;
        }

        if let Some(object) = fields.as_object() {
            for (field, value) in object {
                let text = json_value_to_text(value);
                if !text.is_empty() {
                    self.set_person_field_by_id(id, field, &text, src)?;
                }
            }
        }

        let _ = self.record_sync_log(
            "persons",
            &id.to_string(),
            if target == PersonResolution::NotFound {
                "INSERT"
            } else {
                "UPDATE"
            },
            Some(
                &serde_json::json!({ "name": clean_name, "relationship": clean_relationship })
                    .to_string(),
            ),
        );

        self.load_person_record(id)?
            .ok_or_else(|| anyhow::anyhow!("No se pudo cargar la ficha de persona creada"))
    }

    fn set_person_field_by_id(
        &self,
        id: i64,
        field: &str,
        value: &str,
        source: &str,
    ) -> Result<()> {
        let clean_field = field.trim().to_lowercase().replace(' ', "_");
        if clean_field.is_empty() {
            anyhow::bail!("El campo a guardar no puede estar vacío.");
        }
        let clean_value = value.trim();
        let stored_value = match clean_field.as_str() {
            "birthday" | "cumple" | "cumpleanos" => {
                normalize_birthday(clean_value).unwrap_or_else(|| clean_value.to_string())
            }
            "phone" | "telefono" | "whatsapp" => {
                normalize_phone_e164(clean_value).unwrap_or_else(|| clean_value.to_string())
            }
            _ => clean_value.to_string(),
        };
        let src = if source.trim().is_empty() {
            "chat"
        } else {
            source.trim()
        };
        self.connection.execute(
            "INSERT INTO person_fields (person_id, field, value, confidence, source, created_at)
             VALUES (?1, ?2, ?3, 1.0, ?4, CURRENT_TIMESTAMP)
             ON CONFLICT(person_id, field) DO UPDATE SET
                 value = excluded.value,
                 confidence = 1.0,
                 source = excluded.source,
                 created_at = CURRENT_TIMESTAMP",
            rusqlite::params![id, clean_field, stored_value, src],
        )?;
        Ok(())
    }

    /// Actualiza un campo tipado sin duplicar notas en `personal_facts`.
    pub fn set_person_field(
        &self,
        alias: &str,
        field: &str,
        value: &str,
        source: &str,
    ) -> Result<Option<PersonRecord>> {
        let id = match self.resolve_person(alias)? {
            PersonResolution::Found(id) => id,
            PersonResolution::NotFound => return Ok(None),
            PersonResolution::Ambiguous(ids) => anyhow::bail!(
                "Hay varias personas que coinciden con '{}' (ids: {}). Decime cuál usar antes de guardar el campo.",
                alias,
                ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
            ),
        };
        self.set_person_field_by_id(id, field, value, source)?;
        self.load_person_record(id)
    }

    /// Asocia una nota existente de `personal_facts` a una ficha sin borrarla.
    pub fn link_person_fact(&self, alias: &str, fact_id: i64) -> Result<Option<PersonRecord>> {
        let id = match self.resolve_person(alias)? {
            PersonResolution::Found(id) => id,
            PersonResolution::NotFound => {
                // El alias proviene de la nota: crear ficha mínima en lugar de adivinar.
                self.upsert_person(alias, None, &[], &serde_json::json!({}), None, None, "chat")?
                    .id
            }
            PersonResolution::Ambiguous(ids) => anyhow::bail!(
                "Hay varias personas que coinciden con '{}' (ids: {}). Decime cuál usar antes de vincular la nota.",
                alias,
                ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
            ),
        };
        let exists: bool = self
            .connection
            .query_row(
                "SELECT 1 FROM personal_facts WHERE id = ?1",
                [fact_id],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if !exists {
            anyhow::bail!("No existe una nota con id #{}.", fact_id);
        }
        self.connection.execute(
            "UPDATE personal_facts SET person_id = ?1 WHERE id = ?2",
            rusqlite::params![id, fact_id],
        )?;
        self.load_person_record(id)
    }

    /// Borrado explícito de la ficha; las notas originales sobreviven sin vínculo.
    pub fn delete_person(&self, query: &str) -> Result<bool> {
        let id = match self.resolve_person(query)? {
            PersonResolution::Found(id) => id,
            PersonResolution::NotFound | PersonResolution::Ambiguous(_) => return Ok(false),
        };
        self.connection.execute(
            "UPDATE personal_facts SET person_id = NULL WHERE person_id = ?1",
            [id],
        )?;
        self.connection
            .execute("DELETE FROM person_aliases WHERE person_id = ?1", [id])?;
        self.connection
            .execute("DELETE FROM person_fields WHERE person_id = ?1", [id])?;
        self.connection
            .execute("DELETE FROM persons WHERE id = ?1", [id])?;
        let _ = self.record_sync_log("persons", &id.to_string(), "DELETE", None);
        Ok(true)
    }

    /// Bloque determinístico inyectado ANTES del top-8 léxico de notas.
    pub fn build_people_directory_block(&self, query: &str) -> Result<String> {
        let lower = fold_spanish_lowercase(query);
        let wants_people = [
            "mi hija",
            "mi hijo",
            "mi pareja",
            "mi mama",
            "mi mamá",
            "mi madre",
            "mi papa",
            "mi papá",
            "mi padre",
            "cumple de",
            "cumpleaños de",
            "fecha de nacimiento",
            "nacimiento de",
            "telefono de",
            "teléfono de",
            "directorio",
            "personas",
            "ficha de",
            "quien es",
            "quién es",
        ]
        .iter()
        .any(|kw| lower.contains(kw));
        if !wants_people {
            return Ok(String::new());
        }

        let people = self.list_people()?;
        if people.is_empty() {
            return Ok(String::new());
        }

        let relationship = extract_relationship(query);
        let mut selected: Vec<PersonRecord> = if let Some(rel) = &relationship {
            let filtered: Vec<PersonRecord> = people
                .iter()
                .filter(|p| {
                    p.relationship
                        .as_deref()
                        .map(|r| fold_spanish_lowercase(r).eq(rel.as_str()))
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            if filtered.is_empty() {
                people
            } else {
                filtered
            }
        } else {
            people
        };
        selected.truncate(20);

        let mut block = String::from("\n[DIRECTORIO DE PERSONAS]\n");
        for person in &selected {
            let rel = person
                .relationship
                .as_deref()
                .map(|r| {
                    if fold_spanish_lowercase(r).starts_with("mi ") {
                        r.to_string()
                    } else {
                        format!("mi {}", r)
                    }
                })
                .unwrap_or_else(|| "sin vínculo".to_string());
            let birthday = person
                .fields
                .get("birthday")
                .cloned()
                .unwrap_or_else(|| "?".to_string());
            let phone = person
                .fields
                .get("phone")
                .cloned()
                .unwrap_or_else(|| "?".to_string());
            let aliases = if person.aliases.is_empty() {
                person.canonical_name.clone()
            } else {
                person
                    .aliases
                    .iter()
                    .take(8)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            block.push_str(&format!(
                "- {} | vínculo: {} | cumple: {} | tel: {} | alias: {}\n",
                person.canonical_name, rel, birthday, phone, aliases
            ));
        }
        Ok(block)
    }

    /// Backfill no destructivo: aliases de WhatsApp + notas de familia → fichas.
    /// Las filas originales NEVER se borran; las nuevas se marcan `source='migrated'`.
    pub fn backfill_people_from_existing_data(&self) -> Result<usize> {
        self.backfill_people_from_existing_data_with_force(false)
    }

    pub fn backfill_people_from_existing_data_with_force(&self, force: bool) -> Result<usize> {
        if !force && self.get_kv(PEOPLE_BACKFILL_MARKER_KEY)?.as_deref() == Some("1") {
            return Ok(0);
        }

        let mut migrated = 0usize;

        // 1) wa_contact_aliases (KV): alias → JID/teléfono + nota libre.
        if let Some(raw) = self.get_kv(WA_CONTACT_ALIASES_KEY)? {
            if let Ok(serde_json::Value::Array(entries)) =
                serde_json::from_str::<serde_json::Value>(&raw)
            {
                for entry in entries {
                    let alias = entry
                        .get("alias")
                        .and_then(json_value_to_text_opt)
                        .unwrap_or_default();
                    let target = entry
                        .get("target")
                        .and_then(json_value_to_text_opt)
                        .unwrap_or_default();
                    let note = entry
                        .get("note")
                        .and_then(json_value_to_text_opt)
                        .unwrap_or_default();
                    if alias.is_empty() && target.is_empty() {
                        continue;
                    }
                    let name = if alias.is_empty() {
                        note.clone()
                    } else {
                        alias.clone()
                    };
                    if name.is_empty() {
                        continue;
                    }
                    let relationship =
                        extract_relationship(&note).or_else(|| extract_relationship(&alias));
                    let mut aliases: Vec<String> = Vec::new();
                    aliases.push(alias.clone());
                    if !note.is_empty()
                        && note.chars().count() <= 40
                        && !note.chars().any(|c| c.is_ascii_digit())
                        && relationship.is_none()
                    {
                        aliases.push(note.clone());
                    }
                    let mut fields = serde_json::Map::new();
                    if let Some(phone) = normalize_phone_e164(&target) {
                        fields.insert("phone".to_string(), serde_json::Value::String(phone));
                    }
                    let record = self.upsert_person(
                        &name,
                        relationship.as_deref(),
                        &aliases,
                        &serde_json::Value::Object(fields),
                        None,
                        Some(&alias),
                        "migrated",
                    )?;
                    if record.source == "migrated" || record.id > 0 {
                        migrated += 1;
                    }
                }
            }
        }

        // 2) personal_facts: categoría 'familia' o texto con vínculo conocido.
        let mut stmt = self.connection.prepare(
            "SELECT id, category, fact FROM personal_facts WHERE person_id IS NULL ORDER BY id ASC",
        )?;
        let facts: Vec<(i64, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        for (fact_id, category, fact_text) in facts {
            let relationship = extract_relationship(&fact_text);
            if !category.eq_ignore_ascii_case("familia") && relationship.is_none() {
                continue;
            }
            let name = extract_name_from_fact(&fact_text).or_else(|| relationship.clone());
            let Some(name) = name else { continue };
            let mut fields = serde_json::Map::new();
            if let Some(phone) = extract_phone_from_text(&fact_text) {
                fields.insert("phone".to_string(), serde_json::Value::String(phone));
            }
            if let Some(birthday) = extract_birthday_from_text(&fact_text) {
                fields.insert("birthday".to_string(), serde_json::Value::String(birthday));
            }
            let aliases: Vec<String> = relationship
                .as_ref()
                .map(|r| relationship_variants(r))
                .unwrap_or_default();
            let name_hint = name.clone();
            let record = self.upsert_person(
                &name,
                relationship.as_deref(),
                &aliases,
                &serde_json::Value::Object(fields),
                None,
                Some(&name_hint),
                "migrated",
            )?;
            self.connection.execute(
                "UPDATE personal_facts SET person_id = ?1 WHERE id = ?2",
                rusqlite::params![record.id, fact_id],
            )?;
            migrated += 1;
        }

        // Escritura directa: el marker es interno y NO debe ensuciar
        // `sync_log` (los tests de replicación esperan solo escrituras de
        // dominio explícitas).
        self.connection.execute(
            "INSERT OR REPLACE INTO kv_store (key, value, updated_at) VALUES (?1, '1', CURRENT_TIMESTAMP)",
            [PEOPLE_BACKFILL_MARKER_KEY],
        )?;
        Ok(migrated)
    }
}
