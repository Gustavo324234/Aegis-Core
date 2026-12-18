"""Shared configuration and helpers for the Aegis agent sandbox."""

from __future__ import annotations

import time
from pathlib import Path
from typing import Dict, List


BASE_DIR = Path(__file__).resolve().parent
WORKSPACE_DIR = BASE_DIR / "workspace"
PROMPTS_DIR = BASE_DIR / "prompts"
ENV_PATH = BASE_DIR.parent.parent / ".env"
LOG_FILE = BASE_DIR / "sandbox.log"
MEMORY_FILE = WORKSPACE_DIR / "aegis_memory.json"


def log_event(message: str) -> None:
    """Appends an event to the persistent sandbox.log file."""
    timestamp = time.strftime("%Y-%m-%d %H:%M:%S")
    with open(LOG_FILE, "a", encoding="utf-8") as f:
        f.write(f"[{timestamp}] {message}\n")


def load_env(env_file: Path) -> Dict[str, List[str]]:
    env: Dict[str, List[str]] = {}
    if not env_file.exists():
        return env
    with open(env_file, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                k, v = line.split("=", 1)
                keys = [item.strip() for item in v.split(",") if item.strip()]
                env[k.strip()] = keys
    return env