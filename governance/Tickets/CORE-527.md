# CORE-527: Frontend Web Security (shell/ui)

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Frontend Engineer

---

## Description

Harden `shell/ui` against unsafe URL schemes, cross-origin `postMessage` spoofing, weak password generation, plaintext passphrase storage in `sessionStorage`, secret leakage in client logs, and dev-server `setup_token` exposure.

## Technical Scope

- `shell/ui/src/utils/safeUrl.ts` (new shared helper)
- `shell/ui/src/components/chat/MessageList.tsx`
- `shell/ui/src/components/connected_accounts/OAuthProvidersSection.tsx`
- `shell/ui/src/components/RouterConfig/TenantKeyManager.tsx`
- `shell/ui/src/components/settings/RouterInspector.tsx`
- `shell/ui/src/components/workspace/PRManagerPanel.tsx`
- `shell/ui/src/components/modules/DevStudioTab.tsx`
- `shell/ui/src/components/proactive/DailyCommandBar.tsx`
- `shell/ui/src/components/proactive/NightShiftCard.tsx`
- `shell/ui/src/components/ConnectionQR.tsx`
- `shell/ui/src/components/AdminDashboard.tsx`
- `shell/ui/vite.config.ts`
- `shell/ui/src/store/slices/authSlice.ts`
- `shell/ui/src/store/slices/adminSlice.ts`
- `shell/ui/src/components/PersonalQuickSetup.tsx`
- `shell/ui/src/utils/clientLogger.ts`
- `shell/ui/src/utils/apiClient.ts`

## Acceptance Criteria

- [x] All external/dynamic links are validated through `isSafeHttpUrl` / `isSafeMarkdownHref`.
- [x] `OAuthProvidersSection.tsx` validates `event.origin` and `event.source === popupRef.current`.
- [x] `AdminDashboard.tsx` generates temporary passwords using `crypto.getRandomValues`.
- [x] `vite.config.ts` enables `/__aegis_local_setup` only with `AEGIS_ENABLE_LOCAL_SETUP=1` and loopback peer check.
- [x] `authSlice.ts`, `adminSlice.ts`, and `PersonalQuickSetup.tsx` never store plaintext passphrases as `sessionKey`.
- [x] `clientLogger.ts` and `apiClient.ts` redact secrets/tokens before reporting client logs, and `clientLogger.ts` reads `sessionKey` from `sessionStorage`.
