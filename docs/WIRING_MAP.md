# Aegis Core — Wiring Map & Single Sources of Truth

> End-to-end connection map so contributors and autonomous agents **reuse existing wiring** instead of creating duplicate endpoints, helpers, or stores.  
> Generated from and validated against `python tools/audit_wiring.py --report`.

---

## 1. End-to-End Capability Matrix

| Capability | Web UI (`shell/ui/src/`) | Mobile (`app/`) | HTTP / WS / gRPC (`ank-http` / `ank-server`) | Kernel (`ank-core/src/`) | Storage / Sidecar | Status |
|---|---|---|---|---|---|---|
| **Auth / Owner Session** | `LoginScreen`, `PersonalQuickSetup`, `authSlice.ts`, `useAegisStore.ts` | Orion ID auth | `/api/auth/{login,logout,session,bootstrap-status,quick-personal-setup,change_password}` | `citadel.rs` (`HttpOnly` cookie + WS `Origin` guard), `enclave/master.rs` | SQLCipher master DB, `CitadelSessionStore` | ✅ Connected |
| **Chat & ReAct Loop** | `ChatTerminal`, `chatSlice.ts`, `MemoryTab` | Mobile chat | `/ws/chat/:tenant_id`, `/api/chat-history`, `/api/personal/facts` | `scheduler/`, `chal/execution.rs`, `context_builder.rs`, `enclave/personal_memory.rs` | `chat_history.log`, `TenantDB` | ✅ Connected |
| **Router v3 & KeyPool** | `MotorAiTab`, `RouterInspector`, `InferenceModeSelector`, `MessageList` | — | `/api/router/{keys/*,models,sync,status,stats,v3/inspector,v3/feedback,inference-mode,v3/harnesses/*}` | `router/{mod,health,scoring,stats,syncer,rate_tracker,key_pool/}.rs` | `router_tracker:global`, KeyPool | ✅ Connected |
| **Workspace Skills** | `MessageList` (`SKILL.md` modal) | — | `GET/POST /api/workspace/skills` | `agents/instructions.rs` | `<root>/.aegis/skills/*/SKILL.md` | ✅ Connected |
| **Autonomous Engineering** | `MissionControlCard`, `AgentThread`, `AgentTreeView`, `NightShiftCard` | — | `/ws/agents/:tenant_id`, `/api/workspace/*` | `agents/orchestrator/{mod,runner,engineering_pipeline}.rs`, `workspace/scout.rs`, `chronos/night_shift.rs` | `projects/{id}/project.json`, `slot-*` worktrees | ✅ Connected |
| **Integrated Browser** | `IntegratedBrowserPanel` | — | `/api/browser/*`, `/ws/browser/:tenant_id` | `browser/{mod,guards,snapshot}.rs` | Chromium CDP per tenant | 🟡 Partial (`browser_error` WS event unconsumed in UI) |
| **Voice / Siren / TTS** | `SirenConfigTab`, `naturalVoice.ts` | — | `/api/siren/{tts,utterance,voice-settings}`, `/ws/siren/:tenant_id` | `router/siren.rs`, `chal/tools/` | `tools/desktop_voice/aegis_voice_daemon.py`, Edge/ElevenLabs | 🟡 Partial (`siren_event`, `/neural-voices`, `/webrtc/offer/:tenant_id` unreferenced) |
| **WhatsApp Channel** | `SettingsPanel` | — | `/api/whatsapp/*`, `/api/internal/inbound` | `whatsapp/{manager,inbound,messaging}.rs` | `tools/whatsapp_bridge/` (`:8100`) | ✅ Connected (`/internal/inbound` is sidecar → kernel) |
| **Telegram & Proactive Outbox** | `ProactiveActionCard`, `DailyCommandBar` | Push wake | `/api/personal/{proactive*,summary*,daily-hub}`, `aegis-connect-relay /push/wake` | `telegram/`, `chronos/anticipatory/`, `proactive_outbox` | `TenantDB`, FCM | ✅ Connected |
| **MCP Servers** | `ModulesAppHub` / settings | — | `/api/mcp/servers`, `/api/mcp/*` | `ank-mcp` (`sse.rs`, `registry.rs`, `stdio.rs`) | YAML config | 🟡 Partial (`/servers` unreferenced by literal path token) |
| **Video Studio & Music** | `VideoStudioPanel`, `MusicPlayer` | — | `/api/video/*`, `/api/music/*` | `video_studio/` | Local media / Spotify / YouTube | ✅ Connected |
| **Remote Tunnel** | `ConnectionQR` | Aegis Connect | `aegis-connect-relay /ws/connect` | `tunnel/client.rs` | Relay WSS | ✅ Connected |
| **Diagnostics & Bug Reports** | `ReportBugWidget`, `clientDiagnostics.ts` | — | `POST /api/system/diagnostics/report`, `GET /api/system/diagnostics/reports` | `ank-http/src/routes/status.rs` | `<data_dir>/diagnostics_reports/` + optional webhook | ✅ Connected |

---

## 2. Single Sources of Truth ("Do Not Reinvent")

| Concern | Canonical Location | Rule |
|---|---|---|
| **Auth & Owner Role** | `ank-http/src/citadel.rs` (`CitadelAuthenticated`, `auth.is_master`) | Never check `tenant_id == "root"` or `"admin"` — personal owner uses `is_master = true`. |
| **Tenant ID Validation** | `ank-core/src/enclave/` (`validate_tenant_id`) | Always validate before building any disk path or DB lookup. |
| **Rate Limiting** | `ank-http/src/rate_limiter.rs` (`AuthRateLimiter`) | Shared across HTTP auth/bootstrap and gRPC `ank-server/src/server.rs`. |
| **SSRF URL Guards** | `ank-http/src/routes/engine.rs` (`validate_engine_api_url`) & `ank-core/src/browser/guards.rs` (`validate_agent_navigation_url`) | Reuse for all user-supplied provider/MCP/browser/video URLs. |
| **Encrypted Tenant Vault** | `ank-core/src/enclave/vault.rs` (`TenantDB` AES-256-GCM + AAD `tenant_id:domain`) | Never store plaintext site credentials or API keys. |
| **API Key Storage** | `ank-core/src/router/key_pool/` | Reuse `CognitiveRouter::key_pool_ref()`; redact global labels for non-masters. |
| **TTS Text Sanitizer** | `shell/ui/src/audio/naturalVoice.ts` (`cleanMarkdownForSpeech`) & `tools/desktop_voice/aegis_voice_daemon.py` (`speak_text_native`) | Always strip `[AEGIS_*]`, `[MUSIC_*]`, `[VIDEO_*]`, and `[CONTEXT]` markers before speaking. |
| **CSP Security Headers** | `ank-http/src/static_files.rs` (`apply_security_headers`) | Update allowlist explicitly when adding external SDK origins. |
| **Git Worktrees & Commits** | `ank-core/src/git/bridge.rs` (`WorktreeGuard`, `format_commit_message_with_coauthor`) | Never write directly to `main`/`master`; keep `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>`. |
| **Autonomous Pipeline** | `ank-core/src/agents/orchestrator/engineering_pipeline.rs` | Honors `VERIFY:` lines from Mission Specs and drops commands referencing nonexistent scripts. |

---

## 3. Loose Wires & Audit Backlog (from `tools/audit_wiring.py --report`)

Latest baseline scan (`total` counts):
- **HTTP/WS Route Segments:** `165` total — `159` connected, `6` unreferenced:
  - `/internal/inbound` — expected (called by Node WhatsApp sidecar loopback).
  - `/neural-voices`, `/webrtc/offer/:tenant_id` — Siren voice/WebRTC endpoints not referenced in current UI.
  - `/servers` — MCP route prefix (verify client wiring).
  - `/:agent_id`, `/:number` — dynamic sub-routes matched via parent prefixes in UI.
- **WebSocket Events:** `12` total — `10` connected, `2` unreferenced:
  - `browser_error` — emitted by `ank-http/src/ws/browser.rs`, not yet surfaced in `shell/ui/src/` store/panel.
  - `siren_event` — emitted by `ws/siren`, verify UI listener coverage.
- **Agent Tool Match Arms:** `53` total — `29` referenced in `context_builder.rs` / `chat_agent.md`, `24` subagent-only or action-subcommands (e.g. `list_files`, `write_file`, `execute_command`, `web_search`, `create_branch`, `create_pr`, `manage_git_pr`, `ask_user`, `add_playbook_rule`, `configure_night_shift`). Review before adding new tools so existing subagent capabilities are reused.

### Legacy Terminology Cleanup (Non-Blocking)
- Personal quick-setup replaced the standalone `admin` user with an owner tenant (`is_master = true`). Some UI strings and comments still refer to `"global keys"` / `"admin"` — unify gradually when touching Settings UI.

---

## 4. Keep This Map Fresh

```powershell
$env:PYTHONIOENCODING="utf-8"; python tools/audit_wiring.py --report
```

Re-run whenever adding, renaming, or removing HTTP/WS routes, agent tools, or WebSocket events.
