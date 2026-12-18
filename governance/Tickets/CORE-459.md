# CORE-459 — Linux x86_64 compilado contra un baseline de glibc compatible

**Tipo:** fix
**Prioridad:** Crítica
**Épica:** Governance & Tooling
**Estado:** ✅ Done
**Asignado a:** DevOps Engineer

---

## Problema

El release estable `v0.3.0` se publicó con un `ank-server` Linux x86_64 que no
arranca en un VPS con una glibc más antigua:

```
/usr/local/bin/ank-server: /lib/x86_64-linux-gnu/libm.so.6:
version `GLIBC_2.43' not found (required by /usr/local/bin/ank-server)
```

Causa raíz: el job `build-linux-x86_64` de `.github/workflows/publish-native.yml`
corría en `ubuntu-latest`. Desde finales de 2026 esa etiqueta resuelve a Ubuntu
26.04, que trae **glibc 2.43**. El binario se enlaza dinámicamente contra esa
versión y el *dynamic loader* lo rechaza en cualquier host con glibc anterior
(Ubuntu 22.04/24.04, Debian 12, etc.). El servicio entra en `activating
(auto-restart)` con `status=1/FAILURE` y el instalador termina con un genérico
*health check timed out* en lugar de explicar el problema.

Agravante: `aegis update` reportaba **"Actualización completada"** aunque el
binario recién descargado no pudiera ejecutarse, porque `systemctl start`
devuelve éxito para una unidad `Type=simple` que muere al instante.

## Solución implementada

1. **Baseline de compilación** (`publish-native.yml`):
   - `build-linux-x86_64` pasa de `ubuntu-latest` a **`ubuntu-22.04`**
     (glibc **2.35**), compatible con Ubuntu 22.04+/Debian 12+.
   - `build-linux-arm64` mantiene `ubuntu-24.04-arm` (glibc 2.39, único runner
     ARM hospedado) pero declara su baseline explícito.
2. **Verificación en CI**: nuevo paso *Verify glibc baseline* que inspecciona
   los símbolos `GLIBC_*` con `objdump -T` y falla el job si el binario requiere
   una versión superior al baseline del job (`2.35` en x86_64, `2.39` en ARM64).
   Así una futura actualización de runner no vuelve a subir el mínimo en
   silencio.
3. **Fallo temprano y claro** (`install.sh`): tras extraer los binarios, ejecuta
   `ank-server --version`; si falla, aborta antes de instalar el servicio e
   imprime el error del loader y la glibc del host.
4. **Update seguro** (`installer/aegis`):
   - Valida el binario descargado **antes** de reemplazar el actual; si no
     ejecuta, conserva el binario viejo y sale con error.
   - Tras `systemctl start`, revalida `$BIN_PATH --version` para no reportar
     como completada una actualización que dejó el servicio caído.
5. **Protoc moderno en Linux** (incidente del primer intento de `v0.3.1`):
   el `protobuf-compiler` de Ubuntu 22.04 es 3.12 y rechaza los campos
   `proto3 optional` (`--experimental_allow_proto3_optional was not set`). Se
   quita del `apt` y se instala con `taiki-e/install-action` (igual que el job
   de Windows) en los builds Linux x86_64 y ARM64.
6. **Aislamiento de caché por imagen de runner** (segundo intento de `v0.3.1`):
   `actions-rust-lang/setup-rust-toolchain` activa por defecto su propia caché
   (`Swatinem/rust-cache`) **sin discriminador de imagen de runner**. Eso hizo
   que objetos compilados en Ubuntu 26.04 (glibc 2.43) se restauraran en
   Ubuntu 22.04 (glibc 2.35) y el link fallara con `__isoc23_strtol`,
   `__isoc23_strtoul` y `__cxa_call_terminate` indefinidos. Se desactiva esa
   caché embebida (`cache: "false"`) en los 5 jobs y se deja solo la caché
   explícita `Swatinem/rust-cache` con clave versionada por baseline
   (`linux-x86_64-glibc235-v1`, `linux-arm64-glibc239-v1`), forzando un rebuild
   limpio.
7. **Kernels AVX512-FP16 desactivados en x86_64** (tercer intento de `v0.3.1`):
   con la caché ya limpia, GCC 11 de Ubuntu 22.04 falla al compilar `numkong`
   (`cc1: error: attribute 'avx512fp16' argument 'target' is unknown`). El
   probe de `numkong` activa `NK_TARGET_SAPPHIREAMX` con solo `-mamx-*`, pero
   sus headers emiten un `target("avx512fp16")` que requiere GCC ≥ 12. Se
   fuerzan `NK_TARGET_SAPPHIRE=0` y `NK_TARGET_SAPPHIREAMX=0` en el build de
   x86_64; el dispatch dinámico cae a los kernels Haswell/Skylake/Icelake.

## Criterios de aceptación

- [x] `build-linux-x86_64` corre en `ubuntu-22.04` (glibc 2.35).
- [x] Paso de verificación falla si algún símbolo `GLIBC_*` supera el baseline.
- [x] `install.sh` aborta con diagnóstico si el binario no puede ejecutarse.
- [x] `aegis update` conserva el binario anterior y falla si el nuevo no ejecuta.
- [x] Los builds Linux usan un `protoc` moderno (`taiki-e/install-action`), no el 3.12 de Ubuntu 22.04.
- [x] La caché de Rust está aislada por baseline/imagen (sin caché embebida sin clave).
- [x] `numkong` compila con GCC 11 (kernels AVX512-FP16/AMX desactivados).
- [x] CI en verde en el PR.
- [x] Release `v0.3.1` recompilado y verificado en un host con glibc < 2.43.

## Reconciliación (2026-12-18)

- PR #408 mergeado en `main` con CI en verde.
- Tag `v0.3.1` apunta al merge commit `cbc5504` (con el fix de `numkong` para GCC 11).
- Release `v0.3.1` publicada como Latest; la verificación manual en un host con glibc < 2.43 no está registrada en este ticket.

## Verification

```bash
# En el runner (o localmente sobre el binario empaquetado):
objdump -T target/release/ank-server | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1
# esperado en x86_64: GLIBC_2.35 (o menor)

# En el host destino:
ldd --version | head -1
/usr/local/bin/ank-server --version

# Simulación del guard del instalador (mensaje esperado si hay mismatch):
/usr/local/bin/ank-server --version || echo "binario incompatible"
```
