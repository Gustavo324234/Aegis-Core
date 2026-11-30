# CORE-423: Atajo kernel de agradecimientos sin consumo de tokens (QA-5)

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Media
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Kernel Engineer + Shell Engineer

---

## Description

El atajo de agradecimientos de QA-6 vive solo en `ChatTerminal.tsx`:funciona con texto escrito en la UI, pero no cubre voz, reintentos ni clientes WS directos, y las respuestas no se persisten en el historial del servidor. Esos casos siguen gastando tokens y yendo al router.

## Fix propuesto

- En `ws/chat.rs`, después del onboarding y antes de construir el PCB, detectar mensajes puros de agradecimiento (`gracias`, `muchas gracias`, `thanks`, variantes con signos y prefijo `[CONTEXT: ...]`).
- Responder con una réplica local determinista, sin llamar al router ni streaming.
- Persistir `USER` + `ASSISTANT` en `chat_history.log` y en `session_history` para que la conversación siga siendo coherente.
- Mantener el atajo de la UI (QA-6) como respuesta especulativa; el kernel evita duplicado si el mensaje ya fue marcado por la UI.

**Implementado en `ws/chat.rs`:** `is_pure_thanks()` espejo de `thanksReply.ts` (acentos, signos, ES/EN), insertado tras el onboarding y antes del `status`/PCB; reply determinista, persistencia `USER`+`ASSISTANT` en `chat_history.log` y `session_history`, `last_failed_prompt=None` y `continue` sin router. Tests de detección positiva/negativa, incluido el prefijo `[CONTEXT: Currently playing "..."]` que agrega `chatSlice.ts`. Helper renombrado `send_onboarding_message` → `send_local_reply` (5 call sites). `cargo check -p ank-http` pasa. La UI NO envía estos mensajes, así que no hay duplicado por diseño.

**Estado del código:** `is_pure_thanks()` en `ws/chat.rs` (espejo de `thanksReply.ts`, tolera `[CONTEXT: Currently playing "..."]`), reply determinista ES/EN, persistencia `USER`+`ASSISTANT`, helper `send_local_reply`. `cargo check -p ank-http` OK. Falta validación final y rebuild del sandbox.

## Acceptance Criteria

- [ ] "gracias" por WS directo, por voz y tras reintento responde sin ninguna llamada al router (verificado en logs/métricas).
- [ ] El intercambio aparece en `GET /api/chat/history` tras recargar.
- [ ] "gracias, hacé tal cosa" sigue fluyendo al modelo normalmente.
- [ ] `cargo check --workspace` y `cargo test --workspace` en verde.
