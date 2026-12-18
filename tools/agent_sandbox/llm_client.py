"""LLM client with key rotation and provider fallback."""

from __future__ import annotations

import threading
import time
from typing import Any, Dict, List, Optional

import requests

from tools.agent_sandbox.config import ENV_PATH, load_env


class LLMClient:
    def __init__(self, provider: str = "gemini", model: Optional[str] = None):
        self.env = load_env(ENV_PATH)
        self.provider = provider
        self.key_idx = 0
        self.lock = threading.Lock()

        if provider == "gemini":
            self.api_keys = self.env.get("GEMINI_API_KEYS") or self.env.get("GEMINI_API_KEY", [])
            self.api_url = "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
            self.model = model or "gemini-3.6-flash"
        elif provider == "openrouter":
            self.api_keys = self.env.get("OPENROUTER_API_KEYS") or self.env.get("OPENROUTER_API_KEY", [])
            self.api_url = "https://openrouter.ai/api/v1/chat/completions"
            self.model = model or "openrouter/free"
        elif provider == "groq":
            self.api_keys = self.env.get("GROQ_API_KEYS") or self.env.get("GROQ_API_KEY", [])
            self.api_url = "https://api.groq.com/openai/v1/chat/completions"
            self.model = model or "openai/gpt-oss-120b"
        else:
            raise ValueError(f"Unknown provider: {provider}")

        if not self.api_keys:
            raise ValueError(f"API key for {provider} not found in {ENV_PATH}")

        # Configure automatic cross-provider fallback (Gemini <-> OpenRouter)
        if provider == "gemini":
            self.fallback_keys = self.env.get("OPENROUTER_API_KEYS") or self.env.get("OPENROUTER_API_KEY", [])
            self.fallback_url = "https://openrouter.ai/api/v1/chat/completions"
            self.fallback_model = "google/gemini-2.5-flash"
        else:
            self.fallback_keys = self.env.get("GEMINI_API_KEYS") or self.env.get("GEMINI_API_KEY", [])
            self.fallback_url = "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
            self.fallback_model = "gemini-2.5-flash"

    def chat_completion(
        self,
        messages: List[Dict[str, Any]],
        tools: Optional[List[Dict[str, Any]]] = None,
        temperature: float = 0.2,
        max_tokens: int = 2048,
    ) -> Dict[str, Any]:
        num_keys = len(self.api_keys)
        last_err = "Unknown error"

        for attempt in range(max(num_keys, 3)):
            with self.lock:
                current_key = self.api_keys[self.key_idx % num_keys]

            headers = {
                "Authorization": f"Bearer {current_key}",
                "Content-Type": "application/json",
            }
            payload = {
                "model": self.model,
                "messages": messages,
                "temperature": temperature,
                "max_tokens": max_tokens,
            }
            if tools:
                payload["tools"] = tools

            start_time = time.time()
            try:
                resp = requests.post(self.api_url, json=payload, headers=headers, timeout=30)
                elapsed = time.time() - start_time
                if resp.status_code in (429, 500, 502, 503, 504):
                    last_err = f"HTTP {resp.status_code}: {resp.text[:200]}"
                    with self.lock:
                        self.key_idx = (self.key_idx + 1) % num_keys
                    time.sleep(1.0)
                    continue

                if resp.status_code != 200:
                    return {
                        "error": f"HTTP {resp.status_code}: {resp.text}",
                        "elapsed": elapsed,
                    }
                data = resp.json()
                choice = data["choices"][0]["message"]
                usage = data.get("usage", {})
                return {
                    "role": choice.get("role", "assistant"),
                    "content": choice.get("content"),
                    "tool_calls": choice.get("tool_calls"),
                    "usage": usage,
                    "elapsed": elapsed,
                }
            except Exception as e:
                last_err = str(e)
                time.sleep(0.5)

        # Fallback to secondary provider if primary provider is overloaded (503/429)
        if self.fallback_keys:
            for fb_key in self.fallback_keys[:2]:
                headers = {
                    "Authorization": f"Bearer {fb_key}",
                    "Content-Type": "application/json",
                }
                payload = {
                    "model": self.fallback_model,
                    "messages": messages,
                    "temperature": temperature,
                    "max_tokens": max_tokens,
                }
                if tools:
                    payload["tools"] = tools
                start_time = time.time()
                try:
                    resp = requests.post(self.fallback_url, json=payload, headers=headers, timeout=30)
                    elapsed = time.time() - start_time
                    if resp.status_code == 200:
                        data = resp.json()
                        choice = data["choices"][0]["message"]
                        return {
                            "role": choice.get("role", "assistant"),
                            "content": choice.get("content"),
                            "tool_calls": choice.get("tool_calls"),
                            "usage": data.get("usage", {}),
                            "elapsed": elapsed,
                        }
                except Exception:
                    pass

        return {"error": f"All keys/fallbacks exhausted. Last error: {last_err}", "elapsed": 0}