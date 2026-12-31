#!/usr/bin/env python3
"""
Aegis OS — Wiring Audit Tool (stdlib only, UTF-8 safe).

Scans the repository to cross-reference:
1. Axum `.route(...)` declarations in `kernel/crates/ank-http/src/` vs client
   references in `shell/ui/src/`, `app/`, and `tools/`.
2. Agent tool names defined in `kernel/crates/ank-core/src/chal/tools/` vs
   references in `context_builder.rs` and `kernel/config/agents/chat_agent.md`.
3. WebSocket event names emitted in `ank-http/src/ws/` vs handled in
   `shell/ui/src/store/`.

Usage:
    python tools/audit_wiring.py --report
    python tools/audit_wiring.py --json
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path
from typing import Dict, List, Set, Tuple

REPO_ROOT = Path(__file__).resolve().parent.parent

ROUTE_RE = re.compile(r'\.route\(\s*"([^"]+)"')
TOOL_NAME_RE = re.compile(
    r'"([a-z][a-z0-9_]{2,})"\s*=>|"name"\s*:\s*"([a-z][a-z0-9_]{2,})"|fn\s+([a-z][a-z0-9_]{2,})_spec'
)
WS_EVENT_RE = re.compile(r'"event"\s*:\s*"([a-z][a-z0-9_]{2,})"')


def _read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


SKIP_DIRS = {
    "node_modules",
    "dist",
    "target",
    ".git",
    "server_data",
    ".venv",
    "venv",
    "__pycache__",
    ".expo",
    "build",
    ".gradle",
}


def _collect_files(base: Path, exts: Tuple[str, ...]) -> List[Path]:
    if not base.exists():
        return []
    out: List[Path] = []
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames[:] = [d for d in sorted(dirnames) if d not in SKIP_DIRS]
        dp = Path(dirpath)
        for fname in sorted(filenames):
            p = dp / fname
            if p.suffix.lower() in exts:
                out.append(p)
    return out


def _normalize_route_token(route: str) -> str:
    """Extracts the most distinctive static prefix/segment of an Axum route."""
    cleaned = route.strip()
    if not cleaned.startswith("/"):
        cleaned = "/" + cleaned
    # Strip trailing path parameters like /:id or /:tenant_id
    parts = [p for p in cleaned.split("/") if p and not p.startswith(":")]
    if not parts:
        return cleaned
    return "/" + "/".join(parts)


def scan_http_routes(root: Path) -> Dict[str, List[str]]:
    routes_dir = root / "kernel" / "crates" / "ank-http" / "src"
    rs_files = _collect_files(routes_dir / "routes", (".rs",)) + _collect_files(
        routes_dir / "ws", (".rs",)
    )

    declared: Set[str] = set()
    for f in rs_files:
        for match in ROUTE_RE.findall(_read_text(f)):
            if match.startswith("/"):
                declared.add(match)

    client_files = (
        _collect_files(root / "shell" / "ui" / "src", (".ts", ".tsx"))
        + _collect_files(root / "app", (".ts", ".tsx", ".js"))
        + _collect_files(root / "tools", (".py", ".ts", ".js"))
    )
    client_corpus = "\n".join(_read_text(f) for f in client_files)

    connected: List[str] = []
    unreferenced: List[str] = []
    for route in sorted(declared):
        token = _normalize_route_token(route)
        # Match either full normalized path or final static segment for nested routers
        tail = token.rstrip("/").split("/")[-1]
        if token in client_corpus or (len(tail) >= 4 and tail in client_corpus):
            connected.append(route)
        else:
            unreferenced.append(route)

    return {"connected": connected, "unreferenced": unreferenced}


def scan_agent_tools(root: Path) -> Dict[str, List[str]]:
    tools_dir = root / "kernel" / "crates" / "ank-core" / "src" / "chal" / "tools"
    tool_files = _collect_files(tools_dir, (".rs",))
    tool_names: Set[str] = set()
    ignored = {"name", "type", "string", "object", "array", "boolean", "number", "description", "properties", "required", "action", "result", "error", "status"}

    for f in tool_files:
        text = _read_text(f)
        for m in TOOL_NAME_RE.finditer(text):
            name = next((g for g in m.groups() if g), "")
            if name and name not in ignored and ("_" in name or name in ("web_search",)):
                tool_names.add(name)

    ctx_text = _read_text(root / "kernel" / "crates" / "ank-core" / "src" / "chal" / "context_builder.rs")
    prompt_text = _read_text(root / "kernel" / "config" / "agents" / "chat_agent.md")
    wiring_corpus = ctx_text + "\n" + prompt_text

    connected: List[str] = []
    unreferenced: List[str] = []
    for name in sorted(tool_names):
        if name in wiring_corpus:
            connected.append(name)
        else:
            unreferenced.append(name)

    return {"connected": connected, "unreferenced": unreferenced}


def scan_ws_events(root: Path) -> Dict[str, List[str]]:
    ws_dir = root / "kernel" / "crates" / "ank-http" / "src" / "ws"
    ws_files = _collect_files(ws_dir, (".rs",))
    emitted: Set[str] = set()
    for f in ws_files:
        for ev in WS_EVENT_RE.findall(_read_text(f)):
            emitted.add(ev)

    store_files = _collect_files(root / "shell" / "ui" / "src", (".ts", ".tsx"))
    store_corpus = "\n".join(_read_text(f) for f in store_files)

    connected: List[str] = []
    unreferenced: List[str] = []
    for ev in sorted(emitted):
        if ev in store_corpus:
            connected.append(ev)
        else:
            unreferenced.append(ev)

    return {"connected": connected, "unreferenced": unreferenced}


def build_report(root: Path = REPO_ROOT) -> Dict[str, Dict[str, List[str]]]:
    return {
        "http_ws_routes": scan_http_routes(root),
        "agent_tools": scan_agent_tools(root),
        "ws_events": scan_ws_events(root),
    }


def print_report(report: Dict[str, Dict[str, List[str]]]) -> None:
    print("=== Aegis Wiring Audit Report ===")
    for section, label in (
        ("http_ws_routes", "HTTP/WS Route Segments"),
        ("agent_tools", "Agent Tool Definitions"),
        ("ws_events", "WebSocket Events"),
    ):
        data = report[section]
        conn = data["connected"]
        unref = data["unreferenced"]
        total = len(conn) + len(unref)
        print(f"\n[{label}] total={total} connected={len(conn)} unreferenced={len(unref)}")
        for item in unref[:40]:
            print(f"  - unreferenced: {item}")
        if len(unref) > 40:
            print(f"  ... (+{len(unref) - 40} more)")


def main() -> int:
    parser = argparse.ArgumentParser(description="Audit Aegis-Core wiring across Rust, UI, and prompts.")
    parser.add_argument("--report", action="store_true", help="Print human-readable report.")
    parser.add_argument("--json", action="store_true", help="Print JSON output.")
    args = parser.parse_args()

    report = build_report(REPO_ROOT)
    if args.json:
        print(json.dumps(report, indent=2, ensure_ascii=False))
    else:
        print_report(report)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
