"""Compare the states and verdicts of the Quint example with Quint's own tools.

Pass the quint executable with --quint or the QUINT environment variable. `quint verify` needs
Java on PATH and downloads Apalache into QUINT_HOME on first use. The Apalache archive also
contains TLC. Tested with Java 21.
"""

import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
SPEC = ROOT / "examples" / "quint" / "delivery.qnt"
QUINT_VERSION = "0.35.1"
MAX_STEPS = 6
SIMULATED_STEPS = 8
STATES = 5
TIMEOUT = 600
# The kind selects the command line option. Every property in the example's output needs a case.
CASES = {
    "loggedInRange": ("invariants", "holds"),
    "neverRetried": ("invariants", "violated"),
    "retrying": ("observation", "reachable"),
    "deliveredWhenStrong": ("temporal", "holds"),
    "deliveredWhenWeak": ("temporal", "violated"),
    "pendingIsDelivered": ("temporal", "holds"),
    "staysDelivered": ("temporal", "holds"),
    "deliveredWithoutResume": ("temporal", "violated"),
}
# A verdict needs both the exit code and the marker. `quint verify` also exits with 1 when it
# cannot run, and with 0 when it stops at a prompt without checking anything.
OUTCOMES = {
    (0, "ok"): "holds",
    (1, "violation"): "violated",
    (0, "observed"): "reachable",
    (1, "not observed"): "unreachable",
}


class Failure(Exception):
    """A required comparison could not be verified."""


def require(condition, context, message):
    if not condition:
        raise Failure(f"{context}: {message}")


def run_command(directory, command):
    try:
        result = subprocess.run(
            command, cwd=directory, stdin=subprocess.DEVNULL, capture_output=True,
            text=True, timeout=TIMEOUT,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise Failure(f"{command[0]}: {error}") from error
    return result.returncode, result.stdout + result.stderr


def outcome(context, code, output):
    markers = re.findall(r"^\[(ok|violation|observed|not observed|failure)\]", output, re.M)
    require(len(markers) == 1 and (code, markers[0]) in OUTCOMES, context,
            f"no verdict (exit code {code}, markers {markers})\n{output[-2000:]}")
    return OUTCOMES[code, markers[0]]


def rust_results(directory):
    command = ["cargo", "run", "--quiet", "--locked", "--manifest-path", str(ROOT / "Cargo.toml"),
               "--features", "quint", "--example", "quint"]
    code, output = run_command(directory, command)
    require(code == 0, "example", f"exit code {code}\n{output[-2000:]}")
    lines = re.findall(r"^verdict: (\w+) (.+)$", output, re.M)
    verdicts = dict(lines)
    require(len(lines) == len(verdicts), "example", "a property has two verdicts")
    require(verdicts.keys() == CASES.keys(), "example",
            f"different cases: {sorted(verdicts.keys() ^ CASES.keys())}")
    replayed = set(re.findall(r"^replayed: (\w+) ", output, re.M))
    require(replayed == {name for name, verdict in verdicts.items() if verdict == "violated"},
            "example", "a violation has no replayed witness")
    states = re.findall(r"^state: (\w+) (\d+)$", output, re.M)
    require(len(states) == len(set(states)) == STATES, "example", f"expected {STATES} states: {states}")
    transitions = re.findall(r"^transitions: (\d+) without Idle$", output, re.M)
    require(len(transitions) == 1, "example", "no transition count")
    return verdicts, states, int(transitions[0])


def verify(directory, quint, name, backend):
    kind, _ = CASES[name]
    command = [quint, "verify", str(SPEC), "--main", "delivery", "--backend", backend,
               f"--{kind}", name]
    if kind != "invariants":
        command.append("--no-invariant")
    if backend == "apalache":
        command += ["--max-steps", str(MAX_STEPS)]
    context = f"{name} ({backend})"
    code, output = run_command(directory, command)
    verdict = outcome(context, code, output)
    if backend == "tlc" and verdict == "holds":
        explored = re.search(r"(\d+) distinct states found, 0 states left on queue", output)
        require(explored and int(explored[1]) == STATES, context,
                f"expected a complete search of {STATES} states\n{output[-2000:]}")
    return verdict


def compare_states(directory, quint, states, transitions):
    """Compare the reachable states. TLC stays within the Rust states and finds as many."""
    members = ", ".join(f'("{phase}", {logged})' for phase, logged in states)
    code, output = run_command(directory, [
        quint, "verify", str(SPEC), "--main", "delivery", "--backend", "tlc",
        "--invariant", f"(phase, logged).in(Set({members}))",
    ])
    require(outcome("states", code, output) == "holds", "states", "TLC reaches a state that Rust does not")
    explored = re.search(
        r"(\d+) states generated, (\d+) distinct states found, 0 states left on queue", output
    )
    # TLC generates the initial state and the target of each transition.
    require(explored and explored.groups() == (str(1 + transitions), str(len(states))), "states",
            f"expected {len(states)} states and {transitions} transitions\n{output[-2000:]}")
    print(f"exhaustive: the same {len(states)} states and {transitions} transitions in TLC and Tokimori")


def simulate(directory, quint):
    code, output = run_command(directory, [
        quint, "run", str(SPEC), "--main", "delivery", "--backend", "typescript", "--max-samples", "1",
        "--max-steps", str(SIMULATED_STEPS), "--seed", "1", "--invariants", "loggedInRange",
    ])
    actual = outcome("simulation", code, output)
    require(actual == "holds", "simulation", f"loggedInRange is {actual}")
    # Without observations, an initial action that is never enabled yields [ok] and length 0.
    length = re.search(r"^Trace length statistics: max=(\d+), min=(\d+)", output, re.M)
    require(length and length[1] == length[2] and int(length[1]) > 0, "simulation",
            f"expected one nonempty run\n{output[-2000:]}")
    print(f"simulated: loggedInRange holds in the {length[1]} states of one run with a limit of "
          f"{SIMULATED_STEPS} steps and seed 1. Other runs are open")


def check(directory, quint):
    code, output = run_command(directory, [quint, "--version"])
    require(code == 0 and output.strip() == QUINT_VERSION, quint,
            f"expected version {QUINT_VERSION}, got {output.strip()!r}")
    code, output = run_command(directory, [quint, "typecheck", str(SPEC)])
    require(code == 0, "typecheck", output[-2000:])

    rust, states, transitions = rust_results(directory)
    compare_states(directory, quint, states, transitions)
    for name, (_, expected) in CASES.items():
        require(rust[name] == expected, name, f"expected {expected}, Tokimori got {rust[name]}")
        actual = verify(directory, quint, name, "tlc")
        require(actual == expected, name, f"Tokimori got {expected}, TLC got {actual}")
        print(f"exhaustive: {name} {actual} in TLC and Tokimori")
    # Apalache has no fairness, and quint asks for confirmation before it checks any temporal property.
    for name, (kind, expected) in CASES.items():
        if kind != "temporal":
            actual = verify(directory, quint, name, "apalache")
            require(actual == expected, name, f"Tokimori got {expected}, Apalache got {actual}")
            print(f"bounded: {name} {actual} in Apalache within {MAX_STEPS} steps")
    simulate(directory, quint)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--quint", default=os.environ.get("QUINT", "quint"),
                        help="the quint executable (default: $QUINT, then quint)")
    arguments = parser.parse_args()
    started = time.monotonic()
    try:
        quint = shutil.which(arguments.quint)
        require(quint, arguments.quint, "not found or not executable")
        # Apalache writes its logs into the working directory.
        with tempfile.TemporaryDirectory(prefix="tokimori-quint-") as work:
            check(Path(work), os.path.abspath(quint))
    except Failure as error:
        print(error, file=sys.stderr)
        return 1
    print(f"Completed Quint cross-check in {time.monotonic() - started:.1f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
