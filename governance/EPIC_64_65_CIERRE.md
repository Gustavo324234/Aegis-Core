# EPIC 64 + EPIC 65 — Plan de Cierre

- **Fecha:** 2026-11-30
- **Autor:** Arquitecto IA
- **Alcance:** cerrar EPIC 64 (CORE-420) y EPIC 65 (CORE-421 a CORE-431). Sin superficie nueva.

---

## 1. Diagnóstico

El código de casi todos los tickets abiertos **ya está escrito**. Lo que bloquea el cierre no es implementación, es validación:

1. **Un único lote sin validar en CI.** CORE-420, 421, 422, 423 y 424 tienen código aplicado con `cargo check` parcial. Por decisión de Tavo no se corren tests locales: la verificación final es GitHub Actions + rebuild del sandbox.
2. **Una sola implementación pendiente:** CORE-431 (micrófono). Solo está aplicada la mitigación en vivo; los cambios de `ChatTerminal.tsx` / `sirenSlice.ts` están sin hacer.
3. **Dos acciones humanas:** aprobar UAC del firewall (CORE-426) e instalar el APK en el celular (CORE-425).
4. **Un bloqueo externo:** el relay `wss://` público de CORE-424 no existe. No se resuelve cerrando la epic; se separa (ver §5).

## 2. Estado verificado por ticket (lectura de `Tickets/CORE-NNN.md`)

| Ticket | Código | Falta para Done | Responsable |
|---|---|---|---|
| CORE-420 | Fase A en vivo; Fase B escrita (última suite local 25/26) | CI verde + tests unitarios presentes (normalización, upsert/fusión, ambigüedad, backfill) + prueba en vivo + backfill de `tavo` | Kernel + Shell |
| CORE-421 | Implementado (`AEGIS_CHAT_HISTORY_LIMIT`, default 60, clamp 1..200) | CI verde + prueba en vivo QA-1 | Kernel |
| CORE-422 | Implementado (router 80/80 local) | CI verde + prueba en vivo QA-2 | Kernel + AI Architect |
| CORE-423 | Implementado (`is_pure_thanks`, `send_local_reply`) | CI verde + prueba en vivo QA-5 | Kernel + Shell |
| CORE-424 | 3 de 6 criterios cumplidos | Decisión de scope (§5) + CI verde | Kernel + Shell + DevOps |
| CORE-425 | APK compilado, manifest verificado | Instalar APK, login y alert con status/motivo (depende de CORE-426) | Tavo |
| CORE-426 | Script `allow_firewall.ps1` listo | Tavo ejecuta con UAC y confirma desde el celular | Tavo |
| CORE-430 | Todos los criterios cumplidos (tests 7/7) | Tavo lo prueba en vivo sobre `:8090` | Tavo |
| CORE-431 | **Solo mitigación en vivo** | **Implementar los 3 cambios pendientes** + CI verde | Shell + Kernel |

Cerrados dentro de la epic: CORE-427, 428, 429. **EPIC 65 está en 3/11, no 3/9** (el encabezado de `TICKETS_MASTER.md` está mal).

## 3. Compuertas de cierre (en orden)

### G1 — Implementar CORE-431 (único trabajo de código que falta)
Shell Engineer, según el ticket:
- Un stop explícito de micrófono suprime el auto-restart (flag `suppressAutoRestart` en el store, consumido por `restartMicForConversation`), tanto con `autoContinueMic=true` como en modo `conversation`.
- Al salir de `wakeword` hacia `text`, POST `always_on_enabled: false`.
- Tests de UI que fijen el estado del mic tras un stop.

### G2 — Lote de validación en CI
Tavo pushea una rama de integración y abre PR. Un commit por ticket, formato `tipo(área): CORE-XXX descripción`.
Criterio de verde: `cargo check --workspace`, `cargo test --workspace`, `cargo clippy` sin warnings, `tsc --noEmit` y Vitest.
Si CI falla, el fallo se asigna al ticket dueño; no se reabren los demás.

### G3 — Rebuild del sandbox y QA en vivo

| Ticket | Prueba | Resultado esperado |
|---|---|---|
| 421 | 20+ turnos y luego referirse al turno 1 (frase QA-1: resumen de los neones a Guada) | Se resuelve sin pedir repetirlo; log con `injected/omitted/limit`; `chat_history.log` sin recortar |
| 422 | Forzar 429 del proveedor principal y pedir envío de WhatsApp | Invoca la herramienta y devuelve `confirmation_required`; log del fallback con `supports_tools=true` |
| 423 | "gracias" por WS directo, por voz y tras reintento; luego "gracias, hacé X" | Los puros no tocan el router; aparecen en `GET /api/chat/history` tras recargar; el compuesto sí va al modelo |
| 420 | "la fecha de nacimiento de mi hija es 5/3"; "el teléfono de Ana es +54 9 11 1234-5678"; con más de 8 notas, preguntar "¿cuándo cumple mi hija?" | Ficha con `relationship=hija`, `birthday=--03-05`, alias `mi hija`; teléfono normalizado E.164 y resoluble por `manage_whatsapp(list_contacts)` |
| 420 | Arrancar con la DB existente de `tavo` | Esquema idempotente y backfill sin pérdida de `personal_facts` ni aliases |
| 431 | Detener mic en `text`, `conversation` y `wakeword`, con `autoContinueMic` en `true` y `false` | `isRecording=false`, sin `MediaStream` abierto, `always_on_enabled=false` al volver a `text` |
| 430 | `backup`, `verify`, `restore --dry-run` sobre el sandbox real | Sin imprimir contenido sensible; `aegis_memory.json` intacto tras el dry-run |

### G4 — Acciones de Tavo
1. Ejecutar `powershell -ExecutionPolicy Bypass -File tools\agent_sandbox\allow_firewall.ps1` y aceptar UAC (CORE-426). Verificar con `Get-NetFirewallRule -DisplayName "Aegis Sandbox 8090 (LAN)"` y abriendo `http://192.168.1.8:8090/health` desde el celular.
2. Instalar el APK (SHA-256 `53c1d4e4bcf116f2583db6f1d2765d56ce7b223d10a36b05ffca45c10ee6805a`) y loguear con `tavo` en modo LOCAL IP (CORE-425). Probar también un error forzado para ver status y motivo en el alert.
3. Si la red del celular se detecta como Pública, repetir la regla con `-Profile Public` o marcarla Privada.

### G5 — Gobernanza
- Pasar cada ticket a Done **solo cuando su fila de G3/G4 esté verificada**.
- Corregir encabezados de `TICKETS_MASTER.md` (EPIC 64: 0/1; EPIC 65: conteo real) y correr `python tools/sync_tickets_master.py --report`.
- Actualizar `AEGIS_CONTEXT.md`: ruta del repo, alcance "hasta Epic 65" y estado vigente.
- Marcar en `SANDBOX_QA_BACKLOG.md` los QA-1, 2, 5, 10, 11, 12, 13 y 14 al cerrarse.

## 4. Orden de ejecución

1. G1 (Shell) y G4.1 (Tavo, UAC) en paralelo: no dependen entre sí.
2. G2 (push + CI) apenas G1 esté listo.
3. G3 (rebuild + QA en vivo) y G4.2 (APK) con CI verde.
4. G5 (cierre administrativo).

## 5. Decisión de scope — CORE-424 → CORE-432

Dos criterios dependen de un relay `wss://` público que hoy no existe (host Orion sin resolver, `aegistest.orioncrea.com` devuelve 502). Mantener 424 abierto bloquea la epic por algo que no se puede resolver con código.

**Decisión (confirmada por Tavo, 2026-11-30):** CORE-424 conserva sus 3 criterios cumplidos (no anunciar túnel falso, no inventar dominios Orion, no filtrar tokens) y su criterio de CI; los 2 criterios bloqueados (relay público y conexión remota por QR) pasan a **CORE-432 — Relay público de Aegis Connect**, fuera de EPIC 65, dentro del roadmap de Aegis Connect.

CORE-424 pasa a Done cuando el lote de CI esté en verde (G2).

## 6. Criterio de epic cerrada

- **EPIC 64:** CORE-420 Done con todos sus criterios verificados en vivo y CI verde.
- **EPIC 65:** CORE-421 a 426, 430 y 431 en Done (424 según §5), con `sync_tickets_master.py --report` sin discrepancias.
- Ningún ticket pasa a Done por declaración: lo cierra la evidencia de CI o de la prueba en vivo.
