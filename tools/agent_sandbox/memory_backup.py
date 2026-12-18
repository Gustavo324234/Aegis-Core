"""Backup y restore local de la memoria del sandbox (CORE-430).

Python puro, sin dependencias ni compilación. Por defecto NO incluye
``chat_history`` en los backups (bloqueo CORE-428).

Uso:
    python tools/agent_sandbox/memory_backup.py backup [--include-chat] [--include-tenant-db]
    python tools/agent_sandbox/memory_backup.py list
    python tools/agent_sandbox/memory_backup.py verify <id>
    python tools/agent_sandbox/memory_backup.py restore <id> [--dry-run] [--mode merge]

``--include-tenant-db`` agrega un snapshot de las bases SQLCipher de cada tenant
(``server_data/users/<tenant>/memory.db`` y su ``-wal``). Los archivos se copian
tal cual, ya cifrados por SQLCipher; nunca se descifran ni se guarda la llave.
"""

from __future__ import annotations

import argparse
import base64
import binascii
import hashlib
import json
import os
import re
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

BASE_DIR = Path(__file__).resolve().parent
DEFAULT_MEMORY_FILE = BASE_DIR / "workspace" / "aegis_memory.json"
DEFAULT_BACKUP_DIR = BASE_DIR / "backups"
DEFAULT_SERVER_DATA_DIR = BASE_DIR / "server_data"

FORMAT_ID = "aegis-memory-backup"
SCHEMA_VERSION = 2
SUPPORTED_SCHEMAS = (1, 2)

LIST_KEYS: Tuple[str, ...] = ("facts", "ledger", "reminders")
CHAT_KEY = "chat_history"
TENANT_DB_KEY = "tenant_dbs"
TENANT_DB_FILES: Tuple[str, ...] = ("memory.db", "memory.db-wal")
SCALAR_KEYS: Tuple[str, ...] = ("compacted_summary", "last_consolidated_turn_count")
DEFAULT_INCLUDED: Tuple[str, ...] = LIST_KEYS + SCALAR_KEYS
KNOWN_KEYS = DEFAULT_INCLUDED + (CHAT_KEY, TENANT_DB_KEY)

_SAFE_TENANT_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")
_SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
_TENANT_FILE_B64_MAX = 128 * 1024 * 1024


class BackupError(RuntimeError):
    """Error de usuario: archivo faltante, checksum inválido, esquema extraño, etc."""


def default_memory_data() -> Dict[str, Any]:
    """Espejo de PersonalMemoryStore._default_data() sin importar sandbox.py."""
    return {
        "facts": [],
        "ledger": [],
        "reminders": [],
        "chat_history": [],
        "compacted_summary": "",
        "last_consolidated_turn_count": 0,
    }


def _canonical(value: Any) -> str:
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def _checksum(data: Dict[str, Any]) -> str:
    return hashlib.sha256(_canonical(data).encode("utf-8")).hexdigest()


def _clone(value: Any) -> Any:
    return json.loads(json.dumps(value, ensure_ascii=False))


def atomic_write_bytes(path: Path, content: bytes) -> None:
    """Escribe con fsync + os.replace para no dejar archivos a medias."""
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(
        prefix=f".{path.name}.", suffix=".tmp", dir=str(path.parent)
    )
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(content)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_name, path)
    except BaseException:
        try:
            Path(tmp_name).unlink(missing_ok=True)
        except OSError:
            pass
        raise


def atomic_write_text(path: Path, text: str) -> None:
    """Escribe con fsync + os.replace para no dejar backups a medias."""
    atomic_write_bytes(path, text.encode("utf-8"))


def load_memory(path: Path) -> Optional[Dict[str, Any]]:
    if not path.exists():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise BackupError(f"No se pudo leer la memoria {path}: {exc}") from exc
    if not isinstance(data, dict):
        raise BackupError(f"La memoria {path} no contiene un objeto JSON.")
    return data


def validate_payload_data(data: Dict[str, Any]) -> None:
    unknown = sorted(set(data) - set(KNOWN_KEYS))
    if unknown:
        raise BackupError(f"Claves desconocidas en el backup: {', '.join(unknown)}")
    for key in LIST_KEYS + (CHAT_KEY,):
        if key in data and not isinstance(data[key], list):
            raise BackupError(f"El campo '{key}' del backup debe ser una lista.")
    if "compacted_summary" in data and not isinstance(data["compacted_summary"], str):
        raise BackupError("El campo 'compacted_summary' del backup debe ser texto.")
    if "last_consolidated_turn_count" in data:
        value = data["last_consolidated_turn_count"]
        if isinstance(value, bool) or not isinstance(value, int) or value < 0:
            raise BackupError("'last_consolidated_turn_count' debe ser un entero >= 0.")
    if TENANT_DB_KEY in data:
        validate_tenant_dbs(data[TENANT_DB_KEY])


def _sha256_bytes(content: bytes) -> str:
    return hashlib.sha256(content).hexdigest()


def _is_safe_tenant(name: Any) -> bool:
    return isinstance(name, str) and bool(_SAFE_TENANT_RE.match(name)) and name not in (".", "..")


def collect_tenant_dbs(
    server_data_dir: Path = DEFAULT_SERVER_DATA_DIR,
    tenants: Optional[List[str]] = None,
) -> List[Dict[str, Any]]:
    """Lee las bases SQLCipher de cada tenant sin descifrarlas (ya van cifradas)."""
    users_dir = server_data_dir / "users"
    if not users_dir.is_dir():
        if tenants:
            raise BackupError(f"No existe {users_dir}; no hay TenantDB para respaldar.")
        return []
    selected = None if tenants is None else set(tenants)
    entries: List[Dict[str, Any]] = []
    for tenant_dir in sorted(p for p in users_dir.iterdir() if p.is_dir()):
        tenant = tenant_dir.name
        if not _is_safe_tenant(tenant):
            continue
        if selected is not None and tenant not in selected:
            continue
        files: List[Dict[str, Any]] = []
        for name in TENANT_DB_FILES:
            path = tenant_dir / name
            if path.is_symlink() or not path.is_file():
                continue
            raw = path.read_bytes()
            files.append(
                {
                    "name": name,
                    "size": len(raw),
                    "sha256": _sha256_bytes(raw),
                    "content_b64": base64.b64encode(raw).decode("ascii"),
                }
            )
        if files:
            entries.append({"tenant": tenant, "files": files})
    if selected is not None:
        missing = sorted(selected - {entry["tenant"] for entry in entries})
        if missing:
            raise BackupError(f"No se encontró TenantDB para: {', '.join(missing)}.")
    return entries


def validate_tenant_dbs(value: Any) -> None:
    if not isinstance(value, list):
        raise BackupError("El campo 'tenant_dbs' debe ser una lista.")
    seen_tenants = set()
    for entry in value:
        if not isinstance(entry, dict):
            raise BackupError("Cada entrada de 'tenant_dbs' debe ser un objeto.")
        tenant = entry.get("tenant")
        if not _is_safe_tenant(tenant):
            raise BackupError(f"Nombre de tenant inválido en el backup: {tenant!r}.")
        if tenant in seen_tenants:
            raise BackupError(f"Tenant duplicado en el backup: {tenant}.")
        seen_tenants.add(tenant)
        files = entry.get("files")
        if not isinstance(files, list) or not files:
            raise BackupError(f"El tenant '{tenant}' del backup no tiene archivos.")
        seen_names = set()
        for item in files:
            if not isinstance(item, dict):
                raise BackupError(f"Archivo inválido en el tenant '{tenant}'.")
            name = item.get("name")
            if name not in TENANT_DB_FILES or name in seen_names:
                raise BackupError(
                    f"Archivo no permitido en el tenant '{tenant}': {name!r}."
                )
            seen_names.add(name)
            digest = item.get("sha256")
            if not isinstance(digest, str) or not _SHA256_RE.match(digest):
                raise BackupError(f"SHA-256 inválido para '{tenant}/{name}'.")
            encoded = item.get("content_b64")
            if not isinstance(encoded, str) or len(encoded) > _TENANT_FILE_B64_MAX:
                raise BackupError(f"Contenido inválido para '{tenant}/{name}'.")
            try:
                raw = base64.b64decode(encoded, validate=True)
            except (binascii.Error, ValueError) as exc:
                raise BackupError(f"Base64 inválido para '{tenant}/{name}'.") from exc
            size = item.get("size")
            if isinstance(size, bool) or not isinstance(size, int) or size != len(raw):
                raise BackupError(f"Tamaño inválido para '{tenant}/{name}'.")
            if _sha256_bytes(raw) != digest:
                raise BackupError(
                    f"SHA-256 inválido para '{tenant}/{name}': el snapshot está corrupto o fue modificado."
                )


def restore_tenant_dbs(
    entries: List[Dict[str, Any]],
    server_data_dir: Path = DEFAULT_SERVER_DATA_DIR,
) -> None:
    """Reescribe las bases cifradas tal cual estaban en el snapshot."""
    for entry in entries:
        tenant = entry["tenant"]
        target_dir = server_data_dir / "users" / tenant
        present = {item["name"] for item in entry["files"]}
        for name in TENANT_DB_FILES + ("memory.db-shm",):
            if name not in present:
                try:
                    (target_dir / name).unlink(missing_ok=True)
                except OSError:
                    pass
        for item in entry["files"]:
            raw = base64.b64decode(item["content_b64"], validate=True)
            if _sha256_bytes(raw) != item["sha256"]:
                raise BackupError(
                    f"SHA-256 inválido para '{tenant}/{item['name']}' al restaurar."
                )
            atomic_write_bytes(target_dir / item["name"], raw)


def create_backup(
    memory_file: Path = DEFAULT_MEMORY_FILE,
    backup_dir: Path = DEFAULT_BACKUP_DIR,
    include_chat: bool = False,
    now: Optional[datetime] = None,
    include_tenant_db: bool = False,
    server_data_dir: Path = DEFAULT_SERVER_DATA_DIR,
    tenants: Optional[List[str]] = None,
) -> Tuple[Path, str]:
    """Crea un backup versionado. Devuelve (ruta, checksum)."""
    memory = load_memory(memory_file)
    if memory is None:
        raise BackupError(
            f"No existe {memory_file}; no hay memoria que respaldar."
        )

    included = list(DEFAULT_INCLUDED)
    if include_chat:
        included.append(CHAT_KEY)
    data = {key: _clone(memory[key]) for key in included if key in memory}
    if include_tenant_db:
        tenant_entries = collect_tenant_dbs(server_data_dir, tenants)
        if not tenant_entries:
            raise BackupError(
                f"No se encontraron TenantDB en {server_data_dir / 'users'}."
            )
        included.append(TENANT_DB_KEY)
        data[TENANT_DB_KEY] = tenant_entries
    validate_payload_data(data)

    moment = now or datetime.now(timezone.utc)
    stamp = moment.strftime("%Y%m%dT%H%M%S%fZ")
    checksum = _checksum(data)
    payload = {
        "schema": SCHEMA_VERSION,
        "created_at": moment.isoformat(timespec="microseconds").replace("+00:00", "Z"),
        "source": str(memory_file),
        "included": included,
        "data": data,
    }
    wrapper = {
        "format": FORMAT_ID,
        "checksum": checksum,
        "payload": payload,
    }
    target = backup_dir / f"aegis_memory_{stamp}_{checksum[:8]}.json"
    counter = 2
    while target.exists():
        target = backup_dir / f"aegis_memory_{stamp}_{checksum[:8]}_{counter}.json"
        counter += 1
    atomic_write_text(
        target, json.dumps(wrapper, indent=2, ensure_ascii=False) + "\n"
    )
    return target, checksum


def load_backup(path: Path) -> Tuple[Dict[str, Any], Dict[str, Any]]:
    """Verifica formato, esquema y checksum. Devuelve (payload, data)."""
    try:
        wrapper = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise BackupError(f"No se pudo leer el backup {path}: {exc}") from exc
    if not isinstance(wrapper, dict) or wrapper.get("format") != FORMAT_ID:
        raise BackupError(f"{path.name} no es un backup Aegis.")
    payload = wrapper.get("payload")
    if not isinstance(payload, dict):
        raise BackupError(f"{path.name} no tiene payload.")
    schema = payload.get("schema")
    if schema not in SUPPORTED_SCHEMAS:
        raise BackupError(
            f"Esquema {schema!r} no soportado (se espera {SCHEMA_VERSION})."
        )
    data = payload.get("data")
    if not isinstance(data, dict):
        raise BackupError(f"{path.name} no tiene datos de memoria.")
    expected = wrapper.get("checksum")
    if not isinstance(expected, str) or _checksum(data) != expected:
        raise BackupError(
            f"Checksum inválido en {path.name}: el backup está corrupto o fue modificado."
        )
    if schema == 1 and TENANT_DB_KEY in data:
        raise BackupError(
            f"{path.name} declara esquema 1 pero incluye TenantDB (esquema 2)."
        )
    validate_payload_data(data)
    return payload, data


def resolve_backup(backup_dir: Path, identifier: str) -> Path:
    """Acepta ruta completa, nombre de archivo, stem o prefijo único."""
    direct = Path(identifier)
    if direct.is_file():
        return direct
    candidates = [
        backup_dir / identifier,
        backup_dir / f"{identifier}.json",
    ]
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    matches = sorted(backup_dir.glob(f"{identifier}*.json"))
    if len(matches) == 1:
        return matches[0]
    if len(matches) > 1:
        raise BackupError(
            f"El prefijo '{identifier}' es ambiguo ({len(matches)} backups)."
        )
    raise BackupError(f"No se encontró el backup '{identifier}' en {backup_dir}.")


def list_backups(backup_dir: Path) -> List[Tuple[Path, Optional[Dict[str, Any]], str]]:
    """Devuelve (ruta, payload o None, estado) ordenados por nombre."""
    entries: List[Tuple[Path, Optional[Dict[str, Any]], str]] = []
    if not backup_dir.exists():
        return entries
    for path in sorted(backup_dir.glob("*.json")):
        try:
            payload, _ = load_backup(path)
            entries.append((path, payload, "ok"))
        except BackupError as exc:
            entries.append((path, None, f"INVALID: {exc}"))
    return entries


def _identity(item: Any) -> str:
    if isinstance(item, dict) and "id" in item:
        return "id:" + str(item["id"])
    return "json:" + _canonical(item)


def apply_backup(
    current: Dict[str, Any], data: Dict[str, Any], mode: str
) -> Dict[str, Any]:
    """Aplica el backup preservando las claves que el backup no incluye."""
    result = {key: _clone(value) for key, value in current.items()}

    if mode == "replace":
        for key, value in data.items():
            if key == TENANT_DB_KEY:
                continue
            result[key] = _clone(value)
    elif mode == "merge":
        for key in LIST_KEYS + (CHAT_KEY,):
            if key not in data:
                continue
            existing = result.get(key)
            if not isinstance(existing, list):
                existing = []
            seen = {_identity(item) for item in existing}
            for item in data[key]:
                ident = _identity(item)
                if ident in seen:
                    continue
                existing.append(_clone(item))
                seen.add(ident)
            result[key] = existing
        if data.get("compacted_summary"):
            result["compacted_summary"] = data["compacted_summary"]
        if "last_consolidated_turn_count" in data:
            result["last_consolidated_turn_count"] = max(
                int(result.get("last_consolidated_turn_count") or 0),
                int(data["last_consolidated_turn_count"]),
            )
    else:
        raise BackupError(f"Modo de restore desconocido: {mode}")

    defaults = default_memory_data()
    for key, value in defaults.items():
        result.setdefault(key, _clone(value))
    return result


def summarize(data: Dict[str, Any]) -> str:
    """Solo cantidades y escalares: nunca imprime contenido de memoria."""
    parts = []
    for key in LIST_KEYS + (CHAT_KEY,):
        if key in data:
            parts.append(f"{key}={len(data[key])}")
    if "compacted_summary" in data:
        parts.append(
            f"compacted_summary={'sí' if data['compacted_summary'] else 'no'}"
        )
    if "last_consolidated_turn_count" in data:
        parts.append(f"turnos={data['last_consolidated_turn_count']}")
    if TENANT_DB_KEY in data:
        entries = data[TENANT_DB_KEY]
        file_count = sum(len(entry.get("files", [])) for entry in entries)
        parts.append(f"tenant_dbs={len(entries)}({file_count} archivos)")
    return ", ".join(parts)


def restore_backup(
    identifier: str,
    memory_file: Path = DEFAULT_MEMORY_FILE,
    backup_dir: Path = DEFAULT_BACKUP_DIR,
    mode: str = "replace",
    dry_run: bool = False,
    include_chat: bool = False,
    server_data_dir: Path = DEFAULT_SERVER_DATA_DIR,
) -> Dict[str, Any]:
    """Restaura un backup. Nunca escribe si dry_run=True."""
    path = resolve_backup(backup_dir, identifier)
    _, data = load_backup(path)
    current = load_memory(memory_file) or default_memory_data()
    restored = apply_backup(current, data, mode)
    tenant_entries = data.get(TENANT_DB_KEY) or []
    restore_tenants = mode == "replace" and bool(tenant_entries)

    result: Dict[str, Any] = {
        "backup": path.name,
        "mode": mode,
        "dry_run": dry_run,
        "current": summarize(current),
        "restored": summarize(restored),
        "tenant_dbs": [entry["tenant"] for entry in tenant_entries],
        "tenant_dbs_restored": False,
        "safety_backup": None,
    }
    if dry_run:
        return result

    has_existing_tenant = any(
        (server_data_dir / "users" / entry["tenant"]).is_dir()
        for entry in tenant_entries
    )
    result["safety_backup"] = create_backup(
        memory_file=memory_file,
        backup_dir=backup_dir,
        include_chat=include_chat,
        include_tenant_db=restore_tenants and has_existing_tenant,
        server_data_dir=server_data_dir,
    )[0].name
    atomic_write_text(
        memory_file, json.dumps(restored, indent=2, ensure_ascii=False) + "\n"
    )
    if restore_tenants:
        restore_tenant_dbs(tenant_entries, server_data_dir)
        result["tenant_dbs_restored"] = True
    return result


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Backup y restore de aegis_memory.json (CORE-430)"
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_backup = sub.add_parser("backup", help="Crea un backup versionado")
    p_backup.add_argument("--include-chat", action="store_true")
    p_backup.add_argument(
        "--include-tenant-db",
        action="store_true",
        help="Incluye snapshot cifrado de las TenantDB (server_data/users/*/memory.db)",
    )
    p_backup.add_argument(
        "--server-data-dir", type=Path, default=DEFAULT_SERVER_DATA_DIR
    )
    p_backup.add_argument(
        "--tenant",
        action="append",
        dest="tenants",
        help="Limitar el snapshot a este tenant (repetible)",
    )
    p_backup.add_argument("--memory-file", type=Path, default=DEFAULT_MEMORY_FILE)
    p_backup.add_argument("--backup-dir", type=Path, default=DEFAULT_BACKUP_DIR)

    p_list = sub.add_parser("list", help="Lista backups y su estado")
    p_list.add_argument("--backup-dir", type=Path, default=DEFAULT_BACKUP_DIR)

    p_verify = sub.add_parser("verify", help="Verifica checksum y esquema")
    p_verify.add_argument("id")
    p_verify.add_argument("--backup-dir", type=Path, default=DEFAULT_BACKUP_DIR)

    p_restore = sub.add_parser("restore", help="Restaura un backup")
    p_restore.add_argument("id")
    p_restore.add_argument("--mode", choices=("replace", "merge"), default="replace")
    p_restore.add_argument("--dry-run", action="store_true")
    p_restore.add_argument("--include-chat", action="store_true")
    p_restore.add_argument(
        "--server-data-dir", type=Path, default=DEFAULT_SERVER_DATA_DIR
    )
    p_restore.add_argument("--memory-file", type=Path, default=DEFAULT_MEMORY_FILE)
    p_restore.add_argument("--backup-dir", type=Path, default=DEFAULT_BACKUP_DIR)

    return parser


def main(argv: Optional[List[str]] = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "backup":
            path, checksum = create_backup(
                memory_file=args.memory_file,
                backup_dir=args.backup_dir,
                include_chat=args.include_chat,
                include_tenant_db=args.include_tenant_db,
                server_data_dir=args.server_data_dir,
                tenants=args.tenants,
            )
            print(f"[OK] Backup: {path.name}")
            print(
                f"     sha256={checksum}  include_chat={args.include_chat}"
                f"  include_tenant_db={args.include_tenant_db}"
            )
            return 0

        if args.command == "list":
            entries = list_backups(args.backup_dir)
            if not entries:
                print(f"[INFO] No hay backups en {args.backup_dir}.")
                return 0
            for path, payload, state in entries:
                if payload is None:
                    print(f"[INVALID] {path.name}: {state}")
                    continue
                included = ",".join(payload.get("included", []))
                print(
                    f"{path.name}  {payload.get('created_at')}  "
                    f"[{included}]  {path.stat().st_size} bytes"
                )
            return 0

        if args.command == "verify":
            path = resolve_backup(args.backup_dir, args.id)
            payload, data = load_backup(path)
            print(f"[OK] {path.name}: esquema={payload['schema']}  {summarize(data)}")
            return 0

        result = restore_backup(
            identifier=args.id,
            memory_file=args.memory_file,
            backup_dir=args.backup_dir,
            mode=args.mode,
            dry_run=args.dry_run,
            include_chat=args.include_chat,
            server_data_dir=args.server_data_dir,
        )
        label = "DRY-RUN" if result["dry_run"] else "OK"
        print(f"[{label}] backup={result['backup']} mode={result['mode']}")
        print(f"  antes: {result['current']}")
        print(f"  despues: {result['restored']}")
        if result["tenant_dbs"]:
            state = "restauradas" if result["tenant_dbs_restored"] else "sin cambios"
            print(
                f"  tenant_dbs={len(result['tenant_dbs'])}({state}): "
                f"{', '.join(result['tenant_dbs'])}"
            )
        if result["safety_backup"]:
            print(f"  safety_backup={result['safety_backup']}")
        return 0
    except BackupError as exc:
        print(f"[ERROR] {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
