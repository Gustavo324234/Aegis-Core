# CORE-421: Historial de chat completo en el bucle conversacional (QA-1)

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Kernel Engineer

---

## Description

`kernel/crates/ank-http/src/ws/chat.rs` recorta el historial visible al modelo con `history.len().saturating_sub(12)`. Con 12 turnos de ventana, referencias dichas antes (*"enviá el resumen de los neones a Guada"*) desaparecen y el modelo responde que no tiene el texto, aunque el dato siga en `chat_history.log`.

## Fix propuesto

- Reemplazar el recorte fijo por una ventana configurable `AEGIS_CHAT_HISTORY_LIMIT` (default `60` mensajes) con límite superior de seguridad.
- Nunca recortar el historial **persistido**; solo la porción inyectada al prompt.
- Registrar en logs cuántos mensajes se inyectaron y cuántos se omitieron, para diagnóstico.

**Implementado en `ws/chat.rs`:** `CHAT_HISTORY_LIMIT` (`AEGIS_CHAT_HISTORY_LIMIT`, default 60, clamp 1..200), precarga y caché alineadas a esa ventana, `tracing::info!` con `injected/omitted/limit`, y tests de default/bounds. `cargo check -p ank-http` pasa.

**Estado del código:** implementado en `ws/chat.rs` (constante `CHAT_HISTORY_LIMIT`, precarga/caché alineadas, log `injected/omitted/limit`, clamp 1..200, default 60). `cargo check -p ank-http` OK. Falta la validación final del workspace y el rebuild del sandbox para probar QA-1 en vivo.

## Acceptance Criteria

- [ ] Con 20+ turnos previos, una referencia al turno 1 se resuelve sin pedir que la repitan.
- [ ] El historial persistido no se modifica por el recorte del prompt.
- [ ] `cargo check --workspace` y `cargo test --workspace` en verde.
- [ ] Verificado en vivo en el sandbox con la frase de QA-1.
