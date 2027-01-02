<p align="center">
  <img src="docs/assets/logo.png" alt="Logo de Aegis OS" width="88" />
</p>

# Aegis OS

> **El asistente de IA autohospedado que sigue funcionando cuando se agotan los tiers gratuitos.**
>
> Un solo binario en Rust. Multiusuario y cifrado por usuario. Traé tus claves gratuitas (Gemini, Groq, Cerebras, OpenRouter, GitHub Models… 14+ proveedores) — Aegis rota cuentas y proveedores antes de chocar con el límite `429`.

[🇺🇸 Read in English](README.md) · [🗺️ Mapa de Arquitectura](docs/ARCHITECTURE_MAP.md) · [⚡ Spec Router v3](docs/architecture/router_v3.md) · [📊 Benchmarks](docs/BENCHMARK.md) · [🤝 Contribuir](CONTRIBUTING.md)

[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL--3.0-blue.svg)](LICENSE)
[![Build & Test](https://github.com/Gustavo324234/Aegis-Core/actions/workflows/publish-native.yml/badge.svg)](https://github.com/Gustavo324234/Aegis-Core/actions)
[![Rust Version](https://img.shields.io/badge/rust-1.80%2B-orange.svg)](Cargo.toml)
[![Zero-Panic CI](https://img.shields.io/badge/Kernel-Zero--Panic%20CI-green.svg)](ARCHITECTURE.md)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-%E2%9D%A4-pink?logo=github)](https://github.com/sponsors/Gustavo324234)

<!-- TODO: docs/assets/demo.gif -->
> **Video demo próximamente.** Estamos preparando un recorrido corto mostrando failover ante `429` en vivo en el Router Inspector, configuración multiusuario cifrada y tareas en segundo plano sin bloquear el chat.

---

## ¿Por qué Aegis?

Si usás un asistente personal o de equipo chico con tiers gratuitos o de bajo costo, un error `429 Too Many Requests`, `402` o un stream colgado te corta el flujo. Aegis está diseñado para ese problema:

1. **Router v3 resiliente sobre tiers gratuitos:** Agrupa múltiples cuentas y 14+ proveedores compatibles con OpenAI (Gemini, Groq, Cerebras, SambaNova, GitHub Models, Mistral, DeepSeek, OpenRouter, Anthropic, OpenAI, xAI, Ollama y Ollama Cloud) además de CLI harnesses locales opcionales. Los errores se aíslan a la clave que falló, las cabeceras `x-ratelimit-*` enfrían claves antes del `429`, y el turno rota de proveedor sin cortar la ejecución.
2. **Un binario, multiusuario y cifrado por usuario:** Instalá `ank-server` en tu VPS o servidor casero y dale cuenta a tu familia o equipo. Cada usuario tiene su propia base de datos aislada y cifrada con SQLCipher, sin necesitar Python ni Node para el servidor principal.
3. **Memoria persistente y agentes en segundo plano:** Mantenés una sola conversación continua mientras los workers en segundo plano ejecutan tareas más largas (archivos, comandos, búsquedas) y avisan al terminar sin congelar el chat.
4. **Gateway OpenAI-compatible (`/v1`):** Creá virtual keys solo de inferencia (`sk-aegis-...`) en **Settings → Engine → Router v3 Inspector** y apuntá tu IDE, CLI o scripts a `http://localhost:8000/v1` para reutilizar el pool anti-`429` (sin exponer comandos, archivos ni memoria).
5. **Canales donde ya estás:** UI web en React embebida (con el Router v3 Inspector en vivo), más integraciones en beta para Telegram, WhatsApp, MCP y Google Calendar.

---

## Usá Aegis como Gateway compatible con OpenAI (`/v1`)

¿Ya tenés editores, scripts o herramientas que hablan la API de OpenAI? Apuntalos a Aegis con una virtual key stateless (`sk-aegis-...`) creada en **Settings → Engine → Router v3 Inspector**:

```bash
curl http://localhost:8000/v1/chat/completions \
  -H "Authorization: Bearer sk-aegis-tu-virtual-key" \
  -H "Content-Type: application/json" \
  -d '{"model":"auto","messages":[{"role":"user","content":"Hola!"}]}'
```

Las virtual keys son estrictamente **solo inferencia** (`scope: inference`): reutilizan el failover de Router v3 y los cooldowns de `x-ratelimit-*` sin exponer shell, archivos ni memoria del tenant. Mirá los benchmarks reproducibles en [docs/BENCHMARK.md](docs/BENCHMARK.md).

---

## Inicio rápido (60 segundos)

Hay binarios nativos precompilados para Linux (`x86_64`, `arm64`), macOS (`arm64`, `x86_64`) y Windows (`x86_64`). Los instaladores verifican checksums SHA-256 antes de extraer.

> **Nota de seguridad:** Si preferís auditar los scripts antes de ejecutarlos, descargalos primero. Para cualquier despliegue fuera de `localhost`, terminá HTTPS delante de Aegis (reverse proxy/túnel o `AEGIS_TLS_CERT`). Ver [SECURITY.md](SECURITY.md).

### Linux y macOS (instalación local de usuario — sin `sudo`)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | bash
```

Instala en `~/.local/bin` y `~/.local/share/aegis` verificando SHA-256. Funciona en Linux (`x86_64`, `arm64`) y macOS (Apple Silicon `arm64` e Intel `x86_64`).

### Servidor Linux / VPS (servicio `systemd`)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

### Windows (PowerShell como Administrador)

```powershell
irm https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 | iex
```

### Docker Compose (zero-config)

```bash
curl -fsSL -o docker-compose.yml https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/docker-compose.yml
docker compose up -d
```

No requiere `.env`: en el primer arranque `ank-server` auto-genera y persiste una clave raíz dentro del volumen `aegis_data` (también podés definir `AEGIS_ROOT_KEY` explícitamente si gestionás secretos por fuera).

Al iniciar, abrí la URL de configuración que imprime el instalador (por defecto `http://localhost:8000`), agregá al menos una clave gratuita (por ejemplo Gemini u OpenRouter) en **Settings → Engine** y empezá a chatear.

---

## Probar sin instalar (Sandbox en Python)

¿Querés probar la memoria conversacional, el registro de gastos y los jobs en segundo plano sin instalar el binario ni compilar Rust? Usá el sandbox independiente (Python 3.10+):

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core
python tools/agent_sandbox/sandbox.py
```

En Windows podés levantar el servidor web aislado (`http://localhost:8090`) y la CLI con `scripts\run_sandbox.bat`. Ver [tools/agent_sandbox/README.md](tools/agent_sandbox/README.md).

---

## Madurez (estado honesto)

Aegis está en desarrollo activo y entrando en **beta pública**. Separamos lo que usamos todos los días de lo que todavía está en beta o experimental:

| Estado | Componentes |
| :--- | :--- |
| **Estable** | Cognitive Router v3, binario único en Rust (`ank-server`) e instaladores con checksums, enclaves multiusuario SQLCipher, chat web embebido en React, memoria por capas, CLI `aegis` |
| **Beta** | Pipeline de ingeniería autónoma, Night Shift / AutoDev, Radar proactivo, bridges de WhatsApp y Telegram, cliente MCP, navegador Chromium CDP, Google Calendar |
| **Experimental (Labs)** | Voz Siren / biometría / wake-word, app móvil (`app/`), sandbox Maker / Wasm, Video Studio, flake NixOS (`distro/`), relay Aegis Connect / Orion ID |

---

## Cuándo usar Aegis

Aegis está pensado para personas y equipos chicos que buscan:

- **Despliegue sin dependencias externas:** un único binario nativo en Rust en lugar de stacks pesados con múltiples contenedores y bases de datos.
- **Inferencia gratuita e híbrida sin cortes:** rotación automática de cuentas y proveedores cuando una clave gratuita alcanza el límite `429`.
- **Aislamiento real por usuario en un mismo servidor:** enclaves independientes cifrados con SQLCipher para cada cuenta en un VPS liviano o servidor casero.
- **Ejecución continua en segundo plano:** tareas largas que notifican dentro de una misma conversación sin bloquear el chat.

---

## Arquitectura

```text
Navegador / Canales (Web UI, Telegram, WhatsApp, MCP)
                │  HTTP + WebSocket
                ▼
         ank-server (binario único en Rust)
                ├── ank-http   HTTP :8000 — REST API, WebSocket, UI React embebida
                ├── ank-core   Cognitive Router v3, memoria, scheduler, agentes
                └── gRPC       Comunicación interna (:50051)
```

Decisiones clave:
- **LLMs como unidades probabilísticas:** Un scheduler determinístico en Rust maneja reintentos, rate limits, aislamiento y límites de herramientas.
- **Disciplina zero-panic en CI:** El código Rust de producción niega `clippy::unwrap_used` y `clippy::expect_used` en CI.
- **Profundizar:** [ARCHITECTURE.md](ARCHITECTURE.md) · [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md) · [docs/architecture/router_v3.md](docs/architecture/router_v3.md) · [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) · [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md)

---

## Compilar desde fuente

**Requisitos:** Rust 1.80+, Node.js 20+, `protoc`

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core
make build-embed
./target/release/ank-server
```

---

## Comandos comunes de la CLI

```bash
aegis status            # Estado del servicio y conectividad API
aegis version           # Versión instalada
aegis logs 200          # Seguir los últimos logs
aegis diag              # Reporte de diagnóstico
aegis update            # Actualizar al último release estable
aegis update --nightly  # Actualizar al último build de main
```

Ver [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) para la referencia completa y equivalentes en Windows.

---

## Estado del proyecto y contribuciones

**Construido por un desarrollador solo, buscando colaboradores activamente.**

Después de 9 meses desarrollando Aegis en solitario, lo abro a colaboradores interesados en IA autohospedada resiliente, ingeniería en Rust o UX local-first.

- Elegí una tarea inicial en [GitHub Issues (`good first issue`)](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22good+first+issue%22) o explorá el catálogo curado en [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md)
- Leé [CONTRIBUTING.md](CONTRIBUTING.md) para la guía de arranque de 5 minutos (sin CLA — inbound = outbound `AGPL-3.0-only`)
- Revisá [docs/DOGFOODING.md](docs/DOGFOODING.md) para notas honestas de operación
- Podés ayudar reportando bugs, probando particularidades de proveedores gratuitos, mejorando documentación o dejando una estrella

### Sponsor

Si Aegis te ahorra tiempo o costos de API, podés apoyar infraestructura y pruebas en [GitHub Sponsors](https://github.com/sponsors/Gustavo324234).

---

## Licencia

GNU Affero General Public License v3.0 (`AGPL-3.0-only`) — ver [LICENSE](LICENSE). Hay licencias comerciales disponibles para despliegues propietarios contactando al autor.

Copyright (c) 2026 Gustavo Aversente
