# CORE-439: Pipeline multimodal end-to-end para imágenes en Chat Web, App Móvil, WebSocket y CHAL (QA-21B)

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores
- **Asignado a:** Kernel Engineer + Shell Engineer + AI Architect

---

## Description

**Depende de:** [CORE-438](file:///e:/Aegis/Aegis-Core/governance/Tickets/CORE-438.md) (`supports_vision` en `ModelEntry` y `CognitiveRouter`).

Actualmente todo el pipeline conversacional de Aegis OS transporta únicamente texto plano (`ChatMessage.content: Option<String>` en `kernel/crates/ank-core/src/chal/mod.rs:174`). Ni la interfaz web (`ChatTerminal.tsx`), ni la app móvil (`app/app/(main)/chat.tsx`), ni el WebSocket (`ws/chat.rs`), ni `CloudProxyDriver` / `Ollama` permiten adjuntar, enrutar o analizar imágenes (capturas de pantalla, fotos tomadas con el celular, diagramas, facturas/tickets para registrar gastos, etc.).

## Cambios propuestos

1. **Estructuras multimodales en CHAL y Drivers (`ank-core/src/chal/`):**
   - Añadir `ImageAttachment` en `chal/mod.rs` (`mime_type: String`, `data_base64: String`, `media_id: Option<String>`, `width: Option<u32>`, `height: Option<u32>`) y `#[serde(default, skip_serializing_if = "Vec::is_empty")] pub images: Vec<ImageAttachment>` en `ChatMessage` (manteniendo retrocompatibilidad total cuando `images` está vacío).
   - En `chal/drivers/cloud.rs` (`CloudProxyDriver`):
     - Cuando `msg.images` no está vacío, serializar `content` como arreglo multimodal estándar OpenAI-compatible (`[{"type": "text", "text": ...}, {"type": "image_url", "image_url": {"url": "data:<mime>;base64,<data>"}}]`), compatible con OpenAI, OpenRouter, Gemini OpenAI-compat, Groq Vision y Anthropic proxy/adaptador.
   - En el driver local Ollama (`chal/drivers/`): mapear `msg.images` al arreglo `images: ["<base64>", ...]` nativo de `/api/chat` de Ollama.
2. **Routing consciente de Visión (`ank-core/src/pcb.rs` + `router/mod.rs`):**
   - Añadir `pub requires_vision: bool` en `PCB`.
   - En `ws/chat.rs` y `chal/mod.rs`, activar `pcb.requires_vision = true` cuando el turno actual (o las imágenes activas inyectadas en la ventana reciente de conversación) contenga adjuntos visuales.
   - En `CognitiveRouter::decide`, cuando `pcb.requires_vision == true`, filtrar estrictamente candidatos y toda la `fallback_chain` a `entry.supports_vision == true`. Si ningún modelo disponible del tenant soporta visión, devolver un error tipado y amigable explicando qué proveedor/modelo habilitar (nunca enviar imágenes a ciegas ni descartarlas en silencio).
3. **Ingesta segura, límites y persistencia liviana (`ank-http/src/ws/chat.rs` + `enclave`):**
   - Validar en backend: máximo `4` imágenes por mensaje, tamaño máximo decodificado `4 MB` por imagen (`10 MB` total por turno), y verificación de magic bytes reales (`image/png`, `image/jpeg`, `image/webp`, `image/gif`).
   - Persistir los binarios de imagen bajo el directorio aislado del tenant (`users/<tenant>/workspace/.chat_media/<uuid>.<ext>`) y guardar únicamente la referencia compacta `[media:<id>]` en `chat_history.log` / historial para no inflar logs ni memoria RAM, sirviéndolas autenticadas por Citadel en `GET /api/chat/media/:id` para rehidratar el historial en UI.
4. **UI Web (`shell/ui/src/components/ChatTerminal.tsx`, `chatSlice.ts`) y App Móvil (`app/app/(main)/chat.tsx`):**
   - **Web (`ChatTerminal.tsx`):** botón de adjuntar imagen junto al input, soporte de pegar captura desde portapapeles (`Ctrl+V` / `onPaste`) y arrastrar y soltar (`drag & drop`), compresión/redimensionado en canvas a máx. `1568px` de lado mayor antes de enviar, tira de miniaturas previas con botón `×` para quitar, y visualización de las imágenes dentro de la burbuja del mensaje (con lightbox simple al hacer clic).
   - **App Móvil (`chat.tsx`):** botón para elegir foto de galería o tomar foto con cámara (`expo-image-picker`), previsualización previa al envío y renderizado en el chat.

## Acceptance Criteria

- [ ] En la Web UI se puede adjuntar una imagen por botón, `Ctrl+V` o drag-and-drop, ver su miniatura antes de enviar y recibir respuesta de un modelo con `supports_vision == true` describiendo o extrayendo datos reales de la imagen (ej. leer un ticket de compra o una captura de error).
- [ ] En la App Móvil se puede adjuntar una foto de cámara o galería y obtener respuesta multimodal del servidor.
- [ ] Cuando un turno incluye imagen, tanto el modelo primario como todos los modelos de `fallback_chain` tienen `supports_vision == true`; si no hay ninguno disponible para el tenant, se informa con mensaje claro sin romper el socket.
- [ ] `chat_history.log` no almacena megabytes de base64 crudo; al recargar la página, las imágenes enviadas siguen viéndose vía `GET /api/chat/media/:id` autenticado por tenant (aislamiento cross-tenant garantizado).
- [ ] Imágenes corruptas, tipos MIME no permitidos o payloads mayores al límite son rechazados limpiamente con error `400`/evento WS controlado.
- [ ] Tests unitarios en Rust (serialización multimodal `ChatMessage`, filtro `requires_vision` en `CognitiveRouter`, validación de magic bytes/tamaño y aislamiento de `GET /api/chat/media/:id`) y tests Vitest + `tsc --noEmit` en `shell/ui`.
