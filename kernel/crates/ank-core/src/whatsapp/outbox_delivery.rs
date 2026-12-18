use super::WhatsAppManager;
use crate::enclave::TenantDB;
use crate::proactive_outbox::ChannelOutcome;
use anyhow::Result;

impl WhatsAppManager {
    /// CORE-468: entrega una notificación proactiva al propio número del tenant
    /// (`KV_WA_SELF_JID`) **sin** pasar por `require_confirmation` ni crear una
    /// propuesta `send_whatsapp` espuria. Cualquier otro destinatario se rechaza
    /// para no eludir la confirmación obligatoria hacia terceros.
    pub async fn deliver_self_notification(
        &self,
        tenant_id: &str,
        session_key: &str,
        self_jid: &str,
        text: &str,
    ) -> Result<ChannelOutcome> {
        let clean_jid = self_jid.trim();
        let clean_text = text.trim();
        if clean_jid.is_empty() || clean_text.is_empty() {
            return Ok(ChannelOutcome::Failed {
                retryable: false,
                reason: "self_jid_or_text_empty".to_string(),
            });
        }

        let configured = {
            let db = TenantDB::open(tenant_id, session_key)?;
            db.get_kv(crate::proactive_outbox::KV_WA_SELF_JID)?
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let Some(configured) = configured else {
            return Ok(ChannelOutcome::NotConfigured);
        };
        if configured != clean_jid {
            return Ok(ChannelOutcome::Failed {
                retryable: false,
                reason: "self_jid_mismatch".to_string(),
            });
        }

        if let Err(e) = self.ensure_bridge_running().await {
            return Ok(ChannelOutcome::Failed {
                retryable: true,
                reason: format!("bridge_unavailable: {}", e),
            });
        }

        let status = self
            .bridge_request(
                reqwest::Method::GET,
                &format!("/status?tenant={}", urlencoding::encode(tenant_id)),
                None,
                5,
            )
            .await;
        match status {
            Ok(snap) if snap["connected"].as_bool().unwrap_or(false) => {}
            Ok(_) => {
                return Ok(ChannelOutcome::Failed {
                    retryable: true,
                    reason: "whatsapp_not_connected".to_string(),
                });
            }
            Err(e) => {
                return Ok(ChannelOutcome::Failed {
                    retryable: true,
                    reason: format!("status_check_failed: {}", e),
                });
            }
        }

        match self
            .deliver_with_rate_limit(tenant_id, session_key, clean_jid, clean_jid, clean_text)
            .await
        {
            Ok(_) => Ok(ChannelOutcome::Delivered {
                channel: "whatsapp".to_string(),
            }),
            Err(e) => Ok(ChannelOutcome::Failed {
                retryable: true,
                reason: e.to_string(),
            }),
        }
    }
}
