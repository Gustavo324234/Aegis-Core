# Aegis OS — Public Launch Plan

## 1. Go / No-Go Checklist

- [ ] A new user can install Aegis and get a first reply in under 5 minutes without help.
- [ ] README (`README.md` + `README.es.md`) has a real demo video or GIF.
- [ ] At least 10 `good first issue` issues are open on GitHub.
- [ ] Private beta (≤ 5 testers on `https://aegistest.orioncrea.com`) completes 1 week with zero open blockers.
- [ ] CI is green and a stable product release tag is published.

## 2. Manual Tasks for the Maintainer

- [ ] **Cut a stable `v0.4.0` tag after merging the launch PRs.** The latest stable product tag today is `v0.3.1` (Dec 5), and `v*` product tags are created manually.
- [ ] Record a 2–3 minute demo video and 3–4 short GIFs:
  1. Router v3 failover (`429` → healthy key/provider) inside Router Inspector.
  2. Multi-user encrypted login & Engine setup.
  3. Non-blocking background task notifying the chat.
  4. Expense/memory logging across turns.
- [ ] GitHub repository settings:
  - Set Homepage to `https://aegis.orioncrea.com`.
  - Upload `docs/assets/social-preview.png` (1280×640) as the repository Social Preview image.
  - Enable GitHub Discussions.
  - Review topics (`self-hosted`, `rust`, `llm-router`, `ai-assistant`, `multi-tenant`, `sqlcipher`).
- [ ] Create the 12 starter GitHub Issues drafted below (with `good first issue` / `help wanted` labels).
- [ ] Review VPS security before expanding access: port `8080` is currently listening on `0.0.0.0:8080` with no `ufw` firewall; restrict it to NPM / loopback when ready.
- [ ] Merge the `launch/repo-polish` PR in `Aegis-Core` and the `launch/web-refresh` PR in `Aegis-Web` (note: merging `Aegis-Web` to `main` triggers production deploy).

## 3. Draft Starter Issues (`good first issue`)

1. **`docs: add Router v3 quickstart with 2 free-tier keys`** (`good first issue`, `documentation`) — Step-by-step guide to configure Gemini + Groq or OpenRouter and verify rotation in Router Inspector.
2. **`docs: add troubleshooting guide for common 429/401/402 errors`** (`good first issue`, `documentation`) — Explain how Router v3 classifies failures and what users should check first.
3. **`docs: add Nginx Proxy Manager & Caddy TLS reverse-proxy examples`** (`good first issue`, `documentation`) — Copy-paste configs setting `x-forwarded-proto: https` and WebSocket headers.
4. **`test(router): add unit tests for malformed x-ratelimit-* headers`** (`good first issue`, `testing`) — Ensure empty, negative, or non-numeric rate-limit headers never panic or poison cooldowns.
5. **`test(router): add unit tests for non-chat model discovery filter`** (`good first issue`, `testing`) — Cover edge cases in `is_non_chat_model_id` (`lyria`, `imagen`, `-tts`, `-audio`).
6. **`test(ui): add Vitest coverage for InferenceModeSelector`** (`good first issue`, `ui`, `testing`) — Verify mode persistence states and error handling.
7. **`test(ui): add Vitest coverage for ReportBugWidget secret redaction preview`** (`good first issue`, `ui`, `testing`) — Ensure the bug-report dialog handles empty and error states cleanly.
8. **`feat(ui): add copy-button feedback to Router Inspector entries`** (`good first issue`, `ui`) — Allow copying provider/model IDs directly when filing bug reports.
9. **`docs: add Docker Compose persistence & backup guide`** (`good first issue`, `documentation`) — Document backing up and restoring the `aegis_data` volume safely.
10. **`chore(ci): verify relative markdown links in PR check`** (`good first issue`, `ci`) — Add a lightweight link checker script for `README*.md`, `ROADMAP.md`, and `docs/*.md`.
11. **`docs(i18n): audit English/Spanish parity in UI onboarding screens`** (`good first issue`, `documentation`, `i18n`) — Flag mixed-language strings shown during first-run setup.
12. **`feat(sandbox): add automated scenario checking multi-provider fallback wording`** (`good first issue`, `testing`) — Extend `tools/agent_sandbox/sandbox.py --test` with one more end-to-end check.

## 4. Staggered Launch Posts (Days 11–14)

**Core technical hook:** *"How I built a self-hosted Rust router that survives free-tier 429s."*

**Suggested order:**
1. **Day 11 — r/selfhosted:** Focus on single Rust binary, multi-user SQLCipher enclaves, Docker/native install, and honest maturity table.
2. **Day 12 — r/LocalLLaMA:** Focus on Hybrid mode (Ollama + free cloud tiers), Router v3 Inspector, and proactive `x-ratelimit-*` cooldowns.
3. **Day 13 — Show HN:** Title: `Show HN: Aegis OS – Self-hosted AI assistant in Rust that rotates free API tiers` — lead with the problem (429/402 interruptions), architecture, honest solo-dev status, and link to Router v3 spec + repo.
4. **Day 14 — r/rust + Spanish/LatAm dev communities (X, LinkedIn, Discord):** Highlight zero-panic Clippy gates in CI, `ank-server` single binary, SQLCipher per tenant, and invite contributors.

Stay available during the first 48 hours after each post to answer questions honestly and turn recurring questions into README improvements.
