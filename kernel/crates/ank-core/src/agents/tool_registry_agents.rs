use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn spawn_agent() -> ToolDefinition {
        ToolDefinition {
            name: "spawn_agent",
            description: "Create a subordinate agent to handle a specific task or domain.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "role": {
                        "type": "string",
                        "enum": ["project_supervisor", "supervisor", "specialist"],
                        "description": "The role of the new agent."
                    },
                    "name": {
                        "type": "string",
                        "description": "Human-readable identifier. Required for project_supervisor."
                    },
                    "scope": {
                        "type": "string",
                        "description": "Task or domain description. Injected into the agent's instructions."
                    },
                    "task_type": {
                        "type": "string",
                        "enum": ["code", "analysis", "planning", "creative"],
                        "description": "Cognitive nature of the task. Used by the CMR to select a model."
                    }
                },
                "required": ["role", "scope"]
            }),
        }
    }

    pub(crate) fn query_agent() -> ToolDefinition {
        ToolDefinition {
            name: "query_agent",
            description: "Query an active project for information without creating any work.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "project": {
                        "type": "string",
                        "description": "Project name to query."
                    },
                    "question": {
                        "type": "string",
                        "description": "The specific question to answer."
                    }
                },
                "required": ["project", "question"]
            }),
        }
    }

    pub(crate) fn report() -> ToolDefinition {
        ToolDefinition {
            name: "report",
            description: "Report the result of your work to your parent agent.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["completed", "error", "blocked"],
                        "description": "Outcome of the task."
                    },
                    "summary": {
                        "type": "string",
                        "description": "Concise summary of what was done or what failed."
                    },
                    "observations": {
                        "type": "string",
                        "description": "Optional findings relevant to the parent agent."
                    }
                },
                "required": ["status", "summary"]
            }),
        }
    }

    /// CORE-263: Permite a supervisores pausar y preguntar al usuario via Chat Agent.
    pub(crate) fn ask_user() -> ToolDefinition {
        ToolDefinition {
            name: "ask_user",
            description: "Pausar la tarea y hacerle una pregunta al usuario via el Chat Agent. Usar cuando necesités una decisión que solo el usuario puede tomar. El supervisor queda en pausa hasta recibir la respuesta.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "question": {
                        "type": "string",
                        "description": "La pregunta para el usuario."
                    },
                    "context": {
                        "type": "string",
                        "description": "Contexto breve de por qué necesitás esta información."
                    }
                },
                "required": ["question"]
            }),
        }
    }

    /// CORE-263: Permite al Chat Agent enviar la respuesta del usuario a un supervisor pausado.
    pub(crate) fn answer_supervisor() -> ToolDefinition {
        ToolDefinition {
            name: "answer_supervisor",
            description: "Enviar la respuesta del usuario a un supervisor que está esperando input. Usar cuando el usuario responde a una pregunta de un supervisor activo.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "agent_id": {
                        "type": "string",
                        "description": "UUID del agente supervisor que está esperando."
                    },
                    "answer": {
                        "type": "string",
                        "description": "La respuesta del usuario."
                    }
                },
                "required": ["agent_id", "answer"]
            }),
        }
    }

    /// CORE-385: Permite al Chat Agent enviar una instrucción o respuesta directamente a Google Antigravity.
    pub(crate) fn send_to_antigravity() -> ToolDefinition {
        ToolDefinition {
            name: "send_to_antigravity",
            description: "Envía una instrucción, pedido técnico o respuesta del usuario a Google Antigravity (tanto al SDK oficial google-antigravity como a la sesión activa del IDE). Usalo cuando el usuario diga 'decile a Antigravity que...', 'pedile a Antigravity...', o quiera delegar trabajo en Antigravity.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "instruction": {
                        "type": "string",
                        "description": "Instrucción o mensaje completo para enviar a Antigravity."
                    },
                    "project_name": {
                        "type": "string",
                        "description": "Nombre opcional del proyecto o sesión (por defecto 'Antigravity')."
                    }
                },
                "required": ["instruction"]
            }),
        }
    }

    /// Permite al Chat Agent agregar nuevas API keys, proveedores o modelos directamente desde el chat.
    pub(crate) fn manage_ai_provider() -> ToolDefinition {
        ToolDefinition {
            name: "manage_ai_provider",
            description: "Lista proveedores configurados, consulta catálogo (p.ej. OpenRouter/free) o agrega/elimina API keys.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["add", "add_model", "list", "catalog", "remove"],
                        "description": "'list', 'catalog', 'add' (key nueva), 'add_model', 'remove'."
                    },
                    "provider": {
                        "type": "string",
                        "description": "'groq'|'gemini'|'openrouter'|'openai'|'anthropic'|'deepseek'|'xai'|'mistral'|'ollama'. Opcional si se infiere de api_key."
                    },
                    "api_key": {
                        "type": "string",
                        "description": "Clave API (no requerida para ollama/list/catalog/add_model/remove)."
                    },
                    "model": {
                        "type": "string",
                        "description": "ID del modelo (ej: 'gemini-3.6-flash', 'deepseek/deepseek-v4-flash', 'openai/gpt-oss-120b')."
                    },
                    "api_url": {
                        "type": "string",
                        "description": "URL base opcional para endpoints custom u Ollama."
                    },
                    "set_primary": {
                        "type": "boolean",
                        "description": "Si es true, fija como motor primario."
                    },
                    "free_only": {
                        "type": "boolean",
                        "description": "Filtro para action='catalog'."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Máximo de modelos en 'catalog' (default 30, max 100)."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    /// Permite al Chat Agent inspeccionar, habilitar o deshabilitar módulos del microkernel y plugins cargados.
    pub(crate) fn manage_modules() -> ToolDefinition {
        ToolDefinition {
            name: "manage_modules",
            description: "Lista los módulos del microkernel disponibles en el sistema (con su estado habilitado/deshabilitado y herramientas expuestas), lista los plugins activos cargados, y permite habilitar o deshabilitar un módulo por su module_id.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "enable", "disable"],
                        "description": "'list' para listar todos los módulos disponibles e instalados y plugins cargados; 'enable' o 'disable' para activar o desactivar un módulo."
                    },
                    "module_id": {
                        "type": "string",
                        "description": "ID del módulo a habilitar o deshabilitar (requerido para 'enable' y 'disable', por ejemplo 'aegis-biz')."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    // --- CORE-375: Personal Assistant Instant Tools ---
}
