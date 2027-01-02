"""Cross-check Tokimori and xiryu verdicts under extracted fairness assumptions."""

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
XIRYU_VERSION = "xiryu 0.15.0"
SAME_MEANING = {"VERIFIED": "Holds", "VIOLATION": "Violated", "VACUOUS": "NoFairExecutions"}
# Each status has one exit code. The scope states what the result covers.
STATUSES = {
    "VERIFIED": (0, None, "unbounded: every fair run (complete LTL, completeness bound {steps}, "),
    "VIOLATION": (1, "ltl_lasso", "one fair {steps}-step lasso in the model "),
    "VACUOUS": (3, "fair_run", "not a proof (nothing checked): no fair infinite run of {steps} steps exists"),
    "INCONCLUSIVE": (3, "ltl_completeness", "not a proof (bounded only): no fair lasso of {steps} steps "),
}
# The declaration in the specification and the meaning that Tokimori extracts from it.
PROPERTIES = {
    "R_DONE": ("inevitable state == done", 'Eventually("done")'),
    "R_ANSWER": ("leads_to state == ready -> state == done",
                 'Response { trigger: "ready", response: "done" }'),
}


@dataclass(frozen=True)
class Case:
    assumptions: str
    xiryu: str
    tokimori: str
    property: str = "R_DONE"
    steps: int = 20
    # Why the two results cannot be compared.
    limit: str | None = None


CASES = {
    "none": Case("[]", "VIOLATION", "Violated"),
    "weak_take": Case("[Weak(Take)]", "VIOLATION", "Violated"),
    "strong_take": Case("[Strong(Take)]", "VERIFIED", "Holds"),
    "justice_done": Case("[Justice(Done)]", "VERIFIED", "Holds"),
    "justice_never": Case("[Justice(Never)]", "VACUOUS", "NoFairExecutions"),
    "response": Case("[Strong(Take)]", "VERIFIED", "Holds", property="R_ANSWER"),
    "patient_none": Case("[]", "VIOLATION", "Violated"),
    "patient_weak": Case("[Weak(Take)]", "VERIFIED", "Holds"),
    "parallel": Case("[Strong(Wait), Strong(Rush)]", "VIOLATION", "Violated"),
    "terminal": Case("[Strong(Take)]", "VACUOUS", "NoFairExecutions"),
    "relapse_inevitable": Case("[]", "VERIFIED", "Holds"),
    "relapse_response": Case("[]", "VIOLATION", "Violated", property="R_ANSWER"),
    "one_step": Case("[Strong(Take)]", "VACUOUS", "Holds", steps=1,
                     limit="xiryu found no fair run within its bound"),
    "three_steps": Case("[Strong(Take)]", "INCONCLUSIVE", "Holds", steps=3,
                        limit="xiryu did not reach its completeness bound"),
    "rust_limit": Case("[Strong(Take)]", "VERIFIED", "Inconclusive",
                       limit="Tokimori stopped at its limit"),
}


class Failure(Exception):
    """A required comparison could not be verified."""


def require(condition, context, message):
    if not condition:
        raise Failure(f"{context}: {message}")


def run(command, directory):
    try:
        return subprocess.run(command, cwd=directory, capture_output=True, text=True)
    except OSError as error:
        raise Failure(f"{command[0]}: {error}") from error


def run_json(command, directory, context):
    result = run(command, directory)
    try:
        report = json.loads(result.stdout)
    except ValueError as error:
        raise Failure(f"{context}: invalid JSON: {error}: {result.stderr.strip()}") from error
    require(
        isinstance(report, dict) and result.returncode == report.get("exit_code"),
        context, f"exit {result.returncode} disagrees with the report: {report}",
    )
    return report


def tokimori_results(directory):
    result = run([
        "cargo", "run", "--quiet", "--manifest-path", str(ROOT / "Cargo.toml"),
        "--example", "xiryu_fairness", "--features", "xiryu", "--", str(directory),
    ], ROOT)
    require(result.returncode == 0, "Tokimori", result.stderr.strip())
    observed = {}
    for line in result.stdout.splitlines():
        match = re.fullmatch(r"(\w+): (\w+) (.+) (\w+) (\[.*\]) -> (\w+)", line)
        require(match, "Tokimori", f"unexpected output: {line}")
        name, *row = match.groups()
        require(name not in observed, name, "duplicate result")
        observed[name] = tuple(row)
    require(observed.keys() == CASES.keys(), "Tokimori",
            f"missing or unexpected cases: {sorted(observed.keys() ^ CASES.keys())}")
    for name, case in CASES.items():
        declaration, meaning = PROPERTIES[case.property]
        expected = (case.property, meaning, "InfinitePathsOnly", case.assumptions, case.tokimori)
        require(observed[name] == expected, name, f"expected {expected}, got {observed[name]}")
        lines = (directory / f"{name}.dsl").read_text().splitlines()
        declared = [(before, line) for before, line in zip(lines, lines[1:])
                    if line.startswith(("inevitable", "leads_to"))]
        require(declared == [(f"#: id: {case.property}", declaration)], name,
                f"expected only {case.property} `{declaration}`, got {declared}")
        trace = directory / f"{name}.json"
        require(trace.exists() == (case.tokimori == "Violated"), name,
                "a trace must exist exactly for a violation")


def check_spec(xiryu, directory, name, case):
    report = run_json([
        xiryu, "check", "--domain", "state_machine", "--require-reference", "--json", f"{name}.dsl",
    ], directory, name)
    rows = report.get("results")
    require(isinstance(rows, list) and len(rows) == 1, name, f"expected one result: {report}")
    row = rows[0]
    exit_code, phase, scope = STATUSES[case.xiryu]
    actual = {key: row.get(key) for key in ("status", "exit_code", "mode", "steps", "phase", "error")}
    expected = {
        "status": case.xiryu, "exit_code": exit_code, "mode": "ltl_complete", "steps": case.steps,
        "phase": phase, "error": None,
    }
    require(actual == expected and report["exit_code"] == exit_code, name,
            f"expected {expected}, got {actual}")
    require(str(row.get("scope")).startswith(scope.format(steps=case.steps)), name,
            f"unexpected scope: {row.get('scope')}")
    return row


def check_trace(xiryu, directory, spec, trace):
    return run_json([
        xiryu, "trace", "check", "--domain", "state_machine", "--json", f"{spec}.dsl", f"{trace}.json",
    ], directory, f"{trace} trace against {spec}")


def check(xiryu, directory):
    version = run([xiryu, "--version"], directory)
    require(version.returncode == 0 and version.stdout.strip() == XIRYU_VERSION, "xiryu",
            f"expected {XIRYU_VERSION}, got {version.stdout.strip()} {version.stderr.strip()}")
    tokimori_results(directory)

    for name, case in CASES.items():
        row = check_spec(xiryu, directory, name, case)
        agree = SAME_MEANING.get(case.xiryu) == case.tokimori
        require(agree == (case.limit is None), name, "the verdicts disagree")
        if case.tokimori == "Violated":
            trace = check_trace(xiryu, directory, name, name)
            violated = [(entry.get("id"), entry.get("expr")) for entry in trace.get("violated_properties") or []]
            require(
                trace.get("status") == "PROPERTY_VIOLATED" and trace["exit_code"] == 1
                and trace.get("check_init") is True and trace.get("action_inference_used") is False
                and trace.get("fairness_outcome") == "fair" and violated == [(case.property, PROPERTIES[case.property][0])],
                name, f"xiryu did not confirm the counterexample: {trace}",
            )
        print(f"{name}: {PROPERTIES[case.property][0]}, assumptions {case.assumptions}")
        print(f"  xiryu: {case.xiryu} (exit {row['exit_code']}, {row['mode']}, steps {row['steps']})")
        print(f"    scope: {row['scope']}")
        print(f"    excluded: {row['unmodeled']}")
        print(f"  Tokimori: {case.tokimori} (InfinitePathsOnly)")
        print(f"  comparison: {'agree' if agree else 'not comparable, ' + case.limit}")

    # The same lasso is not fair once `take` is strongly fair.
    unfair = check_trace(xiryu, directory, "strong_take", "weak_take")
    require(
        unfair.get("status") == "INVALID_TRACE" and unfair["exit_code"] == 5
        and unfair.get("reason_code") == "UNFAIR_LASSO",
        "unfair control", f"expected an unfair lasso: {unfair}",
    )
    compared = sum(case.limit is None for case in CASES.values())
    traces = sum(case.tokimori == "Violated" for case in CASES.values())
    print(f"{compared} verdicts agree, {traces} counterexamples confirmed by xiryu, 1 unfair lasso "
          f"rejected, {len(CASES) - compared} results not comparable")


def executable(path):
    # Commands run in a temporary directory. A bare name is still looked up on PATH.
    return os.path.abspath(path) if os.path.dirname(path) else path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--xiryu", default=os.environ.get("XIRYU", "xiryu"),
                        help="the xiryu executable (default: $XIRYU or xiryu on PATH)")
    arguments = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory(prefix="tokimori-xiryu-fairness-") as work:
            check(executable(arguments.xiryu), Path(work))
    except (Failure, OSError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
