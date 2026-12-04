# CORE-448: UI del Navegador Integrado en *Split-Screen* junto al chat, miniatura en vivo, inspector y botón *Tomar control*

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Shell Engineer

---

## Description

Cuando Aegis navega o cuando el usuario quiere abrir e inspeccionar una web dentro de Aegis, la interfaz debe mantener el hilo conversacional limpio mediante un **indicador compacto en vivo** que, con **1 clic**, despliega un panel **Split-Screen** junto al chat con pestañas, barra de direcciones, inspector de red/página y el conmutador **🖐️ Tomar control / 🤖 Devolver a Aegis** (además de permitir abrir el navegador directamente desde la barra superior en cualquier momento).

## Depende de

- `CORE-446` (`WS /ws/browser` y rutas `/api/browser/*`).
- `CORE-447` (eventos de pasos de navegación de los agentes).

## Archivos Exactos a Modificar / Crear

1. `shell/ui/src/store/slices/browserSlice.ts` (nuevo slice Zustand conectado a `/ws/browser`)
2. `shell/ui/src/components/browser/BrowserLivePill.tsx` (nuevo indicador compacto flotante en `ChatTerminal` con miniatura en vivo + dominio + acción actual)
3. `shell/ui/src/components/browser/IntegratedBrowserPanel.tsx` (nuevo panel Split-Screen con viewport interactivo, pestañas, barra URL, Inspector y bóveda rápida del dominio)
4. `shell/ui/src/components/ChatTerminal.tsx` (layout adaptable 100% chat ↔ Split-Screen 50/50 en desktop y drawer completo en móvil + botón de apertura directa en el header)
5. `shell/ui/src/i18n.ts`

## Especificación Técnica Paso a Paso

### 1. Indicador Compacto `BrowserLivePill.tsx` en el Chat
- Aparece automáticamente sobre el área de input de `ChatTerminal.tsx` cuando Aegis inicia actividad en `BrowserManager` (o cuando el estado pasa a `WaitingUserTakeover`, resaltado en ámbar con aviso *"Aegis necesita que inicies sesión / verifiques en la página"*).
- Muestra miniatura actual (`screencast_frame`), hostname actual, paso en curso y botón **Expandir navegador**. No abre el Split-Screen a la fuerza salvo que el usuario haga clic.

### 2. Panel `IntegratedBrowserPanel.tsx` (Co-Control + Inspector + Credenciales del Sitio)
- **Barra superior del navegador:** selector de pestañas abiertas (`+` nueva pestaña, `×` cerrar), botones Atrás / Adelante / Recargar, barra de URL editable (`Enter` envía `navigate`), selector de política de confianza del dominio actual (`Preguntar siempre | Estándar | Confiable sin pagos`) y botón para guardar usuario/contraseña de ese dominio en la bóveda cifrada (`CORE-440`, sin volver a mostrar nunca la contraseña guardada).
- **Switch de Co-Control:**
  - En modo `Agent`: muestra borde cian sutil *"Aegis operando"* y botón **🖐️ Tomar control**.
  - En modo `User`: captura clics proporcionales a `1280x800`, rueda de scroll y teclado sobre el `<canvas>`/`<img>` del stream y los envía por `/ws/browser`, mostrando botón destacado **🤖 Devolver control a Aegis**.
- **Sub-panel Inspector colapsable:** muestra las últimas peticiones de red (`network_log` con método, status HTTP y tiempo) y el snapshot de elementos interactivos (`[ref=N]`) para depuración o inspección rápida de una página.

### 3. Acceso Manual Directo
- Agregar ícono `Globe` ("Navegador") en el header de `ChatTerminal.tsx` para que el usuario pueda abrir el navegador integrado dentro de Aegis cuando quiera (por ejemplo, para dejar iniciada su sesión en un sitio antes de pedirle una tarea 24/7 a Aegis).

## Reglas Críticas para el Implementador

- No usar nunca el nombre `"Handoff"` en componentes, textos ni i18n; usar **Navegador de Aegis** / **Aegis Browser**.
- Cargar `IntegratedBrowserPanel` con `React.lazy()` (`CORE-404`) para no sumar peso al bundle inicial cuando el navegador está cerrado.
- Al desmontar o cerrar el panel, pausar el envío de frames de alta frecuencia o degradar a miniatura de baja tasa para ahorrar CPU/ancho de banda.

## Acceptance Criteria

- [ ] Mientras Aegis navega, `BrowserLivePill` muestra el progreso de forma no intrusiva y un clic despliega el Split-Screen junto al chat (o vista adaptable en pantallas móviles).
- [ ] Al pulsar **Tomar control**, los eventos de clic, scroll y teclado sobre el visor se transmiten con coordenadas normalizadas a `/ws/browser`; al pulsar **Devolver a Aegis**, el agente puede continuar.
- [ ] Si el motor entra en `WaitingUserTakeover` (ej. 2FA o CAPTCHA), el indicador alerta claramente al usuario para intervenir manualmente.
- [ ] Tests Vitest para `BrowserLivePill`, transición `Agent` ↔ `User` en `browserSlice` y escalado de coordenadas de mouse en `IntegratedBrowserPanel`.
- [ ] `npx tsc --noEmit` y `npm test` en `shell/ui` en verde.
