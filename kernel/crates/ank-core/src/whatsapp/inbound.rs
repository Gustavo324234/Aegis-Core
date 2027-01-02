use super::*;

pub const KV_WA_REQUIRE_PAIRING: &str = "wa_require_pairing";
pub const KV_WA_PAIRING_STATE: &str = "wa_pairing_state";
const WA_PAIRING_TTL_SECS: u64 = 600;

fn wa_now_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Generates a 6-digit one-time pairing code stored in `TenantDB` so unknown
/// WhatsApp senders can be approved explicitly without burning LLM tokens.
pub fn start_whatsapp_pairing(db: &TenantDB) -> Result<String> {
    use argon2::password_hash::rand_core::{OsRng, RngCore};
    let code = format!("{:06}", OsRng.next_u32() % 1_000_000);
    let expires_at = wa_now_epoch().saturating_add(WA_PAIRING_TTL_SECS);
    let state = json!({
        "code": code,
        "expires_at": expires_at,
    });
    db.set_kv(KV_WA_PAIRING_STATE, &state.to_string())?;
    db.set_kv(KV_WA_REQUIRE_PAIRING, "true")?;
    Ok(code)
}

/// Verifies a submitted 6-digit pairing code in constant time and clears it on match.
pub fn try_verify_whatsapp_pairing_code(db: &TenantDB, candidate: &str) -> Result<bool> {
    let trimmed = candidate.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(false);
    }
    let Some(raw) = db.get_kv(KV_WA_PAIRING_STATE)? else {
        return Ok(false);
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Ok(false);
    };
    let Some(code) = val.get("code").and_then(|v| v.as_str()) else {
        return Ok(false);
    };
    let expires_at = val.get("expires_at").and_then(|v| v.as_u64()).unwrap_or(0);
    if expires_at <= wa_now_epoch() {
        let _ = db.set_kv(KV_WA_PAIRING_STATE, "");
        return Ok(false);
    }
    if crate::telegram::constant_time_eq(trimmed, code) {
        let _ = db.set_kv(KV_WA_PAIRING_STATE, "");
        return Ok(true);
    }
    Ok(false)
}

/// Returns `true` for non-personal WhatsApp sources (channels/newsletters,
/// broadcast feeds, or numeric-only 15+ digit group/channel IDs).
pub(crate) fn is_non_personal_whatsapp_source(chat_jid: &str, sender_name: &str) -> bool {
    let jid_lower = chat_jid.trim().to_ascii_lowercase();
    if jid_lower == "status@broadcast"
        || jid_lower.ends_with("@newsletter")
        || jid_lower.ends_with("@broadcast")
    {
        return true;
    }
    let local_part = jid_lower.split('@').next().unwrap_or("");
    let is_long_numeric_id = |s: &str| s.len() >= 15 && s.bytes().all(|b| b.is_ascii_digit());
    is_long_numeric_id(local_part) || is_long_numeric_id(sender_name.trim())
}

/// Level 0 deterministic classifier & prompt-injection sandboxer for inbound WhatsApp messages.
/// Never executes tools directly; only creates `pending` proactive proposals when actionable.
pub fn classify_inbound_whatsapp(
    db: &TenantDB,
    is_group: bool,
    chat_jid: &str,
    sender_phone: &str,
    sender_name: &str,
    raw_text: &str,
) -> Result<InboundWhatsappOutcome> {
    let text = raw_text.trim();
    if text.is_empty() {
        return Ok(InboundWhatsappOutcome::Ignored);
    }

    // Check quick-reply shortcut ("1" / "dale" / "2") when sent from user's own JID.
    if let Ok(Some(self_jid)) = db.get_kv(crate::proactive_outbox::KV_WA_SELF_JID) {
        if !self_jid.trim().is_empty() && chat_jid == self_jid.trim() {
            if let Some(reply) = crate::proactive_outbox::try_handle_whatsapp_quick_reply(db, text)?
            {
                return Ok(InboundWhatsappOutcome::QuickReplyHandled(reply));
            }
        }
    }

    if is_non_personal_whatsapp_source(chat_jid, sender_name) {
        return Ok(InboundWhatsappOutcome::Ignored);
    }

    let lower = text.to_lowercase();
    let effective_is_group = is_group || chat_jid.trim().to_ascii_lowercase().ends_with("@g.us");
    if effective_is_group {
        let priority_groups = db.get_kv("wa_priority_groups")?.unwrap_or_default();
        let is_priority_group = priority_groups
            .split(',')
            .any(|g| !g.trim().is_empty() && g.trim() == chat_jid);
        if !is_priority_group && !lower.contains("aegis") {
            return Ok(InboundWhatsappOutcome::Ignored);
        }
    }

    let words: Vec<&str> = text.split_whitespace().collect();
    let has_question = text.contains('?');
    let has_digit = text.chars().any(|c| c.is_ascii_digit());
    let has_schedule_kw = [
        "mañana", "manana", "hoy", "hs", "hora", "turno", "reunion", "reunión", "cita", "agenda",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    let has_money_kw = [
        "$", "transfer", "venc", "factura", "pagar", "pago", "cbu", "alias", "cobro",
    ]
    .iter()
    .any(|kw| lower.contains(kw));

    // Discard short non-actionable acks with 0 LLM tokens.
    if words.len() < 4 && !has_question && !has_digit && !has_schedule_kw && !has_money_kw {
        return Ok(InboundWhatsappOutcome::Ignored);
    }

    let known_contact = resolve_contact_alias(db, sender_name).is_some()
        || (!sender_phone.trim().is_empty() && resolve_contact_alias(db, sender_phone).is_some())
        || matches!(
            db.resolve_person(sender_name),
            Ok(crate::enclave::PersonResolution::Found(_))
        );

    if !known_contact {
        let require_pairing = db
            .get_kv(KV_WA_REQUIRE_PAIRING)?
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
        if require_pairing {
            if try_verify_whatsapp_pairing_code(db, text)? {
                let alias = if !sender_phone.trim().is_empty() {
                    sender_phone.trim()
                } else {
                    sender_name.trim()
                };
                if !alias.is_empty() {
                    let _ = save_contact_alias(db, alias, chat_jid, Some("paired"));
                }
                return Ok(InboundWhatsappOutcome::QuickReplyHandled(format!(
                    "Dispositivo vinculado correctamente ({alias})."
                )));
            }
            return Ok(InboundWhatsappOutcome::Ignored);
        }
        if !has_question && !has_schedule_kw && !has_money_kw {
            return Ok(InboundWhatsappOutcome::Ignored);
        }
    }

    let priority = if known_contact && (has_schedule_kw || has_money_kw || has_question) {
        "high"
    } else {
        "normal"
    };

    let clean_sender = sender_name.replace(['\r', '\n'], " ");
    let clean_phone = sender_phone.replace(['\r', '\n'], " ");
    let truncated_text: String = text.chars().take(4000).collect();
    let escaped_text = truncated_text.replace(
        "[/MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]",
        "[\\/MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]",
    );
    let safe_wrapped = format!(
        "[MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]\nRemitente: {} ({})\nContenido: {}\n[/MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]",
        clean_sender, clean_phone, escaped_text
    );
    let title = format!(
        "WhatsApp de {}: {}",
        clean_sender,
        escaped_text.chars().take(60).collect::<String>()
    );
    let default_remind_at = if lower.contains("mañana") || lower.contains("manana") {
        let tomorrow = chrono::Local::now().date_naive() + chrono::Duration::days(1);
        format!("{} 09:00", tomorrow.format("%Y-%m-%d"))
    } else {
        (chrono::Local::now() + chrono::Duration::hours(2))
            .format("%Y-%m-%d %H:%M")
            .to_string()
    };
    let payload_val = if has_schedule_kw {
        json!({
            "chat_jid": chat_jid,
            "sender_name": sender_name,
            "sender_phone": sender_phone,
            "untrusted_text": safe_wrapped,
            "priority": priority,
            "description": title,
            "remind_at": default_remind_at,
        })
    } else {
        json!({
            "chat_jid": chat_jid,
            "sender_name": sender_name,
            "sender_phone": sender_phone,
            "untrusted_text": safe_wrapped,
            "priority": priority,
        })
    };
    let prop_id = db.create_proactive_proposal(
        if has_schedule_kw {
            "create_reminder"
        } else {
            "whatsapp_inbound"
        },
        &title,
        &safe_wrapped,
        &payload_val.to_string(),
        if priority == "high" { 0.85 } else { 0.72 },
        "whatsapp_inbound",
    )?;
    let pid_hint = match db.resolve_person(sender_name) {
        Ok(crate::enclave::PersonResolution::Found(id)) => vec![id],
        _ => Vec::new(),
    };
    let _ = db.enrich_proactive_signal_entities(prop_id, json!({"person_ids": pid_hint, "sender_phone": sender_phone, "chat_jid": chat_jid, "sender_name": sender_name}), priority, false);
    crate::chronos::anticipatory::notify_signal(db.tenant_id());

    Ok(InboundWhatsappOutcome::ProposalCreated {
        proposal_id: prop_id,
        priority: priority.to_string(),
        summary: title,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_personal_whatsapp_sources_are_filtered() {
        assert!(is_non_personal_whatsapp_source(
            "120363174658337329@newsletter",
            "Noticias"
        ));
        assert!(is_non_personal_whatsapp_source("status@broadcast", "User"));
        assert!(is_non_personal_whatsapp_source(
            "12345@broadcast",
            "Canal Broadcast"
        ));
        assert!(is_non_personal_whatsapp_source(
            "120363174658337329@g.us",
            "Grupo"
        ));
        assert!(is_non_personal_whatsapp_source(
            "contact@s.whatsapp.net",
            "120363174658337329"
        ));
        assert!(!is_non_personal_whatsapp_source(
            "5491122334455@s.whatsapp.net",
            "Juan"
        ));
    }

    #[test]
    fn classify_inbound_ignores_newsletter_and_group_jids() {
        let _env = crate::enclave::ScopedTestDataDir::new().expect("scoped test dir");
        let db = TenantDB::open("t_wa_inbound_filter", "key_wa_inbound_filter_123")
            .expect("open test db");
        let newsletter = classify_inbound_whatsapp(
            &db,
            false,
            "120363174658337329@newsletter",
            "120363174658337329",
            "120363174658337329",
            "Recordatorio hoy a las 18 hs: oferta imperdible?",
        )
        .expect("classify newsletter");
        assert!(matches!(newsletter, InboundWhatsappOutcome::Ignored));

        let group_jid = classify_inbound_whatsapp(
            &db,
            false,
            "equipo@g.us",
            "5491122334455",
            "Maria",
            "Nos vemos hoy a las 15 hs en la oficina?",
        )
        .expect("classify group jid");
        assert!(matches!(group_jid, InboundWhatsappOutcome::Ignored));
    }

    #[test]
    fn whatsapp_pairing_blocks_unknown_until_valid_code_sent() {
        let _env = crate::enclave::ScopedTestDataDir::new().expect("scoped test dir");
        let db =
            TenantDB::open("t_wa_pairing_test", "key_wa_pairing_test_123").expect("open test db");
        let code = start_whatsapp_pairing(&db).expect("generate pairing code");
        assert_eq!(code.len(), 6);

        let blocked = classify_inbound_whatsapp(
            &db,
            false,
            "5491100001111@s.whatsapp.net",
            "5491100001111",
            "Unknown",
            "Hola, agendame una reunión hoy a las 18?",
        )
        .expect("classify blocked");
        assert!(matches!(blocked, InboundWhatsappOutcome::Ignored));

        let paired = classify_inbound_whatsapp(
            &db,
            false,
            "5491100001111@s.whatsapp.net",
            "5491100001111",
            "Unknown",
            &code,
        )
        .expect("classify pairing code");
        assert!(matches!(
            paired,
            InboundWhatsappOutcome::QuickReplyHandled(_)
        ));
    }
}
