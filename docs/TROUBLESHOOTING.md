# Troubleshooting Guide

Common fixes for fresh installs, Docker Compose, macOS, local inference engines, and reverse proxies.

First step on any host:

```bash
aegis doctor          # Human-readable health, hardware & local runtime probe
aegis doctor --json   # Machine-readable output for bug reports
```

---

## 1. Docker Compose & `master_root.key`

- **`ank-server` starts with zero `.env`:** When `AEGIS_ROOT_KEY` is omitted, Aegis auto-generates a 32-byte key at `/data/keys/master_root.key` inside the persistent `aegis_data` volume.
- **Back up your key:** If you delete or lose `aegis_data/keys/master_root.key`, existing SQLCipher tenant databases cannot be decrypted. Store a safe backup or set `AEGIS_ROOT_KEY` explicitly.
- **Reaching local Ollama / LM Studio / llama.cpp from Docker:** Inside a container `localhost` refers to the container itself. Use `http://host.docker.internal:11434/v1/chat/completions` (Ollama), `:1234` (LM Studio), or `:8080` (llama.cpp / MLX). On Linux add `extra_hosts: ["host.docker.internal:host-gateway"]`.

## 2. macOS Gatekeeper Warning

The user-mode installer automatically runs `xattr -d com.apple.quarantine` on `~/.local/bin/ank-server` and `~/.local/bin/ank-cli`. If you extracted a release zip manually and macOS blocks execution, clear the quarantine flag:

```bash
xattr -d com.apple.quarantine ~/.local/bin/ank-server ~/.local/bin/ank-cli
```

## 3. Reverse Proxy WebSockets (Caddy / Nginx / Traefik)

Aegis uses WebSockets for live chat streaming (`/ws/chat/...`) and background agent progress (`/ws/agents/...`).

- **Caddy:** Automatically proxies WebSockets with `reverse_proxy 127.0.0.1:8000`.
- **Nginx:** Make sure `Upgrade` and `Connection` headers are forwarded:
  ```nginx
  proxy_http_version 1.1;
  proxy_set_header Upgrade $http_upgrade;
  proxy_set_header Connection "upgrade";
  proxy_set_header Host $host;
  proxy_set_header X-Forwarded-Proto $scheme;
  proxy_set_header X-Forwarded-Host $host;
  ```
- **CSWSH protection:** Cross-origin WebSocket upgrades are rejected with `403`. Forward the real `Host` / `X-Forwarded-Host` header matching the browser's `Origin`.

## 4. Frequent `429 Too Many Requests` on Free Tiers

- Add at least **2–3 free-tier providers** (for example Google AI Studio + Groq + OpenRouter) in **Settings → Engine** so Router v3 has healthy fallback capacity.
- Check live cooldowns, rotations, and free/local share inside **Settings → Engine → Router v3 Inspector**.
- On a specific reply that looks off, click **👎 Retry / Otro modelo** below the message to penalize that model for the task and immediately re-run with an alternative.

## 5. Session Reset or Cookie Issues

- On HTTPS deployments behind a reverse proxy, ensure `X-Forwarded-Proto: https` is forwarded so session cookies include the `Secure` attribute.
- To force a clean login in a browser, clear cookies and `sessionStorage` for the Aegis origin.
