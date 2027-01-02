"""Compare the states, transitions and verdicts of the Quint example with Quint's own tools.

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
    transitions = re.findall(r"^transition: (\w+ \d+) (\w+) (\w+ \d+)$", output, re.M)
    transitions = [(tuple(source.split()), action.lower(), tuple(target.split()))
                   for source, action, target in transitions]
    # The graph assertions name the Rust actions, so the source must have no other step branch.
    branches = sorted(re.findall(r"^branch: (\w+)$", output, re.M))
    actions = sorted({action for _, action, _ in transitions})
    require(branches == actions, "example", f"step branches {branches}, Rust actions {actions}")
    return verdicts, states, transitions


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


def graph_module(states, transitions):
    """Assert in Quint that each action has exactly the transitions of the Rust model."""
    def members(rows):
        return "Set(" + ", ".join(f"({', '.join(row)})" for row in rows) + ")"

    def row(*parts):
        return [value for phase, logged in parts for value in (f'"{phase}"', logged)]

    definitions = {"states": f"always((phase, logged).in({members(row(state) for state in states)}))"}
    for action in sorted({action for _, action, _ in transitions}):
        edges = [(source, target) for source, name, target in transitions if name == action]
        definitions[f"{action}Steps"] = (
            f"always(({action} implies (phase, logged, next(phase), next(logged))"
            f".in({members(row(*edge) for edge in edges)})).orKeep((phase, logged)))"
        )
        definitions[f"{action}Enabled"] = (
            f"always(enabled({action}) iff (phase, logged)"
            f".in({members(row(source) for source, _ in edges)}))"
        )
        # `Steps` ignores a step that changes nothing. In an execution that stays at a source, the
        # action is unfair only if it can still change the state.
        for index, (source, _) in enumerate(edges):
            definitions[f"{action}Changes{index}"] = (
                f"eventually(always((phase, logged) == ({', '.join(row(source))})))"
                f" implies not(weakFair({action}, (phase, logged)))"
            )
    lines = [f"  temporal {name} = {body}" for name, body in definitions.items()]
    text = "\n".join(["module graph {", '  import delivery.* from "./delivery"', *lines, "}", ""])
    return text, list(definitions)


def compare_graph(directory, quint, states, transitions):
    """Compare the reachable states and the transitions of each action."""
    # An enabled action then has one possible target, and its steps and sources determine it.
    sources = [(source, action) for source, action, _ in transitions]
    require(len(sources) == len(set(sources)), "graph", "an action has two targets in one state")
    require(all(source != target for source, _, target in transitions), "graph",
            "a transition changes nothing, and the assertions ignore such steps")
    text, names = graph_module(states, transitions)
    # Quint resolves an import relative to the importing file.
    shutil.copyfile(SPEC, directory / "delivery.qnt")
    (directory / "graph.qnt").write_text(text)
    code, output = run_command(directory, [
        quint, "verify", "graph.qnt", "--main", "graph", "--backend", "tlc", "--no-invariant",
        "--temporal", ",".join(names),
    ])
    violated = re.findall(r"(\w+) is violated", output)
    require(outcome("graph", code, output) == "holds", "graph",
            f"TLC and Tokimori have different states or transitions: {violated}")
    explored = re.search(
        r"(\d+) states generated, (\d+) distinct states found, 0 states left on queue", output
    )
    # TLC generates the initial state and the target of each transition, so there are no others.
    require(explored and explored.groups() == (str(1 + len(transitions)), str(len(states))), "graph",
            f"expected {len(states)} states and {len(transitions)} transitions\n{output[-2000:]}")
    print(f"exhaustive: the same {len(states)} states and {len(transitions)} transitions, by source, "
          "action and target, in TLC and Tokimori")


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
    compare_graph(directory, quint, states, transitions)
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
