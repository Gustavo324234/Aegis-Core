# 🧪 Aegis Agent Sandbox — Personal Assistant Simulator

The **Aegis Agent Sandbox** (`tools/agent_sandbox/`) is a zero-dependency Python simulator and benchmark harness designed to test, iterate, and perfect **Aegis Personal Assistant** intelligence in seconds—without needing to recompile the entire Rust (`ank-core`) and React (`shell/ui`) stack on every prompt or tool change.

---

## ✨ What It Simulates

1. **Single Infinite Chat (`Chat Conductor`):** One natural conversation thread that remembers context across sessions.
2. **Short-Term & Long-Term Memory (`PersonalMemoryStore`):**
   - **Short-Term:** Sliding window of recent conversation turns persisted in `workspace/aegis_memory.json`.
   - **Long-Term (`facts`):** Personal preferences, routines, health/dietary restrictions, and project facts injected dynamically into every turn.
   - **Implicit Consolidation (`Chronos`):** Background analysis of recent conversations to extract facts the user mentioned in passing without explicitly saying *"remember this"*.
3. **Semantic Personal Ledger & Reminders:**
   - Instant tools (`log_expense_or_entry`, `query_ledger`, `remember_fact`, `manage_reminder`).
   - Natural semantic inference: saying *"Agregá $10.000 de súper"* or *"Sumá $4.500 de carnicería"* automatically normalizes both into the **`comida`** category and reports the running category total.
4. **Non-Blocking Background Workers (`spawn_agent`):**
   - Heavy tasks (coding scripts, reading/writing files, executing commands, web search) run on background threads (`threading.Thread`) in interactive mode so you can keep chatting while the worker executes and notifies you with `🔔 [SEGUNDO PLANO COMPLETADO]`.
5. **Multi-Key Rotation & Provider Fallback:**
   - Automatically loads all `OPENROUTER_API_KEY*` and `GEMINI_API_KEY*` keys from the root `.env` (or uses local `ollama`) and rotates seamlessly on HTTP 429/503 rate limits.

---

## 🚀 Quick Start (30 Seconds)

From the root of the repository:

```bash
# 1. Interactive Personal Assistant Chat Mode
python tools/agent_sandbox/sandbox.py

# 2. Run the Automated 5-Scenario Benchmark Suite
python tools/agent_sandbox/sandbox.py --test
```

On Windows, you can also double-click **`run_sandbox.bat`** in the root directory, which launches both the isolated test web server (`http://localhost:8090`, using `--server-only` to skip the CLI) and the interactive CLI simulator.

### Provider Options

```bash
# Default: OpenRouter (with automatic fallback to Gemini if configured in .env)
python tools/agent_sandbox/sandbox.py --provider openrouter

# Google Gemini Direct API
python tools/agent_sandbox/sandbox.py --provider gemini

# 100% Free Local Inference via Ollama
python tools/agent_sandbox/sandbox.py --provider ollama --model qwen2.5:7b
```

---

## 💬 Interactive Commands

Inside the interactive chat, you can talk naturally or use these slash commands to inspect the assistant's internal state:

| Command | Description |
| :--- | :--- |
| `/memoria` | Inspect all long-term facts, reminders, and `Chronos` consolidations |
| `/gastos` | View your personal ledger table and category totals (`comida`, `transporte`, etc.) |
| `/chronos` | Trigger `Chronos` consolidation to extract implicit facts from recent dialogue |
| `/jobs` | Check the live status of background workers spawned by Aegis |
| `/workspace` | List files created by background workers in `tools/agent_sandbox/workspace/` |
| `/view <file>` | Print the contents of a file inside the sandbox workspace |
| `/clear` | Clear short-term chat history while preserving long-term facts and expenses |
| `/verbose` | Toggle detailed JSON tool-call inspection on/off |
| `/log` | Show the path to the full `.jsonl` execution trace of the current session |
| `/exit` | Exit the simulator |

---

## 💾 Memory backup & restore (CORE-430)

`aegis_memory.json` can be exported, verified and restored without recompiling anything:

```bash
# Create a backup (facts, ledger, reminders, compacted summary; NO chat by default)
python tools/agent_sandbox/memory_backup.py backup

# Include chat explicitly (sensitive: never commit these files)
python tools/agent_sandbox/memory_backup.py backup --include-chat

# List / verify / preview a restore (prints counts only, never memory contents)
python tools/agent_sandbox/memory_backup.py list
python tools/agent_sandbox/memory_backup.py verify <backup-id>
python tools/agent_sandbox/memory_backup.py restore <backup-id> --dry-run

# Apply: replace managed fields, or merge by id
python tools/agent_sandbox/memory_backup.py restore <backup-id> --mode replace
python tools/agent_sandbox/memory_backup.py restore <backup-id> --mode merge
```

Backups live in `tools/agent_sandbox/backups/` and are git-ignored (CORE-428). Each one
carries a schema version and a SHA-256 checksum of its payload; `verify` rejects modified
files. A restore always writes a safety backup first. Fields absent from a backup (such as
`chat_history` when using the default) are left untouched in the live memory file.

### TenantDB snapshot (SQLCipher, CORE-430)

Use `--include-tenant-db` to also include the real tenant database from
`server_data/users/<tenant>/memory.db` (and its `-wal` if present):

```bash
# Snapshot of JSON memory + all tenants (SQLCipher) in one file
python tools/agent_sandbox/memory_backup.py backup --include-tenant-db

# Only one tenant
python tools/agent_sandbox/memory_backup.py backup --include-tenant-db --tenant tavo

# Verify checksums and preview a full restore (JSON + TenantDB) without writing
python tools/agent_sandbox/memory_backup.py verify <backup-id>
python tools/agent_sandbox/memory_backup.py restore <backup-id> --dry-run

# Full restore: JSON memory + TenantDB files (replace mode only)
python tools/agent_sandbox/memory_backup.py restore <backup-id>
```

- The TenantDB files are copied byte-for-byte as SQLCipher ciphertext. The backup never
decrypts them and never stores the session key.
- The manifest records a SHA-256 checksum of every DB/WAL file and of the whole payload;
  `verify` and `restore` reject any modified or corrupted snapshot.
- `restore` replaces `memory.db` and `memory.db-wal` atomically, removes a stale `-shm`,
  and deletes a stale `-wal` when the snapshot does not include one. In `--mode merge`,
  TenantDB files are left untouched (binary DBs cannot be merged).
- For a consistent copy on a live server, stop Aegis (or run the backup with low write
traffic) before running `backup --include-tenant-db`.

---

## 📂 Directory Structure

```text
tools/agent_sandbox/
├── sandbox.py                     # Compatibility shim / entrypoint (public API unchanged)
├── config.py                      # Environment loading and provider/model configuration
├── memory_store.py                # PersonalMemoryStore (JSON persistence)
├── llm_client.py                  # Multi-key LLM client and provider fallback
├── tool_defs.py                   # Tool schemas and prompts
├── mock_executor.py               # Local test executor
├── agent.py                       # Chat conductor, workers and tool loop
├── cli.py                         # Interactive CLI and slash commands
├── memory_backup.py               # Memory backup/restore CLI (CORE-430, stdlib only)
├── test_memory_backup.py          # Backup/restore unit tests (run in CI)
├── test_launch_web_server.py      # Isolated test launcher tests
├── scenarios.json                 # Automated Personal Assistant benchmark suite (5 core scenarios)
├── prompts/
│   ├── v1_hierarchical/           # Legacy 3-tier hierarchy prompts (for A/B comparison)
│   └── v2_direct/                 # Active Personal Assistant prompts:
│       ├── chat_conductor.md      # Main personal assistant prompt & semantic rules
│       └── worker_specialist.md   # Background execution worker prompt
├── workspace/                     # Isolated sandbox filesystem + aegis_memory.json (gitignored)
├── backups/                       # Versioned memory backups (gitignored, CORE-428)
└── logs/                          # Detailed .jsonl session traces (gitignored)
```
