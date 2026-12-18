use super::*;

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

    let lower = text.to_lowercase();
    if is_group {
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

    if !known_contact && !has_question && !has_schedule_kw && !has_money_kw {
        return Ok(InboundWhatsappOutcome::Ignored);
    }

    let priority = if known_contact && (has_schedule_kw || has_money_kw || has_question) {
        "high"
    } else {
        "normal"
    };

    let safe_wrapped = format!(
        "[MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]\nRemitente: {} ({})\nContenido: {}\n[/MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]",
        sender_name, sender_phone, text
    );
    let title = format!(
        "WhatsApp de {}: {}",
        sender_name,
        text.chars().take(60).collect::<String>()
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
