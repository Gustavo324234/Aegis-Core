"""Workspace file and shell tool executor."""

from __future__ import annotations

import json
import os
import shlex
import subprocess
from pathlib import Path
from typing import Any, Dict

from tools.agent_sandbox.config import WORKSPACE_DIR

_ALLOWED_COMMANDS = {
    "ls",
    "dir",
    "cat",
    "type",
    "echo",
    "pwd",
    "head",
    "tail",
    "wc",
    "grep",
    "find",
    "git",
    "python",
    "python3",
    "pytest",
    "cargo",
    "node",
    "npm",
}


class MockToolExecutor:
    """Executes workspace file & shell tools."""

    def __init__(self, workspace: Path):
        self.workspace = workspace.resolve()
        self.workspace.mkdir(parents=True, exist_ok=True)

    def _resolve_in_workspace(self, rel_path: str) -> Path | None:
        target = (self.workspace / rel_path).resolve()
        if not target.is_relative_to(self.workspace):
            return None
        return target

    def execute(self, name: str, args: Dict[str, Any]) -> str:
        try:
            if name == "read_file":
                target = self._resolve_in_workspace(args["path"])
                if target is None:
                    return json.dumps({"error": "Path traversal forbidden"})
                if not target.exists():
                    return json.dumps({"error": f"File not found: {args['path']}"})
                return json.dumps({"content": target.read_text(encoding="utf-8")})

            elif name == "write_file":
                target = self._resolve_in_workspace(args["path"])
                if target is None:
                    return json.dumps({"error": "Path traversal forbidden"})
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(args["content"], encoding="utf-8")
                return json.dumps({"status": "ok", "bytes_written": len(args["content"])})

            elif name == "list_files":
                rel = args.get("path", "") or "."
                target = self._resolve_in_workspace(rel)
                if target is None:
                    return json.dumps({"error": "Path traversal forbidden"})
                if not target.exists() or not target.is_dir():
                    return json.dumps({"error": f"Directory not found: {rel}"})
                items = [p.name + ("/" if p.is_dir() else "") for p in target.iterdir()]
                return json.dumps({"files": items})

            elif name == "execute_command":
                cmd = args["command"]
                argv = shlex.split(cmd, posix=(os.name != "nt"))
                if not argv:
                    return json.dumps({"error": "Empty command"})
                program = Path(argv[0]).name.lower()
                if program.endswith(".exe"):
                    program = program[:-4]
                if program not in _ALLOWED_COMMANDS:
                    return json.dumps({"error": f"Command not allowed: {argv[0]}"})
                safe_env = {
                    k: v
                    for k, v in os.environ.items()
                    if k.upper() in {
                        "PATH",
                        "HOME",
                        "USERPROFILE",
                        "SYSTEMROOT",
                        "WINDIR",
                        "TEMP",
                        "TMP",
                        "PATHEXT",
                        "LANG",
                        "LC_ALL",
                    }
                }
                res = subprocess.run(
                    argv,
                    shell=False,
                    env=safe_env,
                    cwd=str(self.workspace),
                    capture_output=True,
                    text=True,
                    timeout=15,
                )
                return json.dumps({
                    "returncode": res.returncode,
                    "stdout": res.stdout[:2000],
                    "stderr": res.stderr[:2000],
                })

            elif name == "report":
                return json.dumps({"acknowledged": True, "status": args.get("status")})

            return json.dumps({"error": f"Unknown tool: {name}"})

        except Exception as e:
            return json.dumps({"error": str(e)})