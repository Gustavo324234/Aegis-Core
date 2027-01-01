# Self-Hosted Deployment Templates

Use [docker-compose.selfhost.yml](./docker-compose.selfhost.yml) with Docker Compose, Coolify, CasaOS, Runtipi, or Unraid.

## Quick Start

```bash
docker compose -f docker-compose.selfhost.yml up -d
```

- By default, port `8000` is bound to `127.0.0.1` so it is never accidentally exposed over plaintext HTTP on a public VPS.
- Put a TLS reverse proxy (Caddy, Nginx Proxy Manager, Traefik, or Cloudflare Tunnel) in front with WebSockets enabled.
- All encrypted SQLCipher enclaves, workspaces, and router state persist in the `aegis_data` volume (`/var/lib/aegis`).
