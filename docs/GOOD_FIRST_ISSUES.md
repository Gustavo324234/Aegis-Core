# Curated Good First Issues

A focused set of 12 starter tasks designed to take **30–60 minutes** each. No deep kernel knowledge required — every task lists the exact files to edit and the command to verify your change.

You can publish these to GitHub in one command using [`tools/publish_good_first_issues.py`](../tools/publish_good_first_issues.py):

```bash
# Preview only (default)
python tools/publish_good_first_issues.py --dry-run

# Create missing labels & open issues via GitHub CLI (gh)
python tools/publish_good_first_issues.py --publish
```

---

## Frontend / UI (`shell/ui/`) — React & TypeScript

1. **Add unit tests for `MemoryTab` search and 1-click forget flow**
   - Files: `shell/ui/src/components/settings/MemoryTab.tsx`, `shell/ui/src/__tests__/`
   - Verification: `cd shell/ui && npx vitest run`
2. **Add unit tests for `PersonalQuickSetup` free API key links and extra-key rows**
   - Files: `shell/ui/src/components/PersonalQuickSetup.tsx`, `shell/ui/src/__tests__/`
   - Verification: `cd shell/ui && npx vitest run`
3. **Add Vitest coverage for `MessageList` 👍/👎 feedback & alternate-model retry controls**
   - Files: `shell/ui/src/components/chat/MessageList.tsx`, `shell/ui/src/__tests__/`
   - Verification: `cd shell/ui && npx vitest run`
4. **Add EN/ES tooltip explanations for Router Inspector resilience metrics**
   - Files: `shell/ui/src/components/settings/RouterInspector.tsx`, `shell/ui/src/i18n.ts`
   - Verification: `cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run`
5. **Expand `maskApiKeysForDisplay` coverage for additional provider key prefixes in UI tests**
   - Files: `shell/ui/src/store/slices/chatSlice.ts`, `shell/ui/src/__tests__/`
   - Verification: `cd shell/ui && npx vitest run`
6. **Extend `mermaidLiteSvg.ts` to support basic `sequenceDiagram` lifelines and edge labels**
   - Files: `shell/ui/src/utils/mermaidLiteSvg.ts`
   - Verification: `cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run`

## Provider Presets, Router & CLI

7. **Add verified free-tier/OpenAI-compatible provider preset for Hyperbolic or Nebius**
   - Files: `kernel/crates/ank-core/src/router/models.yaml`, `shell/ui/src/constants/enginePresets.ts`
   - Verification: `cargo test -p ank-core --lib router::tests`
8. **Expand unit tests for `is_non_chat_model_id` discovery filter with real image/TTS/embedding IDs**
   - Files: `kernel/crates/ank-core/src/router/discovery.rs`
   - Verification: `cargo test -p ank-core --lib router::discovery`
9. **Add edge-case unit tests for `url_norm::normalize_chat_api_url` (trailing slash, `/v1` suffix, custom ports)**
   - Files: `kernel/crates/ank-core/src/router/url_norm.rs`
   - Verification: `cargo test -p ank-core --lib router::url_norm`
10. **Add SSE streaming support (`stream: true`) to `ank-cli stdio-rpc` adapter**
    - Files: `kernel/crates/ank-cli/src/stdio_rpc.rs`
    - Verification: `cargo test -p ank-cli`
11. **Add Runtipi / Unraid self-host deployment manifests matching `docker-compose.selfhost.yml`**
    - Files: `installer/templates/`
    - Verification: Validate YAML syntax and loopback bind defaults.
12. **Add `workspace::skills` integration test checking non-master `POST /api/workspace/skills` returns `403`**
    - Files: `kernel/crates/ank-http/src/routes/workspace.rs`
    - Verification: `cargo test -p ank-http --lib routes::workspace::tests`
