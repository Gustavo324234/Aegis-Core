import unittest
from pathlib import Path
import sys

TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import audit_wiring  # noqa: E402
import dispatch_to_aegis  # noqa: E402


class TestAegisWorkflowTools(unittest.TestCase):
    def test_audit_wiring_report_structure(self) -> None:
        report = audit_wiring.build_report()
        self.assertIn("http_ws_routes", report)
        self.assertIn("agent_tools", report)
        self.assertIn("ws_events", report)
        self.assertGreater(len(report["http_ws_routes"]["connected"]), 0)

    def test_find_unwrap_expect_additions_flags_non_test_rust(self) -> None:
        diff = "\n".join([
            "+++ b/kernel/crates/ank-core/src/example.rs",
            "@@ -1,2 +1,4 @@",
            "+let x = foo().unwrap();",
            "+// commented .expect(\"ignore\")",
            "+let y = bar().expect(\"boom\");",
            "+++ b/kernel/crates/ank-core/src/tests/example_test.rs",
            "@@ -1,1 +1,2 @@",
            "+let z = ok().unwrap();",
        ])
        findings = dispatch_to_aegis.find_unwrap_expect_additions(diff)
        self.assertEqual(len(findings), 2)
        self.assertEqual(findings[0][0], "kernel/crates/ank-core/src/example.rs")
        self.assertIn("unwrap()", findings[0][1])
        self.assertIn("expect(", findings[1][1])


if __name__ == "__main__":
    unittest.main()
