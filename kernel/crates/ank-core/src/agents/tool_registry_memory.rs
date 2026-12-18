use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn remember_fact() -> ToolDefinition {
        ToolDefinition {
            name: "remember_fact",
            description: "Guarda, actualiza (consolidando un recuerdo existente sin duplicar) o elimina un dato importante sobre el usuario en la memoria a largo plazo (preferencias, familia, rutinas, gustos, proyectos, reglas, salud).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["upsert", "update", "delete"],
                        "description": "Acción sobre la memoria: 'upsert' (por defecto, actualiza si existe una nota del mismo tema o crea una nueva), 'update' (reemplaza la nota por 'id'), o 'delete' (elimina una nota por 'id')."
                    },
                    "id": {
                        "type": "string",
                        "description": "ID numérico de la nota existente (ej. '12' o '#12') tomado de [MEMORIA A LARGO PLAZO DEL USUARIO], requerido para 'delete' y recomendado para 'update'."
                    },
                    "category": {
                        "type": "string",
                        "description": "Categoría del recuerdo: 'preferencias', 'rutina', 'salud', 'trabajo', 'familia', 'general'."
                    },
                    "fact": {
                        "type": "string",
                        "description": "El hecho concreto y consolidado a recordar a largo plazo (no requerido si action='delete')."
                    }
                },
                "required": ["category", "fact"]
            }),
        }
    }

    /// CORE-420: registro único por persona (ficha tipada + alias + vínculo).
    /// `remember_fact` queda para preferencias/rutina; los datos de personas
    /// deben ir a esta herramienta para no depender de notas de texto libre.
    pub(crate) fn manage_people() -> ToolDefinition {
        ToolDefinition {
            name: "manage_people",
            description: "Gestiona el directorio de personas del usuario: crea o fusiona una ficha por persona (nombre, vínculo, alias, cumpleaños, teléfono), consulta fichas, actualiza campos tipados, vincula notas existentes y borra fichas. Ante un alias ambiguo, preguntá cuál persona quería decir en lugar de adivinar.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["upsert", "get", "list", "set_field", "link_fact", "delete"],
                        "description": "'upsert' crea/fusiona, 'get' devuelve ficha + notas vinculadas, 'list' lista el directorio, 'set_field' actualiza un campo sin duplicar notas, 'link_fact' asocia una nota por id, 'delete' borra la ficha (no las notas)."
                    },
                    "name": {
                        "type": "string",
                        "description": "Nombre canónico de la persona (para upsert/get/delete)."
                    },
                    "alias": {
                        "type": "string",
                        "description": "Alias, apodo o vínculo ('Ana', 'mi hija') para resolver la ficha."
                    },
                    "relationship": {
                        "type": "string",
                        "description": "Vínculo: hija, hijo, pareja, madre, amigo... Se registra automaticamente como alias 'mi <vínculo>'."
                    },
                    "aliases": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Alias adicionales de la persona."
                    },
                    "fields": {
                        "type": "object",
                        "description": "Campos tipados: phone (E.164), birthday (YYYY-MM-DD o --MM-DD), email, address, etc."
                    },
                    "notes": {
                        "type": "string",
                        "description": "Notas libres de la ficha."
                    },
                    "merge_by": {
                        "type": "string",
                        "description": "Alias/vínculo/nombre por el que se debe resolver la fusión en 'upsert'."
                    },
                    "field": {
                        "type": "string",
                        "description": "Campo a actualizar en 'set_field' (phone, birthday, email...)."
                    },
                    "value": {
                        "type": "string",
                        "description": "Valor del campo en 'set_field'."
                    },
                    "fact_id": {
                        "type": ["string", "integer"],
                        "description": "ID de una nota existente de [MEMORIA A LARGO PLAZO] para 'link_fact'."
                    },
                    "confirm": {
                        "type": "boolean",
                        "description": "Confirmación explícita para 'delete' (por defecto se respeta la acción del modelo)."
                    }
                },
                "required": ["action"]
            }),
        }
    }
}
