"""Exercise the harness against disposable Rust sources. No project API is stubbed."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import harness


class HarnessTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.script = self.root / "tools/harness.py"
        self.script.parent.mkdir()
        shutil.copyfile(harness.__file__, self.script)

    def invoke(self, *args, code=0):
        tools = harness.ROOT / "target/harness/tools/bin"
        env = {**os.environ, "PATH": str(tools) + os.pathsep + os.environ["PATH"]}
        run = subprocess.run([sys.executable, self.script, *args], cwd=self.root,
                             capture_output=True, text=True, env=env)
        self.assertEqual(run.returncode, code, run.stdout + run.stderr)
        return json.loads(run.stdout)

    def crate(self, tests):
        (self.root / "Cargo.toml").write_text(
            '[package]\nname="sample"\nversion="0.1.0"\nedition="2021"\n[workspace]\n'
        )
        (self.root / "src").mkdir()
        (self.root / "src/lib.rs").write_text(
            "pub mod other;\n\npub fn positive(n: i32) -> bool {\n    n > 0\n}\n"
        )
        (self.root / "src/other.rs").write_text(
            "pub fn unused() -> i32 {\n    7\n}\n"
        )
        (self.root / "tests").mkdir()
        (self.root / "tests/contract.rs").write_text(tests)

    def test_workspace_coverage_and_thresholds(self):
        self.crate("#[test]\nfn positive() {\n    assert!(sample::positive(5));\n}\n")
        result = self.invoke("rust")
        self.assertEqual(result["metrics_target"], "crate")
        rust = result["crate"]
        self.assertEqual(rust["tests"]["passed"], 1)
        self.assertEqual(rust["complexity"]["files"], 2)
        self.assertEqual(rust["complexity"]["functions"], 2)
        self.assertLess(rust["coverage"]["lines"]["percent"], 100)
        self.assertEqual(rust["coverage"]["functions"]["count"], 2)
        self.assertEqual(rust["coverage"]["functions"]["covered"], 1)
        failed = self.invoke("rust", "--min-lines", "100", "--max-cyclomatic", "0", code=1)
        self.assertIn("line coverage", failed["error"])
        self.assertIn("cyclomatic", failed["error"])

    def test_missing_crate_is_not_a_rust_pass(self):
        result = self.invoke("rust", code=2)
        self.assertIn("Cargo.toml", result["error"])
        (self.root / "src").mkdir()
        self.assertIn("Cargo.toml", self.invoke("all", code=2)["error"])

    def test_ignored_only(self):
        self.crate("#[test]\n#[ignore]\nfn pending() {}\n")
        result = self.invoke("rust", "--quick", code=1)
        self.assertIn("no passing tests", result["error"])

    def test_failure_propagates(self):
        self.crate("#[test]\nfn regression() {\n    assert!(!sample::positive(1));\n}\n")
        result = self.invoke("rust", "--quick", code=1)
        self.assertIn("regression", result["error"])
        self.assertNotIn("coverage", result["crate"])

    def test_example_and_mutated_implementation(self):
        docs = self.root / "docs"
        docs.mkdir()
        doc = (harness.ROOT / "docs/delivery.md").read_text()
        path = docs / "delivery.md"
        path.write_text(doc)
        result = self.invoke("all", "--quick")
        self.assertEqual(result["crate"]["status"], "not_implemented")
        self.assertEqual(result["xiryu"]["retry"]["status"], "VIOLATION")
        self.assertEqual(result["xiryu"]["missing"]["status"], "VACUOUS")
        self.assertEqual(result["example"]["tests"]["passed"], 1)
        self.assertNotIn("coverage", result["example"])
        path.write_text(harness.replace_once(doc, "(Retrying, Finish) => Some(Done)",
                                            "(Retrying, Finish) => Some(Retrying)"))
        failed = self.invoke("example", "--quick", code=1)
        self.assertIn("delivery_transitions_match_spec", failed["error"])


if __name__ == "__main__":
    unittest.main()
