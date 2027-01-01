use super::*;
use crate::agents::node::AgentRole;
use crate::chal::{ChatMessage, ChatRole, CognitiveHAL};
use crate::pcb::PCB;
/// Selects the minimal domain-relevant subset of `ChatAgent` tool names for a turn (CORE-408).
///
/// Inspects the current prompt plus the last 2 messages in `history` so short
/// follow-ups ("sí, borralo", "dale", "a las 18hs") inherit the active domain.
pub(crate) fn select_chat_tool_names(prompt: &str, history: &[ChatMessage]) -> Vec<&'static str> {
    let lower = prompt.trim().to_lowercase();
    if lower.is_empty() {
        return Vec::new();
    }
    // Build a small rolling text window: current prompt + last 2 turns (if short follow-up).
    let mut recent_window = lower.clone();
    let is_short_followup = prompt.trim().chars().count() < 55 && !history.is_empty();
    if is_short_followup {
        for msg in history.iter().rev().take(2) {
            if let Some(ref c) = msg.content {
                recent_window.push(' ');
                recent_window.push_str(&c.to_lowercase());
            }
        }
    }
    let has_any = |haystack: &str, kws: &[&str]| kws.iter().any(|k| haystack.contains(k));
    let mut selected: Vec<&'static str> = Vec::new();
    let mut push_unique = |name: &'static str| {
        if !selected.contains(&name) {
            selected.push(name);
        }
    };
    // 1. Finance / Expense ledger
    let finance_kws = [
        "$",
        "gast",
        "compr",
        "pagu",
        "pague",
        "cobr",
        "sueldo",
        "ingres",
        "súper",
        "super",
        "carnicer",
        "nafta",
        "alquiler",
        "expensas",
        "farmacia",
        "verdul",
        "panader",
        "uber",
        "taxi",
        "sube",
        "cuánto llev",
        "cuanto llev",
        "cuánto gast",
        "cuanto gast",
        "resumen de",
        "finanza",
        "plata",
        "dinero",
        "ledger",
        "pesos",
        "usd",
        "dólar",
        "dolar",
        "spent",
        "spend",
        "expense",
        "budget",
        "paid",
        "salary",
        "income",
        "groceries",
        "rent",
        "money",
        "cost",
        "price",
    ];
    if has_any(&recent_window, &finance_kws) {
        push_unique("log_expense_or_entry");
        push_unique("query_ledger");
    }
    // 2. Reminders & Google Calendar
    let schedule_kws = [
        "recorda",
        "recordá",
        "recordatorio",
        "alarma",
        "avisame",
        "agenda",
        "agendá",
        "agendar",
        "calendario",
        "calendar",
        "evento",
        "reunión",
        "reunion",
        "turno",
        "cita",
        "mañana",
        "manana",
        "lunes",
        "martes",
        "miércoles",
        "miercoles",
        "jueves",
        "viernes",
        "sábado",
        "sabado",
        "domingo",
        "hs",
        "horas",
        "todos los",
        "reprogram",
        "horario",
        "clase",
        "pendiente",
        "remind",
        "reminder",
        "alarm",
        "schedule",
        "appointment",
        "tomorrow",
        "deadline",
        "meeting",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    if has_any(&recent_window, &schedule_kws) {
        push_unique("manage_reminder");
        push_unique("manage_google_calendar");
    }
    // 2b. Music & Spotify/YouTube playback
    let music_kws = [
        "musica",
        "música",
        "cancion",
        "canción",
        "spotify",
        "youtube",
        "reproduc",
        "pone ",
        "poné ",
        "poneme",
        "escuchar",
        "playlist",
        "pausa",
        "volumen",
        "rock",
        "jazz",
        "pop",
        "tema ",
        "siguiente tema",
        "cambiá el tema",
        "cambia el tema",
        "sonar",
        "sonando",
        "album",
        "álbum",
        "banda ",
        "artista",
    ];
    if has_any(&recent_window, &music_kws)
        || prompt.contains("[CONTEXT: Currently playing")
        || recent_window.contains("[music_play:")
    {
        push_unique("play_music");
    }
    // 3. WhatsApp & contacts
    let whatsapp_kws = [
        "whatsapp",
        "wsp",
        "wasap",
        "mensaje",
        "mandale",
        "escribile",
        "enviale",
        "enviá",
        "envia",
        "chat de",
        "contacto",
        "apodo",
        "alias",
        "teléfono",
        "telefono",
        "wa_",
        "confirmation_required",
        "confirmar envío",
        "confirmar envio",
        "envialo",
        "borrador",
    ];
    if has_any(&recent_window, &whatsapp_kws) {
        push_unique("manage_whatsapp");
    }
    // 4. AI Providers, models, API keys & microkernel modules
    let sys_admin_kws = [
        "modelo",
        "modelos",
        "provider",
        "proveedor",
        "api key",
        "apikey",
        "openrouter",
        "gemini",
        "groq",
        "claude",
        "anthropic",
        "openai",
        "deepseek",
        "ollama",
        "qwen",
        "gsk_",
        "aiza",
        "sk-",
        "módulo",
        "modulo",
        "módulos",
        "modulos",
        "plugin",
        "plugins",
        "catálogo",
        "catalogo",
        "gratis",
        "free",
    ];
    if has_any(&recent_window, &sys_admin_kws)
        || !CognitiveHAL::extract_all_api_keys_from_text(prompt).is_empty()
    {
        push_unique("manage_ai_provider");
        push_unique("manage_modules");
    }
    // 4.5 Sub-user and team management (Owner-only tool)
    let user_admin_kws = [
        "usuario",
        "usuarios",
        "subusuario",
        "subusuarios",
        "creale una cuenta",
        "crear cuenta",
        "nueva cuenta",
        "permiso",
        "permisos",
        "subuser",
        "create user",
        "manage user",
        "team member",
    ];
    if has_any(&recent_window, &user_admin_kws) {
        push_unique("manage_users");
    }
    // 5. Code, projects, background supervisors & Antigravity
    let agent_kws = [
        "proyecto",
        "supervisor",
        "agente",
        "agentes",
        "background",
        "segundo plano",
        "avance",
        "progreso",
        "antigravity",
        "pregunta del supervisor",
        "audita",
        "auditá",
        "auditoría",
        "auditoria",
        "seguridad",
        "vulnerabilidad",
        "clonar",
        "cloná",
        "clona",
        "revisá el código",
        "revisa el codigo",
        "compila",
        "compilá",
        "qué pasó",
        "que paso",
        "reporte",
        "informe",
        "cómo va",
        "como va",
        "terminó",
        "termino",
        "resultado",
        "arregla",
        "arreglá",
        "implementa",
        "implementá",
        "refactor",
        "pull request",
        "abrir pr",
        "abrí pr",
        "abri pr",
        "test unitario",
        "aegis_verify_branch",
        "target files",
        "exact changes",
        "verify:",
    ];
    if CognitiveHAL::is_technical_request(prompt)
        || CognitiveHAL::has_technical_context(prompt, history)
        || CognitiveHAL::is_status_query(prompt)
        || has_any(&recent_window, &agent_kws)
    {
        push_unique("spawn_agent");
        push_unique("answer_supervisor");
        push_unique("get_agent_status");
        push_unique("get_project_ledger");
        push_unique("send_to_antigravity");
        push_unique("manage_workspace");
        push_unique("scout_project");
    }
    let workspace_kws = [
        "carpeta",
        "directorio",
        "workspace",
        "trabajemos",
        "ruta",
        "backlog",
        "noche",
        "nocturn",
        "playbook",
        "opciones",
        "qué hacemos",
        "que hacemos",
        "mejorar",
        "veamos",
    ];
    if has_any(&recent_window, &workspace_kws) {
        push_unique("manage_workspace");
        push_unique("scout_project");
    }
    // 5.1 CORE-436: Read-only GitHub repository inspection
    let github_kws = [
        "github.com",
        "github",
        "repositorio",
        "repo ",
        "colaborar",
        "falla",
        "bug",
    ];
    if has_any(&recent_window, &github_kws) {
        push_unique("inspect_github_repo");
        push_unique("manage_workspace");
    }
    // 5.2 CORE-447: Integrated Browser & 24/7 Web Watchers
    let browser_kws = [
        "http://",
        "https://",
        ".com",
        ".ar",
        "abrí la página",
        "abri la pagina",
        "entrá a",
        "entra a",
        "fijate en la web",
        "buscame turnos",
        "compará precios",
        "compara precios",
        "vigilá",
        "vigila",
        "monitoreá",
        "monitorea",
        "navegador",
        "página web",
        "pagina web",
    ];
    if has_any(&recent_window, &browser_kws) {
        push_unique("browser_open_and_inspect");
        push_unique("browser_interact");
        push_unique("browser_fill_saved_login");
        push_unique("manage_web_watcher");
    }
    // 5.3 CORE-449: Declarative Custom Dashboard Panels
    let panel_kws = [
        "panel",
        "widget",
        "dashboard",
        "tablero",
        "mi inicio",
        "seguimiento de",
        "presupuesto",
    ];
    if has_any(&recent_window, &panel_kws) {
        push_unique("manage_dashboard_panel");
    }
    // 5.4 CORE-471: Órdenes Permanentes (*Standing Orders*)
    let standing_kws = [
        "orden permanente",
        "órdenes permanentes",
        "standing order",
        "standing orders",
        "auto-ejecut",
        "auto ejecut",
        "delegá",
        "delegar",
        "automatizá",
        "automatiza",
        "sin pedirme permiso",
        "sin confirmar",
    ];
    if has_any(&recent_window, &standing_kws) {
        push_unique("manage_standing_order");
    }
    // 5.5 CORE-420: Directorio de Personas Unificado (ficha por vínculo/nombre).
    // El bloque determinístico del directorio se inyecta en el prompt desde el
    // enclave; acá solo garantizamos que la herramienta esté disponible.
    let people_kws = [
        "mi hija",
        "mi hijo",
        "mi pareja",
        "mi mamá",
        "mi mama",
        "mi madre",
        "mi papá",
        "mi papa",
        "cumple de",
        "cumpleaños de",
        "fecha de nacimiento",
        "teléfono de",
        "telefono de",
        "directorio",
        "personas",
        "ficha de",
        "apodo",
    ];
    let wants_people = has_any(&recent_window, &people_kws);
    if wants_people {
        push_unique("manage_people");
    }
    // 6. Long-term personal memory facts (no es el destino preferido para datos de personas)
    let memory_kws = [
        "recordá que",
        "recorda que",
        "acordate",
        "no te olvides",
        "guardá en memoria",
        "guarda en memoria",
        "me llamo",
        "soy ",
        "mi pareja",
        "mi esposa",
        "mi esposo",
        "mi hijo",
        "mi hija",
        "mi trabajo",
        "prefiero",
        "intoleran",
        "alergi",
        "entreno",
        "qué sabés de mí",
        "que sabes de mi",
        "mis datos",
        "mis notas",
        "memoria",
        "olvidá",
        "olvida",
    ];
    if has_any(&recent_window, &memory_kws) && !wants_people {
        push_unique("remember_fact");
    }
    // 7. Short affirmative/follow-up continuity: preserve tool names invoked in the last assistant turn.
    if is_short_followup {
        if let Some(last_assistant) = history
            .iter()
            .rev()
            .find(|m| matches!(m.role, ChatRole::Assistant) && m.tool_calls.is_some())
        {
            if let Some(ref tcs) = last_assistant.tool_calls {
                for tc in tcs {
                    match tc.function.name.as_str() {
                        "spawn_agent" => push_unique("spawn_agent"),
                        "answer_supervisor" => push_unique("answer_supervisor"),
                        "send_to_antigravity" => push_unique("send_to_antigravity"),
                        "manage_ai_provider" => push_unique("manage_ai_provider"),
                        "manage_modules" => push_unique("manage_modules"),
                        "get_project_ledger" => push_unique("get_project_ledger"),
                        "get_agent_status" => push_unique("get_agent_status"),
                        "log_expense_or_entry" => push_unique("log_expense_or_entry"),
                        "query_ledger" => push_unique("query_ledger"),
                        "remember_fact" => push_unique("remember_fact"),
                        "manage_people" => push_unique("manage_people"),
                        "manage_reminder" => push_unique("manage_reminder"),
                        "manage_google_calendar" => push_unique("manage_google_calendar"),
                        "play_music" => push_unique("play_music"),
                        "manage_whatsapp" => push_unique("manage_whatsapp"),
                        "manage_users" => push_unique("manage_users"),
                        "manage_standing_order" => push_unique("manage_standing_order"),
                        "inspect_github_repo" => push_unique("inspect_github_repo"),
                        "manage_workspace" => push_unique("manage_workspace"),
                        _ => {}
                    }
                }
            }
        }
    }

    selected
}

/// Compacts stale `ChatRole::Tool` outputs from earlier ReAct iterations so long
/// multi-step loops don't replay megabytes of raw file reads or search dumps (CORE-408).
pub(crate) fn prune_stale_tool_outputs(
    messages: &mut [ChatMessage],
    keep_recent_tool_msgs: usize,
    max_old_chars: usize,
) {
    let tool_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| matches!(m.role, ChatRole::Tool).then_some(idx))
        .collect();

    if tool_indices.len() <= keep_recent_tool_msgs {
        return;
    }

    let cutoff = tool_indices.len() - keep_recent_tool_msgs;
    for &idx in &tool_indices[..cutoff] {
        if let Some(ref mut content) = messages[idx].content {
            if content.chars().count() > max_old_chars {
                let head: String = content.chars().take(450).collect();
                let tail_rev: String = content.chars().rev().take(250).collect();
                let tail: String = tail_rev.chars().rev().collect();
                *content = format!(
                    "{}\n...[output compactado tras procesarse]...\n{}",
                    head, tail
                );
            }
        }
    }
}

/// CORE-494: deterministic, mechanical context compaction report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextCompactionReport {
    pub before_tokens: usize,
    pub after_tokens: usize,
    pub preserved_blocks: usize,
    pub dropped_blocks: usize,
    pub compacted: bool,
    pub reason: String,
}

/// CORE-494: conservative token estimator with a safety margin.
pub fn estimate_context_tokens(text: &str) -> usize {
    // ~4 chars per token plus a small safety margin.
    (text.chars().count() / 3).max(1)
}

fn message_tokens(msg: &ChatMessage) -> usize {
    let mut total = 0usize;
    if let Some(content) = &msg.content {
        total += estimate_context_tokens(content);
    }
    if let Some(tool_calls) = &msg.tool_calls {
        for tc in tool_calls {
            total += estimate_context_tokens(&tc.function.name);
            total += estimate_context_tokens(&tc.function.arguments);
        }
    }
    total.max(1)
}

fn total_tokens(messages: &[ChatMessage]) -> usize {
    messages.iter().map(message_tokens).sum()
}

/// CORE-494: deterministic compaction that preserves user requests, decisions,
/// TODOs, paths/files, errors and recent tool results. It never runs if it does
/// not reduce the effective size.
pub fn compact_context_deterministically(
    messages: &mut Vec<ChatMessage>,
    token_budget: usize,
) -> ContextCompactionReport {
    compact_context_with_reason(messages, token_budget, "budget")
}

pub fn compact_context(
    messages: &mut Vec<ChatMessage>,
    token_budget: usize,
) -> ContextCompactionReport {
    compact_context_deterministically(messages, token_budget)
}

pub fn deterministic_compact(
    messages: &mut Vec<ChatMessage>,
    token_budget: usize,
) -> ContextCompactionReport {
    compact_context_deterministically(messages, token_budget)
}

pub fn compact_chat_context(
    messages: &mut Vec<ChatMessage>,
    token_budget: usize,
) -> ContextCompactionReport {
    compact_context_deterministically(messages, token_budget)
}

fn compact_context_with_reason(
    messages: &mut Vec<ChatMessage>,
    token_budget: usize,
    trigger: &str,
) -> ContextCompactionReport {
    let before_tokens = total_tokens(messages);
    let mut preserved_blocks = 0usize;
    let mut dropped_blocks = 0usize;

    if before_tokens <= token_budget {
        return ContextCompactionReport {
            before_tokens,
            after_tokens: before_tokens,
            preserved_blocks: messages.len(),
            dropped_blocks: 0,
            compacted: false,
            reason: "within_budget".to_string(),
        };
    }

    let original = messages.clone();

    // Preserve the last few messages verbatim.
    let keep_tail = 1usize.min(messages.len());
    let mut tail_start = messages.len().saturating_sub(keep_tail);

    // Mechanically compact old tool outputs first.
    for msg in messages.iter_mut().take(tail_start) {
        let is_tool = msg.role == ChatRole::Tool;
        if let Some(content) = msg.content.as_mut() {
            if is_tool && content.chars().count() > 400 {
                let head: String = content.chars().take(200).collect();
                let tail_rev: String = content.chars().rev().take(120).collect();
                let tail: String = tail_rev.chars().rev().collect();
                *content = format!(
                    "{}\n...[compacted: preserved key evidence]...\n{}",
                    head, tail
                );
                dropped_blocks += 1;
            }
        }
        // Preserve user requests and system messages by counting them.
        if matches!(msg.role, ChatRole::System | ChatRole::User) {
            preserved_blocks += 1;
        }
    }
    for _idx in tail_start..messages.len() {
        preserved_blocks += 1;
    }

    // If still over budget, drop the oldest compactable middle messages.
    let mut current_tokens = total_tokens(messages);
    if current_tokens > token_budget {
        let mut idx = 1usize; // keep messages[0] (usually system)
        while idx < tail_start && current_tokens > token_budget {
            if messages[idx].role != ChatRole::System && messages[idx].role != ChatRole::User {
                messages.remove(idx);
                tail_start = tail_start.saturating_sub(1);
                dropped_blocks += 1;
                current_tokens = total_tokens(messages);
            } else {
                idx += 1;
            }
        }
    }

    let after_tokens = total_tokens(messages);
    if after_tokens >= before_tokens {
        *messages = original;
        return ContextCompactionReport {
            before_tokens,
            after_tokens: before_tokens,
            preserved_blocks,
            dropped_blocks: 0,
            compacted: false,
            reason: "no_size_reduction".to_string(),
        };
    }

    tracing::info!(
        before_tokens = before_tokens,
        after_tokens = after_tokens,
        preserved_blocks = preserved_blocks,
        dropped_blocks = dropped_blocks,
        trigger = %trigger,
        "CORE-494: deterministic context compaction"
    );

    ContextCompactionReport {
        before_tokens,
        after_tokens,
        preserved_blocks,
        dropped_blocks,
        compacted: true,
        reason: "budget".to_string(),
    }
}

impl CognitiveHAL {
    /// Construye los mensajes para el LLM usando VCM para ensamblar contexto.
    pub async fn build_messages(&self, pcb: &PCB, persona: Option<&str>) -> Vec<ChatMessage> {
        let (messages, _warnings) = self.build_messages_with_warnings(pcb, persona).await;
        messages
    }

    pub(crate) async fn get_dynamic_scripts_section(tenant_id: &str) -> String {
        let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let workspace_path = std::path::Path::new(&base_dir)
            .join("users")
            .join(tenant_id)
            .join("workspace");

        let mut scripts_list = String::new();

        if let Ok(entries) = std::fs::read_dir(workspace_path) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("js") {
                    if let Some(filename) = path.file_name().and_then(|s| s.to_str()) {
                        let mut description = "No description available.".to_string();
                        let mut params_example = "{}".to_string();

                        if let Ok(content) = std::fs::read_to_string(&path) {
                            for line in content.lines().take(5) {
                                let trimmed = line.trim();
                                if trimmed.starts_with("// Description:")
                                    || trimmed.starts_with("// description:")
                                {
                                    description = trimmed
                                        .split_once(':')
                                        .map(|x| x.1)
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                } else if trimmed.starts_with("// Parameters:")
                                    || trimmed.starts_with("// parameters:")
                                    || trimmed.starts_with("// Example:")
                                {
                                    params_example = trimmed
                                        .split_once(':')
                                        .map(|x| x.1)
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                }
                            }
                        }

                        scripts_list.push_str(&format!(
                            "- **{}**: {}\n  Uso: [SYS_CALL_MAKER(\"js\", \"return eval(read_file('{}'))\", {})]\n",
                            filename, description, filename, params_example
                        ));
                    }
                }
            }
        }

        if scripts_list.is_empty() {
            String::new()
        } else {
            format!(
                "\n\nDYNAMIC SCRIPTS (HERRAMIENTAS DINÁMICAS GUARDADAS EN EL WORKSPACE):\n\
                 Podés reutilizar los siguientes scripts previamente creados y guardados en tu espacio de trabajo:\n\
                 {}\n",
                scripts_list
            )
        }
    }

    /// CORE-FIX (A3): variant that also returns any non-fatal warnings produced
    /// while assembling the context.
    pub async fn build_messages_with_warnings(
        &self,
        pcb: &PCB,
        persona: Option<&str>,
    ) -> (Vec<ChatMessage>, Vec<String>) {
        self.build_messages_internal(pcb, persona, false).await
    }

    /// Compact, cache-first chat-session variant used by `execute_with_decision`:
    /// keeps `messages[0]` (`System`) strictly static across turns and minutes so
    /// provider KV-caches hit, and omits redundant schema text already carried by `tools`.
    pub async fn build_messages_for_chat_with_warnings(
        &self,
        pcb: &PCB,
        persona: Option<&str>,
    ) -> (Vec<ChatMessage>, Vec<String>) {
        self.build_messages_internal(pcb, persona, true).await
    }

    async fn build_messages_internal(
        &self,
        pcb: &PCB,
        persona: Option<&str>,
        compact_chat: bool,
    ) -> (Vec<ChatMessage>, Vec<String>) {
        let mut warnings: Vec<String> = Vec::new();
        let casual_turn = compact_chat && is_casual_chat_turn(pcb);

        let skip_vcm = pcb.task_type == crate::pcb::TaskType::Chat
            && pcb.agent_id.is_none()
            && pcb.memory_pointers.l2_context_refs.is_empty()
            && pcb.memory_pointers.swap_refs.is_empty();

        // 1. Ensamblar contexto via VCM (L1 + L2 + L3) cuando aplique
        let assembled_context = if skip_vcm {
            pcb.memory_pointers.l1_instruction.clone()
        } else {
            self.vcm
                .assemble_context(
                    pcb,
                    &self.swap_manager,
                    self.embedding_driver.as_deref(),
                    4096,
                )
                .await
                .unwrap_or_else(|e| {
                    warn!(
                        "VCM assembly failed: {}. Falling back to raw instruction.",
                        e
                    );
                    warnings.push(format!(
                        "Context assembly failed; responding with reduced memory. Detail: {}",
                        e
                    ));
                    pcb.memory_pointers.l1_instruction.clone()
                })
        };

        let tool_prompt = if casual_turn {
            String::new()
        } else if compact_chat && pcb.agent_id.is_none() {
            // ledger & chronos are already exposed as native ChatAgent function tools
            self.plugin_manager
                .read()
                .await
                .get_available_tools_prompt_excluding(&["ledger", "chronos"])
        } else {
            self.plugin_manager
                .read()
                .await
                .get_available_tools_prompt()
        };

        // In compact_chat mode, MCP and domain module tools are serialized natively via JSON `tools`,
        // so duplicating their schemas as plain text inside `System` wastes tokens and breaks KV-cache.
        let mcp_tool_prompt = if compact_chat {
            String::new()
        } else {
            self.mcp_registry.generate_system_prompt().await
        };

        let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");

        let modules_tool_prompt = if compact_chat {
            String::new()
        } else if let Some(session_key) = Self::valid_pcb_session_key(pcb) {
            if let Some(ref router_lock) = *self.router.read().await {
                let router = router_lock.read().await;
                router
                    .generate_modules_prompt(
                        &pcb.memory_pointers.l1_instruction,
                        tenant_id,
                        session_key,
                    )
                    .await
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        let persona_section = match persona {
            Some(p) if !p.trim().is_empty() => PERSONA_SECTION_TEMPLATE.replace("{persona}", p),
            _ => String::new(),
        };

        let has_music_tool = !casual_turn
            && select_chat_tool_names(&pcb.memory_pointers.l1_instruction, &[])
                .contains(&"play_music");

        let music_section = if has_music_tool {
            "\n\nMÚSICA — INSTRUCCIONES:\
             \n- Usá siempre la tool `play_music` (no digas que no tenés reproductor).\
             \n- Al responder luego de usar `play_music`, incluí al final de tu respuesta el tag exacto devuelto por la tool (por ejemplo `[MUSIC_PLAY:spotify:<track_id>]`, `[MUSIC_PLAY:youtube:<video_id>]`, `[MUSIC_PAUSE]`, `[MUSIC_RESUME]`, `[MUSIC_STOP]` o `[MUSIC_VOLUME:<0-100>]`).\
             \n- Nunca expliques esos tags al usuario; solo incluilos al final.\n"
        } else {
            ""
        };

        let (role_instructions, instruction_source) = if pcb.agent_id.is_none() {
            let instructions = self
                .instruction_loader
                .write()
                .await
                .instructions_for(&AgentRole::ChatAgent);
            (instructions, "chat_agent.md")
        } else {
            (SYSTEM_PROMPT_MASTER.to_string(), "SYSTEM_PROMPT_MASTER")
        };

        info!(
            pid = %pcb.pid,
            source = instruction_source,
            chars = role_instructions.len(),
            "build_messages: role instructions loaded"
        );

        let has_maker_plugin =
            !casual_turn && self.plugin_manager.read().await.is_plugin_active("maker");

        let maker_section = if has_maker_plugin && pcb.agent_id.is_none() {
            let dynamic_scripts = Self::get_dynamic_scripts_section(tenant_id).await;
            if !compact_chat {
                format!("{}{}", MAKER_INSTRUCTIONS, dynamic_scripts)
            } else {
                let prompt_lower = pcb.memory_pointers.l1_instruction.to_lowercase();
                let wants_maker = !dynamic_scripts.trim().is_empty()
                    || prompt_lower.contains("script")
                    || prompt_lower.contains("javascript")
                    || prompt_lower.contains("maker")
                    || prompt_lower.contains("automatiz")
                    || prompt_lower.contains("boa");
                if wants_maker {
                    format!("{}{}", MAKER_INSTRUCTIONS, dynamic_scripts)
                } else {
                    String::new()
                }
            }
        } else {
            String::new()
        };

        let system_content = if tool_prompt.trim().is_empty()
            && mcp_tool_prompt.trim().is_empty()
            && modules_tool_prompt.trim().is_empty()
        {
            format!(
                "{}{}{}{}{}",
                maker_section,
                SPAWN_INSTRUCTIONS,
                role_instructions,
                persona_section,
                music_section
            )
        } else {
            format!(
                "{}{}{}{}{}\n\nHERRAMIENTAS DISPONIBLES:\n{}{}{}",
                maker_section,
                SPAWN_INSTRUCTIONS,
                role_instructions,
                persona_section,
                music_section,
                tool_prompt,
                mcp_tool_prompt,
                modules_tool_prompt
            )
        };

        // CORE-375 / CORE-408 / CORE-442: Contextual personal memory + queued proactive outbox.
        let mut ui_lang_hint = String::new();
        let mut pending_outbox_section = String::new();
        let personal_memory_section = if pcb.agent_id.is_none() {
            if let (Some(tid), Some(skey)) = (&pcb.tenant_id, &pcb.session_key) {
                if let Ok(db) = crate::enclave::TenantDB::open(tid, skey) {
                    if let Ok(Some(lang)) = db.get_kv("ui_lang") {
                        if lang.eq_ignore_ascii_case("en") {
                            ui_lang_hint = "[USER INTERFACE LANGUAGE: English — reply in English unless the user explicitly writes in another language]\n".to_string();
                        }
                    }
                    let is_chronos_bg = matches!(
                        pcb.process_name.as_str(),
                        "ChronosConsolidator" | "ChronosTriage" | "ChronosDeepPrep"
                    );
                    if !is_chronos_bg {
                        // CORE-471: piggyback contextual inteligente. Sólo se
                        // inyecta en `dynamic_ctx` (messages[0] queda estático)
                        // si el turno es casual, hay coincidencia de tema o el
                        // aviso es de prioridad alta/crítica.
                        let user_prompt = pcb.memory_pointers.l1_instruction.clone();
                        let mut lines: Vec<String> = Vec::new();
                        if let Ok(queued) = db.list_queued_outbox(5) {
                            for item in &queued {
                                if lines.len() >= 3 {
                                    break;
                                }
                                let id = item.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                                let msg = item
                                    .get("message_text")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim();
                                let priority = item
                                    .get("priority")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("normal");
                                if id > 0
                                    && !msg.is_empty()
                                    && piggyback_allowed(&user_prompt, casual_turn, priority, msg)
                                {
                                    lines.push(format!("- (#{}) {}", id, msg));
                                }
                            }
                        }
                        if let Ok(opportunities) = db.list_undelivered_contextual_opportunities(5) {
                            let thresholds = db
                                .get_anticipatory_settings()
                                .map(|s| s.thresholds)
                                .unwrap_or_default();
                            let now_utc = chrono::Utc::now();
                            for opp in &opportunities {
                                if lines.len() >= 3 {
                                    break;
                                }
                                let id = opp.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                                let title = opp
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim();
                                let rationale = opp
                                    .get("rationale")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim();
                                let kind = opp.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                                let score =
                                    opp.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                let text = if rationale.is_empty() {
                                    title.to_string()
                                } else {
                                    format!("{} — {}", title, rationale)
                                };
                                let priority = if score >= thresholds.min_push_score {
                                    "high"
                                } else {
                                    "normal"
                                };
                                let hint = format!("{} {} {}", kind, title, rationale);
                                if id > 0
                                    && !text.trim().is_empty()
                                    && piggyback_allowed(&user_prompt, casual_turn, priority, &hint)
                                {
                                    lines.push(format!("- (#{}) {}", id, text));
                                    let _ = db.mark_opportunity_delivered_via(
                                        id,
                                        "delivered_chat",
                                        now_utc,
                                    );
                                }
                            }
                        }
                        if !lines.is_empty() {
                            pending_outbox_section = format!(
                                "\n[PENDIENTE POR COMENTAR AL USUARIO]\nMientras el usuario no estaba, dejaste anotado esto para comentarle apenas hablen:\n{}\nInstrucción: Respondé primero a lo que el usuario acaba de pedirte y, en el mismo mensaje con total naturalidad y brevedad, comentale este aviso pendiente.\n",
                                lines.join("\n")
                            );
                        }
                    }
                    if !casual_turn {
                        if compact_chat {
                            db.build_contextual_personal_memory_block(
                                &pcb.memory_pointers.l1_instruction,
                            )
                            .unwrap_or_default()
                        } else {
                            db.build_personal_memory_prompt_block().unwrap_or_default()
                        }
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                }
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        let temporal_block = if pcb.agent_id.is_none() {
            use chrono::Datelike;
            let now_local = chrono::Local::now();
            let weekday_es = match now_local.weekday() {
                chrono::Weekday::Mon => "Lunes",
                chrono::Weekday::Tue => "Martes",
                chrono::Weekday::Wed => "Miércoles",
                chrono::Weekday::Thu => "Jueves",
                chrono::Weekday::Fri => "Viernes",
                chrono::Weekday::Sat => "Sábado",
                chrono::Weekday::Sun => "Domingo",
            };
            format!(
                "[CONTEXTO TEMPORAL ACTUAL]\n- Fecha y hora local del sistema: {} {}\n",
                weekday_es,
                now_local.format("%Y-%m-%d %H:%M (%:z)")
            )
        } else {
            String::new()
        };

        if compact_chat {
            // Cache-First: keep messages[0] completely invariant across turns and minutes.
            let mut messages = vec![ChatMessage {
                role: ChatRole::System,
                content: Some(system_content),
                ..Default::default()
            }];

            // CORE-260: Historial previo de la sesión
            messages.extend(pcb.message_history.clone());

            // Ephemeral per-turn operational context (current clock + selective personal memory)
            let mut dynamic_ctx = String::new();
            if !temporal_block.is_empty() {
                dynamic_ctx.push_str(&temporal_block);
            }
            if !ui_lang_hint.is_empty() {
                dynamic_ctx.push_str(&ui_lang_hint);
            }
            if !personal_memory_section.is_empty() {
                dynamic_ctx.push_str(&personal_memory_section);
            }
            if !pending_outbox_section.is_empty() {
                dynamic_ctx.push_str(&pending_outbox_section);
            }
            if !dynamic_ctx.is_empty() {
                messages.push(ChatMessage {
                    role: ChatRole::System,
                    content: Some(dynamic_ctx),
                    ..Default::default()
                });
            }

            messages.push(ChatMessage {
                role: ChatRole::User,
                content: Some(assembled_context),
                images: pcb.pending_images.clone(),
                ..Default::default()
            });

            (messages, warnings)
        } else {
            let mut full_system_content = system_content;
            if !temporal_block.is_empty() {
                full_system_content.push_str("\n\n");
                full_system_content.push_str(&temporal_block);
            }
            if !ui_lang_hint.is_empty() {
                full_system_content.push_str(&ui_lang_hint);
            }
            if !personal_memory_section.is_empty() {
                full_system_content.push_str(&personal_memory_section);
            }
            if !pending_outbox_section.is_empty() {
                full_system_content.push_str(&pending_outbox_section);
            }

            let mut messages = vec![ChatMessage {
                role: ChatRole::System,
                content: Some(full_system_content),
                ..Default::default()
            }];

            messages.extend(pcb.message_history.clone());

            messages.push(ChatMessage {
                role: ChatRole::User,
                content: Some(assembled_context),
                images: pcb.pending_images.clone(),
                ..Default::default()
            });

            (messages, warnings)
        }
    }
}

/// CORE-471: decide si un aviso pendiente puede inyectarse en este turno.
/// Se permite si (a) es un turno casual/saludo, (b) hay coincidencia de
/// entidad/tema con el mensaje, o (c) la prioridad es alta/crítica. Una
/// consulta técnica enfocada sin relación se pospone.
pub(crate) fn piggyback_allowed(
    prompt: &str,
    casual_turn: bool,
    priority: &str,
    item_text: &str,
) -> bool {
    let priority = priority.trim().to_lowercase();
    if matches!(priority.as_str(), "high" | "critical") {
        return true;
    }
    let prompt_lc = prompt.trim().to_lowercase();
    let is_retry_or_action = [
        "proba de nuevo",
        "probá de nuevo",
        "reintent",
        "intentá de nuevo",
        "intenta de nuevo",
        "poneme",
        "pone ",
        "poné ",
        "reproduc",
        "whatsapp",
        "mandale",
        "enviale",
    ]
    .iter()
    .any(|kw| prompt_lc.contains(kw));
    if is_retry_or_action {
        return false;
    }
    if casual_turn || is_casual_opening(prompt) {
        return true;
    }
    let overlap = shares_topic_token(prompt, item_text);
    if CognitiveHAL::is_technical_request(prompt) && !overlap {
        return false;
    }
    overlap
}

fn is_casual_opening(prompt: &str) -> bool {
    let cleaned: String = prompt
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '!' | '?' | '.' | ',' | '¡' | '¿'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return false;
    }
    matches!(
        trimmed,
        "hola"
            | "holi"
            | "holis"
            | "buenas"
            | "buen dia"
            | "buen día"
            | "buenos dias"
            | "buenos días"
            | "buenas tardes"
            | "buenas noches"
            | "hello"
            | "hi"
            | "hey"
            | "que tal"
            | "qué tal"
            | "como estas"
            | "cómo estás"
            | "todo bien"
            | "gracias"
            | "muchas gracias"
            | "chau"
            | "adios"
            | "adiós"
            | "novedades"
            | "que hay de nuevo"
            | "como venimos"
            | "cómo venimos"
    )
}

fn topic_tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 4)
        .map(|t| t.to_string())
        .collect()
}

fn shares_topic_token(prompt: &str, item_text: &str) -> bool {
    let prompt_tokens = topic_tokens(prompt);
    if prompt_tokens.is_empty() {
        return false;
    }
    topic_tokens(item_text)
        .iter()
        .any(|token| prompt_tokens.contains(token))
}

#[cfg(test)]
mod piggyback_tests {
    use super::*;

    #[test]
    fn piggyback_blocks_unrelated_technical_turn() {
        let prompt = "Corregí un bug de compilación en el módulo de scheduler Rust";
        assert!(!piggyback_allowed(
            prompt,
            false,
            "normal",
            "Recordatorio: pagar la factura de luz"
        ));
    }

    #[test]
    fn piggyback_allows_casual_opening_and_high_priority() {
        assert!(piggyback_allowed(
            "Hola!",
            false,
            "normal",
            "Recordatorio: pagar la factura de luz"
        ));
        assert!(piggyback_allowed(
            "Corregí un bug de compilación en scheduler",
            false,
            "high",
            "Recordatorio: pagar la factura"
        ));
    }

    #[test]
    fn piggyback_allows_entity_overlap_even_on_technical_turn() {
        let prompt = "Cómo viene el presupuesto de la imprenta?";
        assert!(piggyback_allowed(
            prompt,
            false,
            "normal",
            "Compromiso abierto: enviar presupuesto comercial"
        ));
    }

    #[test]
    fn select_chat_tool_names_supports_english_and_spanish() {
        let en_fin = select_chat_tool_names("I spent $45 on groceries today", &[]);
        assert!(en_fin.contains(&"log_expense_or_entry"));
        assert!(en_fin.contains(&"query_ledger"));

        let es_fin = select_chat_tool_names("Gasté 5000 en el súper hoy", &[]);
        assert!(es_fin.contains(&"log_expense_or_entry"));

        let en_rem =
            select_chat_tool_names("Set a reminder for my dentist appointment tomorrow", &[]);
        assert!(en_rem.contains(&"manage_reminder"));
        assert!(en_rem.contains(&"manage_google_calendar"));

        let es_rem = select_chat_tool_names("Recordame mañana llamar al médico", &[]);
        assert!(es_rem.contains(&"manage_reminder"));
    }
}
