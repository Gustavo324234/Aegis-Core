#!/usr/bin/env python3
"""Publish curated starter issues to GitHub via the `gh` CLI.

Defaults to --dry-run so nothing is modified unless --publish is passed.
Skips any issue whose title already exists in the repository (open or closed).
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from typing import Dict, List, Set

LABELS: Dict[str, tuple[str, str]] = {
    "good first issue": ("7057ff", "Good for newcomers"),
    "help wanted": ("008672", "Extra attention is needed"),
}

ISSUES: List[Dict[str, object]] = [
    {
        "title": "UI: Export current chat conversation as Markdown",
        "labels": ["good first issue", "help wanted"],
        "body": (
            "Add an **Export Markdown** button in the chat header that downloads the active "
            "conversation as a `.md` file (`## User` / `## Assistant` sections).\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/components/chat/ChatHeader.tsx`\n"
            "- `shell/ui/src/store/slices/chatSlice.ts`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run\n"
            "```\n"
        ),
    },
    {
        "title": "UI: Add Python & Node SDK copy tabs for OpenAI /v1 Gateway in Router Inspector",
        "labels": ["good first issue", "help wanted"],
        "body": (
            "Extend the `/v1` Gateway section in Router Inspector with compact copy buttons for "
            "Python (`openai` SDK) and Node.js examples using the active origin and virtual key.\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/components/settings/RouterInspector.tsx`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run\n"
            "```\n"
        ),
    },
    {
        "title": "Tests: Add Vitest coverage for MessageList feedback and alternate-model retry controls",
        "labels": ["good first issue", "help wanted"],
        "body": (
            "Add Testing Library tests verifying that clicking thumbs-up/down on an assistant "
            "message calls `POST /api/router/v3/feedback` and triggers alternate-model retry "
            "when thumbs-down is clicked with a preceding user prompt.\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/components/chat/MessageList.tsx`\n"
            "- `shell/ui/src/__tests__/`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx vitest run\n"
            "```\n"
        ),
    },
    {
        "title": "UI: Localize and add tooltips for Router Inspector resilience metrics",
        "labels": ["good first issue"],
        "body": (
            "Add bilingual EN/ES labels and concise `title` tooltips explaining `429 absorbed`, "
            "`Rotations`, `Failures absorbed`, and `Free / Local` share inside Router Inspector.\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/components/settings/RouterInspector.tsx`\n"
            "- `shell/ui/src/i18n.ts`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run\n"
            "```\n"
        ),
    },
    {
        "title": "UI: Show subtle keyboard shortcut hint inside ChatComposer",
        "labels": ["good first issue"],
        "body": (
            "Add a localized, unobtrusive hint (`Enter to send · Shift+Enter for newline`) below "
            "or inside the chat composer footer.\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/components/chat/ChatComposer.tsx`\n"
            "- `shell/ui/src/i18n.ts`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run\n"
            "```\n"
        ),
    },
    {
        "title": "Tests: Add unit tests for PersonalQuickSetup free key links and backup keys",
        "labels": ["good first issue"],
        "body": (
            "Add Vitest + Testing Library coverage ensuring `PersonalQuickSetup` renders direct "
            "free-tier API key links for supported providers and lets users add/remove backup keys.\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/components/PersonalQuickSetup.tsx`\n"
            "- `shell/ui/src/__tests__/`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx vitest run\n"
            "```\n"
        ),
    },
    {
        "title": "Router: Add verified OpenAI-compatible preset (Hyperbolic or Nebius)",
        "labels": ["good first issue", "help wanted"],
        "body": (
            "Add a verified OpenAI-compatible provider preset with accurate base URL and at least "
            "one current chat model ID.\n\n"
            "**Files to start with:**\n"
            "- `kernel/crates/ank-core/src/router/models.yaml`\n"
            "- `shell/ui/src/constants/enginePresets.ts`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cargo test -p ank-core --lib router::tests\n"
            "cd shell/ui && npx tsc --noEmit && npm run lint\n"
            "```\n"
        ),
    },
    {
        "title": "Skills: Add explicit 'Save as SKILL.md template' button with user confirmation",
        "labels": ["good first issue", "help wanted"],
        "body": (
            "Let users explicitly export a useful multi-step assistant solution as a downloadable "
            "read-only `SKILL.md` draft (human-in-the-loop, no silent memory mutation).\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/components/chat/MessageList.tsx`\n"
            "- `kernel/crates/ank-core/src/agents/instructions.rs`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx tsc --noEmit && npm run lint\n"
            "```\n"
        ),
    },
    {
        "title": "Router: Expand unit tests for is_non_chat_model_id discovery filter",
        "labels": ["good first issue"],
        "body": (
            "Add unit test cases covering real-world image, TTS, audio, embedding, and rerank "
            "model IDs so they are never mistakenly picked for chat turns.\n\n"
            "**Files to start with:**\n"
            "- `kernel/crates/ank-core/src/router/discovery.rs`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cargo test -p ank-core --lib router::discovery\n"
            "```\n"
        ),
    },
    {
        "title": "Router: Add edge-case unit tests for url_norm::normalize_chat_api_url",
        "labels": ["good first issue"],
        "body": (
            "Add unit tests covering trailing slashes, existing `/v1` or `/chat/completions` "
            "suffixes, custom ports, and IPv4/localhost endpoints.\n\n"
            "**Files to start with:**\n"
            "- `kernel/crates/ank-core/src/router/url_norm.rs`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cargo test -p ank-core --lib router::url_norm\n"
            "```\n"
        ),
    },
    {
        "title": "Tests: Expand maskApiKeysForDisplay coverage for additional key formats",
        "labels": ["good first issue"],
        "body": (
            "Add Vitest cases verifying that common provider API key formats (OpenRouter, Gemini, "
            "Groq, ElevenLabs, Ollama Cloud) are redacted before display.\n\n"
            "**Files to start with:**\n"
            "- `shell/ui/src/store/slices/chatSlice.ts`\n"
            "- `shell/ui/src/__tests__/`\n\n"
            "**Verification:**\n"
            "```bash\n"
            "cd shell/ui && npx vitest run\n"
            "```\n"
        ),
    },
    {
        "title": "Docs: Add docs/TROUBLESHOOTING.md for Docker, macOS, and reverse proxies",
        "labels": ["good first issue", "help wanted"],
        "body": (
            "Create a concise troubleshooting guide covering:\n"
            "- Reverse proxy WebSocket upgrade headers (Caddy, Nginx)\n"
            "- macOS Gatekeeper quarantine flag (`xattr -d com.apple.quarantine`)\n"
            "- Backing up `aegis_data/keys/master_root.key` in Docker Compose\n\n"
            "**Files to start with:**\n"
            "- `docs/TROUBLESHOOTING.md` (new)\n"
            "- `README.md` (link it)\n"
        ),
    },
]


def fetch_existing_titles() -> Set[str]:
    proc = subprocess.run(
        ["gh", "issue", "list", "--state", "all", "--limit", "200", "--json", "title"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"gh issue list failed: {proc.stderr.strip()}")
    rows = json.loads(proc.stdout or "[]")
    return {row["title"].strip() for row in rows if isinstance(row, dict) and "title" in row}


def ensure_labels() -> None:
    for name, (color, description) in LABELS.items():
        subprocess.run(
            ["gh", "label", "create", name, "--color", color, "--description", description, "--force"],
            check=False,
        )


def main() -> int:
    parser = argparse.ArgumentParser(description="Publish curated Aegis OS good first issues.")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--dry-run", action="store_true", help="Print issues without calling GitHub.")
    mode.add_argument("--publish", action="store_true", help="Create missing labels and issues via gh.")
    args = parser.parse_args()

    if not args.publish:
        print(f"[DRY RUN] {len(ISSUES)} curated issues ready:")
        for idx, item in enumerate(ISSUES, start=1):
            labels = ", ".join(item["labels"])  # type: ignore[arg-type]
            print(f"  {idx:2d}. [{labels}] {item['title']}")
        print("\nRun with --publish (requires authenticated `gh` CLI) to create them on GitHub.")
        return 0

    try:
        existing = fetch_existing_titles()
    except (OSError, RuntimeError, json.JSONDecodeError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    ensure_labels()
    created = 0
    skipped = 0
    for item in ISSUES:
        title = str(item["title"]).strip()
        if title in existing:
            print(f"SKIP (exists): {title}")
            skipped += 1
            continue
        cmd = [
            "gh",
            "issue",
            "create",
            "--title",
            title,
            "--body",
            str(item["body"]),
        ]
        for label in item["labels"]:  # type: ignore[union-attr]
            cmd.extend(["--label", str(label)])
        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
        if proc.returncode != 0:
            print(f"ERROR creating '{title}': {proc.stderr.strip()}", file=sys.stderr)
            return 1
        print(f"CREATED: {title} -> {proc.stdout.strip()}")
        created += 1

    print(f"\nDone. Created: {created}, Skipped: {skipped}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
