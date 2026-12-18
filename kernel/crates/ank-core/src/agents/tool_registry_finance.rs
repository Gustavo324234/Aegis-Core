use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn log_expense_or_entry() -> ToolDefinition {
        ToolDefinition {
            name: "log_expense_or_entry",
            description: "Registra un gasto, compra, ingreso o movimiento numérico del usuario. Deducí la categoría por sentido común (ej: 'super' -> 'comida', 'nafta' -> 'transporte').",
            parameters: json!({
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
            }),
        }
    }

    pub(crate) fn query_ledger() -> ToolDefinition {
        ToolDefinition {
            name: "query_ledger",
            description: "Consulta los gastos acumulados, totales por categoría, historial de movimientos financieros o elimina un gasto erróneo por 'id'.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["summary", "delete"],
                        "description": "Por defecto 'summary'. Usar 'delete' junto con 'id' para eliminar un gasto erróneo."
                    },
                    "id": {
                        "type": "integer",
                        "description": "ID numérico del gasto a eliminar cuando action='delete'."
                    },
                    "domain": {
                        "type": "string",
                        "description": "'gastos' o 'ingresos' (opcional)"
                    },
                    "category": {
                        "type": "string",
                        "description": "Categoría específica como 'comida', 'transporte' o 'all' para ver todas."
                    }
                }
            }),
        }
    }

    pub(crate) fn add_ledger_entry() -> ToolDefinition {
        ToolDefinition {
            name: "add_ledger_entry",
            description: "Record something important in the project's permanent history. Use for design decisions, completed milestones, or relevant findings that the user should be able to consult later.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "content": {
                        "type": "string",
                        "description": "What to record. Plain language, any domain."
                    }
                },
                "required": ["content"]
            }),
        }
    }

    // --- CORE-276: Approve external path ---
}
