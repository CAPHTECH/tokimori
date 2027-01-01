"""Exercise the configured Stop command in a disposable Git repository."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
HARNESS_STDOUT_MARKER = "untrusted harness stdout"
HARNESS_STDERR = "untrusted harness stderr"
FAKE_HARNESS = """\
import json
import os
from pathlib import Path
import sys

log = Path(__file__).resolve().parents[1] / "calls.jsonl"
with log.open("a", encoding="utf-8") as stream:
    stream.write(json.dumps({"cwd": str(Path.cwd()), "args": sys.argv[1:]}) + "\\n")
sys.stdout.write(os.environ["TOKIMORI_TEST_HARNESS_STDOUT"])
print(os.environ["TOKIMORI_TEST_HARNESS_STDERR"], file=sys.stderr)
sys.exit(int(os.environ["TOKIMORI_TEST_HARNESS_EXIT"]))
"""


class StopHookTests(unittest.TestCase):
    def setUp(self):
        config_path = ROOT / ".codex/hooks.json"
        self.assertTrue(config_path.is_file(), "Missing project Stop hook configuration")
        config = json.loads(config_path.read_text(encoding="utf-8"))
        self.assertEqual(set(config["hooks"]), {"Stop"})
        hooks = [hook for group in config["hooks"]["Stop"] for hook in group["hooks"]]
        self.assertEqual(len(hooks), 1)
        self.assertEqual(hooks[0]["type"], "command")
        self.assertFalse(hooks[0].get("async", False))
        self.command = hooks[0]["command"]

        temporary = tempfile.TemporaryDirectory(prefix="tokimori hook ")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        self.cwd = self.root / "nested"
        self.cwd.mkdir()
        tools = self.root / "tools"
        tools.mkdir()
        shutil.copyfile(ROOT / "tools/stop_hook.py", tools / "stop_hook.py")
        (tools / "harness.py").write_text(FAKE_HARNESS, encoding="utf-8")

    def invoke(self, exit_code, *, active=False):
        report = json.dumps({"detail": HARNESS_STDOUT_MARKER, "exit_code": exit_code}) + "\n"
        event = {"cwd": str(self.cwd), "hook_event_name": "Stop",
                 "turn_id": "test-turn", "stop_hook_active": active}
        env = {**os.environ, "TOKIMORI_TEST_HARNESS_STDOUT": report,
               "TOKIMORI_TEST_HARNESS_STDERR": HARNESS_STDERR,
               "TOKIMORI_TEST_HARNESS_EXIT": str(exit_code)}
        run = subprocess.run(self.command, shell=True, cwd=self.cwd,
                             input=json.dumps(event), env=env, text=True,
                             capture_output=True, timeout=10)
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
        return json.loads(run.stdout), run.stderr, report

    def assert_harness_ran_once(self, report):
        log = (self.root / "calls.jsonl").read_text(encoding="utf-8")
        self.assertEqual([json.loads(line) for line in log.splitlines()],
                         [{"cwd": str(self.root), "args": ["all"]}])
        saved = self.root / "target/harness/last.json"
        self.assertEqual(saved.read_bytes(), report.encode("utf-8"))

    def assert_blocked(self, exit_code):
        output, _, report = self.invoke(exit_code)
        self.assertEqual(output["decision"], "block")
        reason = output["reason"]
        self.assertIn("python3 tools/harness.py all", reason)
        self.assertRegex(reason, rf"\b{exit_code}\b")
        self.assertNotIn(HARNESS_STDOUT_MARKER, json.dumps(output))
        self.assertNotIn(HARNESS_STDERR, json.dumps(output))
        self.assert_harness_ran_once(report)
        return report

    def test_success_runs_full_harness_from_repository_root(self):
        output, stderr, report = self.invoke(0)
        self.assertEqual(output, {})
        self.assertEqual(stderr, "")
        self.assert_harness_ran_once(report)

    def test_check_failure_blocks(self):
        self.assert_blocked(1)

    def test_environment_error_blocks(self):
        self.assert_blocked(2)

    def test_active_stop_skips_harness_and_preserves_report(self):
        first_report = self.assert_blocked(1)
        output, stderr, _ = self.invoke(2, active=True)
        self.assertEqual(output, {})
        self.assertEqual(stderr, "")
        self.assert_harness_ran_once(first_report)


if __name__ == "__main__":
    unittest.main()
