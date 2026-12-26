use crate::agents::node::AgentRole;
use serde_json::{json, Value};

// CORE-498: tool serialization is gated by the model capability contract
// (`ToolRegistry::serialize_tools_for_model` / `agent_tools_for_model`).

/// Proveedor de inferencia — determina el formato de serialización de tool definitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderKind {
    Anthropic,
    OpenAI,
    Groq,
    Gemini,
    Ollama,
    OllamaCloud,
    OpenRouter,
    Xai,
    Mistral,
    DeepSeek,
    Qwen,
}

impl ProviderKind {
    pub fn from_string(s: &str) -> Self {
        // CORE-FIX: normalise aliases ("google" → "gemini", "claude" →
        // "anthropic", "grok" → "xai", case + punctuation variants) so the
        // tool serializer doesn't silently default to OpenAI when the caller
        // happens to spell the provider differently from this match.
        let normalised = crate::router::normalize_provider_id(s);
        match normalised.as_str() {
            "anthropic" => Self::Anthropic,
            "openai" => Self::OpenAI,
            "groq" => Self::Groq,
            "gemini" => Self::Gemini,
            "ollama" => Self::Ollama,
            "ollama_cloud" => Self::OllamaCloud,
            "openrouter" => Self::OpenRouter,
            "xai" => Self::Xai,
            "mistral" => Self::Mistral,
            "deepseek" => Self::DeepSeek,
            "qwen" => Self::Qwen,
            _ => {
                tracing::warn!(
                    provider = s,
                    normalised = %normalised,
                    "ProviderKind::from_string: unknown provider, defaulting to OpenAI"
                );
                Self::OpenAI
            }
        }
    }
}

/// Definición canónica de una herramienta del protocolo Agent Protocol v2.
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

impl From<&ToolDefinition> for crate::pcb::ToolDefinition {
    fn from(def: &ToolDefinition) -> Self {
        Self {
            name: def.name.to_string(),
            description: def.description.to_string(),
            parameters: def.parameters.clone(),
        }
    }
}

impl From<ToolDefinition> for crate::pcb::ToolDefinition {
    fn from(def: ToolDefinition) -> Self {
        Self {
            name: def.name.to_string(),
            description: def.description.to_string(),
            parameters: def.parameters,
        }
    }
}

/// Registra y serializa las herramientas del Agent Protocol v2 (EPIC 47).
///
/// Cada agente recibe un set de herramientas según su rol:
/// - ChatAgent            → [spawn_agent, answer_supervisor]
/// - ProjectSupervisor    → [spawn_agent, query_agent, report, ask_user, add_ledger_entry]
/// - Supervisor           → [spawn_agent, query_agent, report, ask_user, add_ledger_entry]
/// - Specialist           → [report, read_file, write_file, list_files]
pub struct ToolRegistry;

impl ToolRegistry {
    /// Retorna las tool definitions para el rol dado, serializadas para el proveedor indicado.
    pub fn tools_for(role: &AgentRole, provider: &ProviderKind) -> Vec<Value> {
        Self::definitions_for(role)
            .iter()
            .map(|def| Self::serialize(def, provider))
            .collect()
    }

    /// CORE-408: Retorna solo el subconjunto de tool definitions del `ChatAgent`
    /// cuyos nombres coinciden con `allowed_names`, reduciendo tokens y tool-confusion.
    pub fn chat_tools_filtered(allowed_names: &[&str], provider: &ProviderKind) -> Vec<Value> {
        if allowed_names.is_empty() {
            return Vec::new();
        }
        Self::definitions_for(&AgentRole::ChatAgent)
            .into_iter()
            .filter(|def| allowed_names.contains(&def.name))
            .map(|def| Self::serialize(&def, provider))
            .collect()
    }

    /// CORE-498: serializa las tools de chat solo si el modelo declara capacidad
    /// efectiva de tool-use. Un modelo sin tools nunca recibe esquemas.
    pub fn serialize_tools_for_model(
        allowed_names: &[&str],
        provider: &ProviderKind,
        supports_tools: bool,
        dynamic_tools: &[crate::pcb::ToolDefinition],
    ) -> Option<Vec<Value>> {
        if !supports_tools {
            return None;
        }
        let mut list = Self::chat_tools_filtered(allowed_names, provider);
        for dyn_tool in dynamic_tools {
            list.push(Self::serialize_canonical(dyn_tool, provider));
        }
        if list.is_empty() {
            None
        } else {
            Some(list)
        }
    }

    /// CORE-498: variante para agentes del árbol (turnos tool-dependent).
    pub fn agent_tools_for_model(
        role: &AgentRole,
        provider: &ProviderKind,
        supports_tools: bool,
    ) -> Option<Vec<Value>> {
        if !supports_tools {
            return None;
        }
        let defs = Self::tools_for(role, provider);
        if defs.is_empty() {
            None
        } else {
            Some(defs)
        }
    }

    pub fn definitions_for(role: &AgentRole) -> Vec<ToolDefinition> {
        match role {
            // CORE-243: ChatAgent no tiene agent_id — query_agent y report requieren uno.
            // Solo puede hacer spawn_agent (para crear un ProjectSupervisor) y answer_supervisor (CORE-263).
            // CORE-375: Herramientas personales instantáneas (finanzas, memoria, recordatorios).
            AgentRole::ChatAgent => vec![
                Self::spawn_agent(),
                Self::answer_supervisor(),
                Self::send_to_antigravity(),
                Self::manage_ai_provider(),
                Self::manage_modules(),
                Self::get_project_ledger(),
                Self::get_agent_status(), // CORE-289
                Self::log_expense_or_entry(),
                Self::query_ledger(),
                Self::remember_fact(),
                Self::manage_people(),
                Self::manage_reminder(),
                Self::manage_google_calendar(),
                Self::play_music(),
                Self::manage_whatsapp(),
                Self::manage_users(),
                Self::inspect_github_repo(),
                Self::browser_open_and_inspect(),
                Self::browser_interact(),
                Self::browser_fill_saved_login(),
                Self::manage_web_watcher(),
                Self::manage_dashboard_panel(),
                Self::manage_standing_order(),
                Self::manage_workspace(),
                Self::scout_project(),
            ],
            AgentRole::ProjectSupervisor { .. } | AgentRole::Supervisor { .. } => {
                vec![
                    Self::spawn_agent(),
                    Self::query_agent(),
                    Self::report(),
                    Self::ask_user(),
                    Self::add_ledger_entry(),
                    Self::approve_path(),
                    Self::read_file(),
                    Self::write_file(),
                    Self::list_files(),
                    Self::execute_command(),
                    Self::manage_git_pr(),
                    Self::web_search(),
                    Self::inspect_github_repo(),
                    Self::scout_project(),
                ]
            }
            AgentRole::Specialist { scope } if scope.to_lowercase().contains("browser") => vec![
                Self::report(),
                Self::ask_user(),
                Self::web_search(),
                Self::browser_open_and_inspect(),
                Self::browser_interact(),
                Self::browser_fill_saved_login(),
                Self::manage_web_watcher(),
                Self::manage_dashboard_panel(),
            ],
            AgentRole::Specialist { .. } => vec![
                Self::report(),
                Self::read_file(),
                Self::write_file(),
                Self::list_files(),
                Self::execute_command(),
                Self::web_search(),
            ],
        }
    }

    /// Serializa una ToolDefinition al formato del proveedor.
    ///
    /// CORE-FIX: every provider Aegis currently talks to is reached through
    /// an OpenAI-compatible chat-completions endpoint:
    ///   - OpenAI / Groq / xAI / DeepSeek / Mistral / Qwen → native OpenAI compat
    ///   - OpenRouter → OpenAI compat (handles all underlying providers)
    ///   - Gemini → Google's `/v1beta/openai/chat/completions` (OpenAI compat)
    ///   - Anthropic → reached via OpenRouter (OpenAI compat)
    ///   - Ollama / Ollama Cloud → OpenAI compat
    ///
    /// So they all want the same OpenAI tool shape. The previous code branched
    /// to `functionDeclarations` for Gemini (native shape) and `input_schema`
    /// for Anthropic (native shape), but neither path is ever the upstream we
    /// actually hit — every Gemini tool call was being 400'd because the body
    /// shape didn't match the URL.
    ///
    /// If CloudProxyDriver ever grows native Anthropic / native Gemini
    /// support, branch here on a future `ProviderKind::AnthropicNative` /
    /// `GeminiNative` variant.
    pub fn serialize(def: &ToolDefinition, _provider: &ProviderKind) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": def.name,
                "description": def.description,
                "parameters": def.parameters,
            }
        })
    }

    /// CORE-376 / CORE-377: Serializa una `crate::pcb::ToolDefinition` canónica al formato OpenAI-compat
    /// usado por `CloudProxyDriver` y `NativeOllamaDriver` (consistente con `ToolRegistry::serialize`).
    pub fn serialize_canonical(
        def: &crate::pcb::ToolDefinition,
        _provider: &ProviderKind,
    ) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": def.name,
                "description": def.description,
                "parameters": def.parameters,
            }
        })
    }

    /// CORE-376: Serializa una herramienta al formato nativo del proveedor o formato OpenAI compatible.
    pub fn serialize_for_driver(
        def: &ToolDefinition,
        provider: &ProviderKind,
        native_format: bool,
    ) -> Value {
        if !native_format {
            return Self::serialize(def, provider);
        }

        match provider {
            ProviderKind::Anthropic => json!({
                "name": def.name,
                "description": def.description,
                "input_schema": def.parameters,
            }),
            ProviderKind::Gemini => json!({
                "name": def.name,
                "description": def.description,
                "parameters": def.parameters,
            }),
            _ => Self::serialize(def, provider),
        }
    }

    /// CORE-376: Deserializa llamadas a herramientas estructuradas de cualquier proveedor soportado.
    pub fn deserialize_tool_calls(
        provider: &ProviderKind,
        payload: &Value,
    ) -> Result<Vec<crate::pcb::ToolCall>, String> {
        let mut calls = Vec::new();

        match provider {
            ProviderKind::Anthropic => {
                let blocks = if let Some(arr) = payload.as_array() {
                    arr
                } else if let Some(arr) = payload.get("content").and_then(|c| c.as_array()) {
                    arr
                } else {
                    return Ok(calls);
                };

                for block in blocks {
                    if block.get("type").and_then(|t| t.as_str()) == Some("tool_use") {
                        let id = block
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("toolu_unknown")
                            .to_string();
                        let name = block
                            .get("name")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| "Missing 'name' in Anthropic tool_use".to_string())?
                            .to_string();
                        let input = block
                            .get("input")
                            .cloned()
                            .unwrap_or(Value::Object(Default::default()));
                        calls.push(crate::pcb::ToolCall::new(id, name, input));
                    }
                }
            }
            ProviderKind::Gemini => {
                let parts = if let Some(parts) = payload
                    .get("candidates")
                    .and_then(|c| c.get(0))
                    .and_then(|c0| c0.get("content"))
                    .and_then(|cnt| cnt.get("parts"))
                    .and_then(|p| p.as_array())
                {
                    parts
                } else if let Some(parts) = payload.get("parts").and_then(|p| p.as_array()) {
                    parts
                } else {
                    return Ok(calls);
                };

                for (idx, part) in parts.iter().enumerate() {
                    if let Some(fc) = part.get("functionCall") {
                        let name = fc
                            .get("name")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| "Missing 'name' in Gemini functionCall".to_string())?
                            .to_string();
                        let args = fc
                            .get("args")
                            .cloned()
                            .unwrap_or(Value::Object(Default::default()));
                        let id = format!("call_gemini_{}", idx);
                        calls.push(crate::pcb::ToolCall::new(id, name, args));
                    }
                }
            }
            _ => {
                let tool_calls_arr = if let Some(arr) = payload.as_array() {
                    arr
                } else if let Some(arr) = payload.get("tool_calls").and_then(|t| t.as_array()) {
                    arr
                } else if let Some(arr) = payload
                    .get("choices")
                    .and_then(|c| c.get(0))
                    .and_then(|c0| c0.get("message"))
                    .and_then(|m| m.get("tool_calls"))
                    .and_then(|t| t.as_array())
                {
                    arr
                } else {
                    return Ok(calls);
                };

                for tc in tool_calls_arr {
                    let id = tc
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("call_unknown")
                        .to_string();
                    let func = tc
                        .get("function")
                        .ok_or_else(|| "Missing 'function' in tool_call".to_string())?;
                    let name = func
                        .get("name")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| "Missing 'name' in tool_call function".to_string())?
                        .to_string();
                    let args = match func.get("arguments") {
                        Some(Value::String(s)) => {
                            serde_json::from_str::<Value>(s).unwrap_or(Value::String(s.clone()))
                        }
                        Some(v) => v.clone(),
                        None => Value::Object(Default::default()),
                    };
                    calls.push(crate::pcb::ToolCall::new(id, name, args));
                }
            }
        }

        Ok(calls)
    }

    // --- Definiciones de las tres herramientas del protocolo ---
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_specialist_gets_filesystem_tools() {
        let role = AgentRole::Specialist {
            scope: "leer archivo".into(),
        };
        let tools = ToolRegistry::tools_for(&role, &ProviderKind::Anthropic);
        // CORE-FIX: Specialist tiene 6 tools (report + 3 filesystem + execute_command + web_search).
        // Names are now read from t["function"]["name"] because the serializer
        // emits OpenAI shape for every provider (we go through OpenAI-compat
        // endpoints for all of them, including Anthropic via OpenRouter).
        assert_eq!(tools.len(), 6);
        let names: Vec<&str> = tools
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"report"));
        assert!(names.contains(&"read_file"));
        assert!(names.contains(&"write_file"));
        assert!(names.contains(&"list_files"));
        assert!(names.contains(&"execute_command"));
        assert!(names.contains(&"web_search"));
    }

    #[test]
    fn test_supervisor_gets_all_tools() {
        let role = AgentRole::Supervisor {
            name: "Kernel".into(),
            scope: "kernel modules".into(),
        };
        let tools = ToolRegistry::tools_for(&role, &ProviderKind::OpenAI);
        // CORE-276 / CORE-436: supervisores tienen 14 tools (incluyendo ejecución directa, inspect_github_repo, manage_git_pr y scout_project)
        assert_eq!(tools.len(), 14);
        let names: Vec<&str> = tools
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"spawn_agent"));
        assert!(names.contains(&"query_agent"));
        assert!(names.contains(&"report"));
        assert!(names.contains(&"ask_user"));
        assert!(names.contains(&"add_ledger_entry"));
        assert!(names.contains(&"approve_path"));
        assert!(names.contains(&"inspect_github_repo"));
        assert!(names.contains(&"manage_git_pr"));
    }

    #[test]
    fn test_chat_agent_gets_only_spawn() {
        // CORE-243: ChatAgent no tiene agent_id, por lo que query_agent y report
        // fallarían en SyscallExecutor. Solo recibe tools personales/chat permitidas.
        let role = AgentRole::ChatAgent;
        let tools = ToolRegistry::tools_for(&role, &ProviderKind::Groq);
        // CORE-471 / scout_project
        assert_eq!(tools.len(), 25);
        let names: Vec<&str> = tools
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"spawn_agent"));
        assert!(names.contains(&"manage_workspace"));
        assert!(names.contains(&"scout_project"));
        assert!(names.contains(&"inspect_github_repo"));
        assert!(names.contains(&"browser_open_and_inspect"));
        assert!(names.contains(&"browser_interact"));
        assert!(names.contains(&"browser_fill_saved_login"));
        assert!(names.contains(&"manage_web_watcher"));
        assert!(names.contains(&"manage_dashboard_panel"));
        assert!(names.contains(&"manage_standing_order"));
        assert!(names.contains(&"answer_supervisor"));
        assert!(names.contains(&"send_to_antigravity"));
        assert!(names.contains(&"manage_ai_provider"));
        assert!(names.contains(&"manage_modules"));
        assert!(names.contains(&"get_project_ledger"));
        assert!(names.contains(&"get_agent_status"));
        assert!(names.contains(&"log_expense_or_entry"));
        assert!(names.contains(&"query_ledger"));
        assert!(names.contains(&"remember_fact"));
        assert!(names.contains(&"manage_people"));
        assert!(names.contains(&"manage_reminder"));
        assert!(names.contains(&"manage_google_calendar"));
        assert!(names.contains(&"play_music"));
        assert!(names.contains(&"manage_whatsapp"));
        assert!(names.contains(&"manage_users"));
        assert!(
            !names.contains(&"query_agent"),
            "ChatAgent no debe recibir query_agent"
        );

        let provider_tool = tools
            .iter()
            .find(|t| t["function"]["name"] == "manage_ai_provider")
            .unwrap();
        let actions = provider_tool["function"]["parameters"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap();
        assert!(actions.iter().any(|a| a == "catalog"));

        let rem_tool = tools
            .iter()
            .find(|t| t["function"]["name"] == "manage_reminder")
            .unwrap();
        let rem_actions = rem_tool["function"]["parameters"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap();
        assert!(rem_actions.iter().any(|a| a == "update"));
        assert!(rem_actions.iter().any(|a| a == "delete"));
        assert!(rem_tool["function"]["parameters"]["properties"]
            .get("recurrence")
            .is_some());
    }

    #[test]
    fn test_anthropic_uses_openai_shape() {
        // CORE-FIX: Anthropic is reached via OpenRouter (OpenAI-compat), so
        // the tool shape must be OpenAI's `{ type, function: { name, ... } }`,
        // NOT the native `{ name, description, input_schema }`. Previously
        // this test asserted the native shape and the codepath actually used
        // the native shape too — both were wrong relative to the URL.
        let role = AgentRole::Specialist {
            scope: "test".into(),
        };
        let tools = ToolRegistry::tools_for(&role, &ProviderKind::Anthropic);
        assert!(
            tools.iter().all(|t| t["type"].as_str() == Some("function")),
            "OpenAI shape requires top-level type=function"
        );
        assert!(
            tools.iter().all(|t| t["function"]["name"].is_string()),
            "OpenAI shape requires function.name"
        );
    }

    #[test]
    fn test_gemini_uses_openai_shape() {
        // CORE-FIX: Gemini is reached via /v1beta/openai/chat/completions, so
        // it expects OpenAI tools, not Google's native `functionDeclarations`.
        // The previous code sent functionDeclarations and the upstream
        // returned 400 on every tool call.
        let role = AgentRole::Specialist {
            scope: "test".into(),
        };
        let tools = ToolRegistry::tools_for(&role, &ProviderKind::Gemini);
        assert!(
            tools.iter().all(|t| t["type"].as_str() == Some("function")),
            "Gemini OpenAI-compat shape requires top-level type=function"
        );
        assert!(
            tools.iter().all(|t| t["function"]["name"].is_string()),
            "Gemini OpenAI-compat shape requires function.name"
        );
        assert!(
            tools
                .iter()
                .all(|t| t.get("functionDeclarations").is_none()),
            "Gemini OpenAI-compat must NOT use Google's native functionDeclarations"
        );
    }

    #[test]
    fn test_provider_kind_from_string() {
        assert_eq!(
            ProviderKind::from_string("anthropic"),
            ProviderKind::Anthropic
        );
        assert_eq!(ProviderKind::from_string("ollama"), ProviderKind::Ollama);
        assert_eq!(ProviderKind::from_string("GROQ"), ProviderKind::Groq);
        assert_eq!(
            ProviderKind::from_string("unknown_provider"),
            ProviderKind::OpenAI
        );
    }

    #[test]
    fn test_core_376_multi_provider_tool_serialization() {
        let def = ToolDefinition {
            name: "test_calc",
            description: "Calculator",
            parameters: json!({"type": "object", "properties": {"expr": {"type": "string"}}}),
        };

        // Native Anthropic
        let anthropic = ToolRegistry::serialize_for_driver(&def, &ProviderKind::Anthropic, true);
        assert_eq!(anthropic["name"], "test_calc");
        assert!(anthropic.get("input_schema").is_some());
        assert!(anthropic.get("type").is_none());

        // Native Gemini
        let gemini = ToolRegistry::serialize_for_driver(&def, &ProviderKind::Gemini, true);
        assert_eq!(gemini["name"], "test_calc");
        assert!(gemini.get("parameters").is_some());
        assert!(gemini.get("type").is_none());

        // OpenAI format
        let openai = ToolRegistry::serialize_for_driver(&def, &ProviderKind::OpenAI, false);
        assert_eq!(openai["type"], "function");
        assert_eq!(openai["function"]["name"], "test_calc");
    }

    #[test]
    fn test_core_376_tool_deserialization() {
        // OpenAI payload
        let openai_payload = json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "id": "call_123",
                        "type": "function",
                        "function": {
                            "name": "spawn_agent",
                            "arguments": "{\"role\":\"supervisor\",\"scope\":\"audit\"}"
                        }
                    }]
                }
            }]
        });
        let calls =
            ToolRegistry::deserialize_tool_calls(&ProviderKind::OpenAI, &openai_payload).unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_123");
        assert_eq!(calls[0].name, "spawn_agent");
        assert_eq!(calls[0].arguments["role"], "supervisor");

        // Anthropic payload
        let anthropic_payload = json!({
            "content": [{
                "type": "tool_use",
                "id": "toolu_abc",
                "name": "report",
                "input": { "status": "completed", "summary": "done" }
            }]
        });
        let calls =
            ToolRegistry::deserialize_tool_calls(&ProviderKind::Anthropic, &anthropic_payload)
                .unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "toolu_abc");
        assert_eq!(calls[0].name, "report");
        assert_eq!(calls[0].arguments["status"], "completed");

        // Gemini payload
        let gemini_payload = json!({
            "candidates": [{
                "content": {
                    "parts": [{
                        "functionCall": {
                            "name": "ask_user",
                            "args": { "question": "Are you sure?" }
                        }
                    }]
                }
            }]
        });
        let calls =
            ToolRegistry::deserialize_tool_calls(&ProviderKind::Gemini, &gemini_payload).unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "ask_user");
        assert_eq!(calls[0].arguments["question"], "Are you sure?");
    }

    #[test]
    fn test_core_498_serialization_respects_tool_capability() {
        let dynamic = crate::pcb::ToolDefinition::new(
            "dynamic_tool",
            "Dynamic tool",
            json!({"type": "object", "properties": {}}),
        );
        let provider = ProviderKind::from_string("openai");

        assert!(
            ToolRegistry::serialize_tools_for_model(
                &["manage_whatsapp"],
                &provider,
                false,
                &[dynamic.clone()],
            )
            .is_none(),
            "a non tool-capable model must not receive serialized tools"
        );
        let sent = ToolRegistry::serialize_tools_for_model(
            &["manage_whatsapp"],
            &provider,
            true,
            &[dynamic],
        )
        .expect("capable model must receive tools");
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["type"], "function");
        assert_eq!(sent[0]["function"]["name"], "manage_whatsapp");
        assert_eq!(sent[1]["function"]["name"], "dynamic_tool");

        let role = AgentRole::Supervisor {
            name: "Agent".to_string(),
            scope: "generic".to_string(),
        };
        assert!(ToolRegistry::agent_tools_for_model(&role, &provider, false).is_none());
        assert!(ToolRegistry::agent_tools_for_model(&role, &provider, true)
            .is_some_and(|tools| !tools.is_empty()));
    }
}
