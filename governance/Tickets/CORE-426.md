# CORE-426: Regla de Firewall de Windows para el sandbox LAN (QA-11)

- **Tipo:** chore
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** DevOps + Usuario (aprobación UAC)

---

## Description

El server escucha en `0.0.0.0:8090` y `/health` responde 200 desde la PC, pero Windows Firewall tiene los tres perfiles activos y **0 reglas inbound Allow**. El celular no puede alcanzar la IP LAN `192.168.1.8:8090` sin una excepción explícita.

## Fix propuesto

Crear la regla de entrada (requiere Administrator). Se agregó `tools/agent_sandbox/allow_firewall.ps1`, que se auto-eleva vía UAC y crea/habilita la regla de forma idempotente:

```powershell
powershell -ExecutionPolicy Bypass -File tools\agent_sandbox\allow_firewall.ps1
```

O directamente, desde una consola de Administrador:

```powershell
New-NetFirewallRule -DisplayName "Aegis Sandbox 8090 (LAN)" -Direction Inbound -Protocol TCP -LocalPort 8090 -Action Allow -Profile Private
```

Si la red se detecta como Pública, repetir con `-Profile Public` o marcar la red como Privada.

**Estado de la sesión:** el intento desde el agente devolvió `Acceso denegado` (sin UAC), así que queda pendiente de aprobación del usuario. No se activó ningún perfil ni se relajaron otras reglas.

## Acceptance Criteria

- [ ] `Get-NetFirewallRule -DisplayName "Aegis Sandbox 8090 (LAN)"` existe y está habilitada.
- [ ] El navegador del celular abre `http://192.168.1.8:8090/health` y responde `{"status":"Online"}`.
- [ ] La regla queda documentada para futuras instalaciones del sandbox.
