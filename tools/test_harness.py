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

    def delivery_document(self, with_crate=False):
        if with_crate:
            for name in ("Cargo.toml", "README.md"):
                shutil.copyfile(harness.ROOT / name, self.root / name)
            shutil.copytree(harness.ROOT / "src", self.root / "src")
        docs = self.root / "docs"
        docs.mkdir()
        path = docs / "delivery.md"
        shutil.copyfile(harness.ROOT / "docs/delivery.md", path)
        return path

    def test_documented_tokimori_test_must_compile(self):
        path = self.delivery_document(with_crate=True)
        path.write_text(harness.replace_once(
            path.read_text(), "let verdict = check(&Delivery", "let verdict = check_typo(&Delivery"
        ))
        result = self.invoke("example", "--quick", code=1)
        self.assertIn("cannot find function", result["error"])
        self.assertIn("check_typo", result["error"])

    def test_documented_tokimori_tests_cannot_be_ignored(self):
        path = self.delivery_document(with_crate=True)
        path.write_text(harness.replace_once(
            path.read_text(),
            "#[test]\nfn req_delivery_01_trigger_reachable",
            "#[test]\n#[ignore]\nfn req_delivery_01_trigger_reachable",
        ))
        result = self.invoke("all", "--quick", code=1)
        self.assertIn("delivery document tests", result["error"])
        self.assertIn("'ignored': 1", result["error"])

    def test_xiryu_checks_the_lasso_returned_by_tokimori(self):
        path = self.delivery_document(with_crate=True)
        result = self.invoke("example", "--quick")
        integration = result["delivery_integration"]
        self.assertEqual(integration["tests"], {"passed": 4, "ignored": 0, "filtered": 0})
        self.assertEqual(integration["trace_checks"]["delivery"]["status"], "INVALID_TRACE")
        self.assertEqual(integration["trace_checks"]["delivery"]["invalid_step"], 3)
        self.assertEqual(integration["trace_checks"]["retry"]["status"], "PROPERTY_VIOLATED")
        original_trace = integration["counterexample"]

        # Extend the real witness by one period without touching the fixed JSON.
        imports = "use tokimori::{atom, check, find_state, Model, Verdict};"
        wrapper = r"""use tokimori::{atom, find_state, Model, Verdict};

fn check(
    model: &Delivery,
    formula: &tokimori::Formula<Phase>,
) -> Result<Verdict<Phase, Command>, tokimori::CheckError> {
    let mut verdict = tokimori::check(model, formula)?;
    if let Verdict::Violated(witness) = &mut verdict {
        let start = witness.loop_start;
        let states = witness.path.states[start + 1..].to_vec();
        let steps = witness.path.steps[start..].to_vec();
        witness.path.states.extend(states);
        witness.path.steps.extend(steps);
    }
    Ok(verdict)
}
"""
        path.write_text(harness.replace_once(path.read_text(), imports, wrapper))
        longer = self.invoke("example", "--quick")
        actual = longer["delivery_integration"]["counterexample"]
        start = original_trace["loop_start"]
        self.assertEqual(actual["loop_start"], start)
        self.assertEqual(actual["steps"],
                         original_trace["steps"] + original_trace["steps"][start + 1:])
        retry = longer["delivery_integration"]["trace_checks"]["retry"]
        self.assertEqual(retry["status"], "PROPERTY_VIOLATED")
        self.assertIn(f"{len(actual['steps'])} states", retry["scope"])
        self.assertEqual(longer["xiryu"]["retry"]["trace"]["scope"],
                         result["xiryu"]["retry"]["trace"]["scope"])

    def test_example_and_mutated_implementation(self):
        path = self.delivery_document()
        doc = path.read_text()
        result = self.invoke("all", "--quick")
        self.assertEqual(result["crate"]["status"], "not_implemented")
        self.assertNotIn("delivery_integration", result)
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
