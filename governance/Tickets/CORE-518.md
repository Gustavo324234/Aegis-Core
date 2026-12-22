# CORE-518: Universal Opt-In CliHarnessDriver (claude, opencode, freebuff, codex, gemini CLI)

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Media
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Permitir que Aegis aproveche créditos/suscripciones ya autenticadas en la PC del usuario invocando de forma opt-in los CLIs oficiales documentados (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) mediante sus modos no-interactivos, sin leer ni extraer credenciales privadas.

## Technical Scope

- `kernel/crates/ank-core/src/chal/drivers/cli_harness.rs` (nuevo `InferenceDriver`)
- `kernel/config/cli_harnesses.yaml` (definición declarativa de adaptadores)
- `kernel/crates/ank-core/src/router/syncer.rs` (auto-detección en `PATH`)
- `shell/ui` (toggles opt-in por CLI en Ajustes → Motor)

## Acceptance Criteria

- [ ] Auto-detección de CLIs instalados en `PATH` registrados con `AccountTier::SubscriptionCli`.
- [ ] Adaptador declarativo soportando `claude`, `opencode`, `freebuff`, `codex` y `gemini`.
- [ ] Desactivado por defecto (opt-in explícito por usuario y por clase de tarea).
- [ ] Streaming normalizado al canal `UnboundedSender<Result<String, ExecutionError>>`.
- [ ] Tests unitarios con mock de subproceso.
