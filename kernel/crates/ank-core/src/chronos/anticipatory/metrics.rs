use crate::enclave::FeedbackTotals;

// ── CORE-471 (EPIC 70): métricas estructuradas sin PII ─────────────────────
//
// Los campos son exclusivamente contadores numéricos y etiquetas fijas. Nunca
// se aceptan títulos, borradores, mensajes ni texto libre proveniente de datos
// del usuario: la ausencia de PII es estructural.

/// Nombres fijos del embudo anticipatorio. Cualquier cambio exige actualizar
/// el test dedicado que verifica el conjunto exacto de etiquetas.
pub const METRIC_LABELS: &[&str] = &[
    "evaluated",
    "prepared",
    "auto_executed",
    "undone",
    "delivered_ambient",
    "delivered_contextual",
    "delivered_push",
    "approved",
    "dismissed",
    "snoozed",
    "expired",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnticipatoryMetrics {
    pub evaluated: u64,
    pub prepared: u64,
    pub auto_executed: u64,
    pub undone: u64,
    pub delivered_ambient: u64,
    pub delivered_contextual: u64,
    pub delivered_push: u64,
    pub approved: u64,
    pub dismissed: u64,
    pub snoozed: u64,
    pub expired: u64,
}

impl AnticipatoryMetrics {
    /// Aplica totales acumulados de eventos de utilidad de la base.
    pub fn with_feedback_totals(mut self, totals: &FeedbackTotals) -> Self {
        self.undone = totals.undone.max(0) as u64;
        self.approved = totals.approved.max(0) as u64;
        self.dismissed = totals.dismissed.max(0) as u64;
        self.snoozed = totals.snoozed.max(0) as u64;
        self.expired = totals.expired_ignored.max(0) as u64;
        self
    }

    /// Pares campo→valor con etiquetas fijas. Testeable sin capturar logs.
    pub fn log_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("evaluated", self.evaluated),
            ("prepared", self.prepared),
            ("auto_executed", self.auto_executed),
            ("undone", self.undone),
            ("delivered_ambient", self.delivered_ambient),
            ("delivered_contextual", self.delivered_contextual),
            ("delivered_push", self.delivered_push),
            ("approved", self.approved),
            ("dismissed", self.dismissed),
            ("snoozed", self.snoozed),
            ("expired", self.expired),
        ]
    }

    /// Emite una línea estructurada de `tracing` con sólo contadores.
    pub fn emit(&self) {
        tracing::info!(
            metric = "anticipatory_funnel",
            evaluated = self.evaluated,
            prepared = self.prepared,
            auto_executed = self.auto_executed,
            undone = self.undone,
            delivered_ambient = self.delivered_ambient,
            delivered_contextual = self.delivered_contextual,
            delivered_push = self.delivered_push,
            approved = self.approved,
            dismissed = self.dismissed,
            snoozed = self.snoozed,
            expired = self.expired,
            "anticipatory funnel"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_have_only_fixed_numeric_labels_and_no_pii() {
        // Aunque existan datos de usuario en el sistema, la estructura sólo
        // admite u64: no hay campo String por donde filtrar PII.
        let metrics = AnticipatoryMetrics {
            evaluated: 7,
            prepared: 5,
            auto_executed: 2,
            undone: 1,
            delivered_ambient: 3,
            delivered_contextual: 4,
            delivered_push: 6,
            approved: 8,
            dismissed: 9,
            snoozed: 10,
            expired: 11,
        };
        let fields = metrics.log_fields();
        let labels: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
        assert_eq!(labels, METRIC_LABELS);
        let rendered = fields
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join(" ");
        // El render contiene sólo etiquetas y dígitos, sin texto libre.
        for token in rendered.split_whitespace() {
            let (key, value) = token.split_once('=').expect("key=value");
            assert!(METRIC_LABELS.contains(&key));
            assert!(value.chars().all(|c| c.is_ascii_digit()));
        }
    }

    #[test]
    fn feedback_totals_merge_into_metrics() {
        let totals = FeedbackTotals {
            approved: 4,
            dismissed: 2,
            snoozed: 1,
            undone: 3,
            expired_ignored: 5,
        };
        let metrics = AnticipatoryMetrics::default().with_feedback_totals(&totals);
        assert_eq!(metrics.approved, 4);
        assert_eq!(metrics.dismissed, 2);
        assert_eq!(metrics.snoozed, 1);
        assert_eq!(metrics.undone, 3);
        assert_eq!(metrics.expired, 5);
    }
}
