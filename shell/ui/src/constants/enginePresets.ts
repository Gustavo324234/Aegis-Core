export const PROVIDER_PRESETS = {
  openai: {
    label: "OpenAI",
    url: "https://api.openai.com/v1/chat/completions",
    model: "gpt-4o",
    keyLink: "https://platform.openai.com/api-keys",
    provider: "openai"
  },
  anthropic: {
    label: "Anthropic",
    // CORE-FIX: route Anthropic through OpenRouter's OpenAI-compat endpoint.
    // The backend CloudProxyDriver only speaks OpenAI-compat shape; it does
    // NOT know how to talk to api.anthropic.com/v1/messages (different
    // request format). Bundled models.yaml already routes anthropic/* via
    // OpenRouter — this preset now matches that. The user pastes their
    // Anthropic key into OpenRouter's "Anthropic" provider settings (or
    // uses an OpenRouter key directly).
    url: "https://openrouter.ai/api/v1/chat/completions",
    model: "anthropic/claude-sonnet-4-6",
    keyLink: "https://openrouter.ai/keys",
    provider: "anthropic"
  },
  groq: {
    label: "Groq",
    url: "https://api.groq.com/openai/v1/chat/completions",
    model: "openai/gpt-oss-120b",
    keyLink: "https://console.groq.com/keys",
    provider: "groq"
  },
  deepseek: {
    label: "DeepSeek",
    url: "https://api.deepseek.com/v1/chat/completions",
    model: "deepseek-chat",
    keyLink: "https://platform.deepseek.com/api_keys",
    provider: "deepseek"
  },
  grok: {
    label: "Grok (xAI)",
    url: "https://api.x.ai/v1/chat/completions",
    model: "grok-4.5",
    keyLink: "https://console.x.ai",
    provider: "grok"
  },
  openrouter: {
    label: "OpenRouter",
    url: "https://openrouter.ai/api/v1/chat/completions",
    model: "openrouter/free",
    keyLink: "https://openrouter.ai/keys",
    provider: "openrouter"
  },
  ollama: {
    // CORE-FIX: switched to /v1/chat/completions (OpenAI-compat shim) because
    // the cloud driver speaks OpenAI's SSE format. The native /api/chat
    // endpoint returns NDJSON without the `data: ` prefix, so the streaming
    // parser silently produced 0 tokens — the exact "model returned empty"
    // symptom from the smoke test with cogito-2.1:671b.
    label: "Ollama",
    url: "http://localhost:11434/v1/chat/completions",
    model: "llama3.2",
    keyLink: null,
    provider: "ollama"
  },
  ollama_cloud: {
    // CORE-FIX: same as Ollama local — point at the OpenAI-compat endpoint
    // (Ollama Cloud serves it at /v1) so streaming responses parse correctly.
    label: "Ollama Cloud",
    url: "https://ollama.com/v1/chat/completions",
    model: "llama3.3:70b-cloud",
    keyLink: "https://ollama.com/settings/api-keys",
    provider: "ollama_cloud"
  },
  lm_studio: {
    label: "LM Studio (Local)",
    url: "http://localhost:1234/v1/chat/completions",
    model: "local-model",
    keyLink: null,
    provider: "lm_studio"
  },
  llama_cpp: {
    label: "llama.cpp Server",
    url: "http://localhost:8080/v1/chat/completions",
    model: "local-model",
    keyLink: null,
    provider: "llama_cpp"
  },
  vllm: {
    label: "vLLM (Local)",
    url: "http://localhost:8001/v1/chat/completions",
    model: "local-model",
    keyLink: null,
    provider: "vllm"
  },
  mlx: {
    label: "MLX Server (Apple Silicon)",
    url: "http://localhost:8080/v1/chat/completions",
    model: "local-model",
    keyLink: null,
    provider: "mlx"
  },
  gemini: {
    label: "Gemini",
    url: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
    // CORE-FIX: default is gemini-2.5-flash. The previous default
    // (gemini-2.0-flash) was already a generation behind, and discovery now
    // pulls the real list from Google so the user picks the actual model.
    // This default is only used when discovery hasn't returned yet.
    model: "gemini-2.5-flash",
    keyLink: "https://aistudio.google.com/app/apikey",
    provider: "gemini"
  },
  cerebras: {
    label: "Cerebras",
    url: "https://api.cerebras.ai/v1/chat/completions",
    model: "llama-3.3-70b",
    keyLink: "https://cloud.cerebras.ai",
    provider: "cerebras"
  },
  sambanova: {
    label: "SambaNova",
    url: "https://api.sambanova.ai/v1/chat/completions",
    model: "Meta-Llama-3.3-70B-Instruct",
    keyLink: "https://cloud.sambanova.ai/apis",
    provider: "sambanova"
  },
  github_models: {
    label: "GitHub Models",
    url: "https://models.github.ai/inference/chat/completions",
    model: "openai/gpt-4.1-mini",
    keyLink: "https://github.com/settings/tokens",
    provider: "github_models"
  },
  mistral: {
    label: "Mistral",
    url: "https://api.mistral.ai/v1/chat/completions",
    model: "mistral-small-latest",
    keyLink: "https://console.mistral.ai/api-keys",
    provider: "mistral"
  },
  custom: {
    label: "Custom",
    url: "",
    model: "",
    keyLink: null,
    provider: "custom"
  },
} as const;

export type ProviderType = keyof typeof PROVIDER_PRESETS;

export const PROVIDER_SHORT_LABELS: Record<ProviderType, string> = {
  openai: "OpenAI",
  anthropic: "Anthropic",
  groq: "Groq",
  deepseek: "DeepSeek",
  grok: "Grok",
  openrouter: "OpenRouter",
  ollama: "Ollama",
  ollama_cloud: "Ollama Cloud",
  lm_studio: "LM Studio",
  llama_cpp: "llama.cpp",
  vllm: "vLLM",
  mlx: "MLX",
  gemini: "Gemini",
  cerebras: "Cerebras",
  sambanova: "SambaNova",
  github_models: "GitHub",
  mistral: "Mistral",
  custom: "Custom",
};
