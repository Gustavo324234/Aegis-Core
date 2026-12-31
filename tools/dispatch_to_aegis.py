#!/usr/bin/env python3
"""
Aegis OS — Mission Dispatch & Branch Audit Helper (stdlib-first).

Supports the Architect & Reviewer workflow (`docs/AEGIS_DELEGATION_PROTOCOL.md`):
- `--audit-branch <branch>`: Fetches `origin`, lists commits ahead of `main`,
  shows `git diff --stat`, and flags added `.unwrap()`/`.expect()` in non-test `.rs` lines.
- `--dispatch-file <mission.md>` / `--prompt "..."`: Logs in to Aegis HTTP API
  and submits a mission to the WebSocket chat endpoint (requires `websockets` package).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import List, Tuple

UNWRAP_EXPECT_RE = re.compile(r"\.(unwrap|expect)\s*\(")


def find_unwrap_expect_additions(diff_text: str) -> List[Tuple[str, str]]:
    """
    Scans a unified git diff and returns `(file, line)` pairs for newly added
    `.unwrap()` or `.expect()` calls in non-test `.rs` files.
    """
    findings: List[Tuple[str, str]] = []
    current_file = ""
    in_test_block = False

    for raw in diff_text.splitlines():
        if raw.startswith("+++ b/"):
            current_file = raw[6:].strip()
            in_test_block = "/tests/" in current_file or current_file.endswith("_test.rs")
            continue
        if not current_file.endswith(".rs") or in_test_block:
            continue
        if raw.startswith("@@"):
            continue
        if "#[cfg(test)]" in raw:
            in_test_block = True
            continue
        if raw.startswith("+") and not raw.startswith("+++"):
            code = raw[1:]
            stripped = code.strip()
            if stripped.startswith("//"):
                continue
            if UNWRAP_EXPECT_RE.search(code):
                findings.append((current_file, stripped))

    return findings


def _run_git(args: List[str]) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )


def audit_branch(branch: str, base: str = "main", fetch: bool = True) -> int:
    if fetch:
        print(f"[audit] Fetching origin ({base}, {branch})...")
        _run_git(["fetch", "origin", base, branch])

    target_ref = f"origin/{branch}"
    check = _run_git(["rev-parse", "--verify", target_ref])
    if check.returncode != 0:
        target_ref = branch
        check = _run_git(["rev-parse", "--verify", target_ref])
        if check.returncode != 0:
            print(f"[audit] Branch not found locally or on origin: {branch}", file=sys.stderr)
            return 1

    base_ref = f"origin/{base}" if _run_git(["rev-parse", "--verify", f"origin/{base}"]).returncode == 0 else base
    log_res = _run_git(["log", "--oneline", f"{base_ref}..{target_ref}"])
    stat_res = _run_git(["diff", "--stat", f"{base_ref}...{target_ref}"])
    diff_res = _run_git(["diff", f"{base_ref}...{target_ref}"])

    print(f"\n=== Commits on {target_ref} ahead of {base_ref} ===")
    print(log_res.stdout.strip() or "(none)")
    print(f"\n=== Diff Stat ({base_ref}...{target_ref}) ===")
    print(stat_res.stdout.strip() or "(no changes)")

    panics = find_unwrap_expect_additions(diff_res.stdout)
    if panics:
        print(f"\n[WARNING] Found {len(panics)} added .unwrap()/.expect() call(s) in non-test Rust:")
        for fname, line in panics[:20]:
            print(f"  - {fname}: {line}")
        return 2

    print("\n[OK] Zero added .unwrap()/.expect() calls detected in non-test Rust lines.")
    return 0


def _login_token(base_url: str, tenant_id: str, passphrase: str) -> str:
    payload = json.dumps({"tenant_id": tenant_id, "session_key": passphrase}).encode("utf-8")
    req = urllib.request.Request(
        f"{base_url.rstrip('/')}/api/auth/login",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=15) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    token = data.get("session_token") or data.get("session_key") or data.get("token")
    if not token:
        raise RuntimeError(f"Login did not return a session token: {data}")
    return str(token)


def dispatch_mission(prompt: str, base_url: str, tenant_id: str, token: str) -> int:
    try:
        import websockets.sync.client as ws_client  # type: ignore
    except ImportError:
        print(
            "[dispatch] Missing optional package 'websockets'. Install with `pip install websockets` "
            "or paste the Mission Spec directly into the Aegis chat UI.",
            file=sys.stderr,
        )
        return 1

    ws_base = base_url.rstrip("/").replace("https://", "wss://").replace("http://", "ws://")
    encoded_tenant = urllib.parse.quote(tenant_id, safe="")
    url = f"{ws_base}/ws/chat/{encoded_tenant}"
    print(f"[dispatch] Sending mission to {url} ...")
    with ws_client.connect(
        url,
        additional_headers={"x-citadel-key": token},
        open_timeout=10,
    ) as ws:
        ws.send(json.dumps({"action": "submit", "prompt": prompt}))
        print("[dispatch] Mission submitted. Monitor progress in Aegis UI or logs.")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Dispatch missions to Aegis and audit generated branches.")
    parser.add_argument("--audit-branch", default="", help="Branch name to audit against main (e.g. aegis/autodev).")
    parser.add_argument("--base", default="main", help="Base branch for diff comparison.")
    parser.add_argument("--no-fetch", action="store_true", help="Skip git fetch when auditing.")
    parser.add_argument("--dispatch-file", default="", help="Path to a Mission Spec markdown file.")
    parser.add_argument("--prompt", default="", help="Inline mission prompt text.")
    parser.add_argument("--url", default=os.environ.get("AEGIS_URL", "http://127.0.0.1:8090"))
    parser.add_argument("--tenant", default=os.environ.get("AEGIS_TENANT", ""))
    parser.add_argument("--token", default=os.environ.get("AEGIS_SESSION_TOKEN", ""))
    parser.add_argument("--passphrase", default=os.environ.get("AEGIS_PASSWORD", ""))
    args = parser.parse_args()

    if args.audit_branch:
        return audit_branch(args.audit_branch, base=args.base, fetch=not args.no_fetch)

    prompt = args.prompt.strip()
    if args.dispatch_file:
        prompt = Path(args.dispatch_file).read_text(encoding="utf-8").strip()

    if not prompt:
        parser.print_help()
        return 0

    if not args.tenant:
        print("[dispatch] AEGIS_TENANT (or --tenant) is required.", file=sys.stderr)
        return 1

    token = args.token.strip()
    if not token:
        if not args.passphrase:
            print("[dispatch] Provide --token / AEGIS_SESSION_TOKEN or --passphrase / AEGIS_PASSWORD.", file=sys.stderr)
            return 1
        token = _login_token(args.url, args.tenant, args.passphrase)

    return dispatch_mission(prompt, args.url, args.tenant, token)


if __name__ == "__main__":
    raise SystemExit(main())
