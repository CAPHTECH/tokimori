"""Compare TLC with the Rust example on every configuration in examples/tla."""

import argparse
from dataclasses import dataclass
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
MODULE = ROOT / "examples" / "tla" / "Scheduler.tla"
OVERLAP = ROOT / "tests" / "tla" / "Overlap.tla"
TLC_VERSION = "TLC2 Version 2.19 of 08 August 2024"
STUTTER = "Stutter"
HOLDS, SAFETY_VIOLATION, LIVENESS_VIOLATION = 0, 12, 13
VERDICT_TEXT = {
    HOLDS: "Model checking completed. No error has been found.",
    SAFETY_VIOLATION: "is violated.",
    LIVENESS_VIOLATION: "Temporal properties were violated.",
}

# A state is the pair of the variables pending and busy. These predicates and property forms are
# written from Scheduler.tla, without the Rust example or the adapter.
JOBS = 2
PREDICATES = {
    "WithinBatch": lambda state: 0 <= state[0] <= JOBS,
    "Unfinished": lambda state: state[0] > 0,
    "Finished": lambda state: state[0] == 0,
    "Occupied": lambda state: state[1],
    "Free": lambda state: not state[1],
}
PROPERTIES = {
    "WithinBatch": ("always", "WithinBatch"),
    "Unfinished": ("always", "Unfinished"),
    "Completes": ("eventually", "Finished"),
    "Recovers": ("response", "Occupied", "Free"),
}


@dataclass(frozen=True)
class Case:
    config: str
    exit_code: int
    properties: tuple[str, ...]
    weak: tuple[str, ...] = ()
    strong: tuple[str, ...] = ()


CASES = (
    Case("Safety.cfg", HOLDS, ("WithinBatch",)),
    Case("Unfinished.cfg", SAFETY_VIOLATION, ("Unfinished",)),
    Case("NoFairness.cfg", LIVENESS_VIOLATION, ("Recovers",)),
    Case("WeakRecovers.cfg", HOLDS, ("Recovers",), ("Release", "Run")),
    Case("Weak.cfg", LIVENESS_VIOLATION, ("Completes",), ("Release", "Run")),
    Case("Strong.cfg", HOLDS, ("WithinBatch", "Completes", "Recovers"), ("Release",), ("Run",)),
)


class Failure(Exception):
    """A required comparison could not be verified."""


def require(condition, context, message):
    if not condition:
        raise Failure(f"{context}: {message}")


def run_command(directory, command):
    try:
        return subprocess.run(command, cwd=directory, capture_output=True, text=True)
    except OSError as error:
        raise Failure(f"{command[0]}: {error}") from error


@dataclass(frozen=True)
class Trace:
    """A path whose steps are (action, target). A finite path has no loop start."""

    initial: tuple
    steps: tuple
    loop_start: int | None

    def states(self):
        return [self.initial, *(target for _, target in self.steps)]


# --- Rust output ---

RUST_STATE = re.compile(r"<<(\d+), (TRUE|FALSE)>>")


def rust_state(text, context):
    match = RUST_STATE.fullmatch(text)
    require(match, context, f"invalid state {text!r}")
    return int(match[1]), match[2] == "TRUE"


def rust_path(text, context):
    first, *rest = re.split(r" -(\w+)-> ", text)
    steps = tuple((action, rust_state(target, context)) for action, target in zip(rest[::2], rest[1::2]))
    return rust_state(first, context), steps


def rust_assumptions(text, context):
    """Reads a list such as [Weak("Release"), Strong("Run")]."""
    item = r'(?:Weak|Strong)\("\w+"\)'
    require(re.fullmatch(rf"\[(?:{item}(?:, {item})*)?\]", text), context, "invalid assumptions")
    return sorted(re.findall(r'(Weak|Strong)\("(\w+)"\)', text))


def rust_results():
    process = run_command(
        ROOT, ["cargo", "run", "--quiet", "--locked", "--example", "tla", "--features", "tla"]
    )
    require(process.returncode == 0, "Rust example", process.stderr.strip())
    initial, edges, assumptions, verdicts = set(), set(), {}, {}
    for line in process.stdout.splitlines():
        kind, separator, rest = line.partition(": ")
        require(separator, "Rust example", f"unexpected line {line!r}")
        if kind == "edge":
            source, steps = rust_path(rest, line)
            require(len(steps) == 1, line, "expected one step")
            edges.add((source, *steps[0]))
        elif kind == "initial":
            initial.add(rust_state(rest, line))
        elif kind == "assumed":
            config, name, listed = rest.split(" ", 2)
            require((config, name) not in assumptions, line, "duplicate assumptions")
            assumptions[config, name] = rust_assumptions(listed, line)
        elif kind.endswith(".cfg"):
            match = re.fullmatch(
                r"(\w+) (?:holds|violated by (.+), repeating from state (\d+))", rest
            )
            require(match, line, "invalid verdict")
            key = kind, match[1]
            require(key not in verdicts, line, "duplicate verdict")
            if match[2] is None:
                verdicts[key] = None
            else:
                first, steps = rust_path(match[2], line)
                verdicts[key] = Trace(first, steps, int(match[3]) - 1)
        else:
            require(kind in ("mapping", "dropped", "edited"), "Rust example", f"unexpected line {line!r}")
    require(assumptions.keys() == verdicts.keys(), "Rust example", "assumptions without a verdict")
    return initial, edges, assumptions, verdicts


# --- TLC output ---


def scheduler_state(text, context):
    match = re.fullmatch(r"/\\ pending = (\d+)\n/\\ busy = (TRUE|FALSE)", text.strip())
    require(match, context, f"invalid state {text!r}")
    return int(match[1]), match[2] == "TRUE"


def tlc_graph(path, state, context):
    """Reads the initial states and the transitions. TLC fills the nodes of initial states. It draws
    stuttering steps as unlabelled dashed edges, and only if it checks a temporal property."""
    nodes, initial, edges = {}, set(), set()
    for line in path.read_text().splitlines():
        if match := re.fullmatch(r'(-?\d+) \[label="((?:[^"\\]|\\.)*)"(,style = filled)?\];?', line):
            label = match[2].replace("\\n", "\n").replace("\\\\", "\\")
            nodes[match[1]] = state(label, context)
            if match[3]:
                initial.add(nodes[match[1]])
        elif match := re.match(r"(-?\d+) -> (-?\d+) \[(.*)\];", line):
            label = re.search(r'label="(\w+)"', match[3])
            require(label or 'style="dashed"' in match[3], context, f"invalid edge {line!r}")
            edges.add((match[1], label[1] if label else STUTTER, match[2]))
        else:
            require(not re.match(r"-?\d", line), context, f"invalid node or edge {line!r}")
    require(len(set(nodes.values())) == len(nodes), context, "two nodes have the same state")
    return initial, {(nodes[source], action, nodes[target]) for source, action, target in edges}


def tlc_trace(output, context):
    """Reads the numbered states of a counterexample and the step that closes it."""
    initial, steps, loop_start = None, [], None
    pattern = r"^(State|Back to state) (\d+): (?:<(\w+)[^>\n]*>|(Stuttering))$\n?((?:/\\.*\n)*)"
    for kind, number, action, stuttering, body in re.findall(pattern, output, re.MULTILINE):
        number = int(number)
        require(loop_start is None, context, "the counterexample continues after its loop")
        states = [initial, *(target for _, target in steps)]
        if kind == "Back to state":
            require(0 < number <= len(states), context, f"invalid loop to state {number}")
            loop_start = number - 1
            steps.append((action, states[loop_start]))
        elif stuttering:
            loop_start = len(steps)
            steps.append((STUTTER, states[-1]))
        elif number == 1:
            require(initial is None and action == "Initial", context, "invalid initial state")
            initial = scheduler_state(body, context)
        else:
            require(number == len(steps) + 2, context, f"unexpected state {number}")
            steps.append((action, scheduler_state(body, context)))
    require(initial is not None, context, "no counterexample")
    return Trace(initial, tuple(steps), loop_start)


def run_tlc(options, work, module, config, expected):
    context = f"TLC {config.name}"
    directory = work / config.stem
    directory.mkdir()
    dump = directory / "graph.dot"
    command = [
        options.java, "-XX:+UseParallelGC", f"-Djava.io.tmpdir={directory}",
        "-cp", options.jar, "tlc2.TLC", "-workers", "1", "-deadlock",
        "-metadir", str(directory / "states"), "-dump", "dot,actionlabels", str(dump),
        "-config", str(config), str(module),
    ]
    process = run_command(directory, command)
    output = process.stdout
    require(output.startswith(TLC_VERSION), context,
            f"expected {TLC_VERSION}: {output[:200]} {process.stderr[:500]}")
    require(process.returncode == expected and VERDICT_TEXT[expected] in output, context,
            f"expected exit {expected}, got {process.returncode}:\n{output}")
    return output, dump


# --- Comparison ---


def replay(trace, initial, edges, context):
    states = trace.states()
    require(trace.initial in initial, context, "the first state is not initial in the other graph")
    for index, (source, step) in enumerate(zip(states, trace.steps), 1):
        require((source, *step) in edges, context, f"step {index} is not in the other graph: {source} {step}")
    if trace.loop_start is not None:
        require(0 <= trace.loop_start < len(trace.steps) and states[-1] == states[trace.loop_start],
                context, "the cycle does not close")


def violates(trace, name):
    """Evaluates the property on the states. The last state of a lasso repeats its loop entry."""
    form, *operands = PROPERTIES[name]
    predicates = [PREDICATES[operand] for operand in operands]
    states = trace.states()
    if form == "always":
        return not all(map(predicates[0], states))
    if trace.loop_start is None:
        return False
    cycle = states[trace.loop_start:]
    if form == "eventually":
        return not any(map(predicates[0], states))
    trigger, response = predicates
    return not any(map(response, cycle)) and any(
        trigger(state) and not any(map(response, states[index:]))
        for index, state in enumerate(states)
    )


def require_fair(trace, case, edges, context):
    """Applies the TLA+ definitions, in which a pair of states decides the action of a step."""
    cycle = trace.states()[trace.loop_start:]
    for action in case.weak + case.strong:
        enabled = [any(edge[:2] == (state, action) for edge in edges) for state in cycle]
        taken = any((source, action, target) in edges for source, target in zip(cycle, cycle[1:]))
        required = any(enabled) if action in case.strong else all(enabled)
        require(taken or not required, context, f"the cycle is unfair to {action}")


def check_case(options, work, case, rust_initial, rust_edges, assumptions, verdicts):
    config = MODULE.with_name(case.config)
    output, dump = run_tlc(options, work, MODULE, config, case.exit_code)
    context = case.config
    found = {name: verdicts.pop((context, name), "missing") for name in case.properties}
    require("missing" not in found.values(), context, f"missing Rust verdict: {found}")

    expected = sorted([("Weak", action) for action in case.weak]
                      + [("Strong", action) for action in case.strong])
    for name in case.properties:
        require(assumptions[context, name] == expected, context,
                f"expected the assumptions {expected} for {name}, got {assumptions[context, name]}")

    initial, graph = tlc_graph(dump, scheduler_state, context)
    require(initial == rust_initial, context,
            f"the initial states differ: TLC {sorted(initial)}, Rust {sorted(rust_initial)}")
    temporal = any(PROPERTIES[name][0] != "always" for name in case.properties)
    expected = {edge for edge in rust_edges if temporal or edge[1] != STUTTER}
    if case.exit_code == SAFETY_VIOLATION:
        require(graph and graph <= expected, context, f"unexpected transitions: {graph - expected}")
    else:
        require(graph == expected, context, f"the state graphs differ: {graph ^ expected}")

    if case.exit_code == HOLDS:
        require(set(found.values()) == {None}, context, f"TLC finds no error, Rust finds {found}")
        return initial, graph, None
    (name, witness), = found.items()
    require(witness is not None, context, f"TLC finds a violation of {name}, Rust does not")
    trace = tlc_trace(output, context)
    require((trace.loop_start is None) == (case.exit_code == SAFETY_VIOLATION), context, "wrong trace shape")
    replay(trace, rust_initial, rust_edges, f"{context}: TLC counterexample")
    require(violates(trace, name), context, f"TLC counterexample satisfies {name}")
    require(violates(witness, name), context, f"Rust counterexample satisfies {name}")
    if trace.loop_start is not None:
        require_fair(trace, case, rust_edges, f"{context}: TLC counterexample")
    return initial, graph, witness


def check_overlap(options, work):
    """Confirms the TLC verdict that tests/tla.rs expects, and that one step has two actions."""
    _, dump = run_tlc(options, work, OVERLAP, OVERLAP.with_suffix(".cfg"), LIVENESS_VIOLATION)
    _, graph = tlc_graph(dump, lambda label, _: label, "Overlap.cfg")
    step = {action for source, action, target in graph if (source, target) == ("place = 0", "place = 1")}
    require(step == {"Try", "Slip"}, "Overlap.cfg", f"unexpected actions from 0 to 1: {step}")


def check(options, work):
    configs = {path.name for path in MODULE.parent.glob("*.cfg")}
    require(configs == {case.config for case in CASES}, "examples/tla", f"unexpected files: {configs}")
    rust_initial, rust_edges, assumptions, verdicts = rust_results()
    results = [(case, *check_case(options, work, case, rust_initial, rust_edges, assumptions, verdicts))
               for case in CASES]
    require(not verdicts, "Rust example", f"verdicts without a TLC run: {set(verdicts)}")

    # Every temporal case has the complete graph with its stuttering steps.
    complete = next(graph for case, _, graph, _ in results if case.config == "Strong.cfg")
    for case, initial, _, witness in results:
        if witness is not None:
            context = f"{case.config}: Rust counterexample"
            replay(witness, initial, complete, context)
            require_fair(witness, case, complete, context)
        outcome = "holds" if witness is None else "violated, both counterexamples replayed"
        print(f"{case.config}: TLC exit {case.exit_code}, {', '.join(case.properties)}: {outcome}")
    check_overlap(options, work)
    print(f"Overlap.cfg: TLC exit {LIVENESS_VIOLATION}, as tests/tla.rs expects")
    print(f"{TLC_VERSION}: {len(CASES)} verdicts, {len(rust_initial)} initial state, "
          f"{len(complete)} transitions and all assumptions agree")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", default=os.environ.get("TLA2TOOLS_JAR"),
                        help="tla2tools.jar of release 1.7.4 (default: TLA2TOOLS_JAR)")
    parser.add_argument("--java", default="java", help="the Java command (default: java)")
    options = parser.parse_args()
    if not options.jar:
        parser.error("set --jar or TLA2TOOLS_JAR")
    options.jar = str(Path(options.jar).resolve())
    if os.sep in options.java:
        options.java = str(Path(options.java).resolve())
    try:
        with tempfile.TemporaryDirectory(prefix="tokimori-tla-") as work:
            check(options, Path(work))
    except (Failure, OSError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
