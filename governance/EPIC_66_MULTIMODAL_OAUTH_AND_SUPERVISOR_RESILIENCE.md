# EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores

- **Fecha:** 2026-12-01
- **Autor:** Arquitecto IA
- **Estado:** 🚧 En curso (`CORE-434` aplicado en UI; `CORE-435` a `CORE-439` planificados)
- **Relación con EPIC 64/65:** Separada explícitamente para respetar el congelamiento de alcance de [EPIC_64_65_CIERRE.md](file:///e:/Aegis/Aegis-Core/governance/EPIC_64_65_CIERRE.md) y no bloquear su lote de validación.

---

## 1. Contexto y Diagnóstico de Raíz

Durante la sesión de QA en vivo sobre `:8090`, logs del sandbox (`server_console.log`, `agent_traces.log`) y revisión de la app Android se detectaron cuatro cuellos de botella estructurales más dos ajustes rápidos de UI:

1. **Pulido de Login Gate (`QA-16`, `QA-17` → `CORE-434`):** solapamiento del selector `ES | EN` en `375x667`, falta de asociación `htmlFor`/`id` y `autoComplete`, bajo contraste en footer e i18n incompleto. *(Ya corregido en vivo en `shell/ui`.)*
2. **Fragilidad en Supervisores y Subagentes (`QA-20` → `CORE-435`):**
   - En `chal/mod.rs::execute_agent_loop` (`L2322`), el failover hacia `decision.fallback_chain` está restringido a `iteration == 0`. Si un supervisor recibe HTTP `429` en `iteration >= 1` (ej. tras invocar `spawn_agent`), aborta de inmediato con `Hardware Failure`.
   - En `orchestrator.rs::fail_agent` (`L1960`), al fallar un supervisor no se cancelan sus subagentes hijos activos, dejándolos huérfanos durante `900s` (`Idle timeout`).
   - En `antigravity_runner.rs`, errores `HTTP 503 UNAVAILABLE` repetidos esperan el timeout completo de 5 minutos antes de activar el fallback CMR (`CORE-384`).
3. **Clonado no solicitado al revisar repositorios GitHub (`QA-19` → `CORE-436`):**
   - Ante pedidos de opinión/revisión (*"revisa este proyecto de GitHub"*), el supervisor ordena `git clone` dentro de `users/<tenant>/workspace/` en lugar de inspeccionar vía API/HTTP read-only, y coloca el prompt completo de varios párrafos dentro del campo `role` del subagente.
4. **Deadlock circular OAuth entre App Móvil y Web UI (`QA-18` → `CORE-437`):**
   - En la app Android, `connected-accounts.tsx` no invoca `oauthService.ts` (PKCE nativo `aegis://oauth/{google|spotify}`) sino que abre el navegador apuntando al portal web; mientras que en la Web UI (`ConnectedAccountsTab.tsx`) Spotify no tiene botón de conexión y dice *"se vincula desde Orion Connect / app móvil"*, y `oauth_api.rs` carece de rutas `/spotify/{config,start,callback}`. Además, Google OAuth en navegador móvil sobre HTTP + IP privada LAN es rechazado por políticas de Redirect URI de Google.
5. **Subutilización de modelos potentes y ausencia de Visión (`QA-21` → `CORE-438` y `CORE-439`):**
   - En `router/mod.rs` (`L512-521`), los modelos con `free_tier_eligible: false` filtrados por `has_paid_key_for_tenant == false` se acumulan en `skipped_by_breaker` (`skipped_count=416`), ocultando si el bloqueo es por circuit breaker o porque las API keys quedaron marcadas como `is_free_tier = true`.
   - `ModelEntry` (`catalog.rs`) no modela `supports_vision`, y el pipeline `ChatTerminal.tsx` / `chat.tsx` → `ws/chat.rs` → `ChatMessage` → `CloudProxyDriver` solo admite texto plano sin adjuntos de imagen.

---

## 2. Mapa de Tickets y Orden de Ejecución

| Fase | ID | Tipo | Título | Depende de | Estado |
|---|---|---|---|---|---|
| 1 | [CORE-434](file:///e:/Aegis/Aegis-Core/governance/Tickets/CORE-434.md) | fix | Pulido responsive móvil, accesibilidad e i18n en `LoginScreen` (QA-16, QA-17) | — | 🚧 In Progress |
| 1 | [CORE-435](file:///e:/Aegis/Aegis-Core/governance/Tickets/CORE-435.md) | fix | Resiliencia de supervisores: failover en `iteration >= 1`, fast-fail 503 en Antigravity SDK y cancelación de hijos (QA-20) | — | 📥 Todo |
| 1 | [CORE-436](file:///e:/Aegis/Aegis-Core/governance/Tickets/CORE-436.md) | feat | Inspección read-only de repositorios GitHub sin `git clone` intrusivo y límite de `role` en `spawn_agent` (QA-19) | — | 📥 Todo |
| 1 | [CORE-437](file:///e:/Aegis/Aegis-Core/governance/Tickets/CORE-437.md) | feat | OAuth unificado Web + App Móvil (PKCE) para Spotify y Google sin deadlocks (QA-18) | — | 📥 Todo |
| 2 | [CORE-438](file:///e:/Aegis/Aegis-Core/governance/Tickets/CORE-438.md) | feat | Catálogo 2026 con `supports_vision`, autodetección de tier Paid/Free y priorización de modelos conversacionales potentes (QA-21A) | — | 📥 Todo |
| 2 | [CORE-439](file:///e:/Aegis/Aegis-Core/governance/Tickets/CORE-439.md) | feat | Pipeline multimodal end-to-end para imágenes en Chat Web, App Móvil, WebSocket y CHAL (QA-21B) | CORE-438 | 📥 Todo |

---

## 3. Diagrama de Dependencias y Flujo

```mermaid
flowchart LR
    subgraph Fase1["Fase 1 — Estabilidad, Agentes y OAuth (Paralelizable)"]
        C434["CORE-434: LoginScreen Mobile & A11y"]
        C435["CORE-435: Supervisor Failover & Cascade Cancel"]
        C436["CORE-436: GitHub Read-Only Review & Role Guard"]
        C437["CORE-437: Unified OAuth PKCE (Spotify + Google)"]
    end
    subgraph Fase2["Fase 2 — Modelos Potentes y Visión Multimodal"]
        C438["CORE-438: Vision Catalog + Key Tier Detection"]
        C439["CORE-439: End-to-End Image Chat Pipeline"]
        C438 --> C439
    end
```

---

## 4. Criterios Globales de Cierre de EPIC 66

- `cargo check --workspace`, `cargo test --workspace`, `cargo clippy` sin warnings en GitHub Actions.
- `npx tsc --noEmit` y suite Vitest en verde en `shell/ui` (y typecheck de `app/` para los cambios móviles de `CORE-437` y `CORE-439`).
- Rebuild final de `ank-server` + `shell/ui/dist` (y APK Android cuando corresponda) con verificación en vivo sobre `:8090` y dispositivo móvil.
