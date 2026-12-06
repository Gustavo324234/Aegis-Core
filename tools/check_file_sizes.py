#!/usr/bin/env python3
"""Enforce source file size ceilings across Aegis-Core to prevent God Files."""

import argparse
import os
import sys
from typing import Dict, List, Tuple

# Ensure UTF-8 stdout/stderr on Windows consoles to avoid UnicodeEncodeError.
if sys.platform.startswith("win"):
    try:
        sys.stdout.reconfigure(encoding="utf-8")
        sys.stderr.reconfigure(encoding="utf-8")
    except Exception:
        pass

ROOT_DIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCAN_DIRS = ("kernel", "shell", "app", "tools")
EXCLUDED_DIRS = {
    "target",
    "target_dev",
    "node_modules",
    "dist",
    ".git",
    "graphify-out",
    ".venv",
    ".venv-agy",
    "venv",
    "site-packages",
    "server_data",
    "build",
    ".expo",
    ".gradle",
    "cxx",
    "Pods",
    "android",
    "ios",
    "__pycache__",
}
CHECKED_EXTENSIONS = {".rs", ".ts", ".tsx", ".py", ".mjs"}

DEFAULT_MAX_LINES = 1200
WARN_LINES = 800

# Legacy ceilings prevent existing monolithic files from growing further while
# awaiting modularization in EPIC 68 (CORE-452..456). Remove entries as each file
# is decomposed below DEFAULT_MAX_LINES.
LEGACY_CEILINGS: Dict[str, int] = {
    "kernel/crates/ank-core/src/whatsapp/mod.rs": 1580,
    "kernel/crates/ank-core/src/agents/tool_registry.rs": 1510,
    "kernel/crates/ank-core/src/router/key_pool.rs": 1485,
    "kernel/crates/ank-core/src/video_studio/executor.rs": 1480,
    "tools/agent_sandbox/sandbox.py": 1445,
    "kernel/crates/ank-server/src/main.rs": 1420,
    "kernel/crates/ank-core/src/router/module_runtime.rs": 1300,
    "shell/ui/src/components/SirenConfigTab.tsx": 1255,
    "tools/whatsapp_bridge/index.mjs": 1235,
    "kernel/crates/ank-core/src/video_studio/store.rs": 1220,
    "kernel/crates/ank-cli/src/main.rs": 1215,
}


def collect_source_files(root_dir: str = ROOT_DIR) -> List[Tuple[str, int]]:
    """Walk target directories and return sorted (rel_path, line_count) pairs."""
    results: List[Tuple[str, int]] = []
    for top in SCAN_DIRS:
        top_path = os.path.join(root_dir, top)
        if not os.path.isdir(top_path):
            continue
        for current_root, dirs, filenames in os.walk(top_path):
            dirs[:] = [d for d in dirs if d not in EXCLUDED_DIRS]
            for fname in filenames:
                ext = os.path.splitext(fname)[1].lower()
                if ext not in CHECKED_EXTENSIONS:
                    continue
                abs_path = os.path.join(current_root, fname)
                rel_path = os.path.relpath(abs_path, root_dir).replace("\\", "/")
                try:
                    with open(abs_path, "r", encoding="utf-8", errors="ignore") as fh:
                        line_count = sum(1 for _ in fh)
                    results.append((rel_path, line_count))
                except OSError as exc:
                    print(f"Warning: could not read {rel_path}: {exc}", file=sys.stderr)
    results.sort(key=lambda item: (-item[1], item[0]))
    return results


def run_check(files: List[Tuple[str, int]]) -> int:
    """Validate all source files against DEFAULT_MAX_LINES or LEGACY_CEILINGS."""
    violations: List[Tuple[str, int, int]] = []
    stale_ceilings: List[Tuple[str, int, int]] = []
    seen_paths = {rel_path for rel_path, _ in files}

    for rel_path, line_count in files:
        ceiling = LEGACY_CEILINGS.get(rel_path, DEFAULT_MAX_LINES)
        if line_count > ceiling:
            violations.append((rel_path, line_count, ceiling))
        elif rel_path in LEGACY_CEILINGS and line_count <= DEFAULT_MAX_LINES:
            stale_ceilings.append((rel_path, line_count, ceiling))

    for legacy_path in sorted(LEGACY_CEILINGS):
        if legacy_path not in seen_paths:
            stale_ceilings.append((legacy_path, 0, LEGACY_CEILINGS[legacy_path]))

    if stale_ceilings:
        print("Notice: the following LEGACY_CEILINGS entries can now be removed:")
        for rel_path, line_count, ceiling in stale_ceilings:
            status = "missing/split" if line_count == 0 else f"{line_count} lines"
            print(f"  - {rel_path} ({status}, ceiling {ceiling})")

    if violations:
        print(
            f"FAIL: {len(violations)} file(s) exceeded their line-count ceiling:",
            file=sys.stderr,
        )
        for rel_path, line_count, ceiling in violations:
            print(
                f"  - {rel_path}: {line_count} lines (max {ceiling})",
                file=sys.stderr,
            )
        return 1

    print(
        f"OK: {len(files)} source files checked against max {DEFAULT_MAX_LINES} lines "
        f"({len(LEGACY_CEILINGS)} legacy ceilings tracked, 0 violations)."
    )
    return 0


def run_report(files: List[Tuple[str, int]]) -> int:
    """Print a table of all source files exceeding WARN_LINES."""
    flagged = [(p, n) for p, n in files if n > WARN_LINES]
    legacy_debt_count = 0

    print(f"Source files above {WARN_LINES} lines ({len(flagged)} of {len(files)} total):")
    print(f"{'LINES':>6}  {'CEILING':>7}  {'STATUS':<11}  PATH")
    print("-" * 80)

    for rel_path, line_count in flagged:
        ceiling = LEGACY_CEILINGS.get(rel_path, DEFAULT_MAX_LINES)
        if line_count > ceiling:
            status = "VIOLATION"
        elif rel_path in LEGACY_CEILINGS:
            status = "LEGACY_DEBT"
            legacy_debt_count += 1
        else:
            status = "WARN"
        print(f"{line_count:>6}  {ceiling:>7}  {status:<11}  {rel_path}")

    print("-" * 80)
    print(
        f"Summary: {len(flagged)} files > {WARN_LINES} lines | "
        f"{legacy_debt_count} active LEGACY_DEBT entries."
    )
    return 0


def main() -> int:
    """Parse CLI arguments and run check or report mode."""
    parser = argparse.ArgumentParser(
        description="Check Aegis-Core source files against modular size ceilings."
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Fail with exit code 1 if any file exceeds its ceiling (default).",
    )
    parser.add_argument(
        "--report",
        action="store_true",
        help="Print all files exceeding WARN_LINES (800) with their status.",
    )
    args = parser.parse_args()

    files = collect_source_files()
    if args.report:
        exit_code = run_report(files)
        if args.check:
            return max(exit_code, run_check(files))
        return exit_code
    return run_check(files)


if __name__ == "__main__":
    sys.exit(main())
