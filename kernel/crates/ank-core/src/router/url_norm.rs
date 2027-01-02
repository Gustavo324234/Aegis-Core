use super::catalog::ModelEntry;

/// Canonicalises a provider identifier so downstream matches (catalog lookups,
/// key pool, ToolRegistry, discovery, circuit breaker) never silently disagree
/// on casing, punctuation, or branding aliases.
///
/// Prevents silent mismatches across subsystems (e.g. `"gemini"` vs `"google"`
/// hitting different code paths, or `"openai"` vs `"OPENAI"` missing sticky-cache
/// lookups).
///
/// Always returns lowercase, no punctuation/whitespace, and maps common
/// aliases to a single canonical id:
/// - `"google"`, `"google ai"`, `"googleai"`, `"google-ai-studio"` → `"gemini"`
/// - `"claude"` → `"anthropic"`
/// - `"open-router"`, `"open_router"` → `"openrouter"`
/// - `"grok"` → `"xai"`
/// - `"ollama-cloud"`, `"ollamacloud"` → `"ollama_cloud"`
///
/// Anything else falls through as lowercased-with-stripped-punctuation.
pub fn normalize_provider_id(raw: &str) -> String {
    let lowered = raw.trim().to_lowercase();
    let stripped: String = lowered
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .collect();
    match stripped.as_str() {
        // Gemini family
        "google" | "googleai" | "googleaistudio" | "gemini" | "gemininative" => {
            "gemini".to_string()
        }
        // Anthropic — accept Claude branding
        "anthropic" | "claude" => "anthropic".to_string(),
        // OpenAI
        "openai" | "gpt" => "openai".to_string(),
        // OpenRouter
        "openrouter" => "openrouter".to_string(),
        // xAI (also referred to as Grok)
        "xai" | "grok" => "xai".to_string(),
        // Ollama variants
        "ollama" => "ollama".to_string(),
        "ollamacloud" => "ollama_cloud".to_string(),
        // Local OpenAI-compatible inference servers
        "lmstudio" => "lm_studio".to_string(),
        "llama.cpp" | "llamacpp" | "llamaserver" => "llama_cpp".to_string(),
        "vllm" => "vllm".to_string(),
        "mlx" | "mlxlocal" | "mlxlm" => "mlx".to_string(),
        // Mistral
        "mistral" | "mistralai" => "mistral".to_string(),
        // DeepSeek
        "deepseek" => "deepseek".to_string(),
        // Groq / Qwen — no aliases, just normalised casing
        "groq" => "groq".to_string(),
        "qwen" => "qwen".to_string(),
        // Router v3 Phase 3 (CORE-515): universal free/low-cost providers
        "cerebras" | "cerebrasai" => "cerebras".to_string(),
        "sambanova" | "sambanovacloud" => "sambanova".to_string(),
        "github" | "githubmodels" | "ghmodels" => "github_models".to_string(),
        // Unknown — return the stripped lowercase form so downstream behaves
        // consistently for whatever the user typed.
        _ => stripped,
    }
}

/// Returns the model ID as expected by the provider's native API.
/// Strips the leading "provider/" prefix for APIs that don't use it.
/// OpenRouter is the exception — it expects the full "org/model" format.
pub fn bare_model_id(model_id: &str, provider: &str) -> String {
    match provider {
        // OpenRouter expects the full "org/model" format natively
        "openrouter" => model_id.to_string(),
        // All other providers call their own native API, which expects the
        // model id WITHOUT the synthetic "provider/" prefix. But only strip
        // the prefix when it actually IS the provider id — some real model ids
        // contain a slash that the provider expects verbatim (e.g. groq serves
        // "qwen/qwen3-32b"). Stripping unconditionally turned that into
        // "qwen3-32b" → 404 model_not_found.
        _ => match model_id.split_once('/') {
            Some((prefix, bare))
                if normalize_provider_id(prefix) == normalize_provider_id(provider) =>
            {
                bare.to_string()
            }
            _ => model_id.to_string(),
        },
    }
}

/// CORE-361: Default OpenAI-compatible chat-completions URL for each canonical provider.
pub(super) fn provider_default_chat_url(provider: &str) -> String {
    match normalize_provider_id(provider).as_str() {
        "openai" => "https://api.openai.com/v1/chat/completions".to_string(),
        "groq" => "https://api.groq.com/openai/v1/chat/completions".to_string(),
        "ollama" => "http://localhost:11434/v1/chat/completions".to_string(),
        "ollama_cloud" => "https://ollama.com/v1/chat/completions".to_string(),
        "lm_studio" => "http://localhost:1234/v1/chat/completions".to_string(),
        "llama_cpp" => "http://localhost:8080/v1/chat/completions".to_string(),
        "vllm" => "http://localhost:8001/v1/chat/completions".to_string(),
        "mlx" => "http://localhost:8080/v1/chat/completions".to_string(),
        "anthropic" => "https://api.anthropic.com/v1/chat/completions".to_string(),
        "deepseek" => "https://api.deepseek.com/v1/chat/completions".to_string(),
        "mistral" => "https://api.mistral.ai/v1/chat/completions".to_string(),
        "xai" => "https://api.x.ai/v1/chat/completions".to_string(),
        "qwen" => {
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions".to_string()
        }
        "gemini" => {
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions".to_string()
        }
        "cerebras" => "https://api.cerebras.ai/v1/chat/completions".to_string(),
        "sambanova" => "https://api.sambanova.ai/v1/chat/completions".to_string(),
        "github_models" => "https://models.github.ai/inference/chat/completions".to_string(),
        "openrouter" => "https://openrouter.ai/api/v1/chat/completions".to_string(),
        _ => "https://openrouter.ai/api/v1/chat/completions".to_string(),
    }
}

#[allow(dead_code)]
pub(super) fn entry_api_url(entry: &ModelEntry) -> String {
    provider_default_chat_url(&entry.provider)
}

/// CORE-FIX (F) / CORE-361: normalise a stored/user-supplied chat URL so it points
/// at the OpenAI-compatible `/chat/completions` endpoint that `CloudProxyDriver` speaks.
pub(crate) fn normalize_chat_api_url(provider: &str, url: String) -> String {
    let p = normalize_provider_id(provider);
    let trimmed = url.trim_end_matches('/');
    if matches!(
        p.as_str(),
        "ollama" | "ollama_cloud" | "lm_studio" | "llama_cpp" | "vllm" | "mlx"
    ) {
        if let Some(base) = trimmed.strip_suffix("/api/chat") {
            return format!("{}/v1/chat/completions", base.trim_end_matches('/'));
        }
        if trimmed.ends_with("/v1") {
            return format!("{}/chat/completions", trimmed);
        }
        if !trimmed.ends_with("/chat/completions") {
            return format!("{}/v1/chat/completions", trimmed);
        }
        return trimmed.to_string();
    }

    if p == "anthropic" {
        if let Some(base) = trimmed.strip_suffix("/v1/messages") {
            return format!("{}/v1/chat/completions", base.trim_end_matches('/'));
        }
    }

    if matches!(
        p.as_str(),
        "openai"
            | "openrouter"
            | "groq"
            | "deepseek"
            | "mistral"
            | "xai"
            | "anthropic"
            | "gemini"
            | "qwen"
            | "cerebras"
            | "sambanova"
            | "github_models"
    ) && (trimmed.ends_with("/v1")
        || trimmed.ends_with("/v1beta/openai")
        || trimmed.ends_with("/compatible-mode/v1")
        || trimmed.ends_with("/inference"))
    {
        return format!("{}/chat/completions", trimmed);
    }

    url
}
