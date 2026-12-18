# installer/

Aegis deployment tooling — multiplataforma.

Gestiona la instalación, actualizaciones y operación de Aegis en Linux, macOS y Windows.

## Scripts

| Script | Plataforma | Propósito |
|---|---|---|
| `install.sh` | Linux / macOS | Installer one-line (modos nativo + Docker) |
| `install.ps1` | Windows | Installer PowerShell (instala como Servicio de Windows) |
| `setup-service.sh` | Linux | Configura systemd y entorno (modo nativo) |
| `aegis` | Linux / macOS | CLI de gestión (`start`, `stop`, `update`, etc.) |
| `docker-compose.yml` | Linux / macOS | Deployment Docker |
| `uninstall.sh` | Linux / macOS | Desinstalación limpia |
| `aegis.service` | Linux | Template del servicio systemd |

## Plataformas soportadas

CI genera binarios pre-compilados para las siguientes plataformas en cada commit y release:

| Plataforma | Arquitectura | Binario publicado |
|---|---|---|
| Linux | x86_64 | `ank-server-linux-x86_64.tar.gz` |
| Linux | ARM64 | `ank-server-linux-arm64.tar.gz` |
| macOS | Apple Silicon (ARM64) | `ank-server-macos-arm64.zip` |
| macOS | Intel (x86_64) | `ank-server-macos-x86_64.zip` |
| Windows | x86_64 | `ank-server-windows-x86_64.zip` |

## Canales de release

El instalador resuelve el canal automáticamente:

- **stable (default)** — el `v*` no-prerelease más nuevo publicado por `publish-native`. Inmutable y reproducible.
- **nightly** — build rodante desde `main` (`prerelease`). Útil para probar lo último; cambia en cada push.

No existe un release con tag literal `latest`: el alias `/releases/latest` queda contaminado por releases por-crate de release-please (`shell-ui-vX.Y.Z`, `ank-server-vX.Y.Z`) que no llevan binarios. Por eso ambos instaladores consultan la API y eligen el `v*` correcto (fallback: `nightly`).

```bash
# Linux / macOS
sudo bash install.sh --stable          # último v* (default)
sudo bash install.sh --nightly         # build rodante de main
sudo bash install.sh --tag v0.3.0      # tag exacto
```

```powershell
# Windows
.\install.ps1 -ReleaseTag v0.3.0
```

## Instalación rápida

### Linux / macOS
```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

### Windows (PowerShell como Administrador)
```powershell
irm https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 | iex
```

## Aegis CLI (Linux / macOS)

El comando `aegis` se instala en `/usr/local/bin/aegis` al ejecutar `install.sh`.

### Comandos principales

```bash
aegis status          # Salud del servicio y conectividad API
aegis version         # Versión instalada
aegis logs [N]        # Seguir logs en vivo (default 100 líneas)
aegis diag            # Reporte diagnóstico SRE completo
```

### Control del servicio

```bash
aegis start / stop / restart
aegis token           # Obtener URL de setup con token fresco
aegis tunnel          # Iniciar túnel Cloudflare manualmente
```

### Actualizaciones

```bash
aegis update          # Actualizar al último release estable (v*)
aegis update --nightly # Actualizar al último build nightly de main
```

## Gestión en Windows (PowerShell)

En Windows no hay CLI dedicado. Usá PowerShell para gestionar el servicio `AegisOS`:

```powershell
Start-Service AegisOS
Stop-Service AegisOS
Restart-Service AegisOS
Get-Service AegisOS
Get-EventLog -LogName Application -Source AegisOS -Newest 50

# Actualizar: re-ejecutar el installer
irm https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 | iex
```

Ver [docs/CLI_REFERENCE.md](../docs/CLI_REFERENCE.md) para referencia completa y tabla de equivalencias.

## Aegis Connect Relay (`wss://`) — Hostinger VPS & BYO-Relay

Los templates de producción del relay público se encuentran en `installer/relay/`:

- `installer/relay/aegis-connect-relay.service`: unidad `systemd` endurecida.
- `installer/relay/Caddyfile`: reverse proxy TLS automático con soporte WebSocket (`/ws/connect`, `/u/<tenant>/*`, `/oauth/callback/*`, `/push/wake`).
- `installer/relay/relay.env.example`: variables de entorno (`AEGIS_RELAY_SECRET`, `AEGIS_FCM_PROJECT_ID`, etc.).

### Despliegue rápido en Ubuntu 22.04+ (Hostinger VPS o BYO)

```bash
# 1. Descargar binario release Linux x86_64 (baseline glibc 2.35)
curl -fsSLO https://github.com/Gustavo324234/Aegis-Core/releases/latest/download/aegis-connect-relay-linux-x86_64.tar.gz
tar -xzf aegis-connect-relay-linux-x86_64.tar.gz
sudo install -m 0755 aegis-connect-relay-linux-x86_64 /usr/local/bin/aegis-connect-relay

# 2. Configurar entorno y systemd
sudo mkdir -p /etc/aegis-relay
sudo cp installer/relay/relay.env.example /etc/aegis-relay/relay.env
sudo chmod 0600 /etc/aegis-relay/relay.env
sudo cp installer/relay/aegis-connect-relay.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now aegis-connect-relay

# 3. Configurar Caddy con tu subdominio DNS (puerto 80/443 abiertos)
# Verificar salud externa:
curl -fsS https://<tu-subdominio>/health
```

### Conexión de tu nodo `ank-server` (`aegis_connect.json`)

Generar el token HMAC del tenant (`HMAC-SHA256(AEGIS_RELAY_SECRET, "aegis-relay:<tenant>")`) y configurar `aegis_connect.json` en `AEGIS_DATA_DIR` (o variables `AEGIS_CONNECT_RELAY` + `AEGIS_CONNECT_TOKEN` + `AEGIS_CONNECT_TENANT`):

```json
{
  "tenant": "tavo",
  "token": "orion_id_tok_live_aegis_tavo_<hmac_hex>",
  "relay_url": "wss://<tu-subdominio>/ws/connect"
}
```

## Source

Migrado de: `Aegis-Installer` (archivado)
