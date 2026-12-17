use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

// ── CORE-471 (EPIC 70): tool de chat para Standing Orders ──────────────────
//
// Se define en un módulo propio para no exceder el techo de tamaño de
// `tool_registry.rs` (EPIC 68). Los campos de `ToolDefinition` son públicos.

impl ToolRegistry {
    pub(crate) fn manage_standing_order() -> ToolDefinition {
        ToolDefinition {
            name: "manage_standing_order",
            description: "Crea, lista, pausa/reactiva o elimina Órdenes Permanentes (Standing Orders) para que Aegis auto-ejecute acciones locales reversibles (con Deshacer) solo cuando el usuario lo autoriza.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "create", "toggle", "delete"]
                    },
                    "id": {
                        "type": "integer",
                        "description": "ID de la orden para 'toggle' o 'delete'."
                    },
                    "name": {
                        "type": "string",
                        "description": "Nombre legible de la orden."
                    },
                    "trigger_kind": {
                        "type": "string",
                        "description": "Disparador: log_expense | create_reminder | reschedule_reminder | track_open_loop | pre_meeting_prep."
                    },
                    "conditions": {
                        "type": "object",
                        "description": "Condiciones opcionales: { max_amount, min_amount, person_ids, trusted_packages }."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["auto_execute_with_undo", "always_prepare", "never"]
                    },
                    "enabled": {
                        "type": "boolean",
                        "description": "Estado para 'toggle' o al crear."
                    }
                },
                "required": ["action"]
            }),
        }
    }
}
