"""Run the development harness before a Codex turn ends."""
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPORT = Path("target/harness/last.json")


def main():
    event = json.load(sys.stdin)
    if event.get("stop_hook_active") is True:
        print("{}")
        return

    result = subprocess.run(
        [sys.executable, "tools/harness.py", "all"],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    report = ROOT / REPORT
    report.parent.mkdir(parents=True, exist_ok=True)
    report.write_bytes(result.stdout)

    if result.returncode == 0:
        print("{}")
        return

    failure = "a check failure" if result.returncode == 1 else "an environment or other error"
    reason = (
        f"The development harness reported {failure} (exit code {result.returncode}). "
        f"Review {REPORT} and rerun python3 tools/harness.py all manually. "
        "Report the failure if it persists."
    )
    print(json.dumps({"decision": "block", "reason": reason}, ensure_ascii=False))


if __name__ == "__main__":
    main()
