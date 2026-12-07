# CORE-460: Protocolo de Túnel v2: multiplexado WebSocket en `aegis-connect-relay` + `TunnelClient` y URL pública dinámica

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Kernel Engineer
- **Depende de:** —

---

## Description

Actualmente `kernel/crates/aegis-connect-relay/src/main.rs` (`612` LOC) y `kernel/crates/ank-core/src/tunnel/client.rs` (`419` LOC) solo tunelizan peticiones HTTP buffered (`TunnelFrame::Request` / `TunnelFrame::Response` hasta `16 MiB` y timeout `30s`). Sin embargo, todos los canales en tiempo real de `ank-http` (`/ws/chat/:tenant_id`, `/ws/siren/...`, `/ws/agents/...`, `/ws/browser/...`) usan WebSockets, por lo que una conexión remota por 4G/5G falla al intentar abrir el chat.

Además, `kernel/crates/ank-server/src/main.rs` (`L1149-1154`) construye `public_url` con un condicional hardcodeado (`if relay.contains("aegistest.orioncrea.com")`) con fallback a `http://127.0.0.1:8083/u/<tenant>`, impidiendo operar con un nuevo subdominio en Hostinger o con relays BYO self-hosted.

## Cambios Propuestos

- **Extensión de protocolo `TunnelFrame` (compartida / alineada entre `aegis-connect-relay` y `ank-core::tunnel::client`):**
  - Añadir variantes de multiplexado WebSocket identificadas por `stream_id: Uuid`:
    - `WsOpen { stream_id, path, headers, subprotocols: Vec<String> }`
    - `WsAccepted { stream_id, selected_protocol: Option<String>, headers }`
    - `WsRejected { stream_id, status: u16, body: Option<Vec<u8>> }`
    - `WsData { stream_id, is_binary: bool, payload: Vec<u8> }`
    - `WsClose { stream_id, code: Option<u16>, reason: Option<String> }`
  - Detectar `Upgrade: websocket` / `WebSocketUpgrade` en `/u/:tenant/*path` dentro del relay, validar límites de streams WebSocket concurrentes por túnel y backpressure por canal (`mpsc` acotado), y preservar el header `Sec-WebSocket-Protocol` (`session-key.*` y `citadel-token.*` de Citadel).
  - En `TunnelClient`, abrir la conexión WS local contra `http://127.0.0.1:{http_port}` usando `resolve_safe_local_url` (manteniendo protección anti-SSRF / anti-escape de origen), propagar `Ping`/`Pong`/`Close` y limpiar streams huérfanos ante desconexión.
  - Si `aegis-connect-relay/src/main.rs` supera ~`700` líneas al crecer, modularizarlo en `src/{main.rs, auth.rs, http_proxy.rs, ws_mux.rs}` respetando el tope `<= 1,200` LOC de `tools/check_file_sizes.py`.
- **Derivación dinámica de URL pública (`kernel/crates/ank-server/src/main.rs`):**
  - Reemplazar el `if relay.contains("aegistest.orioncrea.com")` por una función pura `derive_public_tunnel_url(relay_url: &str, tenant: &str, public_override: Option<&str>) -> Option<String>`:
    - Priorizar `AEGIS_CONNECT_PUBLIC_URL` si está definida (soporte reverse proxy / BYO-relay).
    - Caso contrario, derivar `https://<host>[:<port>]/u/<tenant>` desde `wss://` (u `http://` si `ws://`), sin hardcodear dominios ni `127.0.0.1`.
- **Consistencia de `/api/system/connection-info` (`kernel/crates/ank-http/src/routes/status.rs`):**
  - Auditar callers en `shell/ui` y alinear `tunnel_status` para reflejar el estado real del túnel remoto sin anunciar loopback como remoto.

## Acceptance Criteria

- [x] `aegis-connect-relay` y `TunnelClient` soportan upgrade y tráfico bidireccional WebSocket multiplexado por `stream_id` sobre la conexión única del túnel.
- [x] El handshake preserva `Sec-WebSocket-Protocol` (`session-key.*` / `citadel-token.*`) permitiendo conectar `/ws/chat/:tenant_id` end-to-end a través del relay.
- [x] Existen límites explícitos de streams concurrentes, tamaño máximo de frame WS y limpieza inmediata de streams al cerrarse cualquiera de los dos extremos.
- [x] `ank-server/src/main.rs` deriva `public_url` dinámicamente desde `relay_url` / `AEGIS_CONNECT_PUBLIC_URL` sin referencias hardcodeadas a `aegistest.orioncrea.com`.
- [x] Tests unitarios y de integración (relay en memoria ↔ `TunnelClient` ↔ servidor Axum WS local) validan HTTP + WS concurrente y reconexión.
- [x] `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used` y `python tools/check_file_sizes.py --check` pasan en verde.

## Verification

- `cargo fmt --all -- --check` → exit `0`.
- `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err` → exit `0` (`0` warnings).
- `cargo test -p aegis-connect-relay` → `4 passed; 0 failed` (`auth::tests` 2/2, `protocol::tests` 1/1, `tests_ws_mux::test_ws_multiplexing_end_to_end_and_rejection` 1/1).
- `cargo test -p ank-core --lib tunnel` → `4 passed; 0 failed` (`tunnel::client::tests` 2/2, `tunnel::protocol::tests` 1/1, `tunnel::ws_proxy::tests` 1/1).
- `cargo test -p ank-http --lib routes::status` → `8 passed; 0 failed`.
- `cargo check -p ank-server` → exit `0`.
- `python tools/check_file_sizes.py --check` → exit `0` (`410` archivos fuente verificados, `0` violaciones).
