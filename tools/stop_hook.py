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

    failure = "検査失敗" if result.returncode == 1 else "実行環境などのエラー"
    reason = (
        f"開発ハーネスで{failure}が発生しました（終了コード {result.returncode}）。"
        f"{REPORT} を確認し、python3 tools/harness.py all で手動再検査してください。"
        "解消できない場合は失敗の内容を報告してください。"
    )
    print(json.dumps({"decision": "block", "reason": reason}, ensure_ascii=False))


if __name__ == "__main__":
    main()
