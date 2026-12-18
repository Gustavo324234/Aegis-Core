"""Workspace file and shell tool executor."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any, Dict

from tools.agent_sandbox.config import WORKSPACE_DIR


class MockToolExecutor:
    """Executes workspace file & shell tools."""

    def __init__(self, workspace: Path):
        self.workspace = workspace
        self.workspace.mkdir(parents=True, exist_ok=True)

    def execute(self, name: str, args: Dict[str, Any]) -> str:
        try:
            if name == "read_file":
                target = (self.workspace / args["path"]).resolve()
                if not str(target).startswith(str(self.workspace)):
                    return json.dumps({"error": "Path traversal forbidden"})
                if not target.exists():
                    return json.dumps({"error": f"File not found: {args['path']}"})
                return json.dumps({"content": target.read_text(encoding="utf-8")})

            elif name == "write_file":
                target = (self.workspace / args["path"]).resolve()
                if not str(target).startswith(str(self.workspace)):
                    return json.dumps({"error": "Path traversal forbidden"})
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(args["content"], encoding="utf-8")
                return json.dumps({"status": "ok", "bytes_written": len(args["content"])})

            elif name == "list_files":
                rel = args.get("path", "") or "."
                target = (self.workspace / rel).resolve()
                if not target.exists() or not target.is_dir():
                    return json.dumps({"error": f"Directory not found: {rel}"})
                items = [p.name + ("/" if p.is_dir() else "") for p in target.iterdir()]
                return json.dumps({"files": items})

            elif name == "execute_command":
                cmd = args["command"]
                res = subprocess.run(
                    cmd,
                    shell=True,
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