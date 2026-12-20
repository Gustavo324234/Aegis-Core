#!/usr/bin/env python3
"""E2E: valida contenido de respuesta de chat por WebSocket (CORE-508)."""
import json
import os
import socket
import subprocess
import sys
import time
import urllib.request
import urllib.error

try:
    import websocket
except ImportError:
    print("Falta websocket-client. Instala con: pip install websocket-client")
    sys.exit(2)


def wait_port(port, host="127.0.0.1", timeout=120):
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection((host, port), timeout=1):
                return True
        except OSError:
            time.sleep(0.5)
    return False


def http_json(method, url, payload=None, headers=None, timeout=30):
    data = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Content-Type", "application/json")
    if headers:
        for k, v in headers.items():
            req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        try:
            body = json.loads(e.read().decode("utf-8"))
        except Exception:
            body = {"raw": e.read().decode("utf-8", "replace")}
        return e.code, body


EXPECTED_REPLIES = {
    "De nada 😊",
    "Con gusto",
    "No hay de qué",
    "Encantado de ayudarte",
}


def collect(ws, prompt):
    ws.send(json.dumps({
        "prompt": prompt,
        "action": "submit",
        "task_type": "chat",
    }))
    outs = []
    deadline = time.time() + 20
    while time.time() < deadline:
        try:
            raw = ws.recv()
        except Exception:
            break
        if not raw:
            break
        try:
            parsed = json.loads(raw)
        except Exception:
            continue
        data = parsed.get("data") or {}
        if isinstance(data, dict) and "output" in data:
            outs.append(str(data.get("output")))
        if parsed.get("event") == "kernel_event" and isinstance(data, dict) and data.get("status_update"):
            break
    return outs


def drain(ws):
    deadline = time.time() + 5
    while time.time() < deadline:
        try:
            raw = ws.recv()
        except Exception:
            break
        if not raw:
            break
        try:
            parsed = json.loads(raw)
        except Exception:
            continue
        data = parsed.get("data") or {}
        if parsed.get("event") == "kernel_event" and isinstance(data, dict) and data.get("status_update"):
            break


def main():
    root_dir = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    exe_name = "ank-server.exe" if os.name == "nt" else "ank-server"
    exe_path = os.path.join(root_dir, "target", "debug", exe_name)
    if not os.path.exists(exe_path):
        print("No se encontro el binario: " + exe_path)
        return 1

    data_dir = os.path.join(root_dir, "target", "e2e_chat_content_data")
    os.makedirs(data_dir, exist_ok=True)

    env = os.environ.copy()
    env["AEGIS_ROOT_KEY"] = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
    env["AEGIS_DATA_DIR"] = data_dir
    env["AEGIS_HTTP_PORT"] = "8013"
    env["RUST_LOG"] = "warn"

    proc = subprocess.Popen([exe_path], cwd=root_dir, env=env,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        if not wait_port(8013, timeout=120):
            print("El servidor no abrio el puerto 8013")
            return 1

        base = "http://127.0.0.1:8013"
        status, body = http_json("POST", base + "/api/auth/quick-personal-setup", {
            "username": "chatcontent",
            "passphrase": "chatcontentpass",
            "provider": "ollama",
        })
        if status not in (200, 403):
            print("Bootstrap fallo: " + str(status) + " " + str(body))
            return 1

        tenant = "chatcontent"
        password = "chatcontentpass"

        status, body = http_json("POST", base + "/api/auth/login", {
            "tenant_id": tenant,
            "session_key": password,
        })
        if status != 200:
            print("Login fallo: " + str(status) + " " + str(body))
            return 1

        ws_url = "ws://127.0.0.1:8013/ws/chat/" + tenant
        ws = websocket.create_connection(
            ws_url,
            subprotocols=["session-key." + password],
            timeout=20,
        )
        try:
            # Complete onboarding first (deterministic local path).
            drain(ws)
            collect(ws, "Aegis")
            time.sleep(0.5)
            collect(ws, "profesional")
            time.sleep(0.5)

            outputs = collect(ws, "gracias")
            if not outputs:
                print("No se recibio contenido de respuesta")
                return 1
            if not any(out in EXPECTED_REPLIES for out in outputs):
                print("Contenido inesperado: " + str(outputs))
                return 1
            print("Contenido validado: " + str(outputs))
        finally:
            ws.close()

        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        import shutil
        try:
            shutil.rmtree(data_dir)
        except Exception:
            pass


if __name__ == "__main__":
    sys.exit(main())
