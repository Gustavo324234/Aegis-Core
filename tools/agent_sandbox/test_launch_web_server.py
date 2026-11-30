import os
import tempfile
import unittest
from pathlib import Path

from tools.agent_sandbox.launch_web_server import (
    bootstrap_sandbox_env,
    is_server_binary_stale,
    is_ui_dist_stale,
    parse_env_vars,
    resolve_http_port,
    resolve_sandbox_env,
    select_ank_server_binary,
    sync_sandbox_env,
)


class LaunchWebServerTests(unittest.TestCase):
    def test_bootstrap_sandbox_env_isolates_ports_and_carries_root_keys(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".env").write_text(
                'OPENROUTER_API_KEYS=sk-or-fake-1\nGEMINI_API_KEYS="g-fake-2"\nUNRELATED=ignored\n',
                encoding="utf-8",
            )
            target = root / "tools" / "agent_sandbox" / ".env"
            created = bootstrap_sandbox_env(root, target)
            self.assertEqual(created, target)
            parsed = parse_env_vars(created)

            self.assertEqual(parsed["AEGIS_HTTP_PORT"], "8090")
            self.assertEqual(parsed["ANK_HTTP_PORT"], "8090")
            self.assertEqual(parsed["AEGIS_GRPC_PORT"], "50059")
            self.assertEqual(parsed["OPENROUTER_API_KEYS"], "sk-or-fake-1")
            self.assertEqual(parsed["GEMINI_API_KEYS"], "g-fake-2")
            self.assertNotIn("UNRELATED", parsed)
            self.assertEqual(len(parsed["AEGIS_ROOT_KEY"]), 64)
            self.assertTrue(parsed["AEGIS_DATA_DIR"].endswith("tools/agent_sandbox/server_data"))
            self.assertEqual(resolve_http_port(created), 8090)

    def test_resolve_sandbox_env_prefers_explicit_then_local_then_bootstrap(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            explicit = root / "explicit.env"
            explicit.write_text("AEGIS_HTTP_PORT=8091\n", encoding="utf-8")

            # Explicit AEGIS_SANDBOX_ENV path takes precedence when present
            chosen = resolve_sandbox_env(repo_root=root, explicit_env=str(explicit))
            self.assertEqual(chosen, explicit)
            self.assertEqual(resolve_http_port(chosen), 8091)

            # Repo-local tools/agent_sandbox/.env is used when explicit is omitted
            local_env = root / "tools" / "agent_sandbox" / ".env"
            local_env.parent.mkdir(parents=True, exist_ok=True)
            local_env.write_text("AEGIS_HTTP_PORT=8095\n", encoding="utf-8")
            chosen_local = resolve_sandbox_env(repo_root=root)
            self.assertEqual(chosen_local, local_env)
            self.assertEqual(resolve_http_port(chosen_local), 8095)

            # Bootstraps local .env automatically if neither explicit nor local exists
            local_env.unlink()
            bootstrapped = resolve_sandbox_env(repo_root=root)
            self.assertEqual(bootstrapped, local_env)
            self.assertEqual(resolve_http_port(bootstrapped), 8090)

    def test_sync_sandbox_env_heals_stale_paths_and_preserves_custom_port(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "kernel" / "config" / "agents").mkdir(parents=True, exist_ok=True)
            (root / ".env").write_text("GROQ_API_KEYS=gsk_test_123\n", encoding="utf-8")
            local_env = root / "tools" / "agent_sandbox" / ".env"
            local_env.parent.mkdir(parents=True, exist_ok=True)
            local_env.write_text(
                'AEGIS_HTTP_PORT=8097\n'
                'AEGIS_DATA_DIR="C:/Users/Tavo/.gemini/antigravity/brain/130de2ed/scratch/aegis_local_test"\n'
                'AEGIS_AGENTS_CONFIG_DIR="e:/Aegis/Aegis-Core/config/agents"\n',
                encoding="utf-8",
            )

            sync_sandbox_env(root, local_env)
            parsed = parse_env_vars(local_env)
            self.assertEqual(parsed["AEGIS_HTTP_PORT"], "8097")
            self.assertTrue(parsed["AEGIS_DATA_DIR"].endswith("tools/agent_sandbox/server_data"))
            self.assertTrue(parsed["AEGIS_AGENTS_CONFIG_DIR"].endswith("kernel/config/agents"))
            self.assertEqual(parsed["GROQ_API_KEYS"], "gsk_test_123")
            self.assertEqual(parsed["DEV_MODE"], "false")

    def test_select_ank_server_binary_prefers_newest_mtime(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ext = ".exe" if os.name == "nt" else ""
            debug_bin = root / "target" / "debug" / f"ank-server{ext}"
            release_bin = root / "target" / "release" / f"ank-server{ext}"
            debug_bin.parent.mkdir(parents=True, exist_ok=True)
            release_bin.parent.mkdir(parents=True, exist_ok=True)
            release_bin.write_bytes(b"rel")
            debug_bin.write_bytes(b"dbg")
            os.utime(release_bin, (1000, 1000))
            os.utime(debug_bin, (2000, 2000))

            self.assertEqual(select_ank_server_binary(root), debug_bin)

    def test_staleness_detection_for_ui_and_server_binary(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ui_src = root / "shell" / "ui" / "src" / "App.tsx"
            ui_dist = root / "shell" / "ui" / "dist" / "index.html"
            ui_src.parent.mkdir(parents=True, exist_ok=True)
            ui_dist.parent.mkdir(parents=True, exist_ok=True)
            ui_src.write_text("export default function App() {}", encoding="utf-8")
            ui_dist.write_text("<html></html>", encoding="utf-8")

            os.utime(ui_src, (2000, 2000))
            os.utime(ui_dist, (1000, 1000))
            self.assertTrue(is_ui_dist_stale(root))

            os.utime(ui_dist, (3000, 3000))
            self.assertFalse(is_ui_dist_stale(root))

            ext = ".exe" if os.name == "nt" else ""
            rust_src = root / "kernel" / "crates" / "ank-http" / "src" / "lib.rs"
            bin_path = root / "target" / "debug" / f"ank-server{ext}"
            rust_src.parent.mkdir(parents=True, exist_ok=True)
            bin_path.parent.mkdir(parents=True, exist_ok=True)
            rust_src.write_text("pub fn ok() {}", encoding="utf-8")
            bin_path.write_bytes(b"bin")

            os.utime(rust_src, (2000, 2000))
            os.utime(bin_path, (1000, 1000))
            self.assertTrue(is_server_binary_stale(root, bin_path))

            os.utime(bin_path, (3000, 3000))
            self.assertFalse(is_server_binary_stale(root, bin_path))


if __name__ == "__main__":
    unittest.main()
