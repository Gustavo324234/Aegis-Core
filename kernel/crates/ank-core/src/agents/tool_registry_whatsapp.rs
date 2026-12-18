use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn manage_whatsapp() -> ToolDefinition {
        ToolDefinition {
            name: "manage_whatsapp",
            description: "Lee chats, gestiona contactos/apodos y envía mensajes por WhatsApp respetando confirmación previa y anti-spam.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": [
                            "status",
                            "list_chats",
                            "read_messages",
                            "send_message",
                            "confirm_send",
                            "cancel_pending",
                            "list_pending",
                            "set_confirmation",
                            "save_contact",
                            "list_contacts"
                        ],
                        "description": "'status'|'list_chats'|'read_messages'|'send_message'|'confirm_send'|'cancel_pending'|'list_pending'|'set_confirmation'|'save_contact'|'list_contacts'."
                    },
                    "search": {
                        "type": "string",
                        "description": "Filtro nombre/teléfono para list_chats o list_contacts."
                    },
                    "chat": {
                        "type": "string",
                        "description": "Contacto, grupo, alias, teléfono o JID para read_messages."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Máximo de ítems (default 20)."
                    },
                    "to": {
                        "type": "string",
                        "description": "Destinatario para send_message o teléfono/JID para save_contact."
                    },
                    "message": {
                        "type": "string",
                        "description": "Texto del mensaje."
                    },
                    "pending_id": {
                        "type": "string",
                        "description": "ID del borrador pendiente (o 'all' para cancelar todos)."
                    },
                    "require_confirmation": {
                        "type": "boolean",
                        "description": "Para set_confirmation."
                    },
                    "alias": {
                        "type": "string",
                        "description": "Apodo corto para save_contact."
                    },
                    "note": {
                        "type": "string",
                        "description": "Nota opcional para save_contact."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    // --- CORE-275: Specialist filesystem tools ---
}
