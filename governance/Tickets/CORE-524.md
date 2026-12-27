# CORE-524: Mobile APK Updater Fail-Closed Integrity & Android Hardening

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Mobile Engineer

---

## Description

Close critical supply-chain and credential-exposure flaws in the Expo/Android mobile client:
1. Enforce mandatory SHA-256 verification (fail-closed) and HTTPS GitHub host allowlist on redirects in `appUpdater.ts` and `withAegisAssistant.js`.
2. Move Gemini API key from query string (`?key=`) to `x-goog-api-key` header in `cloudRouter.ts`.
3. Set `usesCleartextTraffic: false` by default in `app/app.json`.

## Technical Scope

- `app/src/services/appUpdater.ts`
- `app/plugins/withAegisAssistant.js`
- `app/src/services/cloudRouter.ts`
- `app/app.json`

## Acceptance Criteria

- [x] `appUpdater.ts` validates HTTPS + allowed GitHub hosts and throws if SHA-256 is missing.
- [x] `withAegisAssistant.js::downloadAndInstallApk` disables auto-redirects, validates HTTPS + host on every hop, and aborts if `expectedSha256` is missing or not 64 hex chars.
- [x] `cloudRouter.ts` sends Gemini key via `x-goog-api-key` header.
- [x] `app/app.json` defaults `usesCleartextTraffic` to `false`.
