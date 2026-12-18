use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn web_search() -> ToolDefinition {
        ToolDefinition {
            name: "web_search",
            description: "Search the web for current information. Returns a list of results with titles, URLs, and snippets. Use when you need documentation, current data, or information not available in local files.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Search query. Be specific — 3-6 words work best."
                    },
                    "max_results": {
                        "type": "integer",
                        "description": "Maximum results to return. Default: 5. Max: 10."
                    }
                },
                "required": ["query"]
            }),
        }
    }

    pub(crate) fn inspect_github_repo() -> ToolDefinition {
        ToolDefinition {
            name: "inspect_github_repo",
            description: "Read-only inspection of a GitHub repository via HTTPS API (metadata, file tree sample, README and optionally requested files) WITHOUT cloning or writing to disk. Use this whenever the user asks to review, analyze, or give an opinion on a GitHub repository.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "repo": {
                        "type": "string",
                        "description": "GitHub repository URL (e.g. 'https://github.com/owner/repo') or 'owner/repo' slug."
                    },
                    "paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional list of up to 5 relative file paths to fetch (e.g. ['README.md', 'Cargo.toml', 'package.json']). Defaults to ['README.md']."
                    }
                },
                "required": ["repo"]
            }),
        }
    }

    pub(crate) fn browser_open_and_inspect() -> ToolDefinition {
        ToolDefinition {
            name: "browser_open_and_inspect",
            description: "Opens or navigates the tenant's persistent integrated browser to a URL and returns a compact accessibility snapshot with [ref=N] interactive elements.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Target HTTP(S) URL to open." },
                    "wait_ms": { "type": "integer", "description": "Optional wait after navigation in milliseconds (default 1200)." }
                },
                "required": ["url"]
            }),
        }
    }

    pub(crate) fn browser_interact() -> ToolDefinition {
        ToolDefinition {
            name: "browser_interact",
            description: "Interacts with the active integrated browser tab (click, type, press, scroll, back) using [ref=N] from the latest snapshot. Blocked automatically on financial/irreversible actions or when the user took manual control.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["click", "type", "press", "scroll", "back"] },
                    "ref_id": { "type": "integer", "description": "Target [ref=N] identifier for click or type." },
                    "text": { "type": "string", "description": "Text to type when action is 'type'." },
                    "key": { "type": "string", "description": "Key name when action is 'press' (e.g. 'Enter')." }
                },
                "required": ["action"]
            }),
        }
    }

    pub(crate) fn browser_fill_saved_login() -> ToolDefinition {
        ToolDefinition {
            name: "browser_fill_saved_login",
            description: "Blindly fills saved credentials from the encrypted Citadel vault into the current HTTPS tab when origin matches the domain. Never exposes the password.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "domain": { "type": "string", "description": "Domain name registered in the vault (e.g. 'example.com')." }
                },
                "required": ["domain"]
            }),
        }
    }

    pub(crate) fn manage_web_watcher() -> ToolDefinition {
        ToolDefinition {
            name: "manage_web_watcher",
            description: "Creates, lists, pauses, resumes or deletes 24/7 web page watchers that alert the user when relevant changes occur (minimum interval 15 minutes).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["create", "list", "pause", "resume", "delete"] },
                    "id": { "type": "integer" },
                    "name": { "type": "string" },
                    "url": { "type": "string" },
                    "instruction": { "type": "string" },
                    "interval_minutes": { "type": "integer", "description": "Check interval in minutes (minimum 15)." }
                },
                "required": ["action"]
            }),
        }
    }

    pub(crate) fn manage_dashboard_panel() -> ToolDefinition {
        ToolDefinition {
            name: "manage_dashboard_panel",
            description: "Creates, updates, lists, or deletes live declarative custom panels on the user's Dashboard (kpi_stat, budget_progress, watcher_status_list, upcoming_agenda, checklist).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["create", "update", "list", "delete"] },
                    "id": { "type": "integer" },
                    "title": { "type": "string" },
                    "icon": { "type": "string" },
                    "spec": {
                        "type": "object",
                        "description": "Declarative panel JSON with { blocks: [...] }."
                    }
                },
                "required": ["action"]
            }),
        }
    }
}
