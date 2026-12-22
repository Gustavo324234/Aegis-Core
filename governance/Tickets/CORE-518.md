# CORE-518: Universal Opt-In CliHarnessDriver (claude, opencode, freebuff, codex, gemini CLI)

- **Tipo:** feat
- **Estado:** ✅ Done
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

- [x] Auto-detección de CLIs instalados en `PATH` sin spawnear shell (`detect_installed_harnesses`).
- [x] Adaptador declarativo soportando `claude`, `opencode`, `freebuff`, `codex` y `gemini` (`kernel/config/cli_harnesses.yaml`).
- [x] Desactivado por defecto (opt-in explícito: `enabled: false`).
- [x] Streaming normalizado al canal `GenerateStreamResult`.
- [x] Tests unitarios con subproceso cross-platform (`cli_harness::tests`).
