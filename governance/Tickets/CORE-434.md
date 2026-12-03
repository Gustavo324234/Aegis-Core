# CORE-434: Pulido responsive móvil, accesibilidad e i18n en `LoginScreen` (QA-16, QA-17)

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Media
- **Épica:** EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores
- **Asignado a:** Shell Engineer

---

## Description

En la pasada de QA en vivo sobre `http://localhost:8090/` (pantalla de login `LoginScreen.tsx`) se detectaron problemas de layout en vista móvil (`375x667`), accesibilidad de formularios, contraste e internacionalización (`QA-16` y `QA-17` en `SANDBOX_QA_BACKLOG.md`):

1. El selector de idioma flotante superior derecho (`ES | EN`, `top-4 right-4`) se solapaba con el borde superior derecho de la tarjeta de login en pantallas angostas (`375px`).
2. Los encabezados `AEGIS NEURAL KERNEL` y `CITADEL PROTOCOL - RESTRICTED ACCESS` hacían salto de línea alineados a la izquierda, y el banner inferior (`warning_ring0_monitoring`) quedaba desplazado fuera del viewport de `667px`.
3. Los `<label>` de `Identificador de Tenant` y `Frase de Acceso Citadel` no estaban vinculados programáticamente (`htmlFor`/`id`) a sus `<input>`, y ambos carecían de atributos `autoComplete`.
4. El texto del footer tenía contraste insuficiente (`text-white/10` y `text-white/20`), `CITADEL-V2-PATCHED` tenía subrayado de enlace sin ser interactivo, y `Citadel Encrypted` permanecía sin traducir cuando el idioma activo era `ES`.

## Cambios aplicados

- `shell/ui/src/components/LoginScreen.tsx`:
  - Espaciado superior responsive (`pt-14 sm:pt-4`) y contenedor `flex-col` con `p-6 sm:p-8` en la tarjeta para eliminar el solapamiento con `LanguageSwitcher` y mantener el banner inferior visible en `375x667`.
  - Alineación centrada (`text-center`) y tipografía escalable (`text-xl sm:text-2xl`) en encabezados.
  - Asociación `htmlFor`/`id` (`citadel-tenant-id`, `citadel-passphrase`) y `autoComplete` (`username`, `current-password`).
  - Contraste elevado a `text-white/40` y `text-white/50`, remoción de `underline` en `CITADEL-V2-PATCHED` y uso de `t('citadel_encrypted')`.
- `shell/ui/src/i18n.ts`:
  - Agregada clave `citadel_encrypted` en `es` (`Cifrado Citadel`) y `en` (`Citadel Encrypted`).

## Acceptance Criteria

- [x] En `375x667`, el selector `ES | EN` no se superpone con la tarjeta de login y los encabezados quedan centrados.
- [x] Los dos campos del formulario resuelven por `getByLabel(...)` y exponen `autocomplete="username"` y `autocomplete="current-password"`.
- [x] `Citadel Encrypted` cambia a `Cifrado Citadel` en modo `ES`, `CITADEL-V2-PATCHED` no aparece subrayado y el footer es legible (`text-white/40`).
- [x] `npx tsc --noEmit` pasa sin errores en `shell/ui`.
- [ ] Rebuild de `shell/ui/dist` y verificación en vivo sobre `:8090` + CI en verde.
