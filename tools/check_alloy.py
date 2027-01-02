"""Cross-check the Alloy adapter with the Alloy Analyzer on the dispatch example."""

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ElementTree


ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples" / "alloy"
ALLOY_VERSION = "6.2.0"
BUILTIN = {"univ", "Int", "seq/Int", "String"}

# Each variant adds one fact to the module.
VARIANTS = {
    "base": "",
    "fair": "\nfact ReturnToIdle { always eventually Idle }\n",
    "contradictory": "\nfact Contradiction { Taken }\n",
}

NONE_IN_SCOPE = "no instance in scope"
NO_MODELS = "no models in scope"
FOUND = "instance"

ONE_HOLDER = 'Always("Exclusive")'
DELIVERED = 'Response { trigger: "Taken", response: "Delivered" }'
REACHED = 'Reachable("Delivered")'
UNSUPPORTED = "Unsupported"


class Failure(Exception):
    """A required comparison could not be verified."""


@dataclass(frozen=True)
class Claim:
    """One command, its size and bounds, and what its trace must show."""
    kind: str
    label: str
    workers: int
    steps: int
    property: str
    shows: object = None
    models: str = None
    assertion: str = None


@dataclass(frozen=True)
class Trace:
    loop_start: int
    states: list
    atoms: list

    def position(self, index):
        cycle = len(self.states) - self.loop_start
        return index if index < len(self.states) else self.loop_start + (index - self.loop_start) % cycle

    def future(self, index):
        """Every distinct position at or after an index of the infinite word."""
        return {self.position(i) for i in range(index, index + 2 * len(self.states))}

    def held(self, index):
        return self.states[self.position(index)]["Worker.job"][1]

    def exclusive(self, index):
        jobs = [job for _, job in self.held(index)]
        return len(jobs) == len(set(jobs))

    def done(self, index):
        return self.states[self.position(index)]["Done"][1]


# These functions evaluate each command directly on the Analyzer's valuations.
def two_holders(trace):
    return any(not trace.exclusive(i) for i in trace.future(0))


def kept_forever(trace):
    return any(trace.held(i) and not any(trace.done(j) for j in trace.future(i)) for i in trace.future(0))


def delivered(trace):
    return any(trace.done(i) for i in trace.future(0))


def recurs(trace):
    cycle = trace.future(trace.loop_start)
    return any(trace.held(i) for i in cycle) and any(trace.done(i) for i in cycle)


def handed_over(trace):
    return any(not trace.exclusive(i) and trace.done(i + 1) for i in trace.future(0))


CLAIMS = (
    Claim("check", "alone", 1, 5, ONE_HOLDER, two_holders, "aloneModels", "OneHolder"),
    Claim("run", "aloneModels", 1, 5, UNSUPPORTED),
    Claim("check", "pair", 2, 5, ONE_HOLDER, two_holders, "pairModels", "OneHolder"),
    Claim("run", "pairModels", 2, 5, UNSUPPORTED),
    Claim("check", "short", 2, 2, ONE_HOLDER, two_holders, "shortModels", "OneHolder"),
    Claim("run", "shortModels", 2, 2, UNSUPPORTED),
    Claim("check", "TakenIsDelivered", 1, 5, DELIVERED, kept_forever, "aloneModels", "TakenIsDelivered"),
    Claim("run", "delivery", 1, 5, REACHED, delivered),
    Claim("run", "recurring", 1, 5, UNSUPPORTED, recurs),
    Claim("run", "handover", 2, 5, UNSUPPORTED, handed_over),
)

# The Analyzer's result and the Rust verdict. `short` shows a horizon that hides a violation.
CHECKS = {
    ("base", "alone"): (NONE_IN_SCOPE, "Holds"),
    ("base", "pair"): (FOUND, "Violated"),
    ("base", "short"): (NONE_IN_SCOPE, "Violated"),
    ("base", "TakenIsDelivered"): (FOUND, "Violated"),
    ("fair", "alone"): (NONE_IN_SCOPE, "Holds"),
    ("fair", "pair"): (FOUND, "Violated"),
    ("fair", "short"): (NONE_IN_SCOPE, "Violated"),
    ("fair", "TakenIsDelivered"): (NONE_IN_SCOPE, "Holds"),
}


def require(condition, context, message):
    if not condition:
        raise Failure(f"{context}: {message}")


def run_command(command, input=None, cwd=None):
    try:
        return subprocess.run(command, cwd=cwd, input=input, capture_output=True, text=True)
    except OSError as error:
        raise Failure(f"{command[0]}: {error}") from error


def read_trace(path, context):
    """Convert the XML output. One instance element stands for one state."""
    instances = ElementTree.parse(path).getroot().findall("instance")
    require(instances, context, "no states in the XML output")
    length, cycle = (int(instances[0].get(name)) for name in ("tracelength", "looplength"))
    require(len(instances) == length and 1 <= cycle <= length, context, "inconsistent trace length")
    states = []
    for instance in instances:
        require((int(instance.get("tracelength")), int(instance.get("looplength"))) == (length, cycle),
                context, "the states disagree on the trace length")
        names = {sig.get("ID"): sig.get("label").removeprefix("this/") for sig in instance.findall("sig")}
        state = {}
        for sig in instance.findall("sig"):
            if sig.get("label") in BUILTIN:
                continue
            atoms = [(atom.get("label"),) for atom in sig.findall("atom")]
            state[names[sig.get("ID")]] = (sig.get("var") == "yes", sorted(atoms))
        for field in instance.findall("field"):
            tuples = [tuple(atom.get("label") for atom in item.findall("atom")) for item in field.findall("tuple")]
            state[f'{names[field.get("parentID")]}.{field.get("label")}'] = (field.get("var") == "yes", sorted(tuples))
        states.append(state)
    atoms = sorted({atom for state in states for _, tuples in state.values() for item in tuples for atom in item})
    return Trace(length - cycle, states, atoms)


def analyze(alloy, directory, variant):
    """Run every command of a variant. Return the receipt rows and the traces that were found."""
    path = directory / f"{variant}.als"
    path.write_text((EXAMPLE / "dispatch.als").read_text() + VARIANTS[variant])
    output = directory / f"{variant}-output"
    result = run_command([*alloy, "exec", "--quiet", "--type", "xml", "--command", "*",
                          "--output", str(output), str(path)])
    require(result.returncode == 0, variant, f"Alloy exit {result.returncode}: {result.stderr.strip()}")
    try:
        commands = json.loads((output / "receipt.json").read_text())["commands"]
    except (OSError, ValueError, KeyError) as error:
        raise Failure(f"{variant}: invalid Alloy receipt: {error}\n{result.stderr.strip()}") from error
    expected = {claim.label: claim.kind for claim in CLAIMS}
    require({name: row.get("type") for name, row in commands.items()} == expected,
            variant, f"expected commands {expected}, got {sorted(commands)}")
    traces = {}
    for path in output.glob("*.xml"):
        label = path.name.removesuffix("-solution-0.xml")
        require(label in commands, variant, f"unexpected output {path.name}")
        traces[label] = read_trace(path, f"{variant}/{label}")
    found = {name for name, row in commands.items() if row.get("solution")}
    require(found == set(traces), variant, f"solutions {sorted(found)} but traces {sorted(traces)}")
    return commands, traces


def bounds(row):
    return [row.get(key) for key in ("bitwidth", "maxprefix", "minprefix", "overall", "scopes")]


def classify(claim, commands, traces):
    if claim.label in traces:
        return FOUND
    if claim.models is None:
        return NONE_IN_SCOPE
    require(bounds(commands[claim.label]) == bounds(commands[claim.models]),
            claim.label, f"{claim.models} has other bounds")
    return NONE_IN_SCOPE if claim.models in traces else NO_MODELS


def request(directory, variant, claim, trace):
    """The input lines for one command, in the order of the consumer's output."""
    path = directory / f"{variant}.als"
    yield ["inventory", str(path), claim.kind, claim.label]
    if (variant, claim.label) in CHECKS:
        yield ["verdict", str(claim.workers), claim.assertion, "fair" if variant == "fair" else "-"]
    if trace is not None:
        yield ["trace", str(claim.workers), claim.kind, claim.label, str(trace.loop_start), *trace.atoms]
        for state in trace.states:
            yield ["state"]
            for name, (mutable, tuples) in state.items():
                yield ["relation", name, "var" if mutable else "-", *map(" ".join, tuples)]
        yield ["end"]


def consume(directory, requests):
    consumer = directory / "consumer"
    src = consumer / "src"
    src.mkdir(parents=True)
    (consumer / "Cargo.toml").write_text(
        '[package]\nname = "alloy-check"\nversion = "0.0.0"\nedition = "2021"\n'
        '[workspace]\n[dependencies]\n'
        f'tokimori.path = {json.dumps(str(ROOT), ensure_ascii=False)}\n'
        'tokimori.features = ["alloy"]\n'
    )
    main = Path(__file__).with_suffix(".rs").read_text()
    included = '#[path = "../../dispatch.rs"]'
    require(included in main, "consumer", "the model is not included")
    model = json.dumps(str(EXAMPLE / "dispatch.rs"), ensure_ascii=False)
    (src / "main.rs").write_text(main.replace(included, f"#[path = {model}]"))
    result = run_command(["cargo", "run", "--offline", "--quiet"],
                         "".join("\t".join(line) + "\n" for line in requests), consumer)
    require(result.returncode == 0, "Tokimori", result.stderr.strip())
    return iter([line.split("\t") for line in result.stdout.splitlines()])


def check_inventory(context, claim, variant, row, receipt):
    require(len(row) == 6 and row[0] == "inventory", context, f"expected an inventory, got {row}")
    _, command, scope, steps, bitwidth, meanings = row
    source = receipt["source"].replace("\n", " ")
    require(command == source, context, f"extracted command {command}, Analyzer read {source}")
    workers = f"exactly {claim.workers} Worker"
    require(receipt.get("scopes") == ["exactly 1 Job", workers], context, f"wrong scopes {receipt.get('scopes')}")
    require(scope == f"exactly 1 Job, {workers}, {claim.steps} steps", context, f"wrong scope text {scope}")
    require(receipt["maxprefix"] == claim.steps and steps == f"{claim.steps} steps", context, f"wrong horizon {steps}")
    require(f"default: {receipt['bitwidth']} int" == bitwidth, context, f"wrong bitwidth {bitwidth}")
    expected = claim.property
    if expected == REACHED and variant == "fair":
        expected = UNSUPPORTED
    require(meanings == expected, context, f"expected {expected}, got {meanings}")


def check_trace(context, claim, trace, rows):
    """Compare the imported lasso with the trace. Return whether a step was ambiguous."""
    row = next(rows, [])
    ambiguous = row[:1] == ["ambiguous"]
    if ambiguous:
        step = int(row[1])
        require(not trace.exclusive(step) and trace.done(step + 1), context, f"step {step} is not ambiguous")
        row = next(rows, [])
    kind = "counterexample" if claim.kind == "check" else "example"
    require(len(row) == 4 and row[0] == kind, context, f"expected a {kind}, got {row}")
    words = [
        " ".join(["->".join(item) for item in state["Worker.job"][1]] + [atom for atom, in state["Done"][1]])
        for state in trace.states
    ]
    require(int(row[1]) == trace.loop_start, context, f"loop entry {row[1]}, expected {trace.loop_start}")
    require(row[2].split("|") == [*words, words[trace.loop_start]], context, f"imported states {row[2]}")
    require(claim.shows is None or claim.shows(trace), context, "the trace does not show what the command claims")
    return ambiguous


def check(alloy, directory):
    version = run_command([*alloy, "version"])
    require(version.returncode == 0 and version.stdout.strip() == ALLOY_VERSION, "Alloy",
            f"expected {ALLOY_VERSION}, got {version.stdout.strip()} {version.stderr.strip()}")
    cases = []
    for variant in VARIANTS:
        commands, traces = analyze(alloy, directory, variant)
        for claim in CLAIMS:
            cases.append((variant, claim, commands, traces))
    rows = consume(directory, [
        line for variant, claim, _, traces in cases
        for line in request(directory, variant, claim, traces.get(claim.label))
    ])
    ambiguous = set()
    imported = 0
    for variant, claim, commands, traces in cases:
        context = f"{variant}/{claim.label}"
        result = classify(claim, commands, traces)
        check_inventory(context, claim, variant, next(rows, []), commands[claim.label])
        if variant == "contradictory":
            expected, verdict = (NO_MODELS if claim.kind == "check" else NONE_IN_SCOPE), None
        else:
            expected, verdict = CHECKS.get((variant, claim.label), (FOUND, None))
        require(result == expected, context, f"expected {expected}, got {result}")
        if verdict is not None:
            row = next(rows, [])
            require(row == ["verdict", verdict], context, f"expected Rust verdict {verdict}, got {row}")
        if result == FOUND:
            imported += 1
            if check_trace(context, claim, traces[claim.label], rows):
                ambiguous.add(context)
        print(f"{context}: Analyzer {result}" + (f", Tokimori {verdict}" if verdict else ""))
    require(next(rows, None) is None, "Tokimori", "additional output")
    require({"base/handover", "fair/handover"} <= ambiguous, "handover", f"expected an ambiguous step, got {ambiguous}")
    print(f"Commands: {len(cases)}, traces imported and replayed: {imported}, "
          f"traces that needed action evidence: {len(ambiguous)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", default=os.environ.get("ALLOY_JAR"),
                        help="the Alloy distribution (default: the ALLOY_JAR environment variable)")
    parser.add_argument("--java", default="java", help="the Java executable (default: java)")
    arguments = parser.parse_args()
    if not arguments.jar:
        parser.error("pass --jar or set ALLOY_JAR")
    alloy = [arguments.java, "-jar", str(Path(arguments.jar).resolve())]
    started = time.monotonic()
    try:
        with tempfile.TemporaryDirectory(prefix="tokimori-alloy-") as work:
            check(alloy, Path(work))
    except (Failure, OSError, ElementTree.ParseError) as error:
        print(error, file=sys.stderr)
        return 1
    print(f"Completed Alloy {ALLOY_VERSION} cross-check in {time.monotonic() - started:.1f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
