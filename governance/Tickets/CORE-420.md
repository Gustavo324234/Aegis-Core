# CORE-420: Directorio de Personas Unificado (registro único, lookup por vínculo y campos tipados)

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 64 — Directorio de Personas y Memoria Relacional
- **Asignado a:** Kernel Engineer + Shell Engineer + AI Architect

---

## Description

Hoy no existe un registro de persona. La información sobre personas está repartida en cuatro superficies sin relación entre sí:

1. `wa_contact_aliases` en `kv_store` (`kernel/crates/ank-core/src/whatsapp/mod.rs`): alias → JID/teléfono + `note` libre, con tope de 200 entradas y sin borrado.
2. `personal_facts` (`kernel/crates/ank-core/src/enclave/mod.rs`): notas de texto libre (`category`, `fact`, `source`). Un dato como *"la fecha de nacimiento de mi hija es 5/3"* queda como una frase más; si el hecho se guardó como *"Cumple de Ana: 5/3"*, una consulta posterior sobre *"mi hija"* puede no recuperarlo porque el ranker contextual solo usa solapamiento léxico (descarta `mi`, `de`, `la`).
3. `chat_history.log`: copia en plano de los turnos, sin extracción estructurada.
4. `memory_fragments` (L3): fragmentos episódicos `"User: …\nAssistant: …"`, buscables solo por API, no inyectados como herramienta de chat.

Además, en este repo **"persona" significa la identidad del asistente** (`agent_persona`), no una persona del usuario.

**Objetivo:** un registro por persona, con campos tipados y alias/vínculos (`mi hija`, `Ana`, `pareja`), que se actualice al hablar y que se consulte de forma determinística al responder, sin depender de que el modelo recuerde entre miles de notas.

## Diseño propuesto

### 1. Modelo en SQLCipher (`enclave/mod.rs::init_schema()`)

```sql
CREATE TABLE IF NOT EXISTS persons (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    canonical_name TEXT NOT NULL,
    relationship TEXT,                 -- hija, hijo, pareja, madre, amigo...
    notes TEXT,
    source TEXT NOT NULL DEFAULT 'chat',
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS person_aliases (
    person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
    alias TEXT NOT NULL,               -- normalizado con normalize_alias_key()
    PRIMARY KEY (person_id, alias)
);

CREATE TABLE IF NOT EXISTS person_fields (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
    field TEXT NOT NULL,               -- phone, birthday, email, address, ...
    value TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 1.0,
    source TEXT NOT NULL DEFAULT 'chat',
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (person_id, field)
);
```

- `birthday` se guarda en `YYYY-MM-DD` cuando se conoce el año y en `--MM-DD` cuando no.
- `phone` se normaliza a E.164 reutilizando la lógica de `whatsapp/mod.rs`.
- No se introduce framework de migraciones: se usa el patrón existente de `CREATE TABLE IF NOT EXISTS` + `ALTER TABLE` best-effort.

### 2. Resolución

- Reutilizar `normalize_alias_key()` para aliases en memoria y en DB.
- Resolución determinística: coincidencia exacta de alias → coincidencia de `relationship` → coincidencia parcial **única**; ambigüedad → preguntar, nunca adivinar.
- `mi hija` se registro como alias automático cuando se declara la relación, aunque la persona se llame Ana.

### 3. Herramientas de chat

Nueva herramienta `manage_people` en `tool_registry.rs` + handler en `chal/tool_handlers.rs`:

| action | campos | resultado |
|---|---|---|
| `upsert` | `name`, `relationship`, `aliases[]`, `fields{phone,birthday,...}`, `notes`, `merge_by` | crea o fusiona por alias/vínculo |
| `get` | `name`/`alias`/`relationship` | ficha completa + `personal_facts` vinculados |
| `list` | — | directorio compacto |
| `set_field` | `alias`, `field`, `value` | actualiza un campo sin duplicar nota |
| `link_fact` | `alias`, `fact_id` | asocia una nota existente a la persona |
| `delete` | `alias`/`name` | borrado explícito (con confirmación) |

- Gating en `context_builder.rs`: `mi hija`, `mi hijo`, `mi pareja`, `mi mamá`, `cumple de`, `fecha de nacimiento`, `teléfono de`, `directorio`, `personas`.
- `remember_fact` deja de ser el destino preferido para datos de personas; queda para preferencias/rutina generales.

### 4. Inyección en el prompt

`build_contextual_personal_memory_block()` antepone un bloque determinístico:

```
[DIRECTORIO DE PERSONAS]
- Ana | vínculo: mi hija | cumple: --03-05 | tel: +5491112345678 | alias: mi hija, hija, Ana
```

Se incluyen **todas** las personas (o las que coincidan con el vínculo consultado) antes del top-8 léxico de `personal_facts`. Así *"¿cuándo cumple mi hija?"* no depende de que la phrase original contuviera la palabra `hija`.

### 5. HTTP y UI

- `GET/POST/PUT/DELETE /api/people` en `routes/personal.rs` + registro en `routes/mod.rs`.
- `PersonalAssistantDrawer.tsx`: pestaña **Personas** con ficha, campos y aliases; `Dashboard.tsx`: tarjeta resumen del directorio.
- `manage_whatsapp(save_contact)` pasa a escribir también en `persons`; se agrega `delete_contact` (hoy inexistente).

### 6. Backfill no destructivo

- Importar `wa_contact_aliases` → `persons` + `person_fields(phone)` + `person_aliases`.
-extraer de `personal_facts` con `category='familia'` o texto con vínculo conocido: relationship, teléfono por regex E.164 y fecha por regex `dd/mm`, `dd-mm`, `mes`.
- Mantener las filas originales y marcar `source='migrated'` en las nuevas; **no borrar notas** durante la migración.

## Fases

- **Fase A (en vivo, sin compilación):** ajustar `kernel/config/agents/chat_agent.md` para consolidar cada persona en **una sola** nota de `familia` con alias vínculo + teléfono + cumpleaños, y actualizarla con `[#id]` en vez de crear otra; filtro "Personas" en `PersonalAssistantDrawer` sobre los hechos existentes.
- **Fase B (lote final de compilación):** esquema + repo methods + herramienta `manage_people` + gating + bloque determinístico en el prompt + endpoints + UI completa + backfill + tests.

**Estado del código (sin tests locales, por decisión del usuario):** Fase B escrita en `enclave/mod.rs`, `tool_registry.rs`, `tool_handlers.rs`, `context_builder.rs`, `routes/personal.rs`, `routes/mod.rs` y `PersonalAssistantDrawer.tsx`. Correcciones aplicadas: `resolve_person()` pasa la columna `alias` que faltaba en el `SELECT` (antes daba `NotFound`); `extract_phone_from_text()` acepta teléfonos con espacios/guiones; el marker `people_backfill_v1` se escribe directo en `kv_store` para no ensuciar `sync_log`; `normalize_birthday()` es ahora idempotente con valores `--MM-DD` (evita invertir `--03-05` → `--05-03`). Última suite local conocida: **25/26** antes de este último guard; la verificación final queda delegada a GitHub Actions.

## Acceptance Criteria

- [x] Relevamiento de las superficies actuales y diagnóstico de la causa (alias KV, notas libres, ranker léxico, sin tabla de personas).
- [x] Ticket de gobernanza creado y sincronizado en `TICKETS_MASTER.md`.
- [x] Fase A aplicada: prompt consolidado por persona (`kernel/config/agents/chat_agent.md`, recargado en el sandbox → 5746 chars) y filtro "Personas" en `PersonalAssistantDrawer.tsx`; `tsc --noEmit` + Vitest (44/44) limpios.
- [ ] `persons` / `person_aliases` / `person_fields` creadas de forma idempotente en tenants nuevos y existentes, sin pérdida de `personal_facts` ni aliases previos.
- [ ] Tras decir *"la fecha de nacimiento de mi hija es 5/3"*, existe una ficha con `relationship='hija'`, `birthday='--03-05'` y alias `mi hija`; preguntar *"¿cuándo cumple mi hija?"* responde desde la ficha aunque haya >8 notas y el texto original dijera "Ana".
- [ ] Tras decir *"el teléfono de Ana es +54 9 11 1234-5678"*, `manage_people(get, "Ana")` devuelve el teléfono normalizado y `manage_whatsapp(list_contacts)` lo resuelve para enviar un mensaje.
- [ ] Backfill verificado en el sandbox con los datos actuales de `tavo` (alias de WhatsApp y notas de familia).
- [ ] Tests unitarios de normalización, upsert/fusión, resolución ambigua y backfill; `cargo test --workspace`, `cargo check --workspace`, `tsc --noEmit` y Vitest en verde.

## Notas

- La UI del sandbox vive en `:5173` con HMR; los cambios de esquema/Rust se agrupan en `governance/SANDBOX_QA_BACKLOG.md` → `⏳ Pendiente de compilación (lote final)` y no se compilan durante la sesión de QA en vivo.
- No se debe confundir este directorio con `agent_persona` (identidad del asistente).
