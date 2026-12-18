use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn manage_reminder() -> ToolDefinition {
        ToolDefinition {
            name: "manage_reminder",
            description: "Agrega, lista, actualiza, marca como completado o elimina un recordatorio o rutina recurrente del usuario.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["add", "list", "update", "complete", "delete"]
                    },
                    "id": {
                        "type": "string",
                        "description": "ID numérico del recordatorio (recomendado para 'update', 'complete' y 'delete')."
                    },
                    "text": {
                        "type": "string",
                        "description": "Descripción del recordatorio, o texto para buscar si no se indica 'id'."
                    },
                    "time_hint": {
                        "type": "string",
                        "description": "Fecha y hora calculada en formato 'YYYY-MM-DD HH:MM' según la fecha actual (ej: '2026-11-13 17:00') o referencia ('hoy 17hs', 'mañana 10hs')."
                    },
                    "recurrence": {
                        "type": "string",
                        "description": "Recurrencia opcional: 'none' (único), 'daily', 'weekdays', 'weekly:mon|tue|wed|thu|fri|sat|sun', 'monthly' (ej: 'todos los viernes' -> 'weekly:fri')."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    pub(crate) fn manage_google_calendar() -> ToolDefinition {
        ToolDefinition {
            name: "manage_google_calendar",
            description: "Consulta, crea, modifica o elimina eventos reales en Google Calendar del usuario (requiere cuenta de Google vinculada en Settings → Cuentas Conectadas).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["status", "list", "create", "update", "delete"],
                        "description": "'status' verifica si Google está conectado; 'list' lista eventos próximos; 'create' crea un evento; 'update' modifica por event_id; 'delete' cancela por event_id."
                    },
                    "days": {
                        "type": "integer",
                        "description": "Días hacia adelante a consultar en 'list' (por defecto 7, máximo 60)."
                    },
                    "max_results": {
                        "type": "integer",
                        "description": "Máximo de eventos a devolver en 'list' (por defecto 20, máximo 50)."
                    },
                    "query": {
                        "type": "string",
                        "description": "Filtro opcional de texto para buscar eventos en 'list'."
                    },
                    "event_id": {
                        "type": "string",
                        "description": "ID del evento de Google Calendar (obtenido con 'list'), requerido para 'update' y 'delete'."
                    },
                    "summary": {
                        "type": "string",
                        "description": "Título del evento para 'create' o 'update'."
                    },
                    "start": {
                        "type": "string",
                        "description": "Inicio en formato 'YYYY-MM-DD HH:MM', 'YYYY-MM-DD' (todo el día) o RFC3339."
                    },
                    "end": {
                        "type": "string",
                        "description": "Fin opcional en el mismo formato; si se omite en 'create', se asume 1 hora de duración."
                    },
                    "description": {
                        "type": "string",
                        "description": "Descripción o notas opcionales del evento."
                    },
                    "location": {
                        "type": "string",
                        "description": "Ubicación física o enlace de reunión opcional."
                    },
                    "attendees": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Lista opcional de emails de invitados."
                    },
                    "all_day": {
                        "type": "boolean",
                        "description": "Si es true, crea el evento como todo el día."
                    }
                },
                "required": ["action"]
            }),
        }
    }
}
