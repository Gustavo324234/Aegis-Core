# EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos

- **Fecha:** 2026-12-03 (actualizada tras auditoría 2026-12-04)
- **Autor:** Arquitecto IA
- **Estado:** ✅ Completa (11/11 Done — fusionada en main vía PRs #399, #401 y #403)
- **Prerrequisito:** `EPIC 66` fusionada en `main` (`b206b77`, `#397`)

---

## 1. Visión y Principios Arquitectónicos

Transformar a Aegis OS de un asistente reactivo que espera prompts a **una persona de confianza trabajando para vos con una PC propia las 24 horas, los 7 días de la semana**, preservando el aislamiento criptográfico *local-first* de Citadel:

1. **Operación 24/7 Real tras Reinicios (Opt-In Cifrado):** Mientras el usuario tenga habilitado el **Modo Asistente 24/7**, `MasterEnclave` custodia su `session_key_hash` cifrada bajo `AEGIS_ROOT_KEY` para que `ChronosDaemon` v2 reanude recordatorios, consolidación y vigilancias web automáticamente tras reiniciar el servidor. Si el usuario apaga Modo 24/7, esa entrada se purga al instante.
2. **Proactividad Resolutiva + Cascada Cognitiva de 3 Niveles (Cuidado de Cuotas):**
   - **Nivel 0 (Rust puro, `0` tokens):** Diff SHA-256 de texto en vigilancias web, vencimiento de recordatorios en servidor, cumpleaños próximos en `people` (`CORE-420`), choques exactos de agenda y descarte de ruido trivial en mensajería.
   - **Nivel 1 (Triaje económico):** Modelos locales o gratuitos (`LocalOnly` / `:free` / Flash) clasifican relevancia respetando un tope diario configurable (`daily_llm_budget`).
   - **Nivel 2 (Preparación resolutiva en Prioridad `1`):** Antes de molestar al usuario, Aegis investiga opciones en su PC/navegador, verifica horarios, redacta borradores y entrega el resultado masticado en **Action Cards de 1 clic** (cuya aprobación se ejecuta determinísticamente en Rust con `0` tokens extra).
3. **Enrutador Multicanal Configurable + Cola de *"Lo que estaba por decir"*:**
   - Canales soportados y combinables por usuario: **Web/App en vivo**, **WhatsApp** (respuestas rápidas `"1 / dale"`), **Telegram Nativo** (botones reales `InlineKeyboardMarkup`) y cualquier conector futuro.
   - **Fallback Cero-Configuración y *Quiet Hours*:** Si no hay canal externo configurado o el usuario está en horario de descanso, lo que Aegis iba a decir se guarda en `proactive_outbox` (`status = 'queued'`). Al abrir la UI aparece silenciosamente como tarjeta superior y, **la próxima vez que el usuario le hable o escriba**, Aegis responde su consulta y le comenta naturalmente lo pendiente (marcándolo como entregado para no repetirlo jamás).
4. **Navegador Integrado de Aegis (Sin nombre "Handoff"):**
   - Instancia real de **Chromium/Chrome/Edge local controlada vía CDP (`tokio-tungstenite`)** con perfil persistente aislado por tenant (`users/<tenant>/browser_profile/`), transmitida en vivo a un panel **Split-Screen** junto al chat con inspector y botón **🖐️ Tomar control ↔ 🤖 Devolver a Aegis**.
   - **Seguridad Escalonada Citadel:** Navega y rellena libremente, bloquea SSRF interno, inyecta credenciales desde `TenantDB` de forma ciega (sin exponerlas al LLM ni a logs), pausa ante 2FA/CAPTCHA/login vencido pidiendo *Tomar control* y frena con **Hard Gate** obligatorio antes de pagos, transferencias o envíos irreversibles.
5. **Suite Completa de Sensores + Paneles Dinámicos:**
   - Entradas activas desde el diseño inicial: **WhatsApp entrante**, **Telegram bidireccional**, **Google Calendar + Gmail OAuth opcional**, **`NotificationListenerService` nativo en Android** (con *allowlist* estricta de apps y filtro anti-OTP local) y **Vigilancias Web 24/7** (`web_watchers`).
   - Evolución de `DynamicModulePanel.tsx` para crear por chat **Paneles Vivos** declarativos seguros en el Dashboard (unificado con `CORE-379-p5`).

---

## 2. Invariantes Obligatorias para Modelos Implementadores

> **LEER ANTES DE TOCAR CUALQUIER TICKET DE EPIC 67:**
> 1. **Cero `.unwrap()` / `.expect()` en producción:** El linter de CI prohíbe `clippy::unwrap_used`. Usar `?`, `let Some(...) = ... else`, `unwrap_or_default()` o manejo explícito de errores.
> 2. **Cero crates nuevas innecesarias (`CORE-401` / `deny.toml`):** `ank-core` ya incluye `tokio-tungstenite` (para CDP), `reqwest` (para Telegram y Gmail/Calendar), `aes-gcm` + `rusqlite` (para SQLCipher y bóveda) y `sha2` (para diffs). **No agregar crates de terceros no auditadas** salvo aprobación explícita.
> 3. **Preservar KV-Cache del System Prompt (`CORE-408`):** En `kernel/crates/ank-core/src/chal/context_builder.rs`, `messages[0]` (`ChatRole::System`) debe permanecer **100% estático** entre turnos. Todo contexto dinámico (como `[PENDIENTE POR COMENTAR AL USUARIO]`) debe inyectarse únicamente en `dynamic_ctx` (`L706-722`), justo antes del mensaje del usuario.
> 4. **Integridad de `TenantDB` (`CORE-399`) y Aislamiento Multi-Tenant (`CORE-400`):** Nunca abrir `TenantDB` con clave vacía o `"default"`; nunca cruzar perfiles de navegador, colas proactivas ni eventos WebSocket entre tenants distintos.
> 5. **Secretos fuera del contexto LLM y fuera de logs:** Las contraseñas de `site_credentials` jamás se serializan hacia prompts, resultados de herramientas ni `chat_history.log`; el ejecutor CDP en Rust las inyecta directamente en el DOM. Tampoco se intenta resolver ni saltar CAPTCHAs automáticamente (siempre pausar y pedir *Tomar control*).

---

## 3. Mapa de Tickets y Olas de Ejecución

| Ola | ID | Tipo | Título | Depende de | Estado |
|---|---|---|---|---|---|
| 1 | [CORE-440](./Tickets/CORE-440.md) | feat | Modo 24/7 en `MasterEnclave`, esquema proactivo/bóveda en `TenantDB` y ejecutor REST determinístico de `Action Cards` | — | ✅ Done (PR `#399`) |
| 1 | [CORE-441](./Tickets/CORE-441.md) | feat | `ChronosDaemon` v2 real en `ank-server`, *Server Tick* autónomo de recordatorios y cascada cognitiva de 3 niveles | CORE-440 | ✅ Done |
| 1 | [CORE-442](./Tickets/CORE-442.md) | feat | Enrutador multicanal (`Web/App`, `WhatsApp`, `Telegram` nativo) y entrega orgánica de la cola *"lo que estaba por decir"* | CORE-440 | ✅ Done |
| 1 | [CORE-443](./Tickets/CORE-443.md) | feat | UI de `Proactive Action Cards` de 1 clic, ajustes 24/7 + Telegram y migración de confirmaciones de WhatsApp | CORE-440, CORE-442 | ✅ Done |
| 2 | [CORE-444](./Tickets/CORE-444.md) | feat | Sensores en tiempo real: webhook inbound de WhatsApp Bridge, sync de Google Calendar + Gmail OAuth y *Morning Pulse* | CORE-441, CORE-442 | ✅ Done |
| 2 | [CORE-445](./Tickets/CORE-445.md) | feat | App Android: `NotificationListenerService` nativo con *allowlist* anti-OTP y acciones rápidas hacia `ank-server` | CORE-440, CORE-442 | ✅ Done |
| 3 | [CORE-446](./Tickets/CORE-446.md) | feat | Motor del Navegador Integrado (`ank-core::browser`) vía Chromium CDP, perfil persistente por tenant, Hard Gate e inyección ciega | CORE-440 | ✅ Done |
| 3 | [CORE-447](./Tickets/CORE-447.md) | feat | `BrowserSpecialist`, snapshots compactos de accesibilidad (`[ref=N]`) y vigilancias web 24/7 (`manage_web_watcher`) | CORE-441, CORE-446 | ✅ Done |
| 3 | [CORE-448](./Tickets/CORE-448.md) | feat | UI del Navegador Integrado en *Split-Screen* junto al chat, miniatura en vivo, inspector y botón *Tomar control* | CORE-446, CORE-447 | ✅ Done |
| 4 | [CORE-449](./Tickets/CORE-449.md) | feat | Paneles Dinámicos declarativos creados por chat en Dashboard (unificado con `CORE-379-p5`) y suite QA E2E de EPIC 67 | CORE-443, CORE-448 | ✅ Done |
| 4 | [CORE-450](./Tickets/CORE-450.md) | fix | Endurecimiento de seguridad SSRF/file://, ejecución integral de Action Cards, poller 24/7 Telegram y multi-tab CDP | CORE-449 | ✅ Done |

---

## 4. Diagrama de Dependencias entre Tickets

```mermaid
flowchart LR
    subgraph Ola1["Ola 1 — Núcleo 24/7, Cola Diferida y Action Cards"]
        C440["CORE-440: Enclave 24/7 + Tablas + Approve REST"]
        C441["CORE-441: Chronos v2 + Cascada 3 Niveles"]
        C442["CORE-442: Outbox Multicanal + Telegram + Cola"]
        C443["CORE-443: Action Cards UI + Config 24/7"]
        C440 --> C441
        C440 --> C442
        C442 --> C443
    end

    subgraph Ola2["Ola 2 — Sensores en Vivo y Móvil"]
        C444["CORE-444: WhatsApp Inbound + Gmail/Cal + Morning Pulse"]
        C445["CORE-445: Android Notification Listener + Allowlist"]
        C441 --> C444
        C442 --> C444
        C442 --> C445
    end

    subgraph Ola3["Ola 3 — Navegador Integrado 24/7"]
        C446["CORE-446: Motor Browser CDP + Vault + Hard Gate"]
        C447["CORE-447: Browser Tools + Web Watchers 24/7"]
        C448["CORE-448: Split-Screen Browser UI + Tomar Control"]
        C440 --> C446
        C441 --> C447
        C446 --> C447
        C447 --> C448
    end

    subgraph Ola4["Ola 4 — Paneles Vivos, Hardening y Cierre E2E"]
        C449["CORE-449: Paneles Dinámicos Chat + Suite Regresión"]
        C450["CORE-450: Hardening SSRF/file://, Action Cards, Telegram Boot & Multi-Tab CDP"]
        C443 --> C449
        C448 --> C449
        C449 --> C450
    end
```

---

## 5. Criterios Globales de Cierre de EPIC 67

- `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace` y `cargo clippy --workspace -- -D warnings` en verde.
- `npx tsc --noEmit` y Vitest en verde en `shell/ui`, más typecheck limpio en `app/`.
- `python tools/sync_tickets_master.py --report` con `0` discrepancias.
- Verificación funcional extremo a extremo en sandbox (`:8090`): supervivencia 24/7 tras reinicio, entrega diferida exacta en el próximo turno de chat cuando no hay canal externo, aprobación en 1 clic con `0` tokens de LLM, y navegación interactiva con co-control humano en Split-Screen.
