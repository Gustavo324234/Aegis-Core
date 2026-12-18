# CORE-485: Dividir shell/ui/src/components/SirenConfigTab.tsx en componentes cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Frontend Engineer

---

## Description

Dividir `shell/ui/src/components/SirenConfigTab.tsx` (~1244 líneas) en componentes y módulos cohesivos (`siren/SirenActivationCard.tsx`, `siren/SirenVoiceCard.tsx`, `siren/SirenAdvancedCloudCard.tsx`, `siren/constants.ts`, `siren/types.ts`) sin cambiar comportamiento ni textos visibles de la UI. Se retira el techo legacy de `SirenConfigTab.tsx` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] SirenConfigTab.tsx reducido por debajo de 1200 líneas con componentes cohesivos.
- [x] Build/typecheck/lint/tests de la UI verdes.
- [x] Comportamiento y textos visibles sin cambios.
- [x] gobernanza sincronizada.
