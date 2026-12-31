# EPIC 68 — Modularización Quirúrgica y Salud del Código

- **Fecha:** 2026-12-04
- **Autor:** Arquitecto IA
- **Estado:** ✅ Completa (`6/6` Done — todos los tickets `CORE-451`..`CORE-456` completados)
- **Prerrequisito:** `EPIC 67` fusionada en `main` (PRs `#399`, `#401`, `#403`)

---

## 1. Decisión Arquitectónica

Con `EPIC 67` cerrada en `main`, `Aegis-Core` supera las 130k líneas de código y concentra el mayor costo de mantenimiento en un puñado de archivos monolíticos (>1,200 líneas) dentro de `ank-core`, `ank-http` y `shell/ui`, además de `20` ciclos de importación internos detectados en el grafo arquitectónico.

**Estrategia elegida (máximo retorno con riesgo mínimo):**
1. **Modularización interna profunda dentro de los crates actuales:** dividir cada *God File* en carpetas cohesivas por dominio (`250`–`700` líneas por módulo), manteniendo **intactos los crates del workspace** (`Cargo.toml`). Esto evita disparar tags/versionados nuevos en `.github/release-please-config.json`, conserva el binario único `ank-server` y no altera Docker, NixOS ni los instaladores.
2. **Congelar el perímetro de `ank-core` hacia adelante:** no incorporar nuevas verticales de negocio dentro del núcleo. Toda capacidad vertical futura nace desacoplada como Módulo de Dominio / servidor MCP externo según [MICROKERNEL_ARCHITECTURE.md](../docs/MICROKERNEL_ARCHITECTURE.md).
3. **Guardián automático de tamaño (`tools/check_file_sizes.py`):** tope de `1,200` líneas por archivo fuente nuevo y techos congelados (`LEGACY_CEILINGS`) que impiden que la deuda existente siga creciendo mientras se ejecuta `CORE-452`..`CORE-456`.

---

## 2. Invariantes Obligatorias

> **LEER ANTES DE EJECUTAR CUALQUIER TICKET DE EPIC 68:**
> 1. **Zero-Panic y Zero-Warnings:** prohibido `.unwrap()` / `.expect()` en código Rust de producción (`clippy::unwrap_used`). Toda la suite debe pasar `cargo fmt --all -- --check` y `cargo clippy --workspace -- -D warnings`.
> 2. **Cero ruptura de API pública:** preservar las firmas y `pub use` en cada `mod.rs` / `index.ts` padre para que los callers externos e internos compilen sin reescrituras innecesarias fuera del alcance del ticket.
> 3. **Cero crates nuevas en `Cargo.toml`:** refactor estructural puro con las dependencias existentes.
> 4. **Preservar el KV-Cache de `context_builder.rs` (`CORE-408`):** `messages[0]` (`ChatRole::System`) debe seguir siendo 100% estático; cualquier contexto dinámico permanece en `dynamic_ctx`.
> 5. **Aislamiento multi-tenant intacto:** no relajar chequeos de `TenantDB`, `CitadelAuthenticated` ni validaciones SSRF/sandbox al mover handlers.
> 6. **Retirar techos legacy al cerrar cada ticket:** al dividir un archivo de `LEGACY_CEILINGS`, eliminar su entrada en `tools/check_file_sizes.py` y confirmar `python tools/check_file_sizes.py --check` en verde.

---

## 3. Mapa de Tickets y Orden de Ejecución

| Ola | ID | Tipo | Título | Depende de | Estado |
|---|---|---|---|---|---|
| 0 | [CORE-451](./Tickets/CORE-451.md) | chore | Cierre administrativo de EPIC 66/67 y guardián automático de tamaño (`tools/check_file_sizes.py`) | — | ✅ Done |
| 1 | [CORE-452](./Tickets/CORE-452.md) | refactor | Partición por dominio de `enclave/mod.rs` (`5,843` LOC → submódulos `TenantDB`) | CORE-451 | ✅ Done |
| 1 | [CORE-453](./Tickets/CORE-453.md) | refactor | Partición de `chal/tool_handlers.rs` (`3,514` LOC) y adelgazamiento de `chal/mod.rs` (`2,809` LOC) | CORE-451 | ✅ Done |
| 2 | [CORE-454](./Tickets/CORE-454.md) | refactor | Limpieza de `router/mod.rs`, `agents/orchestrator.rs`, `video_studio/providers.rs` y ruptura de ciclos con `pcb.rs` | CORE-452, CORE-453 | ✅ Done |
| 1 | [CORE-455](./Tickets/CORE-455.md) | refactor | Modularización de rutas pesadas en `ank-http` (`siren_api`, `ws/chat`, `personal`, `oauth_api`) | CORE-451 | ✅ Done |
| 1 | [CORE-456](./Tickets/CORE-456.md) | refactor | Modularización de componentes monolíticos en `shell/ui` (`SettingsPanel`, `VideoStudioPanel`, `ConnectedAccountsTab`, `ChatTerminal`) | CORE-451 | ✅ Done |

```mermaid
flowchart LR
    C451["CORE-451: Cierre EPIC 66/67 + check_file_sizes.py"] --> C452["CORE-452: enclave/* (ank-core)"]
    C451 --> C453["CORE-453: chal/* (ank-core)"]
    C451 --> C455["CORE-455: routes & ws (ank-http)"]
    C451 --> C456["CORE-456: paneles (shell/ui)"]
    C452 --> C454["CORE-454: router + orchestrator + video_studio"]
    C453 --> C454
```

*(Nota: `CORE-452`, `CORE-455` y `CORE-456` tocan árboles completamente disjuntos y pueden ejecutarse en paralelo sin colisiones.)*

---

## 4. Hoja de Ruta Estratégica Post-EPIC 68 (Futuro de Aegis)

Una vez saneada la base de código con `EPIC 68`, la evolución funcional de Aegis sigue tres épicas consecutivas:

1. **EPIC 69 — Aegis Fuera de Casa (`Aegis Connect WSS` Público + App Móvil Offline-First):**
   - Publicación real del relay `wss://` (absorbiendo [CORE-432](./Tickets/CORE-432.md)) para operar desde 4G/5G sin abrir puertos ni depender de HTTP cleartext en LAN.
   - Entrega push de `Proactive Action Cards` 24/7 en Android, OAuth móvil unificado sobre HTTPS real y cola delta offline en la app que sincroniza al recuperar conectividad.
2. **EPIC 70 — Bóveda Documental & RAG Híbrido Cifrado:**
   - Ingesta y parseo local de PDFs, facturas, contratos y notas desde chat o carpeta vigilada, indexados por tenant en SQLCipher + USearch (búsqueda híbrida exacta + semántica).
   - Cruce automático de documentos con el directorio de personas (`people`), recordatorios y libro de gastos sin exponer secretos fuera del enclave.
3. **EPIC 71 — Catálogo 1-Clic de Mini-Apps (MCP/Módulos) & Nodo Dedicado (`distro/nixos`):**
   - Descubrimiento e instalación en 1 clic de módulos verticales externos (MCP / gRPC) fuera de `ank-core`.
   - Endurecimiento y validación final de `distro/nixos` en hardware dedicado funcionando como appliance cognitivo 24/7.

---

## 5. Criterios Globales de Cierre de EPIC 68

- `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace` y `cargo clippy --workspace -- -D warnings` en verde.
- `cd shell/ui && npx tsc --noEmit && npm run lint -- --max-warnings 0 && npm test && npm run build` en verde.
- `python tools/check_file_sizes.py --check` en verde con los archivos refactorizados eliminados de `LEGACY_CEILINGS`.
- `python tools/sync_tickets_master.py --report` con `0` discrepancias.
