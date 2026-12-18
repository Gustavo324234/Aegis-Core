use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppRateConfig {
    pub min_interval_secs: u64,
    pub max_per_minute: usize,
    pub max_per_hour: usize,
    pub max_per_day: usize,
    pub max_per_recipient_10m: usize,
    pub dedup_window_secs: u64,
}

impl Default for WhatsAppRateConfig {
    fn default() -> Self {
        Self {
            min_interval_secs: 5,
            max_per_minute: 6,
            max_per_hour: 30,
            max_per_day: 120,
            max_per_recipient_10m: 5,
            dedup_window_secs: 60,
        }
    }
}

impl WhatsAppRateConfig {
    /// Enforces hard anti-spam bounds so WhatsApp accounts cannot be flooded or banned.
    pub fn sanitize(mut self) -> Self {
        self.min_interval_secs = self.min_interval_secs.clamp(2, 60);
        self.max_per_minute = self.max_per_minute.clamp(1, 20);
        self.max_per_hour = self.max_per_hour.clamp(self.max_per_minute, 120);
        self.max_per_day = self.max_per_day.clamp(self.max_per_hour, 400);
        self.max_per_recipient_10m = self.max_per_recipient_10m.clamp(1, 15);
        self.dedup_window_secs = self.dedup_window_secs.clamp(10, 600);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingWhatsAppMessage {
    pub id: String,
    pub to_input: String,
    pub to_jid: String,
    pub recipient_label: String,
    pub text: String,
    pub created_at_epoch: u64,
    pub expires_at_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppContactAlias {
    pub alias: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub updated_at_epoch: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RateUsageStats {
    pub sent_last_minute: usize,
    pub sent_last_hour: usize,
    pub sent_last_day: usize,
    pub config: WhatsAppRateConfig,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundWhatsappOutcome {
    Ignored,
    QuickReplyHandled(String),
    ProposalCreated {
        proposal_id: i64,
        priority: String,
        summary: String,
    },
}
