"""Exercise the harness against disposable Rust sources. No project API is stubbed."""
import hashlib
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
            # The manifest names examples that need a feature, so Cargo requires their files.
            for name in ("src", "examples"):
                shutil.copytree(harness.ROOT / name, self.root / name)
        docs = self.root / "docs"
        docs.mkdir()
        path = docs / "delivery.md"
        shutil.copyfile(harness.ROOT / "docs/delivery.md", path)
        return path

    def delivery_source_version(self, path):
        source = path.read_bytes().split(b"\n```dsl\n", 1)[1].split(b"```\n", 1)[0]
        return "sha256:" + hashlib.sha256(source).hexdigest()

    def test_delivery_requirement_provenance(self):
        path = self.delivery_document(with_crate=True)
        result = self.invoke("example", "--quick")
        self.assertEqual(result["status"], "passed")
        self.assertIn("requirements", result)
        self.assertIsInstance(result["requirements"], list)
        requirement, = result["requirements"]

        expected = {
            "source_file": "delivery.dsl",
            "source_version": self.delivery_source_version(path),
            "requirement_id": "REQ_DELIVERY_01",
            "declaration_id": "REQ_DELIVERY_01",
            "line": 13,
            "declaration": "leads_to state == Pending -> state == Done",
            "test_name": "req_delivery_01_complete",
            "trigger_test": "req_delivery_01_trigger_reachable",
            "rust_formula": "G(Pending -> F Done)",
        }
        for field, value in expected.items():
            with self.subTest(field=field):
                self.assertEqual(requirement[field], value)
        for field in ("observations", "assumptions", "termination", "fairness", "exclusions"):
            with self.subTest(field=field):
                value = requirement[field]
                self.assertTrue(value.strip() if isinstance(value, str) else value)

        for model, status in (("delivery", "VERIFIED"), ("retry", "VIOLATION"), ("missing", "VACUOUS")):
            with self.subTest(formal_model=model):
                self.assertEqual(requirement["formal"][model], status)
                self.assertEqual(result["xiryu"][model]["status"], status)
        for model, verdict, reachable in (
            ("delivery", "Holds", True), ("retry", "Violated", True), ("missing", "Holds", False),
        ):
            with self.subTest(implementation_model=model):
                implementation = requirement["implementation"][model]
                self.assertEqual(implementation["verdict"], verdict)
                self.assertIs(implementation["trigger_reachable"], reachable)

        integration = result["delivery_integration"]
        self.assertEqual(requirement["counterexample"], integration["counterexample"])
        self.assertEqual(requirement["trace_checks"], integration["trace_checks"])
        self.assertEqual(requirement["trace_checks"]["delivery"]["status"], "INVALID_TRACE")
        self.assertEqual(requirement["trace_checks"]["delivery"]["invalid_step"], 3)
        self.assertEqual(requirement["trace_checks"]["retry"]["status"], "PROPERTY_VIOLATED")

    def test_delivery_source_version_tracks_extracted_bytes(self):
        path = self.delivery_document(with_crate=True)
        previous = self.delivery_source_version(path)
        path.write_text(harness.replace_once(
            path.read_text(),
            "leads_to state == Pending -> state == Done\n```",
            "leads_to state == Pending -> state == Done\n\n```",
        ))
        current = self.delivery_source_version(path)
        self.assertNotEqual(current, previous)
        result = self.invoke("example", "--quick")
        self.assertIn("requirements", result)
        requirement, = result["requirements"]
        self.assertEqual(requirement["source_version"], current)
        self.assertEqual(requirement["line"], 13)

    def test_delivery_requires_the_reviewed_annotation(self):
        path = self.delivery_document(with_crate=True)
        original = path.read_text()
        for annotation in ("", "#: id: REQ_DELIVERY_02"):
            with self.subTest(annotation=annotation):
                # An ordinary comment mentioning the ID is not a declaration annotation.
                path.write_text(harness.replace_once(
                    original, "\n\n#: id: REQ_DELIVERY_01\n",
                    f"\n# REQ_DELIVERY_01\n{annotation}\n",
                ))
                result = self.invoke("example", "--quick", code=1)
                self.assertIn("REQ_DELIVERY_01", result["error"])

    def test_delivery_rejects_a_changed_declaration(self):
        path = self.delivery_document(with_crate=True)
        path.write_text(harness.replace_once(
            path.read_text(),
            "leads_to state == Pending -> state == Done",
            "leads_to state == Retrying -> state == Done",
        ))
        result = self.invoke("example", "--quick", code=1)
        self.assertIn("REQ_DELIVERY_01", result["error"])

    def test_delivery_rejects_a_moved_declaration(self):
        path = self.delivery_document(with_crate=True)
        path.write_text(harness.replace_once(
            path.read_text(),
            "\n#: id: REQ_DELIVERY_01\n",
            "\n\n#: id: REQ_DELIVERY_01\n",
        ))
        result = self.invoke("example", "--quick", code=1)
        self.assertIn("REQ_DELIVERY_01", result["error"])

    def test_delivery_rejects_an_unmapped_declaration(self):
        path = self.delivery_document(with_crate=True)
        original = path.read_text()
        reviewed = "leads_to state == Pending -> state == Done"
        for declaration in (reviewed, "inevitable state == Done"):
            with self.subTest(declaration=declaration):
                path.write_text(harness.replace_once(
                    original, reviewed,
                    f"{reviewed}\n\n#: id: REQ_DELIVERY_02\n{declaration}",
                ))
                result = self.invoke("example", "--quick", code=1)
                self.assertIn("REQ_DELIVERY_02", result["error"])

    def test_delivery_rejects_a_formula_requiring_unconditional_completion(self):
        path = self.delivery_document(with_crate=True)
        path.write_text(harness.replace_once(
            path.read_text(),
            "atom(Phase::Pending)\n        .implies(atom(Phase::Done).eventually())\n        .globally()",
            "atom(Phase::Done).eventually()",
        ))
        result = self.invoke("example", "--quick", code=1)
        self.assertIn("missing", result["error"])
        self.assertIn("check_response disagrees with check", result["error"])

    def test_delivery_rejects_a_changed_formal_transition(self):
        path = self.delivery_document(with_crate=True)
        path.write_text(harness.replace_once(
            path.read_text(),
            "transition finish: Pending -> Done",
            "transition finish: Pending -> Retrying",
        ))
        result = self.invoke("example", "--quick", code=1)
        self.assertIn("transition finish: Pending -> Done", result["error"])

    def test_delivery_formal_mapping_allows_reordered_and_spaced_transitions(self):
        path = self.delivery_document()
        path.write_text(harness.replace_once(
            path.read_text(),
            "transition submit: Idle -> Pending\ntransition defer_once: Pending -> Retrying",
            "transition defer_once: Pending -> Retrying\ntransition submit: Idle  ->  Pending",
        ))
        self.assertEqual(self.invoke("example", "--quick")["status"], "passed")

    def test_delivery_requires_the_named_trigger_test(self):
        path = self.delivery_document(with_crate=True)
        path.write_text(harness.replace_once(
            path.read_text(),
            "fn req_delivery_01_trigger_reachable()",
            "fn renamed_trigger_reachable()",
        ))
        result = self.invoke("example", "--quick", code=1)
        self.assertIn("req_delivery_01_trigger_reachable", result["error"])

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
