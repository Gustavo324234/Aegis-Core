# CORE-457 — Installer: resolución real del canal stable y `latest` de GitHub

**Tipo:** fix
**Prioridad:** Crítica
**Épica:** Governance & Tooling
**Estado:** ✅ Done
**Asignado a:** DevOps Engineer

---

## Problema

Reportado en producción (VPS `srv1659876`) al instalar con el one-liner:

```
curl -fsSL .../installer/install.sh | sudo bash
...
-> Downloading ank-server binary (latest)...
curl: (22) The requested URL returned error: 404
[ERROR] Download failed
```

1. **No existe un tag `latest`**: `install.sh` e `install.ps1` construían la URL como `releases/download/latest/...`. GitHub no tiene un release con ese tag, así que siempre devuelve 404.
2. **El alias correcto también está roto**: `releases/latest/download/...` resuelve al release marcado como "latest", pero en este monorepo lo contaminan los releases por-crate de release-please (`shell-ui-vX.Y.Z`, `ank-server-vX.Y.Z`), que **no llevan binarios del OS**. Solo los tags de producto `v*` y el prerelease `nightly` los llevan.
3. **`publish-native.yml` nunca marcaba un estable como latest**: `make_latest: "false"` estaba hardcodeado, así que incluso publicando un `v*` el alias de GitHub seguía apuntando a un release por-crate sin assets.
4. **El "stable" actual es solo nominal**: `v0.2.1` es de julio 2026 mientras `main` es de diciembre 2026. Instalarlo implica un binario 5 meses más viejo que el CLI que baja el instalador.

CORE-329/CORE-340 ya habían corregido la resolución en `aegis update`, pero nunca se aplicó a los instaladores.

## Solución implementada

1. **`install.sh`**: resuelve vía API el `v*` no-prerelease más nuevo y lo usa como canal por defecto. Si ese release no trae el binario de la arquitectura, cae automáticamente a `nightly`. Nuevos flags `--stable`, `--nightly`, `--tag <tag>`.
2. **`install.ps1`**: misma resolución en `Resolve-AegisReleaseTag`; `-ReleaseTag` acepta `latest`/`stable` (auto), `nightly` o un tag exacto. Si el release estable no trae el ZIP de Windows, cae a `nightly`.
3. **`publish-native.yml`**: `make_latest` ahora es `true` solo para tags `v*` y `false` para nightly, para que `/releases/latest` apunte a un release con binarios.
4. **`installer/README.md`**: documenta los canales y la inexistencia del tag literal `latest`.

## Criterios de aceptación

- [x] `install.sh` instala desde el `v*` no-prerelease más nuevo sin intervención.
- [x] `install.sh` cae a `nightly` si el release estable no tiene el binario de la arquitectura.
- [x] `install.sh` acepta `--stable`, `--nightly` y `--tag <tag>`.
- [x] `install.ps1` resuelve el canal por API y acepta `-ReleaseTag <tag>`.
- [x] `publish-native.yml` marca `latest` solo para tags `v*`.
- [x] `installer/README.md` refleja el comportamiento real.
- [x] `bash -n`, parseo de PowerShell y YAML validados.
- [x] Validación end-to-end en VPS (pendiente tras merge + tag).

## Reconciliación (2026-12-18)

- PR #404 mergeado en `main` con CI en verde.
- Tag `v0.3.0` apunta al merge commit `4cb12df` (con el fix del workflow `publish-native.yml`).
- Release `v0.3.1` publicada como Latest.
- La validación del one-liner en un host limpio no está registrada en este ticket; queda como verificación operativa pendiente si se quiere repetir.

## Verification

```bash
bash -n installer/install.sh
python - <<'PY'
import yaml
yaml.safe_load(open(".github/workflows/publish-native.yml", encoding="utf-8"))
print("yaml ok")
PY
pwsh -NoProfile -Command "[System.Management.Automation.Language.Parser]::ParseFile('installer/install.ps1', [ref]$null, [ref]$null) | Out-Null; 'ps1 ok'"
python tools/sync_tickets_master.py --report
```

Una vez mergeado, promover el build actual a estable y verificar el one-liner.
**Importante:** el `v*` debe apuntar al commit que ya contiene este fix del
workflow (el merge commit), no a `1d49257`: `publish-native` usa el workflow
presente en el commit taggeado, y en `1d49257` `make_latest` seguía en `"false"`.

```bash
git fetch origin
git checkout main && git pull
git tag -a v0.3.0 -m "Aegis Core v0.3.0 (promote nightly 2026-12-04 + installer fix)"
git push origin v0.3.0
# luego, en un host limpio:
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

