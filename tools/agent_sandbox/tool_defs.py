"""Tool definition constants for the Aegis sandbox."""

from __future__ import annotations


TOOL_LOG_EXPENSE = {
    "type": "function",
    "function": {
        "name": "log_expense_or_entry",
        "description": "Registra un gasto, compra, ingreso o movimiento numérico del usuario. Deducí la categoría por sentido común (ej: 'super' -> 'comida', 'nafta' -> 'transporte').",
        "parameters": {
            "type": "object",
            "properties": {
                "domain": {
                    "type": "string",
                    "enum": ["gastos", "ingresos", "otros"],
                    "description": "Dominio del registro (por defecto 'gastos')."
                },
                "category": {
                    "type": "string",
                    "description": "Categoría normalizada en minúsculas: 'comida', 'transporte', 'hogar', 'salud', 'ocio', 'tecnologia', 'impuestos', etc."
                },
                "amount": {
                    "type": "number",
                    "description": "Monto numérico del gasto o ingreso."
                },
                "description": {
                    "type": "string",
                    "description": "Descripción clara del ítem (ej: 'Supermercado', 'Carnicería', 'Carga de nafta')."
                }
            },
            "required": ["category", "amount", "description"]
        }
    }
}

TOOL_QUERY_LEDGER = {
    "type": "function",
    "function": {
        "name": "query_ledger",
        "description": "Consulta los gastos acumulados, totales por categoría o historial de movimientos financieros.",
        "parameters": {
            "type": "object",
            "properties": {
                "domain": {"type": "string", "description": "'gastos' o 'ingresos' (opcional)"},
                "category": {"type": "string", "description": "Categoría específica como 'comida', 'transporte' o 'all' para ver todas."}
            }
        }
    }
}

TOOL_REMEMBER_FACT = {
    "type": "function",
    "function": {
        "name": "remember_fact",
        "description": "Guarda, actualiza (consolidando una nota existente sin duplicar) o elimina un dato importante sobre el usuario en la memoria a largo plazo.",
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["upsert", "update", "delete"],
                    "description": "Acción: 'upsert' (actualiza si ya hay una nota del mismo tema o crea una nueva), 'update' (reemplaza por 'id'), o 'delete' (elimina por 'id')."
                },
                "id": {
                    "type": "string",
                    "description": "ID numérico de la nota existente (ej. '12' o '#12') tomado de [MEMORIA A LARGO PLAZO DEL USUARIO]."
                },
                "category": {
                    "type": "string",
                    "description": "Categoría del recuerdo: 'preferencias', 'rutina', 'salud', 'trabajo', 'familia', 'general'."
                },
                "fact": {
                    "type": "string",
                    "description": "El hecho concreto y consolidado a recordar a largo plazo."
                }
            },
            "required": ["category", "fact"]
        }
    }
}

TOOL_MANAGE_REMINDER = {
    "type": "function",
    "function": {
        "name": "manage_reminder",
        "description": "Agrega, lista o marca como completado un recordatorio o tarea pendiente del usuario.",
        "parameters": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["add", "list", "complete"]},
                "text": {"type": "string", "description": "Texto del recordatorio o tarea."},
                "time_hint": {"type": "string", "description": "Día/hora o referencia temporal (ej: 'mañana 10hs', 'jueves 20hs')."}
            },
            "required": ["action"]
        }
    }
}

TOOL_SPAWN_AGENT = {
    "type": "function",
    "function": {
        "name": "spawn_agent",
        "description": "Delega una tarea técnica pesada (crear scripts, editar código, leer/escribir archivos en disco, ejecutar comandos o investigar en segundo plano) a un agente trabajador.",
        "parameters": {
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "Identificador corto de la tarea"},
                "scope": {"type": "string", "description": "Descripción completa y detallada de lo que debe hacer el agente"},
                "role": {"type": "string", "enum": ["lead_worker", "sub_specialist", "project_supervisor", "specialist"]},
                "task_type": {"type": "string", "enum": ["code", "analysis", "planning"]}
            },
            "required": ["role", "scope"]
        }
    }
}

TOOL_READ_FILE = {
    "type": "function",
    "function": {
        "name": "read_file",
        "description": "Read the contents of a file in the workspace.",
        "parameters": {
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Relative path inside workspace"}
            },
            "required": ["path"]
        }
    }
}

TOOL_WRITE_FILE = {
    "type": "function",
    "function": {
        "name": "write_file",
        "description": "Create or overwrite a file in the workspace.",
        "parameters": {
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Relative path inside workspace"},
                "content": {"type": "string", "description": "The full file content"}
            },
            "required": ["path", "content"]
        }
    }
}

TOOL_LIST_FILES = {
    "type": "function",
    "function": {
        "name": "list_files",
        "description": "List files and directories in the workspace.",
        "parameters": {
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Relative directory path (empty or '.' for root)"}
            }
        }
    }
}

TOOL_EXECUTE_COMMAND = {
    "type": "function",
    "function": {
        "name": "execute_command",
        "description": "Execute a shell command inside the workspace directory.",
        "parameters": {
            "type": "object",
            "properties": {
                "command": {"type": "string", "description": "Shell command to run"}
            },
            "required": ["command"]
        }
    }
}

TOOL_REPORT = {
    "type": "function",
    "function": {
        "name": "report",
        "description": "Report final results of the task to complete execution.",
        "parameters": {
            "type": "object",
            "properties": {
                "status": {"type": "string", "enum": ["completed", "error", "blocked"]},
                "summary": {"type": "string", "description": "Summary of actions taken and final result"}
            },
            "required": ["status", "summary"]
        }
    }
}