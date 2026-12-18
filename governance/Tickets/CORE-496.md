# CORE-496: Ejecutor de comandos unificado y seguro (sin shell interpolation)

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer

---

## Description

Unificar la ejecución de comandos en un único camino seguro basado en allowlist de argv (sin `cmd /C` ni `sh -c` para comandos de herramientas), con bloqueo de operadores de shell, cwd controlado, timeout real y salida acotada. Eliminar auto-installs privilegiados (`sudo`/`apt-get`) del camino de herramientas. Conectar los stubs de syscalls al executor seguro.

## Acceptance Criteria

- [x] Las tools de comando usan el executor seguro (argv) y no interpolan strings en shell.
- [x] Se bloquean operadores/metacaracteres de encadenamiento y redirección no permitida.
- [x] No hay auto-install de paquetes con privilegios desde el loop de agente.
- [x] Timeout y truncado están documentados y coinciden con el comportamiento real.
- [x] Tests cubren allowlist, rechazo de metacaracteres, timeout y truncado.

## Implementation Notes

- `ank_core::executor::command`: parser de argv sin shell, allowlist compartida (`DEFAULT_ALLOWED_PROGRAMS`), validación de operadores/metacaracteres (`;`, `&&`, `||`, `|`, `&`, `>`, `<`, `$`, backticks, newlines), bloqueo de `..`, timeout real con kill del hijo (`kill_on_drop`) y truncado UTF-8 seguro a 8KB por stream (`stdout_truncated`/`stderr_truncated`).
- Builtins seguros (`echo`, `pwd`, `ls`, `cat`, `head`, `tail`) reemplazan los builtins de `cmd`/`sh` y restringen rutas al workspace.
- `execute_command`, `TerminalExecutor` y `Syscall::Exec` usan el mismo executor; se eliminó el bloque de auto-instalación con `apt-get`/`sudo`.
- Descripción de la tool y prompt de specialist actualizados: timeout por defecto 300s (`AEGIS_COMMAND_TIMEOUT`), 8KB por stream, sin instalación automática de paquetes.
- Tests: `executor::command::tests::*`, `executor::terminal::tests::*`, `chal::tests::test_execute_command_rejects_shell_operators_and_non_allowlisted`, `chal::tests::test_execute_command_configurable_timeout`, `syscalls::tests::test_syscall_exec_uses_safe_executor`.
