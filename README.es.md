# Aegis OS — Sistema Operativo de IA Auto-Alojado y Asistente Personal Autónomo

> **Un kernel cognitivo en Rust con política Zero-Panic que unifica más de 14 proveedores LLM, failover multi-cuenta, modelos locales, memoria cifrada y orquestación multi-agente no bloqueante en un único binario.**
>
> 🌐 **[🇺🇸 Read in English](README.md)** · **[🗺️ Mapa de Arquitectura](docs/ARCHITECTURE_MAP.md)** · **[⚡ Spec Router v3](docs/architecture/router_v3.md)** · **[🧪 Probá el Cerebro en 30s (`agent_sandbox`)](tools/agent_sandbox/README.md)** · **[🤝 Cómo Colaborar](CONTRIBUTING.md)**

[![Licencia: AGPL-3.0](https://img.shields.io/badge/Licencia-AGPL--3.0-blue.svg)](LICENSE)
[![Build & Test](https://github.com/Gustavo324234/Aegis-Core/actions/workflows/publish-native.yml/badge.svg)](https://github.com/Gustavo324234/Aegis-Core/actions)
[![Rust Version](https://img.shields.io/badge/rust-1.80%2B-orange.svg)](Cargo.toml)
[![Arquitectura: Zero--Panic](https://img.shields.io/badge/Kernel-Zero--Panic-green.svg)](ARCHITECTURE.md)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-%E2%9D%A4-pink?logo=github)](https://github.com/sponsors/Gustavo324234)

---

## ¿Por qué Aegis OS?

La mayoría de los asistentes de IA open-source son wrappers frágiles en Python atados a una sola API key. En cuanto aparece un `429` o una tarea requiere ejecución en paralelo, se traban, pierden contexto o exponen datos sensibles.

**Aegis OS** está diseñado como un sistema operativo en **Rust** (`ank-server`). Interactuás desde **un único chat infinito cifrado** mientras el kernel determinístico gestiona modelos, aísla cuentas, lanza workers autónomos en segundo plano y protege tus datos localmente con enclaves **Citadel SQLCipher**.

| Pilar Central | Qué Resuelve en Producción | Ingeniería Real |
| :--- | :--- | :--- |
| **🧠 Cognitive Router v3 (`EPIC 72`)** | Las APIs gratuitas/baratas dan `429`, `402` o se cuelgan — y normalmente una cuenta caída bloquea a las demás. | **14+ proveedores OpenAI-compat** (Gemini, Groq, Cerebras, SambaNova, GitHub Models, Mistral, DeepSeek, OpenRouter, Anthropic, OpenAI, xAI, Ollama, Ollama Cloud) + **CLI harnesses locales opt-in** (`claude`, `opencode`, `freebuff`, `codex`, `gemini`). `KeyHealthMatrix` por cuenta, headers `x-ratelimit-*` proactivos, ventana TPM de 60s, failover multi-iteración con Fast-TTFT (`8s`) y benchmarks + calibración Bayesiana. |
| **⚖️ Inferencia Híbrida Local / Cloud (`EPIC 71`)** | Privacidad local cuando estás offline o con datos sensibles, y potencia cloud cuando hace falta. | Modos explícitos `LocalOnly`, `Hybrid` y `CloudOnly` persistidos punta a punta, bandas *Free-First Inteligente* (Banda 0 gratis → Banda 1 ultra-económica → Banda 2 frontier/CLI), compactación determinística y guardas anti-bucle. |
| **🛡️ Kernel Rust Zero-Panic y Privacidad Citadel** | Claves, finanzas, repos y mensajes no pueden guardarse en texto plano ni caer por un panic. | Binario nativo único (`ank-server`) con `clippy::unwrap_used` prohibido en CI, enclaves SQLCipher por tenant, rutas MCP protegidas por auth/owner (`SEC-01`), claves TLS en `chmod 600` y redacción centralizada de secretos. |
| **⚡ Orquestación Multi-Agente No Bloqueante** | Un loop de chat único se congela al programar, auditar repositorios o correr comandos. | Supervisores y especialistas jerárquicos (`read_file`, `write_file`, `execute_command`, `git`, `web_search`) con `FileOwnershipRegistry` (evita conflictos de escritura paralela) y atribución `Co-Authored-By: Aegis OS`. |
| **📚 Memoria Infinita y Motor Proactivo 24/7** | Los hilos descartables olvidan preferencias, proyectos y compromisos. | Memoria en capas L1/L2/L3 (LanceDB), libro personal semántico, daemon nocturno `Chronos` y tarjetas proactivas de acción (Radar de Aegis). |
| **🌐 Omnicanal y Extensible** | Un asistente encerrado en una pestaña no se usa todos los días. | UI React embebida + **Router v3 Inspector**, relay WSS Aegis Connect + app móvil, WhatsApp (Baileys) y Telegram nativo, Voz Siren, navegador Chromium CDP integrado, cliente MCP y SDK de plugins Wasm. |

---

## ⚡ Probá el Cerebro de Aegis en 30 Segundos (Sin Compilar Rust)

¿Querés probar la memoria conversacional, el registro semántico de gastos y los workers en segundo plano ahora mismo —o colaborar mejorando prompts y herramientas sin instalar Rust ni Node? Ejecutá el **Agent Sandbox** incluido (solo requiere Python 3.10+):

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core

# Configurá tu API key gratuita de Gemini u OpenRouter en .env (o usá --provider ollama)
python tools/agent_sandbox/sandbox.py

# O corré la suite automatizada de 5 escenarios del Asistente Personal:
python tools/agent_sandbox/sandbox.py --test
```

En Windows también podés ejecutar directamente **`run_sandbox.bat`**. Mirá [tools/agent_sandbox/README.md](tools/agent_sandbox/README.md) para ver todos los comandos interactivos (`/memoria`, `/gastos`, `/chronos`, `/jobs`).

> **Nota de backup:** `python tools/agent_sandbox/memory_backup.py backup` crea un backup versionado con verificación SHA-256 de la memoria del sandbox (`--include-tenant-db` agrega un snapshot cifrado SQLCipher de la TenantDB; nunca subas backups a git). Ver [Memoria: backup y restore](tools/agent_sandbox/README.md#-memory-backup--restore-core-430).

---

## 🎬 Demostración del Sistema y Flujo de Ejecución

```
[ Usuario en el Chat Único Infinito ]
       │
       ├──> "Agregá $10.000 de súper"
       │         └──> [ Herramienta Personal Instantánea: log_expense_or_entry ]
       │              └──> Infiere categoría "comida" ──> Actualiza Libro ($10.000)
       │
       └──> "Armame en segundo plano un script en Python que analice mis gastos"
                 │
                 ▼
        ┌─────────────────┐
        │   Aegis Chat    │ (Conductor Conversacional Principal — Nunca se bloquea)
        └────────┬────────┘
                 │  (Lanza Worker Asíncrono en Segundo Plano)
                 ▼
     ┌───────────────────────┐
     │ Especialista / Worker │ (Proceso en Segundo Plano)
     └───────────┬───────────┘
                 │
       ┌─────────┼─────────┐
       ▼         ▼         ▼
  [ Filesystem ] [ Terminal ] [ Web Search ]
       │         │         │
       └─────────┼─────────┘
                 ▼
  🔔 Notificación en Vivo inyectada en el Chat Infinito
```

**Pilares de ingeniería:**

- **LLMs como ALUs** — los modelos de lenguaje son unidades de cómputo probabilísticas bajo un scheduler determinístico, no oráculos
- **Kernel Zero-Panic** — escrito en Rust con `clippy::unwrap_used` rechazado en CI
- **Protocolo Citadel** — autenticación multi-tenant Zero-Trust y cifrado SQLCipher en cada capa
- **Un binario** — `ank-server` sirve la API HTTP, WebSocket y la UI React sin runtime externo
- **Aegis Connect** — túneles WebSocket seguros y persistentes vinculados a tu cuenta de Orion ID

---

## Arquitectura

```
Browser / App Mobile
        │  HTTP + WebSocket
        ▼
 ank-server  (binario único Rust)
        │
        ├── ank-http    HTTP :8000  — API REST, WebSocket, UI React embebida
        ├── ank-core    Motor cognitivo — scheduler, VCM, agentes, DAG, plugins
        └── gRPC :50051 — comunicación interna, federación multi-nodo
```

### Bucle de Ejecución Cognitivo

El siguiente diagrama detalla cómo las interacciones de los clientes fluyen determinísticamente a través del gateway HTTP/WebSocket, el scheduler cognitivo (`ank-core`), el enclave cifrado de base de datos multi-tenant (Citadel SQLCipher) y los proveedores externos de inferencia LLM:

```mermaid
sequenceDiagram
    autonumber
    participant Usuario as Usuario / UI Cliente
    participant Server as ank-http (Axum :8000)
    participant Core as ank-core (CognitiveHAL)
    participant Orch as AgentOrchestrator
    participant Enclave as Enclave Citadel (SQLCipher)
    participant LLM as Proveedor / LLM (CMR)

    Usuario->>Server: Petición HTTP / Frame WebSocket
    Server->>Core: Autenticar y Autorizar (Token Citadel)
    Core->>Enclave: Cargar Contexto de Sesión y Capas de Memoria (L1/L2/L3)
    Enclave-->>Core: Retornar Contexto de Tenant y Vectores de Memoria
    Core->>Orch: Spawnear / Reanudar Árbol de Tareas del Agente
    Orch->>LLM: Ingestar Prompt de Sistema y Despachar Llamada a Tool
    LLM-->>Orch: Ejecución de Llamada a Tool / Stream de Respuesta
    Orch->>Core: Ejecutar Syscall del Kernel (FS/Git/Terminal/DB)
    Core->>Server: Emitir Eventos en Vivo por WebSocket
    Server-->>Usuario: Renderizar Output en Tiempo Real en la UI
    Orch->>Enclave: Persistir Libro Mayor del Proyecto e Historial
```

El sistema es multi-tenant: cada tenant tiene un entorno cognitivo aislado con sus propias capas de memoria (L1/L2/L3), árbol de agentes y almacenamiento cifrado (SQLCipher).

Ver [ARCHITECTURE.md](ARCHITECTURE.md) para detalle completo.

---

## Instalación Rápida

> [!IMPORTANT]
> **On-boarding Seguro e Higiene Criptográfica**:
> Los scripts `install.sh` y `install.ps1` verifican automáticamente las sumas criptográficas SHA256 de todos los binarios nativos y recursos comprimidos de la interfaz antes de su extracción.
> Si preferís inspeccionar y auditar los scripts antes de ejecutarlos (fuertemente recomendado para entornos seguros y de producción):
> 
> * **Linux/macOS:**
>   ```bash
>   curl -fsSL -o install.sh https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh
>   less install.sh # Inspeccioná el contenido del script
>   sudo bash install.sh
>   ```
> * **Windows (PowerShell como Administrador):**
>   ```powershell
>   Invoke-WebRequest -Uri https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 -OutFile install.ps1
>   Get-Content install.ps1 # Inspeccioná el contenido del script
>   PowerShell -ExecutionPolicy Bypass -File .\install.ps1
>   ```

Aegis distribuye binarios nativos pre-compilados para todas las plataformas principales. No se requiere compilación.

> [!IMPORTANT]
> **HTTPS fuera de loopback:** En producción, terminá TLS delante de Aegis — directo con `AEGIS_TLS_CERT` o mediante un reverse proxy/túnel que envíe `x-forwarded-proto: https`. El listener HTTP plano es solo para desarrollo local/LAN. Las respuestas de la UI incluyen CSP, `X-Frame-Options: DENY` y `X-Content-Type-Options: nosniff`; HSTS solo se envía en pedidos HTTPS. Ver [SECURITY.md](SECURITY.md#transport-security--security-headers).

### Linux (Ubuntu 22.04+ / Debian 12+)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

El instalador te guía por:
1. **Modo de instalación** — Nativo (recomendado) o Docker
2. **Perfil de inferencia** — Cloud (API keys), Local (Ollama), o Híbrido
3. **Tier de hardware** — Laptop/VPS, Workstation, o servidor SRE-grade

Después de la instalación, Aegis arranca automáticamente e imprime tu URL de configuración:

```
################################################################
#          AEGIS OS — INSTALACIÓN COMPLETA                     #
################################################################

  Acceso Remoto (HTTPS): https://tu-tunel.trycloudflare.com
  URL Local:             http://192.168.1.x:8000?setup_token=...

  El token expira en 30 minutos.
  Para regenerar: sudo aegis token
################################################################
```

### macOS (Apple Silicon e Intel)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

El mismo `install.sh` detecta la plataforma y descarga el binario correcto (`macos-arm64` o `macos-x86_64`).

### Windows (x86_64)

Ejecutá PowerShell **como Administrador**:

```powershell
irm https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 | iex
```

Aegis se instala como un Servicio de Windows (`AegisOS`) y arranca automáticamente. El
instalador también agrega el CLI `aegis` al `PATH` (abrí una terminal nueva), así que los
mismos comandos del CLI de Linux funcionan — `aegis status`, `aegis logs`, `aegis diag`,
`aegis update`. Los comandos estándar de PowerShell también sirven:

```powershell
Start-Service AegisOS
Stop-Service AegisOS
Restart-Service AegisOS
Get-Service AegisOS
```

### Docker Compose (Despliegue Contenerizado en 1-Click)

Si preferís ejecutar Aegis en un contenedor aislado sin modificar dependencias ni paquetes del sistema operativo host:

```bash
curl -fsSL -o docker-compose.yml https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/docker-compose.yml
docker compose up -d
```

Aegis arrancará en `http://localhost:8000` con persistencia de datos aislada en el volumen `aegis_data`.

---

## Plataformas soportadas

Se publican binarios pre-compilados para cada commit a `main` (nightly) y cada release con tag:

| Plataforma | Arquitectura | Binario |
|---|---|---|
| Linux | x86_64 | `ank-server-linux-x86_64.tar.gz` |
| Linux | ARM64 | `ank-server-linux-arm64.tar.gz` |
| macOS | Apple Silicon (ARM64) | `ank-server-macos-arm64.zip` |
| macOS | Intel (x86_64) | `ank-server-macos-x86_64.zip` |
| Windows | x86_64 | `ank-server-windows-x86_64.zip` |

Todos los releases están disponibles en [github.com/Gustavo324234/Aegis-Core/releases](https://github.com/Gustavo324234/Aegis-Core/releases).

---

## Aegis CLI

Después de la instalación, el comando `aegis` está disponible en todo el sistema en **Linux/macOS y Windows**.

> **Windows:** el instalador despliega `aegis.ps1` más un wrapper `aegis.cmd` y los agrega al `PATH` del sistema (abrí una terminal nueva después de instalar). Los comandos de servicio de PowerShell siguen disponibles como alternativa — ver [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) para la tabla de equivalencias completa.

### Estado e información

```bash
aegis status          # Salud del servicio y conectividad API
aegis version         # Versión instalada
aegis logs            # Seguir logs en vivo (últimas 100 líneas)
aegis logs 200        # Seguir últimas 200 líneas
aegis diag            # Reporte diagnóstico SRE completo
```

### Control del servicio

```bash
aegis start           # Iniciar el servicio
aegis stop            # Detener el servicio
aegis restart         # Reiniciar el servicio
aegis token           # Imprimir URL de configuración con token fresco
aegis tunnel          # Iniciar manualmente el túnel Cloudflare
```

### Actualizaciones

```bash
aegis update           # Actualizar al último release estable (default)
aegis update --nightly # Actualizar al último build nightly de main
```

Ver [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) para referencia completa y equivalentes Windows.

---

## Compilar desde el código fuente

**Requisitos:** Rust 1.80+, Node.js 20+, `protoc`

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core

# Build completo: UI + binario embebido
make build-embed

# Ejecutar
./target/release/ank-server
```

---

## Estructura del Repositorio

```
aegis-core/
├── kernel/          Kernel Rust
│   ├── crates/      Arquitectura Rust modular:
│   │   ├── ank-server       Punto de entrada principal (Axum + gRPC)
│   │   ├── ank-core         Motor cognitivo — scheduler, VCM, agentes, DAG
│   │   ├── ank-http         Servidor HTTP/WebSocket (Axum) con UI React embebida
│   │   ├── ank-cli          CLI administrativa
│   │   ├── ank-mcp          Cliente Model Context Protocol
│   │   ├── aegis-supervisor Process manager basado en Rust
│   │   ├── aegis-sdk        SDK de plugins en Wasm
│   │   ├── aegis-connect-relay  Relay de Aegis Connect — túneles WebSocket persistentes
│   │   └── ank-proto        Contratos Protobuf y stubs de Rust generados
│   └── proto/       Contratos Protobuf (gRPC y protocolo de audio Siren)
├── shell/ui/        Interfaz web — React 18 / Vite / TypeScript / Tailwind
├── tools/
│   ├── agent_sandbox/      Simulador Python, CLI de backup/restore (memory_backup.py) y launcher web aislado (:8090)
│   ├── whatsapp_bridge/    Sidecar Node.js (Baileys) — index.mjs delgado + módulos cohesivos en lib/
│   └── antigravity_bridge/ Worker Python y hooks de IDE para delegación al SDK de Antigravity
├── app/             Cliente mobile — React Native / Expo (modos Satélite y Cloud)
├── installer/       Deployment — install.sh, install.ps1, aegis CLI, servicio systemd
├── docs/            ARCHITECTURE_MAP.md, architecture/router_v3.md, guías y benchmarks
├── governance/      Tickets (TICKETS_MASTER.md), epics activos, docs de arquitectura
├── run_sandbox.bat  Lanzador sandbox Windows (server web de prueba + CLI interactiva)
└── distro/          Flake de distribución Linux inmutable (NixOS)
```

---

## Hitos Completados y Roadmap Activo

Creemos en la honestidad de ingeniería absoluta. El núcleo cognitivo, la arquitectura de binario único y el protocolo Citadel están completamente validados y listos para producción. Las extensiones de última generación (como la transmisión de voz WebRTC en tiempo real y el cliente móvil) se mantienen actualmente como capas de investigación y desarrollo experimentales activas para no comprometer la estabilidad del sistema.

| Epic / Componente Central | Descripción | Madurez / Estado |
|---|---|---|
| Epic 32 | Unificación — binario único Rust | `[Core / Estable]` ✅ Listo |
| Epic 42 | Realignment — auth, OAuth, router de modelos | `[Core / Estable]` ✅ Listo |
| Epic 43 | Orquestación Jerárquica Multi-Agente | `[Core / Estable]` ✅ Listo |
| Epic 44 | Developer Workspace (terminal, explorador de archivos, Git, PR manager) | `[Core / Estable]` ✅ Listo |
| Epic 45 | Arquitectura de Agentes Cognitivos | `[Core / Estable]` ✅ Listo |
| Epic 47 | Protocolo de Agente v2 (Paradigma Tool Use reemplaza parsing de texto) | `[Core / Estable]` ✅ Listo |
| Epic 48 | Observabilidad de Shell (Widgets del Dashboard en tiempo real y pestaña Sistema) | `[Core / Estable]` ✅ Listo |
| Epic 49 | Bucle Cognitivo (Loop ReAct multi-agente y capas de memoria semántica) | `[Core / Estable]` ✅ Listo |
| Epic 50 | Inbox de Agente (Intercambios directos Usuario-Supervisor en hilos) | `[Core / Estable]` ✅ Listo |
| Epic 51 | Inteligencia de Modelos (Ollama Cloud, scoring de contexto CMR v2) | `[Core / Estable]` ✅ Listo |
| Epic 53 | Estabilización (loop real de agentes LLM, panel de observabilidad, correcciones SRE) | `[Core / Estable]` ✅ Listo |
| Epic 54 | Aegis Connect (Túneles WebSocket persistentes mapeados a Orion ID) | `[Core / Estable]` ✅ Listo |
| CORE-150 | Scripting en Sandbox (Maker Capability - sandbox JS autónomo) | `[Core / Estable]` ✅ Listo |
| CORE-151 | Integración de contexto de proyecto (VCM y seguimiento de Git) | `[Core / Estable]` ✅ Listo |
| Epic 46 | Lanzamiento Público (docs, comunidad, salud open source) | `[Core / Estable]` ✅ Listo |
| Epic 58 | **Experiencia de Asistente Personal, UX Zero-Friction y Onboarding de Comunidad** | `[Core / Estable]` ✅ Listo ([EPIC 58](governance/EPIC_58_PERSONAL_ASSISTANT_UX_AND_COMMUNITY.md)) |
| Epic 59 | **Delegación SDK Antigravity, Puente IDE Bidireccional e Identidad/Voz** | `[Core / Estable]` ✅ Listo ([EPIC 59](governance/EPIC_59_ANTIGRAVITY_SDK_AND_VOICE_IDENTITY.md)) |
| Epic 60 | **Canales Reales (WhatsApp y Google Calendar), UX de Chat y Resiliencia ReAct** | `[Core / Estable]` ✅ Listo ([EPIC 60](governance/EPIC_60_REAL_WORLD_CHANNELS_OAUTH_AND_RESILIENCE.md)) |
| Epic 61 | **Promoción de Sandbox, Hardening de Seguridad y Maduración SRE** | `[Core / Estable]` ✅ Listo ([EPIC 61](governance/EPIC_61_SANDBOX_PROMOTION_AND_SRE.md)) |
| Epic 62 | **Eficiencia Cognitiva (-60%–75% Tokens), CMR v4 y Matriz de Modelos 2026** | `[Core / Estable]` ✅ Listo ([EPIC 62](governance/EPIC_62_COGNITIVE_EFFICIENCY_AND_MODELS_2026.md)) |
| Epic 63 | **Biometría Vocal Multi-Voz (56-dim), VAD Natural y Asistente Nativo Android/PC** | `[Core / Estable]` ✅ Listo ([EPIC 63](governance/EPIC_63_VOICE_BIOMETRICS_WAKEWORD_AND_NATIVE_ASSISTANT.md)) |
| Epic 68 | **Modularización Quirúrgica y Salud del Código** (sin techos legacy de tamaño de archivo) | `[Core / Estable]` ✅ Listo ([EPIC 68](governance/EPIC_68_MODULARIZATION_AND_CODE_HEALTH.md)) |
| Epic 69 | **Aegis Fuera de Casa** (relay WSS público + `node_id` + app móvil offline-first) | `[Core / Estable]` ✅ Listo ([EPIC 69](governance/EPIC_69_AEGIS_AWAY_FROM_HOME.md)) |
| Epic 70 | **Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad** (Radar de Aegis) | `[Core / Estable]` ✅ Listo ([EPIC 70](governance/EPIC_70_ANTICIPATORY_PROACTIVITY_AND_OUTBOX_RESILIENCE.md)) |
| Epic 71 | **Inferencia Híbrida Local/Cloud, Compactación Determinística y Smoke Eval Suite** | `[Core / Estable]` ✅ Listo (`12/12`, `agent_eval_smoke`) |
| Epic 72 | **Cognitive Router v3** — Aislamiento Multi-Cuenta, Failover Fast-TTFT, Benchmarks Vivos, Proveedores Universales y CLI Harnesses | `[Core / Estable]` ✅ Listo ([EPIC 72](governance/EPIC_72_COGNITIVE_ROUTER_V3.md) · [Spec](docs/architecture/router_v3.md)) |
| Epic 52 | Calidad de Voz (estabilización de stream Siren WebRTC y feedback de silenciar mic) | `[Experimental / I+D]` 🧪 I+D Activo |
| Epic 55 | App Móvil (modos Satélite y Cloud con integración Orion ID y Web) | `[Experimental / I+D]` 🧪 I+D Activo |

---

### Limitaciones Conocidas y Alcance de I+D

Para mantener una total honestidad de ingeniería, diferenciamos claramente entre el núcleo determinístico probado en batalla y las funcionalidades experimentales en fase de I+D:

* **Núcleo y Motor del Kernel (`ank-server`, `ank-core`, `ank-http`)**: Completamente estable, verificado mediante suites de pruebas unitarias/integración, con garantía de Zero-Panic en producción.
* **Protocolo de Voz Siren (`Epic 52`)**: El streaming de audio WebRTC en tiempo real es funcional pero se considera `[Experimental]`. La calidad del audio y la latencia dependen de los códecs del navegador del cliente y la disponibilidad del motor local STT/TTS.
* **Cliente Móvil (`Epic 55` / `app/`)**: La app en React Native Expo soporta autenticación mediante Orion ID y redirección web del workspace, pero la sincronización nativa en segundo plano se mantiene como `[Experimental]`.
* **Sandbox Maker Capability (`CORE-150`)**: La ejecución de scripts en sandbox opera en un entorno restringido, pero el soporte multihilo avanzado en plugins WASM es un módulo activo de I+D.

---

## Roadmap

- [ ] `distro/` — distribución mínima e inmutable de Linux autohospedada
- [ ] Optimización de rendimiento de Cognitive Loop y escalamiento de base de datos vectorial local (LanceDB L3)

---

## Contribuir

Aegis es open source y da la bienvenida a contribuciones.

Leé [CONTRIBUTING.md](CONTRIBUTING.md) para empezar. Se valoran contribuciones de código, documentación, traducciones y reportes de bugs.

El proyecto usa un flujo basado en tickets. Revisá [governance/TICKETS_MASTER.md](governance/TICKETS_MASTER.md) para trabajo abierto.

---

## Apoyar el Proyecto

Aegis es construido y mantenido por un solo desarrollador. Si te resulta útil, considerá apoyar su desarrollo:

- ⭐ **Dale una estrella** — ayuda con la visibilidad
- 🐛 **Reportá bugs** — abrí un issue
- 💬 **Difundilo** — compartilo con personas que construyen sistemas de IA
- ❤️ **Sponsoreá** — [github.com/sponsors/Gustavo324234](https://github.com/sponsors/Gustavo324234)

Los sponsoreos van directamente a la infraestructura de desarrollo: cómputo, costos de API y herramientas.

---

## Cognitive Router v3 e Inteligencia de Calidad en Vivo (`EPIC 72`)

Aegis enruta cada turno con **aislamiento de salud por cuenta**, **detección proactiva de headers de rate-limit**, **timeouts separados Fast-TTFT** y **calidad en 2 capas** (feed versionado de benchmarks + calibración Bayesiana empírica local), logrando velocidad y estabilidad incluso mezclando cuentas gratuitas y económicas.

### Capacidades Clave de Router v3
1. **`KeyHealthMatrix` por Cuenta y Clasificación de Fallos:** `429`, `402`, `401` y `limit: 0` se aíslan estrictamente al `key_id` (o `(key_id, model_id)`) que falló, sin bloquear cuentas hermanas sanas del mismo proveedor. Los fallos de infraestructura (`5xx` / `TTFT timeout`) saltean el proveedor y van directo a otro.
2. **Headers `x-ratelimit-*` Proactivos y Ventana TPM de 60s:** Lee cuota restante en respuestas `200 OK` para enfriar cuentas **antes** del `429`, junto a una ventana deslizante de 60s para evitar errores `413`.
3. **Failover Multi-Iteración y Timeouts Separados:** Recupera en **cualquier iteración del loop ReAct** con `TTFT` de `8s` (`:free`/fallback), `15s` (estándar), `25s` (razonamiento) y `stream_idle` de `15s` — midiendo `ttft_ewma_ms` solo en streams exitosos.
4. **Proveedores Universales y CLI Harnesses Locales:** Soporte nativo para **Gemini, Groq, Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek Directo, OpenRouter, Anthropic, OpenAI, xAI, Ollama y Ollama Cloud** — más `CliHarnessDriver` opt-in (`claude`, `opencode`, `freebuff`, `codex`, `gemini` CLI) y visibilidad en vivo en **Ajustes → Motor → Router v3 Inspector** (`GET /api/router/v3/inspector`).
5. **Feed de Benchmarks en 2 Capas (`kernel/config/benchmarks_v3.json`):** Actualizado semanalmente vía `.github/workflows/update_benchmarks.yml` y fusionado con telemetría empírica Bayesiana a partir de `total >= 3` muestras.

Ver [docs/architecture/router_v3.md](docs/architecture/router_v3.md), [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md) y [docs/BENCHMARKS_PINCHBENCH.md](docs/BENCHMARKS_PINCHBENCH.md) para el detalle completo.

Para notas operativas del mundo real y experiencias de resiliencia SRE, ver [docs/DOGFOODING.md](docs/DOGFOODING.md).

---

## Filosofía

**Los LLMs son ALUs, no oráculos.** Un modelo de lenguaje es una unidad de cómputo probabilística que transforma tokens. La inteligencia del sistema viene de la capa determinística que orquesta esas transformaciones — el scheduler, la jerarquía de memoria, el árbol de agentes. El modelo es una herramienta, no la mente.

**Cognición a nivel de kernel.** Las cargas de trabajo de IA deberían manejarse igual que un SO maneja procesos: scheduling, aislamiento, límites de recursos, comunicación inter-proceso. No como una llamada de librería, sino como un servicio de kernel.

**Un binario.** La complejidad operacional es deuda técnica. Un sistema que corre como un único ejecutable, sin runtime Python, sin daemon Node, sin Docker requerido, es un sistema que puede mantenerse de verdad.

---

## Licencia

GNU Affero General Public License v3.0 (`AGPL-3.0-only`) — ver [LICENSE](LICENSE). Para despliegues propietarios o de código cerrado, contactar al autor para una licencia comercial.

Copyright (c) 2026 Gustavo Aversente
