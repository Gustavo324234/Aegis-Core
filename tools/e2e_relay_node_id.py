#!/usr/bin/env python3
"""E2E: login real a traves del relay usando node_id (CORE-505)."""
import hashlib
import hmac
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


def wait_port(port, host="127.0.0.1", timeout=60):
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
    relay_name = "aegis-connect-relay.exe" if os.name == "nt" else "aegis-connect-relay"
    relay_path = os.path.join(root_dir, "target", "debug", relay_name)
    if not os.path.exists(exe_path):
        print("No se encontro el binario: " + exe_path)
        return 1
    if not os.path.exists(relay_path):
        print("No se encontro el binario: " + relay_path)
        return 1

    secret = "e2e_relay_node_id_secret"
    node_id = "nd_e2e"
    local_tenant = "e2erelay"
    mac = hmac.new(secret.encode(), ("aegis-relay:" + node_id).encode(), hashlib.sha256).hexdigest()
    token = "orion_id_tok_live_aegis_{}_{}".format(node_id, mac)

    data_dir = os.path.join(root_dir, "target", "e2e_relay_node_id_data")
    os.makedirs(data_dir, exist_ok=True)
    config_path = os.path.join(data_dir, "aegis_connect.json")
    with open(config_path, "w", encoding="utf-8") as f:
        json.dump({
            "token": token,
            "tenant": local_tenant,
            "node_id": node_id,
            "relay_url": "ws://127.0.0.1:8083/ws/connect",
            "public_url": None,
        }, f)

    env_server = os.environ.copy()
    env_server["AEGIS_ROOT_KEY"] = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
    env_server["AEGIS_DATA_DIR"] = data_dir
    env_server["AEGIS_HTTP_PORT"] = "8012"
    env_server["RUST_LOG"] = "warn"

    env_relay = os.environ.copy()
    env_relay["AEGIS_RELAY_SECRET"] = secret
    env_relay["AEGIS_RELAY_PORT"] = "8083"
    env_relay["RUST_LOG"] = "warn"

    relay_proc = subprocess.Popen([relay_path], cwd=root_dir, env=env_relay,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    server_proc = subprocess.Popen([exe_path], cwd=root_dir, env=env_server,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        if not wait_port(8083, timeout=60):
            print("El relay no abrio el puerto 8083")
            return 1
        if not wait_port(8012, timeout=60):
            print("El servidor no abrio el puerto 8012")
            return 1

        # Dar tiempo al tunel para registrarse.
        time.sleep(5)

        base = "http://127.0.0.1:8083/u/{}".format(node_id)
        status, body = http_json("POST", base + "/api/auth/quick-personal-setup", {
            "username": local_tenant,
            "passphrase": "e2epassword123",
            "provider": "ollama",
        })
        if status not in (200, 403):
            print("Bootstrap fallo: " + str(status) + " " + str(body))
            return 1

        status, body = http_json("POST", base + "/api/auth/login", {
            "tenant_id": local_tenant,
            "session_key": "e2epassword123",
        })
        if status != 200:
            print("Login via relay/node_id fallo: " + str(status) + " " + str(body))
            return 1
        print("Login via relay/node_id OK")

        return 0
    finally:
        for p in (server_proc, relay_proc):
            try:
                p.terminate()
            except Exception:
                pass


if __name__ == "__main__":
    sys.exit(main())
