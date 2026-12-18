use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn play_music() -> ToolDefinition {
        ToolDefinition {
            name: "play_music",
            description: "Busca y reproduce música usando la cuenta conectada de Spotify o YouTube (Google) del usuario, o controla la reproducción actual (pausar, reanudar, detener, volumen).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["play", "search", "pause", "resume", "stop", "volume"],
                        "description": "'play' busca y reproduce; 'search' solo busca opciones; 'pause'/'resume'/'stop'/'volume' controlan la reproducción."
                    },
                    "query": {
                        "type": "string",
                        "description": "Canción, artista, álbum o género musical (requerido para 'play' y 'search')."
                    },
                    "provider": {
                        "type": "string",
                        "enum": ["auto", "spotify", "youtube"],
                        "description": "Proveedor preferido ('auto' prioriza Spotify y hace fallback a YouTube)."
                    },
                    "volume": {
                        "type": "integer",
                        "description": "Volumen 0-100 (requerido para action='volume')."
                    }
                },
                "required": ["action"]
            }),
        }
    }
}
