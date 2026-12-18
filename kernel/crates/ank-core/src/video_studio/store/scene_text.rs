/// Strips LLM wrapper instructions ("Video promocional vertical...", "Tono moderno...", "Generá recursos, exportá el MP4...")
/// so TTS never reads meta-instructions out loud when falling back to deterministic chunking.
pub fn strip_video_command_boilerplate(raw: &str) -> String {
    let mut cleaned_sentences = Vec::new();
    for piece in raw.split('\n') {
        let trimmed = piece.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Cut trailing production instructions if they appear inline.
        let lower = trimmed.to_lowercase();
        let cut_markers = [
            "generá recursos",
            "genera recursos",
            "generá todo",
            "genera todo",
            "después generá",
            "despues genera",
            "exportá el mp4",
            "exporta el mp4",
            "exportalo a mp4",
            "mostrame la tarjeta",
            "pasame el reproductor",
            "tono moderno",
            "tono ",
        ];
        let mut end_idx = trimmed.len();
        for marker in cut_markers {
            if let Some(pos) = lower.find(marker) {
                // Only cut if preceded by sentence boundary, comma, or start of line
                let prefix = trimmed[..pos].trim_end();
                if prefix.is_empty()
                    || prefix.ends_with('.')
                    || prefix.ends_with(',')
                    || prefix.ends_with(';')
                {
                    end_idx = end_idx.min(pos);
                }
            }
        }
        let head = trimmed[..end_idx]
            .trim()
            .trim_end_matches(&['.', ',', ';', ' '][..]);
        if !head.is_empty() {
            cleaned_sentences.push(head.to_string());
        }
    }
    let joined = cleaned_sentences.join(". ");
    // Strip leading "Video promocional vertical de Aegis OS: ..." prefix while preserving the description after ":"
    let j_lower = joined.to_lowercase();
    for lead in [
        "video promocional vertical de ",
        "video promocional de ",
        "creame un proyecto nuevo ",
        "creame un video ",
        "crea un proyecto nuevo ",
    ] {
        if j_lower.starts_with(lead) {
            if let Some(colon) = joined.find(':') {
                let after = joined[colon + 1..].trim();
                if after.len() >= 12 {
                    return after.to_string();
                }
            }
        }
    }
    joined
}

pub(super) fn find_numbered_scene_markers(text: &str) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut markers = Vec::new();
    for i in 0..chars.len() {
        let (byte_pos, ch) = chars[i];
        if !('1'..='9').contains(&ch) {
            continue;
        }
        let prev_ok = if i == 0 {
            true
        } else {
            let prev = chars[i - 1].1;
            prev.is_whitespace() || matches!(prev, ':' | ';' | ',' | '(' | '-' | '\n')
        };
        if !prev_ok || i + 2 >= chars.len() {
            continue;
        }
        let sep = chars[i + 1].1;
        let after = chars[i + 2].1;
        if (sep == ')' || sep == '.') && after.is_whitespace() {
            markers.push((byte_pos, chars[i + 2].0 + after.len_utf8()));
        }
    }
    markers
}

pub(super) fn split_scene_list_items(inner: &str) -> Vec<String> {
    let mut parts: Vec<String> = inner
        .split(&[',', ';', '\n'][..])
        .map(|s| s.trim())
        .map(|s| {
            let lower = s.to_lowercase();
            if lower.starts_with("y ") || lower.starts_with("e ") {
                s[2..].trim()
            } else {
                s
            }
        })
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    if (2..=3).contains(&parts.len()) {
        if let Some(last) = parts.pop() {
            let lower_last = last.to_lowercase();
            if let Some(y_pos) = lower_last.rfind(" y ") {
                let left = last[..y_pos].trim().to_string();
                let right = last[y_pos + 3..].trim().to_string();
                let r_lower = right.to_lowercase();
                let looks_like_closing_scene = parts.len() == 2
                    || r_lower.contains("cta")
                    || r_lower.contains("cierre")
                    || r_lower.contains("final")
                    || r_lower.contains("prob");
                if !left.is_empty() && !right.is_empty() && looks_like_closing_scene {
                    parts.push(left);
                    parts.push(right);
                } else {
                    parts.push(last);
                }
            } else {
                parts.push(last);
            }
        }
    }
    parts
}

pub(super) fn extract_brand_hint(raw: &str) -> String {
    if raw.to_lowercase().contains("aegis") {
        "Aegis".to_string()
    } else {
        "tu plataforma".to_string()
    }
}

pub(super) fn strip_scene_prefix_label(raw: &str) -> (&'static str, String) {
    let mut s = raw
        .trim()
        .trim_matches(&['(', ')', '.', ',', ';'][..])
        .trim()
        .to_string();
    let lower = s.to_lowercase();
    let mut kind = "body";
    if lower.starts_with("hook") || lower.starts_with("gancho") {
        kind = "hook";
    } else if lower.starts_with("cta")
        || lower.starts_with("cierre")
        || lower.starts_with("llamado")
    {
        kind = "cta";
    }

    for prefix in [
        "hook (0-3s) sobre ",
        "hook 0-3s sobre ",
        "hook (0-3s):",
        "hook 0-3s:",
        "hook 0-3s ",
        "hook:",
        "hook -",
        "hook sobre ",
        "hook ",
        "gancho:",
        "cta final:",
        "cta final",
        "cta:",
        "cta ",
        "cierre / cta:",
        "cierre:",
    ] {
        let cur_low = s.to_lowercase();
        if cur_low.starts_with(prefix) {
            s = s[prefix.len()..].trim().to_string();
            break;
        }
    }
    (kind, s)
}

pub(crate) fn estimate_speech_secs(text: &str) -> f64 {
    let words = text.split_whitespace().count().max(1);
    let est = (words as f64 / 2.4) + 0.8;
    est.clamp(3.0, 14.0)
}

pub(crate) fn shorten_overlay(text: &str, max_chars: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        return clean
            .trim_end_matches(&['.', ',', ';', ':'][..])
            .to_string();
    }
    let mut acc = String::new();
    for (word_count, w) in clean.split_whitespace().enumerate() {
        let next_len = if acc.is_empty() {
            w.chars().count()
        } else {
            acc.chars().count() + 1 + w.chars().count()
        };
        if next_len > max_chars && !acc.is_empty() {
            break;
        }
        if word_count >= 7 {
            break;
        }
        if !acc.is_empty() {
            acc.push(' ');
        }
        acc.push_str(w);
    }
    acc.trim_end_matches(&['.', ',', ';', ':', '-', '—'][..])
        .to_string()
}

pub(super) fn chunk_narration_paragraphs(body: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let sentences: Vec<&str> = trimmed
            .split_inclusive(&['.', '!', '?', ';'][..])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if sentences.is_empty() {
            chunks.push(trimmed.to_string());
            continue;
        }
        // When a single paragraph has 2+ sentences, keep each sentence as a punchy scene unless very short.
        if sentences.len() >= 2
            && chunks.is_empty()
            && body.lines().filter(|l| !l.trim().is_empty()).count() == 1
        {
            for sent in sentences {
                chunks.push(sent.to_string());
            }
            continue;
        }
        let mut current = String::new();
        for sent in sentences {
            let next_words = current.split_whitespace().count() + sent.split_whitespace().count();
            if !current.is_empty() && next_words > 26 {
                chunks.push(current.trim().to_string());
                current = sent.to_string();
            } else {
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(sent);
            }
        }
        if !current.trim().is_empty() {
            chunks.push(current.trim().to_string());
        }
    }
    chunks
}

pub(crate) fn extract_stock_keywords(text: &str, fallback_title: &str) -> String {
    let stop = [
        "para", "como", "cómo", "pero", "este", "esta", "esto", "sobre", "entre", "todos", "todas",
        "desde", "porque", "cuando", "donde", "tiene", "hacer", "puede", "puedes", "solo", "más",
        "with", "that", "this", "from", "your", "about", "what",
    ];
    let combined = format!("{} {}", text, fallback_title);
    let mut words: Vec<String> = Vec::new();
    for tok in combined.split(|c: char| !c.is_alphanumeric()) {
        let lower = tok.to_lowercase();
        if lower.len() >= 4 && !stop.contains(&lower.as_str()) && !words.contains(&lower) {
            words.push(lower);
            if words.len() >= 3 {
                break;
            }
        }
    }
    if words.is_empty() {
        "technology workspace abstract".to_string()
    } else {
        words.join(" ")
    }
}
