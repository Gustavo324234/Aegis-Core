use super::*;

pub fn normalize_alias_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.trim().to_lowercase().chars() {
        let folded = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            _ => ch,
        };
        if folded.is_ascii_alphanumeric() || folded == '+' {
            out.push(folded);
            prev_space = false;
        } else if (folded.is_whitespace() || folded == '_' || folded == '-') && !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

pub fn list_contact_aliases(db: &TenantDB) -> Vec<WhatsAppContactAlias> {
    db.get_kv(KV_CONTACT_ALIASES)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<WhatsAppContactAlias>>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_contact_alias(
    db: &TenantDB,
    alias: &str,
    target: &str,
    note: Option<&str>,
) -> Result<WhatsAppContactAlias> {
    let clean_alias = alias.trim();
    let raw_target = target.trim();
    if clean_alias.is_empty() {
        return Err(anyhow!(
            "Indicá un nombre o apodo (alias) para guardar el contacto."
        ));
    }
    if raw_target.is_empty() {
        return Err(anyhow!("Indicá el número de teléfono o JID del contacto."));
    }

    let normalized_target = if raw_target.contains('@') {
        raw_target.to_string()
    } else {
        let digits: String = raw_target.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() >= 7 {
            format!("+{}", digits)
        } else {
            return Err(anyhow!(
                "El destino '{}' no parece un número de teléfono válido con código de país.",
                raw_target
            ));
        }
    };

    let clean_note = note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let key = normalize_alias_key(clean_alias);
    let mut list = list_contact_aliases(db);
    let entry = WhatsAppContactAlias {
        alias: clean_alias.to_string(),
        target: normalized_target,
        note: clean_note,
        updated_at_epoch: now_epoch(),
    };

    if let Some(pos) = list
        .iter()
        .position(|c| normalize_alias_key(&c.alias) == key)
    {
        list[pos] = entry.clone();
    } else {
        list.push(entry.clone());
    }
    if list.len() > 200 {
        list.sort_by_key(|a| std::cmp::Reverse(a.updated_at_epoch));
        list.truncate(200);
    }

    db.set_kv(KV_CONTACT_ALIASES, &serde_json::to_string(&list)?)?;
    Ok(entry)
}

pub fn resolve_contact_alias(db: &TenantDB, query: &str) -> Option<WhatsAppContactAlias> {
    let q = normalize_alias_key(query);
    if q.is_empty() {
        return None;
    }
    let list = list_contact_aliases(db);
    if let Some(exact) = list.iter().find(|c| normalize_alias_key(&c.alias) == q) {
        return Some(exact.clone());
    }
    if let Some(note_exact) = list.iter().find(|c| {
        c.note
            .as_deref()
            .map(normalize_alias_key)
            .map(|n| !n.is_empty() && n == q)
            .unwrap_or(false)
    }) {
        return Some(note_exact.clone());
    }
    if q.len() >= 3 {
        let partial: Vec<&WhatsAppContactAlias> = list
            .iter()
            .filter(|c| {
                let a = normalize_alias_key(&c.alias);
                let n = c
                    .note
                    .as_deref()
                    .map(normalize_alias_key)
                    .unwrap_or_default();
                a.contains(&q) || q.contains(&a) || (!n.is_empty() && n.contains(&q))
            })
            .collect();
        if partial.len() == 1 {
            return Some(partial[0].clone());
        }
    }
    None
}
