# Session Handoff — `feat/aegis-coauthor-and-local-pr`

> Concise context document for starting a new chat session without losing any technical or operational state.
> Read [ARCHITECTURE_MAP.md](ARCHITECTURE_MAP.md) first, then this file.

---

## 1. Current Git & Live Local Sandbox State

- **Active branch:** `feat/aegis-coauthor-and-local-pr` (latest feature commit before docs: `c69d6ac`)
- **Build & test status:**
  - Rust: `cargo fmt --all -- --check` and strict `cargo clippy -p ank-core -p ank-http -p ank-server -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err` pass with zero warnings.
  - Targeted unit tests green: `workspace::scout` (3/3), `router::health` (7/7), `speaker_id` (7/7), `router::module_runtime` (1/1), `chronos::night_shift` (1/1).
  - Shell UI: `npx tsc --noEmit`, `npm run lint` (`--max-warnings 0`), and `npx vitest run` (`16/16` suites, `83/83` tests) pass.
- **Critical Local Sandbox Rules (Windows PowerShell 5.1):**
  - **ALWAYS** start `ank-server.exe` with:
    ```powershell
    $env:AEGIS_ENV_FILE = "E:\Aegis\Aegis-Core\tools\agent_sandbox\.env"; .\target\debug\ank-server.exe
    ```
    Omitting `AEGIS_ENV_FILE` points `ank-server` to an empty default data directory instead of `tools/agent_sandbox/server_data` (tenant `tavo`).
  - Run Vite UI on port `5173` proxying to `:8090`:
    ```powershell
    Set-Location shell\ui; $env:VITE_AEGIS_PORT = "8090"; npm run dev -- --port 5173
    ```
  - Always stop `ank-server.exe` before running `cargo build -p ank-server` on Windows to avoid `LNK1104` file locks.
  - Append `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` to every commit; never push directly to `main`/`master`.

---

## 2. Major Capabilities Landed on This Branch

### A. Autonomous Engineering & Headless 24/7 `aegis/autodev`
- **Proactive `ProjectScout` pre-flight** (`ank-core/src/workspace/scout.rs`, `chal/execution.rs`, `chal/failover.rs`):
  - Skips `.venv*`, `site-packages`, `node_modules`, `server_data`, `dev_data`, `target`, `__pycache__`.
  - Deterministically runs `ProjectScout::scan` on open discovery prompts, auto-binds `project_root` / `github_repo`, injects fresh disk findings (overriding stale chat history), and guarantees `[AEGIS_PROJECT_OPTIONS:...]` + `[AEGIS_FOLLOWUPS:...]` cards even on fallback models.
- **4-stage Engineering Pipeline** (`agents/orchestrator/engineering_pipeline.rs`, `runner.rs`, `chal/runtime_guards.rs`):
  - Plan → reusable fixed Git worktree slots (`slot-0`, `slot-1`) → 3-tier worker cascade (`CliHarnessDriver` → `AntigravityRunner` → **headless native kernel ReAct worker** via `AgentWorkspaceOverrideGuard` in `chal/tools/mod.rs`) → deterministic verification + cross-model adversarial review (up to 3 attempts, arena engine rotation on attempt 3) → PR or verification staging branch push.
  - Mechanical guards: `check_truncated_write`, `shell_mismatch_hint`, `NoProgressDetector`, cached `has_sccache`.
- **Evolutionary `ProjectLedger` v2 & 24/7 `ChronosDaemon` Night Shift** (`agents/project_ledger.rs`, `chronos/night_shift.rs`, `chronos/mod.rs`, `pr_manager/mod.rs`, `ank-http/src/routes/workspace.rs`):
  - Supports `backlog`, `playbook_rules` (cap 40), `morning_briefings` (cap 30), and extended `NightShiftConfig` (`continuous_24_7`, `cadence_minutes`, `verification_branch: "aegis/autodev"`, `push_to_verification_branch`).
  - Decoupled 3-minute `ChronosDaemon::run_server_tick` loop independent of chat activity; pushes verified commits only to `aegis/autodev` (never `main`/`master`) with `/compare/main...aegis/autodev?expand=1` review URLs.
  - `PrManager` polls active PR checks every 60s and dispatches self-healing fixes on the same branch.
- **Turnkey VPS Deployment Kit** (`installer/Dockerfile.autodev`, `installer/docker-compose.autodev.yml`, `installer/deploy-autodev-vps.sh`):
  - Packages `ank-server`, Rust (`clippy`, `rustfmt`, `sccache`), Node 20, `git`, and `gh` for unattended 24/7 server execution.

### B. `Aegis Dev & Contributor Studio` (`aegis.domain.dev`)
- Backend: `kernel/modules/aegis-dev/module.json`, `ank-core/src/router/module_runtime/dev.rs`.
  - Auto-registers the active repo in `dev_get_overview` and returns live scout options, playbook rules, `autodev_config`, `morning_briefings`, and `compare_url`.
  - Added `dev_sync_scout_issues` to generate real `good_first_issue` / `medium` Kanban tasks from the live scan.
- UI: `shell/ui/src/components/modules/DevStudioTab.tsx`, `NightShiftCard.tsx`.
  - Added **`Auto-Mejora 24/7 (Servidor)`** tab (24/7 toggle, verification branch config, run now, review link, VPS deploy snippet).
  - Added **`Colaboradores & Onboarding`** tab (detect real issues, copy GitHub Issue Markdown, dispatch to `aegis/autodev`, 3 contributor tracks).
- Docs: Root [AGENTS.md](../AGENTS.md) and refreshed [CONTRIBUTING.md](../CONTRIBUTING.md).

### C. Daily Personal Assistant Hub & QA Fixes (`QA-BATCH-15..18`)
- **Daily Hub:** `GET /api/personal/daily-hub` (`ank-http/src/routes/personal/daily_hub.rs`) + `shell/ui/src/components/proactive/DailyCommandBar.tsx` mounted in `Dashboard.tsx`. Shows Google Calendar/Gmail, WhatsApp, Spotify, and AutoDev status pills, **`Planificar mi día`**, always-accessible **`Calendario`**, and **`Dev & 24/7`**.
- **Gmail anticipation enabled by default** (`chronos/sensors.rs`) once Google OAuth is connected unless explicitly disabled.
- **UI cleanup:** Streamlined `Mi Espacio → Vista inteligente` (`Dashboard.tsx`, `RadarPanel.tsx`, `CompositeActionCard.tsx`, `ChatTerminal.tsx` `aegis-open-settings` event).
- **Spotify first-track controls:** Preloaded Spotify SDK, 4-attempt backoff on `/play`, kept native controls on playback error, and removed the redundant bottom animated cyan bar (`MusicPlayer.tsx`).
- **Voice & wake-word over music:** Peak-relative VAD hangover (`750ms` / `6s` max wake segment in `smartVadRecorder.ts`), phonetic `"Jarvis"` / `"Yarvis"` / `"Charvis"` / `"Jarbis"` matcher in both frontend (`wakePhrases.ts`, `sirenSlice.ts`) and backend (`speaker_id.rs`), Groq Whisper vocabulary prompt (`groq_stt.rs`), short-clip speaker-gate tolerance + logging (`utterance.rs`), and 15m per-key 429 cooldown (`router/siren.rs`).
- **Router v3 reliability:** `Stream Interrupted` / `error decoding response body` classified as `TtftTimeout` with per-`(key_id, model_id)` exponential cooldown (`router/health.rs`), key-aware error reporting (`chal/stream_collector.rs`), unconditional sticky-routing invalidation on failures/empty streams (`chal/mod.rs`), and `play_music` context retention when `[CONTEXT: Currently playing ...]` is present (`chal/context_builder.rs`).

---

## 3. Recommended Next Steps for the New Session

1. **Live QA walkthrough on `http://localhost:5173`** (refresh with `F5`):
   - Test `Mi Espacio` → `DailyCommandBar` (`Planificar mi día`, `Calendario`, `Dev & 24/7`).
   - Test `"Veamos qué podemos mejorar en E:\Aegis\Aegis-Core"` (should return real Rust/TS findings + interactive cards without `.venv••••e.py`).
   - Test Spotify Track #1 controls and `"Jarvis"` wake-word recognition while music plays.
   - Optionally rename/simplify **Aegis Dev / Dev & 24/7** labels in Spanish if the user wants clearer UX wording (e.g., *"Programación & Auto-Mejora"*).
2. **Open & merge PR** `feat/aegis-coauthor-and-local-pr` → `main`.
3. **Optional 24/7 VPS deployment:** Run `bash installer/deploy-autodev-vps.sh` on a Linux VPS with `AEGIS_ROOT_KEY`, `GITHUB_TOKEN`, and at least one LLM API key in `.env.autodev`.
