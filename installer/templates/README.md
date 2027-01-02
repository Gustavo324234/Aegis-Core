# Self-Hosted Deployment & Packaging Templates

Use these ready-to-deploy templates for Docker Compose, Coolify, CasaOS, Runtipi, Unraid, and macOS Homebrew:

- [`docker-compose.selfhost.yml`](./docker-compose.selfhost.yml) — generic self-host Compose (loopback-bound `:8000`)
- [`docker-compose.coolify.yml`](./docker-compose.coolify.yml) — Coolify service template (`expose: 8000`)
- [`casaos-app.yml`](./casaos-app.yml) — CasaOS app manifest
- [`aegis.rb`](./aegis.rb) — Homebrew formula template for macOS (`arm64` / `x86_64`)

## Quick Start

```bash
docker compose -f docker-compose.selfhost.yml up -d
```

- By default, port `8000` is bound to `127.0.0.1` so it is never accidentally exposed over plaintext HTTP on a public VPS.
- Put a TLS reverse proxy (Caddy, Nginx Proxy Manager, Traefik, or Tailscale) in front with WebSockets enabled.
- All encrypted SQLCipher enclaves, workspaces, and router state persist in the `aegis_data` volume (`/data`).
- If `AEGIS_ROOT_KEY` is omitted, `ank-server` auto-generates and persists `/data/keys/master_root.key` inside `aegis_data`. Back up that file or pass `AEGIS_ROOT_KEY` explicitly.
