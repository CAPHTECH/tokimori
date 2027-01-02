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

# Alloy lists an atom only under its most specific signature, at three levels here.
HIERARCHY = """
abstract sig Node {}
sig Plain extends Node { var link: lone Node, mark: Node -> Mark }
sig Leaf extends Plain {}
one sig Root extends Node {}
abstract var sig Mark {}
var sig Live, Dead extends Mark {}
var sig Seen in Node {}
sig Both in Plain + Root {}
fact Start { some Leaf and some Plain - Leaf and some link and some mark and some Both }
fact Change { always (Live' != Live and some Live and some Dead and Seen' != Seen and link' != link) }
hierarchy: run {} for 4 but 4 steps
"""


@dataclass(frozen=True)
class Probe:
    """A rule of the adapter guide, the Analyzer's results that support it, and the adapter's answer."""
    name: str
    text: str
    found: dict
    command: tuple = None
    meanings: dict = None


PROBES = (
    Probe("raised scope",
          "sig A {} one sig B, C extends A {} pred P { #A = 1 } assert S { always P }\ncheck S for exactly 1 A",
          {"S": True}, ("check", "S"), {"$scope": "Unsupported"}),
    Probe("raised default",
          "sig A {} one sig B, C, D, E extends A {}\nx: run { #A = 4 }",
          {"x": True}, ("run", "x"), {"$scope": "Unsupported"}),
    Probe("difference of an abstract signature",
          "abstract sig A {} lone sig L extends A {} sig B extends A {}\n"
          "x: run { no L and #B = 3 } for 3\ny: run { no L and #B = 2 } for 3",
          {"x": False, "y": True}, ("run", "x"), {"$scope": "Unsupported"}),
    Probe("difference if the parent comes first",
          "abstract sig A {} lone sig L extends A {} abstract sig M extends A {} lone sig X, Y extends M {}\n"
          "x: run { some X and some Y } for 2 A",
          {"x": False}, ("run", "x"), {"$scope": "Unsupported"}),
    Probe("no difference if the extension comes first",
          "abstract sig M extends A {} lone sig X, Y extends M {} abstract sig A {} lone sig L extends A {}\n"
          "x: run { some X and some Y } for 2 A",
          {"x": True}, ("run", "x"), {"$scope": "Unsupported"}),
    Probe("indirect number if the root comes first",
          "abstract sig A {} abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {}\n"
          "lone sig X, Y extends N {}\nx: run { some X and some Y } for 2 A",
          {"x": False}, ("run", "x"), {"$scope": "Unsupported"}),
    Probe("indirect number if the root comes last",
          "abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {}\n"
          "lone sig X, Y extends N {} abstract sig A {}\nx: run { some X and some Y } for 2 A",
          {"x": True}, ("run", "x"), {"$scope": "Unsupported"}),
    Probe("enumeration",
          "abstract sig A {} one sig B, C, D, E extends A {}\nx: run { #A = 4 } for 2\ny: run { #A != 4 } for 7",
          {"x": True, "y": False}, ("run", "x"), {"$scope": "signature scope"}),
    Probe("partial scope",
          "sig A {} one sig B {}\nx: run { #A = 2 } for 2 A\ny: run { #A = 3 or #B != 1 } for 2 A",
          {"x": True, "y": False}, ("run", "x"), {"$scope": "signature scope"}),
    Probe("default scope and bitwidth",
          "sig A {} x: run { #A = 3 }\ny: run { #A = 4 }\nz: run { some i: Int | i = 7 }\nw: run { some i: Int | i > 7 }",
          {"x": True, "y": False, "z": True, "w": False}, ("run", "x"),
          {"$scope": "default signature scope", "$int": "default integer bitwidth"}),
    Probe("nested step",
          "var sig A {} pred P { some A } fact Start { no A } fact Alternate { always (A'' = A) }\n"
          "x: run { eventually P }\ny: run { eventually (P and after P) }",
          {"x": True, "y": False}, ("run", "x"), {"Alternate": "Unsupported", "x": "Unsupported"}),
    Probe("substitution and precedence",
          "sig T { var n: lone T } var sig A in T {}\n"
          "pred p[x: set T] { some x' } fun f[x: set T]: set T { x' } pred q[x: set T] { after some x }\n"
          "prime: check { all t: T | t.n'.n' = t.(n').(n') }\nunion: check { A + T.n' = (A + T.n)' }\n"
          "call: check { p[A'] iff some A'' }\nfunction: check { f[A'] = A'' }\nlater: check { q[A'] iff some A'' }\n"
          "dot: check { A'.p iff some A'' }\nbound: check { let x = A' | (some x' iff some A'') }\n"
          "rigid: check { all x: A' | x' = x }",
          {"prime": False, "union": True, "call": False, "function": False, "later": False, "dot": False,
           "bound": False, "rigid": False}),
    Probe("partial calls",
          "sig T {} var sig A, B in T {}\npred p[x, y: set T] { some x' and some y' }\n"
          "pred c[i: Int, x: set T] { some i and some x' }\n"
          "box: check { (p[B])[A'] iff (some B' and some A'') }\ndot: check { A'.(p[B]) iff (some B' and some A'') }\n"
          "groups: check { p[B][A'] iff (some B' and some A'') }\nflat: check { (p[B])[A'] iff (some B' and some A') }\n"
          "counted: check { (c[sum a, b: T | 1])[A'] iff some A'' }\nwhole: check { p[B][A] iff (some B' and some A') }",
          {"box": False, "dot": False, "groups": False, "flat": True, "counted": False, "whole": False}),
    Probe("braced quantifier in a call",
          "var sig A {} pred c[i: Int, x: set A] { x' = A } pred P { some A }\n"
          "fact F { always ((c[sum a, b: A { 1 }])[A']) } fact Start { no A }\n"
          "x: run { eventually P }\ny: run { eventually (P and after P) }",
          {"x": True, "y": False}, ("run", "x"), {"F": "Unsupported", "x": "Unsupported"}),
    Probe("bound variables and complete calls",
          "sig T {} var sig A, B in T {} pred p[x: set T] { some x' } fun h[x: set T]: T -> T { x' -> T }\n"
          "every: check { always all x: A' | x' = x and p[x] }\nmembers: check { { x: A' | x' = x } = A' }\n"
          "skolem: run { always some x: A | x' != x }\njoin: check { A'.(h[B]) = A'.(B' -> T) }\n"
          "receiver: check { B'.h[A] = A.(B'' -> T) }",
          {"every": False, "members": False, "skolem": False, "join": False, "receiver": False}),
    Probe("recurrence excludes an example",
          "var sig A {} pred P { some A } pred Q { no A }\n"
          "fact Lock { always (A' = A) } fact J { always eventually (Q) }\nx: run { eventually P }\ny: run {}",
          {"x": False, "y": True}, ("run", "x"), {"J": "Unsupported", "x": "Unsupported"}),
    Probe("static command",
          "sig A {} pred T { always some A } fact F { T } x: run { some A }",
          {"x": True}, ("run", "x"), {"$steps": "Unsupported"}),
    Probe("default horizon",
          "sig A { var f: lone A } x: run { some A }",
          {"x": True}, ("run", "x"), {"$steps": "default time horizon"}),
)
# Scopes that Alloy itself rejects, because they contradict a multiplicity.
REJECTED = (
    ("one sig S {}", "3 S"), ("one sig S {}", "0 S"), ("lone sig S {}", "2 S"), ("some sig S {}", "0 S"),
    ("var one sig S {}", "0 S"), ("sig A {} one sig S extends A {}", "3 but 2 S"),
    ("sig A {} lone sig S extends A {}", "3 but 2 S"), ("sig A {} some sig S extends A {}", "3 but 0 S"),
)
# The bounds that the Analyzer reports for the last two probes.
HORIZONS = {"static command": (-1, -1), "default horizon": (1, 10)}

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
    horizon: tuple

    def position(self, index):
        cycle = len(self.states) - self.loop_start
        return index if index < len(self.states) else self.loop_start + (index - self.loop_start) % cycle

    def future(self, index):
        """Every distinct position at or after an index of the infinite word."""
        return {self.position(i) for i in range(index, index + 2 * len(self.states))}

    def cycle(self):
        return self.future(self.loop_start)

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
    return any(trace.held(i) for i in trace.cycle()) and any(trace.done(i) for i in trace.cycle())


def handed_over(trace):
    return any(not trace.exclusive(i) and trace.done(i + 1) for i in trace.future(0))


def returns_to_idle(trace):
    return any(not trace.held(i) for i in trace.cycle())


def possible_actions(trace, index):
    """Derive the Rust actions between two states from the valuations and the module's events."""
    number = {atom: int(atom.partition("$")[2]) for atom in trace.atoms}
    held, after = set(trace.held(index)), set(trace.held(index + 1))
    done, done_after = set(trace.done(index)), set(trace.done(index + 1))
    actions = ["Wait"] if (held, done) == (after, done_after) else []
    if held < after and len(after - held) == 1:
        (worker, job), = after - held
        name = "Recall" if (job,) in done else "Take"
        if worker not in {other for other, _ in held} and done_after == done - {(job,)}:
            actions.append(f"{name}({number[worker]}, {number[job]})")
    for worker, job in sorted(held):
        if after == {row for row in held if row[1] != job} and done_after == done | {(job,)}:
            actions.append(f"Finish({number[worker]})")
    return actions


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
            state[names[sig.get("ID")]] = (sig.get("var") == "yes", atoms)
        # An atom is listed only under its most specific signature.
        parents = {sig.get("ID"): sig.get("parentID") for sig in instance.findall("sig")}
        for child in names:
            direct = [(atom.get("label"),) for atom in instance.findall(f"sig[@ID='{child}']/atom")]
            parent = parents[child]
            while parent is not None:
                if names[parent] in state:
                    state[names[parent]][1].extend(direct)
                parent = parents.get(parent)
        for _, atoms in state.values():
            atoms.sort()
        for field in instance.findall("field"):
            tuples = [tuple(atom.get("label") for atom in item.findall("atom")) for item in field.findall("tuple")]
            state[f'{names[field.get("parentID")]}.{field.get("label")}'] = (field.get("var") == "yes", sorted(tuples))
        states.append(state)
    atoms = sorted({atom for state in states for _, tuples in state.values() for item in tuples for atom in item})
    horizon = tuple(int(instances[0].get(name)) for name in ("mintrace", "maxtrace"))
    return Trace(length - cycle, states, atoms, horizon)


def read_text(path):
    """Read the relations of each state and the loop entry from the Analyzer's text output."""
    states, loop = [], None
    for line in path.read_text().splitlines():
        if line.startswith("------State "):
            if "(loop)" in line:
                loop = len(states)
            states.append({})
        elif line.startswith("this/"):
            name, _, tuples = line.removeprefix("this/").partition("=")
            rows = tuples.strip("{}")
            states[-1][name.replace("<:", ".")] = sorted(
                tuple(row.split("->")) for row in rows.split(", ") if row)
    return loop, states


def execute(alloy, directory, name, text, output_type="xml"):
    """Run every command of a module. Return the receipt rows and the output directory."""
    path = directory / f"{name}.als"
    path.write_text(text)
    output = directory / f"{name}-{output_type}"
    result = run_command([*alloy, "exec", "--quiet", "--type", output_type, "--command", "*",
                          "--output", str(output), str(path)])
    require(result.returncode == 0, name, f"Alloy exit {result.returncode}: {result.stderr.strip()}")
    try:
        commands = json.loads((output / "receipt.json").read_text())["commands"]
    except (OSError, ValueError, KeyError) as error:
        raise Failure(f"{name}: invalid Alloy receipt: {error}\n{result.stderr.strip()}") from error
    return commands, output


def analyze(alloy, directory, variant):
    """Run a variant of the example. Return the receipt rows and the traces that were found."""
    commands, output = execute(alloy, directory, variant, (EXAMPLE / "dispatch.als").read_text() + VARIANTS[variant])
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


def check_conversion(alloy, directory):
    """Compare the XML conversion with the Analyzer's text output for a module with extensions."""
    _, output = execute(alloy, directory, "hierarchy", HIERARCHY)
    _, text = execute(alloy, directory, "hierarchy", HIERARCHY, "text")
    trace = read_trace(output / "hierarchy-solution-0.xml", "hierarchy")
    loop, states = read_text(text / "hierarchy-solution-0.txt")
    converted = [{name: tuples for name, (_, tuples) in state.items()} for state in trace.states]
    require(trace.loop_start == loop and converted == states, "hierarchy",
            f"converted {trace.loop_start}, {converted}, but the Analyzer shows {loop}, {states}")
    for parent, children in (("Node", ("Plain", "Root")), ("Plain", ("Leaf",)), ("Mark", ("Live", "Dead"))):
        for state in converted:
            require(all(state[child] and set(state[child]) < set(state[parent]) for child in children),
                    "hierarchy", f"{parent} does not extend beyond {children} in {state}")


def probe(alloy, directory, index):
    """Run a probe. Return the input line for the adapter, if the probe has an expected answer."""
    case = PROBES[index]
    name = f"probe{index}"
    commands, output = execute(alloy, directory, name, case.text + "\n")
    found = {label: bool(row.get("solution")) for label, row in commands.items()}
    require(found == case.found, case.name, f"expected {case.found}, got {found}")
    if case.name in HORIZONS:
        trace = read_trace(output / f"{case.command[1]}-solution-0.xml", case.name)
        require(trace.horizon == HORIZONS[case.name], case.name, f"unexpected horizon {trace.horizon}")
    return [["inventory", str(directory / f"{name}.als"), *case.command]] if case.command else []


def check_rejected(alloy, directory):
    for index, (signatures, scope) in enumerate(REJECTED):
        path = directory / f"rejected{index}.als"
        path.write_text(f"{signatures}\nx: run {{}} for {scope}\n")
        result = run_command([*alloy, "exec", "--quiet", "--type", "none", "--output",
                              str(directory / f"rejected{index}"), str(path)])
        require(result.returncode != 0 and "has the multiplicity of" in result.stderr, f"{signatures} for {scope}",
                f"expected an Alloy error, got exit {result.returncode}: {result.stderr.strip()}")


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


def read_inventory(context, rows):
    declarations = {}
    for row in rows:
        if row == ["end"]:
            return declarations
        require(len(row) == 4 and row[0] == "declaration", context, f"expected a declaration, got {row}")
        _, name, meaning, text = row
        require(name not in declarations, context, f"repeated declaration {name}")
        declarations[name] = (meaning, text)
    raise Failure(f"{context}: the inventory ends too early")


def check_inventory(context, claim, variant, inventory, receipt, trace):
    workers = f"exactly {claim.workers} Worker"
    # `N steps` has no explicit lower bound, and no command has an overall number.
    expected = [4, claim.steps, -1, -1, ["exactly 1 Job", workers]]
    require(bounds(receipt) == expected, context, f"the Analyzer used {bounds(receipt)}, expected {expected}")
    if trace is not None:
        require(trace.horizon == (1, claim.steps), context, f"the Analyzer used the horizon {trace.horizon}")
    command = "check command" if claim.kind == "check" else "run command"
    texts = {
        "$command": (command, receipt["source"].replace("\n", " ")),
        "$scope": ("signature scope", f"exactly 1 Job, {workers}, {claim.steps} steps"),
        "$steps": ("time horizon", f"{claim.steps} steps"),
        "$int": ("default integer bitwidth", "default: 4 int"),
    }
    for name, expected in texts.items():
        require(inventory.get(name) == expected, context, f"expected {name} {expected}, got {inventory.get(name)}")
    target = claim.assertion or claim.label
    property = UNSUPPORTED if claim.property == REACHED and variant == "fair" else claim.property
    meaning = inventory.get(target, (None,))[0]
    require(meaning == property, context, f"expected {property}, got {meaning}")
    fairness = inventory.get("ReturnToIdle", (None,))[0]
    require(fairness == ('Justice("Idle")' if variant == "fair" else None), context, f"wrong fairness {fairness}")


def check_trace(context, claim, variant, trace, rows):
    """Compare the imported lasso with the trace. Return whether a step was ambiguous."""
    row = next(rows, [])
    ambiguous = row[:1] == ["ambiguous"]
    possible = [possible_actions(trace, index) for index in range(len(trace.states))]
    first = next((index for index, actions in enumerate(possible) if len(actions) != 1), None)
    require(all(possible), context, f"a step has no action: {possible}")
    require(row == ["ambiguous", str(first)] if first is not None else not ambiguous,
            context, f"the actions {possible} do not agree with {row}")
    if ambiguous:
        row = next(rows, [])
    kind = "counterexample" if claim.kind == "check" else "example"
    require(len(row) == 4 and row[0] == kind, context, f"expected a {kind}, got {row}")
    words = [
        " ".join(["->".join(item) for item in state["Worker.job"][1]] + [atom for atom, in state["Done"][1]])
        for state in trace.states
    ]
    require(int(row[1]) == trace.loop_start, context, f"loop entry {row[1]}, expected {trace.loop_start}")
    require(row[2].split("|") == [*words, words[trace.loop_start]], context, f"imported states {row[2]}")
    # The evidence names worker 0, which is the first possibility. The last step closes the cycle.
    actions = "[" + ", ".join(f"Action({actions[0]})" for actions in possible) + "]"
    require(row[3] == actions, context, f"imported steps {row[3]}, expected {actions}")
    require(variant != "fair" or returns_to_idle(trace), context, "the cycle violates the justice fact")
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
    check_conversion(alloy, directory)
    check_rejected(alloy, directory)
    lines = [
        line for variant, claim, _, traces in cases
        for line in request(directory, variant, claim, traces.get(claim.label))
    ]
    for index in range(len(PROBES)):
        lines += probe(alloy, directory, index)
    rows = consume(directory, lines)
    ambiguous = set()
    imported = 0
    for variant, claim, commands, traces in cases:
        context = f"{variant}/{claim.label}"
        result = classify(claim, commands, traces)
        check_inventory(context, claim, variant, read_inventory(context, rows),
                        commands[claim.label], traces.get(claim.label))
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
            if check_trace(context, claim, variant, traces[claim.label], rows):
                ambiguous.add(context)
        print(f"{context}: Analyzer {result}" + (f", Tokimori {verdict}" if verdict else ""))
    for case in PROBES:
        if case.command:
            inventory = read_inventory(case.name, rows)
            meanings = {name: inventory.get(name, (None,))[0] for name in case.meanings}
            require(meanings == case.meanings, case.name, f"expected {case.meanings}, got {meanings}")
        print(f"Probe {case.name}: as documented")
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
