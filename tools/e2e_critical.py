#!/usr/bin/env python3
"""E2E minimo del camino critico: bootstrap, login y mensaje por WebSocket."""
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


def wait_port(port, host="127.0.0.1", timeout=30):
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection((host, port), timeout=1):
                return True
        except OSError:
            time.sleep(0.5)
    return False


def http_json(method, url, payload=None, headers=None):
    data = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Content-Type", "application/json")
    if headers:
        for k, v in headers.items():
            req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        try:
            body = json.loads(e.read().decode("utf-8"))
        except Exception:
            body = {"raw": e.read().decode("utf-8", "replace")}
        return e.code, body


def main():
    root_dir = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    exe_name = "ank-server.exe" if os.name == "nt" else "ank-server"
    exe_path = os.path.join(root_dir, "target", "debug", exe_name)
    if not os.path.exists(exe_path):
        print("No se encontro el binario: " + exe_path)
        return 1

    data_dir = os.path.join(root_dir, "target", "e2e_critical_data")
    os.makedirs(data_dir, exist_ok=True)

    env = os.environ.copy()
    env["AEGIS_ROOT_KEY"] = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
    env["AEGIS_DATA_DIR"] = data_dir
    env["AEGIS_HTTP_PORT"] = "8011"
    env["RUST_LOG"] = "warn"

    proc = subprocess.Popen([exe_path], cwd=root_dir, env=env,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        if not wait_port(8011, timeout=60):
            print("El servidor no abrio el puerto 8011")
            return 1

        base = "http://127.0.0.1:8011"
        status, body = http_json("POST", base + "/api/auth/quick-personal-setup", {
            "username": "e2euser",
            "passphrase": "e2epassword123",
            "provider": "ollama",
        })
        if status not in (200, 403):
            print("Bootstrap fallo: " + str(status) + " " + str(body))
            return 1

        tenant = "e2euser"
        password = "e2epassword123"

        login_url = base + "/u/nd_e2e/api/auth/login"
        status, body = http_json("POST", login_url, {
            "tenant_id": tenant,
            "session_key": password,
        })
        if status != 200:
            print("Login fallo: " + str(status) + " " + str(body))
            return 1
        print("Login OK")

        ws_url = "ws://127.0.0.1:8011/u/nd_e2e/ws/chat/" + tenant
        ws = websocket.create_connection(
            ws_url,
            subprotocols=["session-key." + password],
            timeout=20,
        )
        try:
            ws.send(json.dumps({
                "prompt": "hola",
                "action": "submit",
                "task_type": "chat",
            }))
            ws.settimeout(20)
            msg = ws.recv()
            if not msg:
                print("No se recibio respuesta por WebSocket")
                return 1
            print("Respuesta WS recibida: " + str(msg)[:200])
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
PY