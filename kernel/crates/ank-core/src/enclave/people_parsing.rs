use super::personal_memory::fold_spanish_lowercase;

/// Vínculos conocidos, ordenados de más específico a más genérico para que
/// "mi hija" gane sobre "hija" al extraer relaciones de texto libre.
pub(super) const PERSON_RELATIONSHIP_HINTS: &[&str] = &[
    "mi hija",
    "mi hijo",
    "mi pareja",
    "mi esposa",
    "mi esposo",
    "mi marido",
    "mi mamá",
    "mi mama",
    "mi madre",
    "mi papá",
    "mi papa",
    "mi padre",
    "mi abuela",
    "mi abuelo",
    "mi hermana",
    "mi hermano",
    "mi amiga",
    "mi amigo",
    "hija",
    "hijo",
    "pareja",
    "esposa",
    "esposo",
    "marido",
    "madre",
    "mama",
    "padre",
    "papa",
    "abuela",
    "abuelo",
    "hermana",
    "hermano",
    "amiga",
    "amigo",
    "sobrina",
    "sobrino",
    "prima",
    "primo",
    "novia",
    "novio",
];

pub(super) fn json_value_to_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

pub(super) fn relationship_variants(relationship: &str) -> Vec<String> {
    let clean = relationship
        .trim()
        .trim_start_matches("mi ")
        .trim()
        .to_lowercase();
    if clean.is_empty() {
        return Vec::new();
    }
    let mut out = vec![clean.clone(), format!("mi {}", clean)];
    if let Some(short) = clean.strip_prefix("mi ") {
        out.push(short.to_string());
    }
    out.sort();
    out.dedup();
    out
}

/// Extrae un vínculo conocido de texto libre. Devuelve la forma canónica
/// (`hija`, `madre`, `pareja`, ...) y registra `mi <vínculo>` como alias.
pub(super) fn extract_relationship(text: &str) -> Option<String> {
    let lower = fold_spanish_lowercase(text);
    for hint in PERSON_RELATIONSHIP_HINTS {
        if lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == *hint)
        {
            return Some(hint.trim_start_matches("mi ").to_string());
        }
    }
    None
}

fn month_number(raw: &str) -> Option<u32> {
    let folded = fold_spanish_lowercase(raw);
    let trimmed = folded.trim().trim_end_matches('.');
    let month = match trimmed {
        "ene" | "enero" => 1,
        "feb" | "febrero" => 2,
        "mar" | "marzo" => 3,
        "abr" | "abril" => 4,
        "may" | "mayo" => 5,
        "jun" | "junio" => 6,
        "jul" | "julio" => 7,
        "ago" | "agosto" => 8,
        "sep" | "sept" | "septiembre" => 9,
        "oct" | "octubre" => 10,
        "nov" | "noviembre" => 11,
        "dic" | "diciembre" => 12,
        _ => trimmed.parse::<u32>().ok()?,
    };
    (1..=12).contains(&month).then_some(month)
}

/// `birthday` canónico: `YYYY-MM-DD` con año, `--MM-DD` sin año.
pub fn normalize_birthday(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return None;
    }

    // Idempotencia: el valor ya puede venir canónico (backfill lo extrae y
    // `set_person_field_by_id()` lo normaliza otra vez). Sin este guard,
    // `--MM-DD` se reinterpreta como día/mes y `--03-05` se invertiría a
    // `--05-03`.
    if let Some(rest) = trimmed.strip_prefix("--") {
        let parts: Vec<&str> = rest.split('-').collect();
        if parts.len() == 2 {
            let month = parts[0].parse::<u32>().ok();
            let day = parts[1].parse::<u32>().ok();
            if matches!((month, day), (Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d))
            {
                return Some(trimmed.to_string());
            }
        }
    }
    if trimmed.len() == 10
        && trimmed.chars().nth(4) == Some('-')
        && trimmed.chars().nth(7) == Some('-')
    {
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() == 3 && parts[0].len() == 4 {
            let year = parts[0].parse::<u32>().ok();
            let month = parts[1].parse::<u32>().ok();
            let day = parts[2].parse::<u32>().ok();
            if matches!((year, month, day), (Some(y), Some(m), Some(d)) if (1900..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d))
            {
                return Some(trimmed.to_string());
            }
        }
    }

    // "5 de marzo" / "marzo 5" / "5 marzo"
    let words: Vec<&str> = trimmed
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == 'º' || c == '°'))
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() == 2 || words.len() == 3 {
        let day_word = words.iter().find(|w| w.chars().all(|c| c.is_ascii_digit()));
        if let Some(day) = day_word {
            if let Some(month) = words
                .iter()
                .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
                .find_map(|w| month_number(w))
            {
                if let Ok(day) = day.parse::<u32>() {
                    if (1..=31).contains(&day) {
                        return Some(format!("--{:02}-{:02}", month, day));
                    }
                }
            }
        }
    }

    let parts: Vec<&str> = trimmed
        .split(['/', '-', '.'])
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() == 2 {
        let day = parts[0].parse::<u32>().ok()?;
        let month = month_number(parts[1])?;
        if !(1..=31).contains(&day) {
            return None;
        }
        return Some(format!("--{:02}-{:02}", month, day));
    }
    if parts.len() == 3 {
        if parts[0].len() == 4 {
            let year = parts[0].parse::<u32>().ok()?;
            let month = month_number(parts[1])?;
            let day = parts[2].parse::<u32>().ok()?;
            if !(1..=31).contains(&day) || !(1900..=2100).contains(&year) {
                return None;
            }
            return Some(format!("{:04}-{:02}-{:02}", year, month, day));
        }
        if parts[2].len() == 4 {
            let day = parts[0].parse::<u32>().ok()?;
            let month = month_number(parts[1])?;
            let year = parts[2].parse::<u32>().ok()?;
            if !(1..=31).contains(&day) || !(1900..=2100).contains(&year) {
                return None;
            }
            return Some(format!("{:04}-{:02}-{:02}", year, month, day));
        }
    }
    None
}

/// Normaliza teléfonos a E.164 simple (`+` + dígitos), reutilizando la
/// filosofía de `whatsapp::save_contact_alias` (dígitos con código de país).
pub fn normalize_phone_e164(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_jid = trimmed.split('@').next().unwrap_or(trimmed);
    let digits: String = without_jid.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = digits.strip_prefix("00").unwrap_or(&digits);
    if digits.len() < 7 {
        return None;
    }
    Some(format!("+{}", digits))
}

pub(super) fn extract_phone_from_text(text: &str) -> Option<String> {
    // Los teléfonos en texto libre suelen venir separados por espacios,
    // guiones o paréntesis ("+54 9 11 1234-5678"). Acumulamos grupos de
    // dígitos mientras el separador tenga otro dígito adelante; así no
    // confundimos una fecha "5/3" con un teléfono ('/' no es separador).
    fn is_phone_separator(c: char) -> bool {
        matches!(c, ' ' | '\t' | '-' | '.' | '(' | ')' | '+')
    }

    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() && chars[i] != '+' {
            i += 1;
            continue;
        }

        let start = i;
        let mut digits = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                digits.push(c);
                i += 1;
            } else if is_phone_separator(c) {
                let mut j = i + 1;
                while j < chars.len() && is_phone_separator(chars[j]) {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        if digits.len() >= 7 {
            if let Some(phone) = normalize_phone_e164(&digits) {
                return Some(phone);
            }
        }
        if i == start {
            i += 1;
        }
    }
    None
}

pub(super) fn extract_birthday_from_text(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    for (idx, ch) in chars.iter().enumerate() {
        if *ch != '/' && *ch != '-' {
            continue;
        }
        let mut left = idx;
        while left > 0 && chars[left - 1].is_ascii_digit() {
            left -= 1;
        }
        let mut right = idx + 1;
        while right < chars.len() && chars[right].is_ascii_digit() {
            right += 1;
        }
        if left < idx && right > idx + 1 {
            let candidate: String = chars[left..right].iter().collect();
            if let Some(birthday) = normalize_birthday(&candidate) {
                return Some(birthday);
            }
        }
    }
    // "nació el 5 de marzo" / "cumple el 5 de marzo"
    let folded = fold_spanish_lowercase(text);
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for i in 0..words.len() {
        if words[i].chars().all(|c| c.is_ascii_digit()) {
            let mut candidate = words[i].to_string();
            if i + 2 < words.len() && words[i + 1] == "de" {
                candidate.push(' ');
                candidate.push_str(words[i + 2]);
            }
            if let Some(birthday) = normalize_birthday(&candidate) {
                return Some(birthday);
            }
        }
    }
    None
}

/// Expuesto para que `manage_whatsapp(save_contact)` pueda derivar el vínculo
/// de la nota del contacto y reflejarlo también en el directorio de personas.
pub fn extract_person_relationship(text: &str) -> Option<String> {
    extract_relationship(text)
}

pub(super) fn extract_name_from_fact(fact: &str) -> Option<String> {
    fn clean(word: &str) -> Option<String> {
        let w = word
            .trim()
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string();
        let skip = [
            "cumple",
            "cumpleaños",
            "cumpleanos",
            "fecha",
            "nacimiento",
            "nacio",
            "teléfono",
            "telefono",
            "mi",
            "la",
            "el",
            "de",
            "del",
            "es",
            "se",
            "llama",
            "son",
            "sus",
            "su",
            "y",
            "en",
        ];
        if w.len() >= 2
            && w.chars().next()?.is_alphabetic()
            && !skip.contains(&fold_spanish_lowercase(&w).as_str())
        {
            Some(w)
        } else {
            None
        }
    }

    let lower = fold_spanish_lowercase(fact);
    for marker in [
        "se llama ",
        "llamada ",
        "cumple de ",
        "nacimiento de ",
        "teléfono de ",
        "telefono de ",
    ] {
        if let Some(pos) = lower.find(marker) {
            let tail = &lower[pos + marker.len()..];
            if let Some(word) = tail
                .split(|c: char| !c.is_alphanumeric())
                .find(|w| !w.is_empty())
            {
                if let Some(name) = clean(word) {
                    return Some(name);
                }
            }
        }
    }

    fact.split(|c: char| !c.is_alphanumeric())
        .filter_map(clean)
        .find(|w| w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
}

pub(super) fn json_value_to_text_opt(value: &serde_json::Value) -> Option<String> {
    let text = json_value_to_text(value);
    (!text.is_empty()).then_some(text)
}
