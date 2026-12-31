#!/usr/bin/env python3
"""
Launcher and diagnostics tool for the isolated Aegis test web server (`ank-server`)
alongside the interactive CLI sandbox (`run_sandbox.bat`).

Never reads or overwrites the production `C:\\ProgramData\\Aegis\\aegis.env`
file or touches production port 8000. Defaults to HTTP port 8090 / gRPC port 50059.
"""

from __future__ import annotations

import argparse
import ctypes
import os
import re
import secrets
import shutil
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
import webbrowser
from pathlib import Path
from typing import Dict, Iterable, List, Optional, Tuple

REPO_ROOT = Path(__file__).resolve().parents[2]
SANDBOX_DIR = REPO_ROOT / "tools" / "agent_sandbox"
LOCAL_SANDBOX_ENV = SANDBOX_DIR / ".env"
DEFAULT_HTTP_PORT = 8090
DEFAULT_GRPC_PORT = 50059
DEFAULT_VITE_PORT = 5173
PRODUCTION_PORT_GUARD = 8000

SYNCED_API_KEYS = (
    "AEGIS_PLUGIN_ROOT_KEY",
    "OPENROUTER_API_KEYS",
    "OPENROUTER_API_KEY",
    "GROQ_API_KEYS",
    "GROQ_API_KEY",
    "GEMINI_API_KEYS",
    "GEMINI_API_KEY",
    "ELEVENLABS_API_KEY",
    "OLLAMA_API_KEY",
    "BRAVE_SEARCH_API_KEY",
)


def _configure_utf8_stdio() -> None:
    for stream in (sys.stdout, sys.stderr):
        try:
            if hasattr(stream, "reconfigure"):
                stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass


def parse_env_vars(env_path: Path) -> Dict[str, str]:
    """Parses simple KEY=VALUE pairs from an env file without executing it."""
    parsed: Dict[str, str] = {}
    if not env_path.exists():
        return parsed
    for raw_line in env_path.read_text(encoding="utf-8", errors="ignore").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        cleaned = value.strip()
        if len(cleaned) >= 2 and (
            (cleaned[0] == '"' and cleaned[-1] == '"')
            or (cleaned[0] == "'" and cleaned[-1] == "'")
        ):
            cleaned = cleaned[1:-1]
        parsed[key.strip()] = cleaned
    return parsed


def _format_env_value(value: str) -> str:
    if any(ch in value for ch in (" ", "\t")) and not (
        value.startswith('"') and value.endswith('"')
    ):
        return f'"{value}"'
    return value


def _write_env_dict(target_env: Path, values: Dict[str, str]) -> None:
    preferred_order = [
        "AEGIS_ROOT_KEY",
        "AEGIS_DATA_DIR",
        "AEGIS_AGENTS_CONFIG_DIR",
        "AEGIS_MODULES_DIR",
        "AEGIS_WHATSAPP_BRIDGE_DIR",
        "AEGIS_ANTIGRAVITY_BRIDGE_DIR",
        "UI_DIST_PATH",
        "AEGIS_MODEL_PROFILE",
        "DEFAULT_MODEL_PREF",
        "DEV_MODE",
        "RUST_LOG",
        "AEGIS_HTTP_PORT",
        "ANK_HTTP_PORT",
        "AEGIS_GRPC_PORT",
        *SYNCED_API_KEYS,
    ]
    lines: List[str] = []
    seen = set()
    for key in preferred_order:
        if key in values and values[key] != "":
            lines.append(f"{key}={_format_env_value(values[key])}")
            seen.add(key)
    for key, val in values.items():
        if key not in seen and val != "":
            lines.append(f"{key}={_format_env_value(val)}")
    target_env.parent.mkdir(parents=True, exist_ok=True)
    target_env.write_text("\n".join(lines) + "\n", encoding="utf-8")


def bootstrap_sandbox_env(repo_root: Path, target_env: Path) -> Path:
    """Creates an isolated sandbox `.env` seeded with API keys from root `.env`."""
    target_env.parent.mkdir(parents=True, exist_ok=True)
    root_vars = parse_env_vars(repo_root / ".env")
    data_dir = (repo_root / "tools" / "agent_sandbox" / "server_data").as_posix()
    agents_dir = (repo_root / "kernel" / "config" / "agents").as_posix()
    modules_dir = (repo_root / "kernel" / "modules").as_posix()
    wa_dir = (repo_root / "tools" / "whatsapp_bridge").as_posix()
    agy_dir = (repo_root / "tools" / "antigravity_bridge").as_posix()
    ui_dist_dir = (repo_root / "shell" / "ui" / "dist").as_posix()

    lines = [
        f"AEGIS_ROOT_KEY={secrets.token_hex(32)}",
        f'AEGIS_DATA_DIR="{data_dir}"',
        f'AEGIS_AGENTS_CONFIG_DIR="{agents_dir}"',
        f'AEGIS_MODULES_DIR="{modules_dir}"',
        f'AEGIS_WHATSAPP_BRIDGE_DIR="{wa_dir}"',
        f'AEGIS_ANTIGRAVITY_BRIDGE_DIR="{agy_dir}"',
        f'UI_DIST_PATH="{ui_dist_dir}"',
        "AEGIS_MODEL_PROFILE=cloud",
        "DEFAULT_MODEL_PREF=CloudOnly",
        "DEV_MODE=false",
        "RUST_LOG=info",
        f"AEGIS_HTTP_PORT={DEFAULT_HTTP_PORT}",
        f"ANK_HTTP_PORT={DEFAULT_HTTP_PORT}",
        f"AEGIS_GRPC_PORT={DEFAULT_GRPC_PORT}",
    ]

    for key_name in SYNCED_API_KEYS:
        val = root_vars.get(key_name)
        if val:
            lines.append(f"{key_name}={val}")

    target_env.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return target_env


def sync_sandbox_env(
    repo_root: Path,
    target_env: Path,
    force_fresh: bool = False,
) -> Path:
    """
    Self-heals an existing `tools/agent_sandbox/.env`:
    - Preserves custom ports and AEGIS_ROOT_KEY (unless `force_fresh=True`).
    - Repairs stale scratch paths (`.gemini/antigravity/brain/`) or broken `config/agents` paths.
    - Ensures parity variables (`AEGIS_MODULES_DIR`, bridge dirs, `DEV_MODE`) and root `.env` keys.
    """
    current = parse_env_vars(target_env)
    updated = dict(current)
    root_vars = parse_env_vars(repo_root / ".env")

    canonical_data_dir = (repo_root / "tools" / "agent_sandbox" / "server_data").as_posix()
    canonical_agents_dir = (repo_root / "kernel" / "config" / "agents").as_posix()
    canonical_modules_dir = (repo_root / "kernel" / "modules").as_posix()
    canonical_wa_dir = (repo_root / "tools" / "whatsapp_bridge").as_posix()
    canonical_agy_dir = (repo_root / "tools" / "antigravity_bridge").as_posix()
    canonical_ui_dir = (repo_root / "shell" / "ui" / "dist").as_posix()

    if force_fresh or not updated.get("AEGIS_ROOT_KEY"):
        updated["AEGIS_ROOT_KEY"] = secrets.token_hex(32)

    cur_data = updated.get("AEGIS_DATA_DIR", "").replace("\\", "/")
    if not cur_data or ".gemini/antigravity/brain/" in cur_data.lower():
        updated["AEGIS_DATA_DIR"] = canonical_data_dir

    cur_agents = updated.get("AEGIS_AGENTS_CONFIG_DIR", "").replace("\\", "/")
    if (
        not cur_agents
        or cur_agents.endswith("/config/agents")
        and not cur_agents.endswith("/kernel/config/agents")
    ) or (cur_agents and not Path(cur_agents).exists() and Path(canonical_agents_dir).exists()):
        updated["AEGIS_AGENTS_CONFIG_DIR"] = canonical_agents_dir

    updated.setdefault("AEGIS_MODULES_DIR", canonical_modules_dir)
    updated.setdefault("AEGIS_WHATSAPP_BRIDGE_DIR", canonical_wa_dir)
    updated.setdefault("AEGIS_ANTIGRAVITY_BRIDGE_DIR", canonical_agy_dir)
    updated.setdefault("UI_DIST_PATH", canonical_ui_dir)
    updated.setdefault("AEGIS_MODEL_PROFILE", "cloud")
    updated.setdefault("DEFAULT_MODEL_PREF", "CloudOnly")
    # DEV_MODE=true disables serving static UI_DIST_PATH in ank-http/static_files.rs
    updated["DEV_MODE"] = "false"
    updated.setdefault("RUST_LOG", "info")

    if "AEGIS_HTTP_PORT" not in updated:
        updated["AEGIS_HTTP_PORT"] = updated.get("ANK_HTTP_PORT", str(DEFAULT_HTTP_PORT))
    if "ANK_HTTP_PORT" not in updated:
        updated["ANK_HTTP_PORT"] = updated["AEGIS_HTTP_PORT"]
    updated.setdefault("AEGIS_GRPC_PORT", str(DEFAULT_GRPC_PORT))

    for key_name in SYNCED_API_KEYS:
        val = root_vars.get(key_name)
        if val:
            updated[key_name] = val

    if updated != current:
        _write_env_dict(target_env, updated)
    return target_env


def resolve_sandbox_env(
    repo_root: Path = REPO_ROOT,
    explicit_env: Optional[str] = None,
    force_fresh: bool = False,
) -> Path:
    """
    Resolves which env file the test web server should load:
    1. Explicit `AEGIS_SANDBOX_ENV` if set and present (returned untouched).
    2. Repo-local `tools/agent_sandbox/.env` if present (self-healed via `sync_sandbox_env`).
    3. Auto-created `tools/agent_sandbox/.env` isolated on port 8090.
    """
    if explicit_env:
        candidate = Path(explicit_env)
        if candidate.exists():
            return candidate

    local_env = repo_root / "tools" / "agent_sandbox" / ".env"
    if local_env.exists():
        return sync_sandbox_env(repo_root, local_env, force_fresh=force_fresh)

    return bootstrap_sandbox_env(repo_root, local_env)


def select_ank_server_binary(repo_root: Path = REPO_ROOT) -> Optional[Path]:
    """Returns the newest compiled `ank-server` executable, if present."""
    ext = ".exe" if os.name == "nt" else ""
    candidates = [
        repo_root / "target" / "debug" / f"ank-server{ext}",
        repo_root / "target" / "release" / f"ank-server{ext}",
    ]
    existing = [path for path in candidates if path.is_file()]
    if not existing:
        return None
    return max(existing, key=lambda p: p.stat().st_mtime)


def resolve_http_port(env_path: Path) -> int:
    """Reads `AEGIS_HTTP_PORT` or `ANK_HTTP_PORT`, defaulting to 8090."""
    env_vars = parse_env_vars(env_path)
    raw = env_vars.get("AEGIS_HTTP_PORT") or env_vars.get("ANK_HTTP_PORT")
    if raw:
        try:
            port = int(raw)
            if 1 <= port <= 65535:
                return port
        except ValueError:
            pass
    return DEFAULT_HTTP_PORT


def resolve_data_dir(env_path: Path, repo_root: Path = REPO_ROOT) -> Path:
    env_vars = parse_env_vars(env_path)
    raw = env_vars.get("AEGIS_DATA_DIR")
    if raw:
        return Path(raw)
    return repo_root / "tools" / "agent_sandbox" / "server_data"


def latest_source_mtime(
    paths: Iterable[Path],
    suffixes: Optional[Tuple[str, ...]] = None,
) -> float:
    """Returns the newest modification timestamp across files/directories."""
    newest = 0.0
    ignored_dirs = {"node_modules", "dist", "target", "target_dev", ".git", "__pycache__"}
    for root_path in paths:
        if not root_path.exists():
            continue
        if root_path.is_file():
            if not suffixes or root_path.suffix.lower() in suffixes:
                newest = max(newest, root_path.stat().st_mtime)
            continue
        for dirpath, dirnames, filenames in os.walk(root_path):
            dirnames[:] = [d for d in dirnames if d not in ignored_dirs]
            for fname in filenames:
                if suffixes and not fname.lower().endswith(suffixes):
                    continue
                try:
                    mtime = (Path(dirpath) / fname).stat().st_mtime
                    if mtime > newest:
                        newest = mtime
                except OSError:
                    continue
    return newest


def is_ui_dist_stale(repo_root: Path = REPO_ROOT) -> bool:
    """Checks whether `shell/ui/dist/index.html` is missing or older than UI sources."""
    index_html = repo_root / "shell" / "ui" / "dist" / "index.html"
    if not index_html.is_file():
        return True
    dist_mtime = index_html.stat().st_mtime
    src_mtime = latest_source_mtime(
        [
            repo_root / "shell" / "ui" / "src",
            repo_root / "shell" / "ui" / "index.html",
            repo_root / "shell" / "ui" / "package.json",
        ],
        suffixes=(".ts", ".tsx", ".js", ".jsx", ".css", ".html", ".json"),
    )
    return src_mtime > dist_mtime + 1.0


def is_server_binary_stale(
    repo_root: Path = REPO_ROOT,
    binary: Optional[Path] = None,
) -> bool:
    """Checks whether `ank-server` binary is missing or older than Rust sources."""
    target_bin = binary or select_ank_server_binary(repo_root)
    if target_bin is None or not target_bin.is_file():
        return True
    bin_mtime = target_bin.stat().st_mtime
    src_mtime = latest_source_mtime(
        [
            repo_root / "kernel" / "crates",
            repo_root / "Cargo.toml",
            repo_root / "Cargo.lock",
        ],
        suffixes=(".rs", ".toml", ".yaml", ".yml", ".sql", ".proto"),
    )
    return src_mtime > bin_mtime + 1.0


def is_port_listening(port: int, host: str = "127.0.0.1") -> bool:
    """Checks via TCP connect whether the test server port is already accepting connections."""
    hosts = (host, "::1") if host in ("127.0.0.1", "localhost") else (host,)
    for target_host in hosts:
        try:
            with socket.create_connection((target_host, port), timeout=0.4):
                return True
        except OSError:
            continue
    return False


def find_listening_pid_on_port(port: int, data_dir: Optional[Path] = None) -> Optional[int]:
    """Finds the PID listening on `port` (refuses production port 8000)."""
    if port == PRODUCTION_PORT_GUARD:
        return None

    if os.name == "nt":
        try:
            proc = subprocess.run(
                ["netstat", "-ano"],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=5,
            )
            pattern = re.compile(
                rf"^\s*TCP\s+(?:127\.0\.0\.1|0\.0\.0\.0|\[::\]|\[::1\]):{port}\s+\S+\s+LISTENING\s+(\d+)\s*$",
                re.IGNORECASE,
            )
            for line in proc.stdout.splitlines():
                match = pattern.match(line)
                if match:
                    return int(match.group(1))
        except Exception:
            pass

    if data_dir is not None:
        pid_file = data_dir / "ank-sandbox.pid"
        if pid_file.is_file():
            try:
                pid = int(pid_file.read_text(encoding="utf-8").strip())
                if pid > 0:
                    return pid
            except Exception:
                pass
    return None


def stop_sandbox_server(
    port: int,
    data_dir: Optional[Path] = None,
    timeout_secs: float = 6.0,
) -> bool:
    """Safely stops only the sandbox server process listening on `port` (never port 8000)."""
    if port == PRODUCTION_PORT_GUARD:
        raise RuntimeError(
            f"Seguridad: se bloqueó detener el puerto {PRODUCTION_PORT_GUARD} (producción)."
        )

    pid = find_listening_pid_on_port(port, data_dir=data_dir)
    if pid is None:
        if data_dir is not None:
            (data_dir / "ank-sandbox.pid").unlink(missing_ok=True)
        return False

    print(f"[INFO] Deteniendo server sandbox en puerto {port} (PID {pid})...")
    if os.name == "nt":
        subprocess.run(
            ["taskkill", "/PID", str(pid), "/T", "/F"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=5,
        )
    else:
        try:
            os.kill(pid, 15)
        except OSError:
            pass

    deadline = time.monotonic() + timeout_secs
    while time.monotonic() < deadline:
        if not is_port_listening(port):
            break
        time.sleep(0.25)

    # Give Windows a brief moment to release executable file handle locks
    time.sleep(0.35)
    if data_dir is not None:
        (data_dir / "ank-sandbox.pid").unlink(missing_ok=True)
    return True


def wait_for_server_ready(port: int, timeout_secs: float = 20.0) -> bool:
    """Polls `/health` (falling back to TCP connect) until the test web server is ready."""
    deadline = time.monotonic() + timeout_secs
    health_url = f"http://127.0.0.1:{port}/health"
    while time.monotonic() < deadline:
        try:
            with urllib.request.urlopen(health_url, timeout=1.0) as resp:
                if 200 <= resp.status < 500:
                    return True
        except urllib.error.HTTPError:
            return True
        except OSError:
            pass
        if is_port_listening(port):
            return True
        time.sleep(0.35)
    return False


def ensure_ui_dist(repo_root: Path = REPO_ROOT, force_build: bool = False) -> None:
    """Builds `shell/ui` if `dist/index.html` is missing, or when `force_build=True`."""
    index_html = repo_root / "shell" / "ui" / "dist" / "index.html"
    stale = is_ui_dist_stale(repo_root)
    if index_html.is_file() and not force_build:
        if stale:
            print("[FAST] UI dist tiene cambios sin empaquetar (usa --live para HMR instantáneo o --build al cerrar).")
        return
    if not stale and index_html.is_file():
        return
    npm_cmd = shutil.which("npm.cmd") or shutil.which("npm")
    if not npm_cmd:
        if index_html.is_file():
            print("[WARN] shell/ui/dist está desactualizado pero no se encontró npm; usando dist existente.")
            return
        raise RuntimeError(
            "Falta shell/ui/dist/index.html y no se encontro npm para compilar la UI."
        )
    print("[INFO] Compilando UI web (shell/ui)...")
    subprocess.run(
        [npm_cmd, "--prefix", "shell/ui", "run", "build"],
        cwd=str(repo_root),
        check=True,
    )


def ensure_server_binary(
    repo_root: Path = REPO_ROOT,
    port: Optional[int] = None,
    data_dir: Optional[Path] = None,
    force_build: bool = False,
) -> Path:
    """Finds the newest `ank-server` binary; only rebuilds if missing or `force_build=True`."""
    binary = select_ank_server_binary(repo_root)
    stale = is_server_binary_stale(repo_root, binary)
    if binary is not None and binary.is_file() and not force_build:
        if stale:
            print("[FAST] Hay cambios en Rust sin compilar; usando binario existente para iniciar rápido (usa --build para recompilar).")
        return binary
    if not stale and binary is not None:
        return binary

    cargo_cmd = shutil.which("cargo")
    if not cargo_cmd:
        if binary is not None and binary.is_file():
            print("[WARN] Binario ank-server desactualizado pero no se encontró cargo; usando binario existente.")
            return binary
        raise RuntimeError(
            "No se encontro target/debug/ank-server ni target/release/ank-server ni cargo."
        )

    if port is not None and is_port_listening(port):
        stop_sandbox_server(port, data_dir=data_dir)

    print("[INFO] Compilando server web de prueba (cargo build -p ank-server)...")
    subprocess.run(
        [cargo_cmd, "build", "-p", "ank-server"],
        cwd=str(repo_root),
        check=True,
    )
    binary = select_ank_server_binary(repo_root)
    if binary is None:
        raise RuntimeError("La compilacion termino pero no se encontro el binario ank-server.")
    return binary


def exec_server_foreground(binary_path: Path, env_path: Path, port: int) -> int:
    """Runs `ank-server` and tees stdout/stderr to `{data_dir}/logs/server_console.log`."""
    if os.name == "nt":
        try:
            ctypes.windll.kernel32.SetConsoleTitleW(
                f"Aegis Test Web Server (http://localhost:{port})"
            )
        except Exception:
            pass

    data_dir = resolve_data_dir(env_path)
    logs_dir = data_dir / "logs"
    logs_dir.mkdir(parents=True, exist_ok=True)
    console_log = logs_dir / "server_console.log"
    pid_file = data_dir / "ank-sandbox.pid"

    child_env = os.environ.copy()
    child_env["AEGIS_ENV_FILE"] = str(env_path)
    print(f"[INFO] Levantando Aegis Test Web Server en http://localhost:{port} ...")
    print(f"[INFO] Binario: {binary_path}")
    print(f"[INFO] Env:     {env_path}")
    print(f"[INFO] DataDir: {data_dir}\n")

    proc = subprocess.Popen(
        [str(binary_path)],
        cwd=str(REPO_ROOT),
        env=child_env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        bufsize=1,
    )
    try:
        pid_file.write_text(str(proc.pid), encoding="utf-8")
    except OSError:
        pass

    try:
        with open(console_log, "a", encoding="utf-8", errors="replace") as log_f:
            log_f.write(f"\n=== Sandbox Start ({time.strftime('%Y-%m-%d %H:%M:%S')}) PID={proc.pid} ===\n")
            log_f.flush()
            if proc.stdout is not None:
                for line in proc.stdout:
                    sys.stdout.write(line)
                    sys.stdout.flush()
                    log_f.write(line)
                    log_f.flush()
        rc = proc.wait()
    finally:
        pid_file.unlink(missing_ok=True)

    if rc != 0:
        print(f"\n[ERROR] El server web termino con codigo {rc}.")
        if sys.stdin and sys.stdin.isatty():
            input("Presiona Enter para cerrar esta ventana...")
    return rc


def _read_setup_url(data_dir: Path, port: int, wait_secs: float = 2.5) -> Optional[str]:
    setup_file = data_dir / "setup_url.txt"
    deadline = time.monotonic() + wait_secs
    while time.monotonic() < deadline:
        if setup_file.is_file():
            content = setup_file.read_text(encoding="utf-8", errors="ignore").strip()
            if content:
                return content
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/system/state", timeout=1.0) as resp:
                body = resp.read().decode("utf-8", errors="ignore")
                if "STATE_OPERATIONAL" in body:
                    return None
        except Exception:
            pass
        time.sleep(0.25)
    return None


def ensure_vite_dev_server(
    repo_root: Path = REPO_ROOT,
    backend_port: int = DEFAULT_HTTP_PORT,
    vite_port: int = DEFAULT_VITE_PORT,
    headless: bool = False,
) -> int:
    """Starts Vite HMR dev server on `vite_port` proxied to `backend_port`."""
    if is_port_listening(vite_port):
        print(f"[LIVE HMR] Vite ya esta activo en http://localhost:{vite_port}")
        return 0

    npm_cmd = shutil.which("npm.cmd") or shutil.which("npm")
    if not npm_cmd:
        raise RuntimeError("No se encontro npm para iniciar Vite en modo --live.")

    vite_env = os.environ.copy()
    vite_env["VITE_AEGIS_PORT"] = str(backend_port)
    vite_env["VITE_DEV_PORT"] = str(vite_port)

    creationflags = 0
    if os.name == "nt":
        if headless:
            creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000) | subprocess.CREATE_NEW_PROCESS_GROUP
        else:
            creationflags = subprocess.CREATE_NEW_CONSOLE | subprocess.CREATE_NEW_PROCESS_GROUP

    subprocess.Popen(
        [npm_cmd, "--prefix", "shell/ui", "run", "dev"],
        cwd=str(repo_root),
        env=vite_env,
        creationflags=creationflags,
        close_fds=True,
    )

    deadline = time.monotonic() + 30.0
    while time.monotonic() < deadline:
        if is_port_listening(vite_port):
            print(f"[LIVE HMR] UI en tiempo real lista en http://localhost:{vite_port} (conectada a backend :{backend_port})")
            return 0
        time.sleep(0.25)

    print(f"[WARN] Vite se inicio en otra ventana; verifica http://localhost:{vite_port} en unos segundos.")
    return 0


def launch_test_web_server(
    repo_root: Path = REPO_ROOT,
    restart: bool = False,
    fresh: bool = False,
    headless: bool = False,
    open_browser: bool = False,
    force_build: bool = False,
    live: bool = False,
) -> int:
    """Ensures UI + binary + isolated env are ready and starts `ank-server` on port 8090."""
    env_path = resolve_sandbox_env(
        repo_root=repo_root,
        explicit_env=os.environ.get("AEGIS_SANDBOX_ENV"),
        force_fresh=fresh,
    )
    port = resolve_http_port(env_path)
    data_dir = resolve_data_dir(env_path, repo_root=repo_root)

    if fresh:
        stop_sandbox_server(port, data_dir=data_dir)
        if data_dir.exists():
            sandbox_root = (repo_root / "tools" / "agent_sandbox").resolve()
            resolved_data = data_dir.resolve()
            if not resolved_data.is_relative_to(sandbox_root) or resolved_data == sandbox_root:
                raise RuntimeError(
                    f"Refusing to delete data_dir outside sandbox root: {resolved_data}"
                )
            print(f"[INFO] Reiniciando datos del sandbox en {resolved_data} ...")
            shutil.rmtree(resolved_data, ignore_errors=True)
        data_dir.mkdir(parents=True, exist_ok=True)
    elif restart and is_port_listening(port):
        stop_sandbox_server(port, data_dir=data_dir)

    if not live:
        ensure_ui_dist(repo_root, force_build=force_build)
    binary_path = ensure_server_binary(
        repo_root,
        port=port,
        data_dir=data_dir,
        force_build=force_build,
    )

    if is_port_listening(port):
        print(f"[OK] El server web de prueba ya esta activo en http://localhost:{port}")
        setup_url = _read_setup_url(data_dir, port, wait_secs=0.5)
        if live:
            ensure_vite_dev_server(repo_root, backend_port=port, headless=headless)
            live_setup = setup_url.replace(f":{port}", f":{DEFAULT_VITE_PORT}", 1) if setup_url else None
            if live_setup:
                print(f"[SETUP LIVE] {live_setup}")
            target_url = live_setup or f"http://localhost:{DEFAULT_VITE_PORT}"
        else:
            if setup_url:
                print(f"[SETUP] Enlace First-Time Setup: {setup_url}")
            target_url = setup_url or f"http://localhost:{port}"
        if open_browser:
            webbrowser.open(target_url)
        return 0

    creationflags = 0
    if os.name == "nt":
        if headless:
            creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000) | subprocess.CREATE_NEW_PROCESS_GROUP
        else:
            creationflags = subprocess.CREATE_NEW_CONSOLE | subprocess.CREATE_NEW_PROCESS_GROUP

    cmd = [
        sys.executable,
        str(Path(__file__).resolve()),
        "--exec-server",
        "--binary",
        str(binary_path),
        "--env-file",
        str(env_path),
        "--port",
        str(port),
    ]
    subprocess.Popen(
        cmd,
        cwd=str(repo_root),
        creationflags=creationflags,
        close_fds=True,
    )

    if wait_for_server_ready(port, timeout_secs=60.0):
        print(f"[OK] Server web de prueba listo en http://localhost:{port}")
        setup_url = _read_setup_url(data_dir, port, wait_secs=3.0)
        if live:
            ensure_vite_dev_server(repo_root, backend_port=port, headless=headless)
            live_setup = setup_url.replace(f":{port}", f":{DEFAULT_VITE_PORT}", 1) if setup_url else None
            if live_setup:
                print(f"[SETUP LIVE] {live_setup}")
            target_url = live_setup or f"http://localhost:{DEFAULT_VITE_PORT}"
        else:
            if setup_url:
                print(f"[SETUP] Enlace First-Time Setup: {setup_url}")
            target_url = setup_url or f"http://localhost:{port}"
        if open_browser:
            webbrowser.open(target_url)
    else:
        print(
            f"[WARN] El server web se inicio en otra ventana; verifica http://localhost:{port} en unos segundos."
        )
    return 0


def _http_get_text(url: str) -> Optional[str]:
    try:
        with urllib.request.urlopen(url, timeout=1.5) as resp:
            return resp.read().decode("utf-8", errors="replace").strip()
    except Exception:
        return None


def run_diagnostics(repo_root: Path = REPO_ROOT) -> int:
    """Prints a compact diagnostic snapshot of the sandbox server, artifacts, and logs."""
    env_path = resolve_sandbox_env(
        repo_root=repo_root,
        explicit_env=os.environ.get("AEGIS_SANDBOX_ENV"),
    )
    port = resolve_http_port(env_path)
    data_dir = resolve_data_dir(env_path, repo_root=repo_root)
    logs_dir = data_dir / "logs"

    binary = select_ank_server_binary(repo_root)
    bin_stale = is_server_binary_stale(repo_root, binary)
    ui_index = repo_root / "shell" / "ui" / "dist" / "index.html"
    ui_stale = is_ui_dist_stale(repo_root)

    listening = is_port_listening(port)
    pid = find_listening_pid_on_port(port, data_dir=data_dir)
    vite_listening = is_port_listening(DEFAULT_VITE_PORT)
    vite_pid = find_listening_pid_on_port(DEFAULT_VITE_PORT) if vite_listening else None
    health = _http_get_text(f"http://127.0.0.1:{port}/health") if listening else None
    sys_state = _http_get_text(f"http://127.0.0.1:{port}/api/system/state") if listening else None
    setup_file = data_dir / "setup_url.txt"
    setup_url = setup_file.read_text(encoding="utf-8", errors="ignore").strip() if setup_file.is_file() else None

    print("=" * 68)
    print(" Aegis Sandbox Diagnostics")
    print("=" * 68)
    print(f" Env File      : {env_path}")
    print(f" Data Dir      : {data_dir}")
    print(f" HTTP Port     : {port} ({'ONLINE' if listening else 'OFFLINE'}, PID={pid or '-'})")
    print(f" Vite HMR Port : {DEFAULT_VITE_PORT} ({'ONLINE' if vite_listening else 'OFFLINE'}, PID={vite_pid or '-'})")
    print(f" Health        : {health or 'N/A'}")
    print(f" System State  : {sys_state or 'N/A'}")
    if setup_url:
        print(f" Setup URL     : {setup_url}")
        if vite_listening:
            print(f" Live Setup URL: {setup_url.replace(f':{port}', f':{DEFAULT_VITE_PORT}', 1)}")
    if binary:
        bin_ts = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(binary.stat().st_mtime))
        print(f" Kernel Binary : {binary} ({bin_ts}) | stale={bin_stale}")
    else:
        print(" Kernel Binary : MISSING")
    if ui_index.is_file():
        ui_ts = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(ui_index.stat().st_mtime))
        print(f" UI Dist       : {ui_index} ({ui_ts}) | stale={ui_stale}")
    else:
        print(" UI Dist       : MISSING")

    print("\n--- Ultimos WARN/ERROR en ank.log ---")
    ank_logs = sorted(logs_dir.glob("ank.log*"), key=lambda p: p.stat().st_mtime) if logs_dir.is_dir() else []
    if ank_logs:
        latest_log = ank_logs[-1]
        lines = latest_log.read_text(encoding="utf-8", errors="replace").splitlines()
        warn_err = [l for l in lines if " WARN " in l or " ERROR " in l][-20:]
        if warn_err:
            for line in warn_err:
                print(f"  {line[:240]}")
        else:
            print(f"  (Sin WARN/ERROR en {latest_log.name})")
    else:
        print("  (Sin archivos ank.log todavia)")

    print("\n--- Ultimos eventos UI (ui_client.log) ---")
    ui_log = logs_dir / "ui_client.log"
    if ui_log.is_file():
        ui_lines = ui_log.read_text(encoding="utf-8", errors="replace").splitlines()[-20:]
        if ui_lines:
            for line in ui_lines:
                print(f"  {line[:240]}")
        else:
            print("  (ui_client.log vacio)")
    else:
        print("  (Sin errores de UI registrados)")

    console_log = logs_dir / "server_console.log"
    if console_log.is_file():
        c_lines = console_log.read_text(encoding="utf-8", errors="replace").splitlines()[-15:]
        errs = [l for l in c_lines if any(tok in l.lower() for tok in ("error", "panic", "fatal", "failed"))]
        if errs:
            print("\n--- Errores recientes en server_console.log ---")
            for line in errs:
                print(f"  {line[:240]}")

    print("=" * 68)
    return 0


def main() -> int:
    _configure_utf8_stdio()
    parser = argparse.ArgumentParser(description="Aegis sandbox web server launcher")
    parser.add_argument("--exec-server", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--binary", help=argparse.SUPPRESS)
    parser.add_argument("--env-file", help=argparse.SUPPRESS)
    parser.add_argument("--port", type=int, default=DEFAULT_HTTP_PORT, help=argparse.SUPPRESS)
    parser.add_argument("--diag", action="store_true", help="Muestra diagnostico del sandbox y ultimos logs")
    parser.add_argument("--stop", action="store_true", help="Detiene solo el server web del sandbox")
    parser.add_argument("--restart", action="store_true", help="Reinicia y recompila si hay cambios")
    parser.add_argument("--fresh", action="store_true", help="Reinicia el sandbox con base de datos limpia")
    parser.add_argument("--headless", action="store_true", help="Inicia sin ventana de consola extra en Windows")
    parser.add_argument("--open", action="store_true", help="Abre la UI del sandbox en el navegador")
    parser.add_argument("--build", action="store_true", help="Fuerza recompilar UI dist y ank-server si hay cambios")
    parser.add_argument("--live", action="store_true", help="Levanta Vite HMR (:5173) conectado al sandbox (:8090) para editar UI en vivo")
    args, _unknown = parser.parse_known_args()

    if args.exec_server:
        if not args.binary or not args.env_file:
            return 2
        return exec_server_foreground(Path(args.binary), Path(args.env_file), args.port)

    if args.diag:
        return run_diagnostics(REPO_ROOT)

    if args.stop:
        env_path = resolve_sandbox_env(
            repo_root=REPO_ROOT,
            explicit_env=os.environ.get("AEGIS_SANDBOX_ENV"),
        )
        port = resolve_http_port(env_path)
        data_dir = resolve_data_dir(env_path, repo_root=REPO_ROOT)
        stopped_backend = stop_sandbox_server(port, data_dir=data_dir)
        stopped_vite = stop_sandbox_server(DEFAULT_VITE_PORT) if is_port_listening(DEFAULT_VITE_PORT) else False
        if stopped_backend or stopped_vite:
            print("[OK] Server sandbox detenido.")
        else:
            print(f"[INFO] No habia server activo en puerto {port} ni {DEFAULT_VITE_PORT}.")
        return 0

    return launch_test_web_server(
        REPO_ROOT,
        restart=args.restart,
        fresh=args.fresh,
        headless=args.headless,
        open_browser=args.open,
        force_build=args.build,
        live=args.live,
    )


if __name__ == "__main__":
    raise SystemExit(main())
