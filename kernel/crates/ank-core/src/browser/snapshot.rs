use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_SNAPSHOT_CHARS: usize = 4000;
pub const MAX_SNAPSHOT_BYTES: usize = 8192;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteractiveRef {
    pub ref_id: usize,
    pub role: String,
    pub label: String,
    pub value: String,
    pub selector: String,
    pub is_submit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageSnapshot {
    pub url: String,
    pub title: String,
    pub status: String, // "Ready" | "WaitingUserTakeover"
    pub refs: Vec<InteractiveRef>,
    pub visible_text: String,
}

/// JS snippet executed via `Runtime.evaluate` (read-only) to extract visible interactive
/// elements and clean body text without raw HTML/SVG bloat.
pub const SNAPSHOT_EXTRACT_JS: &str = r#"(() => {
  const refs = [];
  const candidates = document.querySelectorAll('a, button, input, select, textarea, [role="button"], [role="link"]');
  let idx = 1;
  for (const el of candidates) {
    if (idx > 60) break;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) continue;
    const tag = el.tagName.toLowerCase();
    const role = el.getAttribute('role') || (tag === 'a' ? 'link' : tag === 'input' || tag === 'textarea' ? 'textbox' : tag === 'select' ? 'select' : 'button');
    const label = (el.getAttribute('aria-label') || el.innerText || el.getAttribute('placeholder') || el.getAttribute('name') || el.getAttribute('value') || '').replace(/\s+/g, ' ').trim().slice(0, 80);
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    const isSensitive = el.type === 'password' || ac.includes('password') || ac.includes('one-time-code') || ac.includes('cc-');
    const val = isSensitive ? '' : (typeof el.value === 'string' ? el.value : '').slice(0, 60);
    el.setAttribute('data-aegis-ref', String(idx));
    refs.push({
      ref_id: idx,
      role,
      label,
      value: val,
      selector: `[data-aegis-ref="${idx}"]`,
      is_submit: tag === 'button' || (tag === 'input' && (el.type === 'submit' || el.type === 'button'))
    });
    idx++;
  }
  const text = (document.body?.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 2500);
  return JSON.stringify({ url: location.href, title: document.title || '', refs, visible_text: text });
})()"#;

pub fn parse_snapshot_json(raw_json: &str, status: &str) -> Option<PageSnapshot> {
    let val: Value = serde_json::from_str(raw_json).ok()?;
    let url = val
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let title = val
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let visible_text = val
        .get("visible_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let refs = val
        .get("refs")
        .and_then(|v| serde_json::from_value::<Vec<InteractiveRef>>(v.clone()).ok())
        .unwrap_or_default();
    Some(PageSnapshot {
        url,
        title,
        status: status.to_string(),
        refs,
        visible_text,
    })
}

/// Formats a compact `[ref=N]` text representation capped strictly below 8 KB (`<= 4000` chars).
pub fn format_compact_snapshot(snap: &PageSnapshot) -> String {
    let mut out = format!(
        "URL: {}\nTitle: {}\nStatus: {}\n\n[Interactive Elements]\n",
        snap.url, snap.title, snap.status
    );
    for r in &snap.refs {
        let val_part = if r.value.is_empty() {
            String::new()
        } else {
            format!(" value=\"{}\"", r.value)
        };
        let line = format!(
            "[ref={}] {} \"{}\"{}\n",
            r.ref_id, r.role, r.label, val_part
        );
        if out.len() + line.len() > 2600 {
            break;
        }
        out.push_str(&line);
    }

    if !snap.visible_text.trim().is_empty() {
        out.push_str("\n[Visible Text]\n");
        let remaining = MAX_SNAPSHOT_CHARS.saturating_sub(out.len());
        if remaining > 20 {
            let excerpt: String = snap.visible_text.chars().take(remaining).collect();
            out.push_str(&excerpt);
        }
    }

    if out.len() > MAX_SNAPSHOT_BYTES {
        let mut cut = MAX_SNAPSHOT_BYTES;
        while cut > 0 && !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_formats_refs_and_enforces_size_cap() {
        let huge_text = "x".repeat(20_000);
        let snap = PageSnapshot {
            url: "https://example.com".to_string(),
            title: "Test".to_string(),
            status: "Ready".to_string(),
            refs: vec![InteractiveRef {
                ref_id: 1,
                role: "button".to_string(),
                label: "Buscar".to_string(),
                value: String::new(),
                selector: "[data-aegis-ref=\"1\"]".to_string(),
                is_submit: true,
            }],
            visible_text: huge_text,
        };
        let formatted = format_compact_snapshot(&snap);
        assert!(formatted.contains("[ref=1] button \"Buscar\""));
        assert!(formatted.len() <= MAX_SNAPSHOT_BYTES);
    }

    #[test]
    fn snapshot_truncates_multibyte_utf8_without_panicking() {
        let multibyte_text = "áéíóúñ€🚀".repeat(2_000);
        let snap = PageSnapshot {
            url: "https://example.es".to_string(),
            title: "Página en español".to_string(),
            status: "Ready".to_string(),
            refs: Vec::new(),
            visible_text: multibyte_text,
        };
        let formatted = format_compact_snapshot(&snap);
        assert!(formatted.len() <= MAX_SNAPSHOT_BYTES);
    }
}
