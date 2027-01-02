"""Run generated tests against satisfying and faulty models and check regeneration.

Needs Cargo and rustfmt. Expected outcomes follow from the requirements in
tests/support/generate.rs and from the transitions written out below.
"""

from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
GENERATED = ROOT / "tests/generated"
INPUTS = ("worker", "outbox", "xiryu")

VIOLATED = "property violated"
NO_EXECUTIONS = "no eligible executions"
NO_IDLE = "missing idle step at the last state"
UNREACHABLE = "target unreachable"


def trigger(found, expected):
    return f"unexpected trigger: {found} instead of {expected}"


@dataclass(frozen=True)
class Expected:
    """What one generated test checks, taken from the requirements."""

    spec: str
    declaration: str
    location: str
    revision: str
    requirements: tuple
    formula: str
    kind: str
    predicates: tuple
    fairness: tuple = ()

    @property
    def model(self):
        return "outbox" if self.spec == "outbox" else "worker"


RUNNING = ("justice", "running")
SENT = ("weak", "Send")
ACKNOWLEDGED = ("strong", "Ack")
TAKEN = ("strong", "Take")
TESTS = {
    "worker_finishes": Expected(
        "worker", "R-DONE", "orders.md:8", "r3", ("REQ-PROGRESS",), "F Done",
        "eventually", ("done",), (TAKEN,),
    ),
    "worker_is_never_lost": Expected(
        "worker", "R-LOST", "orders.md:9", "r3", ("REQ-PROGRESS", "REQ-SAFETY"), "G !Lost",
        "never", ("lost",),
    ),
    "scheduler_finishes": Expected(
        "xiryu", "R_DONE", "scheduler.dsl:16", "v1", ("REQ-PROGRESS",), "F Done",
        "eventually", ("done",), (TAKEN,),
    ),
    "outbox_stays_within_capacity": Expected(
        "outbox", "P-CAPACITY", "policy.txt:4", "2026-11", ("REQ-SAFETY", "REQ-MEMORY"),
        "G WithinCapacity", "always", ("within capacity",),
    ),
    "messages_are_never_duplicated": Expected(
        "outbox", "P-ONCE", "policy.txt:5", "2026-11", ("REQ-ONCE",), "G !Duplicated",
        "never", ("duplicated",),
    ),
    "duplicates_are_retracted": Expected(
        "outbox", "P-RETRACT", "policy.txt:6", "2026-11", ("REQ-ONCE",),
        "G(Duplicated -> F Retracted)", "response", ("duplicated", "retracted"),
    ),
    "queued_messages_are_delivered": Expected(
        "outbox", "O-DELIVERY", "outbox.txt:8", "r12", ("REQ-DELIVERY",),
        "G(Queued -> F Delivered)", "response", ("queued", "delivered"), (SENT, ACKNOWLEDGED),
    ),
    "outbox_settles_repeatedly": Expected(
        "outbox", "O-SETTLES", "outbox.txt:10", "r12", ("REQ-DELIVERY",), "G F Settled",
        "infinitely often", ("settled",), (RUNNING, SENT, ACKNOWLEDGED),
    ),
    "halted_outbox_runs_again": Expected(
        "outbox", "O-RESTART", "outbox.txt:11", "r12", ("REQ-OPERATION",),
        "G(Halted -> F Running)", "response", ("halted", "running"), (RUNNING,),
    ),
    "outbox_can_halt": Expected(
        "outbox", "O-HALT", "outbox.txt:12", "r12", ("REQ-OPERATION",), "find_state(Halted)",
        "reachable", ("halted",),
    ),
}
OUTBOX_IDLING = [
    name for name, test in TESTS.items() if test.model == "outbox" and test.kind != "reachable"
]
WORKER_TESTS = [name for name, test in TESTS.items() if test.model == "worker"]

# The models, written from their requirements. An outbox state is (phase, held, copies).
INITIAL = {"worker": "Ready", "outbox": ("Empty", 0, 0)}
HOLDS = {
    "done": lambda state: state == "Done",
    "lost": lambda state: state == "Lost",
    "within capacity": lambda state: state[1] <= 1,
    "duplicated": lambda state: state[2] > 1,
    "retracted": lambda state: state[2] == 0,
    "queued": lambda state: state[0] == "Queued",
    "delivered": lambda state: state[0] == "Delivered",
    "settled": lambda state: state[0] in ("Empty", "Delivered"),
    "halted": lambda state: state[0] == "Halted",
    "running": lambda state: state[0] != "Halted",
}


def successors(model, state, fault):
    """Returns every enabled action and its complete destination under the named fault."""
    if model == "worker":
        steps = {
            "Ready": {("Wait", "Busy"), ("Take", "Done")}, "Busy": {("Retry", "Ready")},
            "Done": {("Hold", "Done")}, "Lost": set(),
        }[state]
        return steps - {("Take", "Done")} if fault == "the resource cannot be taken" else steps
    phase, held, _ = state
    steps = {("Idle", state)}
    if phase == "Queued" and fault == "a queued outbox cannot idle":
        steps = set()
    if phase == "Sending" and fault == "idling counts as an acknowledgement":
        steps = {("Ack", state)}
    if phase == "Empty":
        if fault != "nothing can be queued":
            steps.add(("Enqueue", ("Queued", 1, 0)))
        if fault != "the outbox cannot halt":
            steps.add(("Halt", ("Halted", 0, 0)))
    elif phase == "Queued":
        steps.add(("Send", ("Sending", held, 0)))
    elif phase == "Sending":
        retried = 2 if fault == "a retry holds the message twice" else held
        steps.add(("Fail", ("Queued", retried, 0)))
        if fault != "no acknowledgement arrives":
            copies = 2 if fault == "a message is delivered twice" else 1
            steps.add(("Ack", ("Delivered", 0, copies)))
    elif phase == "Delivered":
        steps.add(("Enqueue", ("Queued", 1, 0)))
    elif fault == "a halted outbox can restart":
        steps.add(("Halt", ("Empty", 0, 0)))
    return steps


@dataclass(frozen=True)
class Fault:
    """A change to one file and the tests that must fail because of it."""

    name: str
    file: str
    old: str
    new: str
    failures: dict


IDLE = "let mut next = vec![(Action::Idle, *state)];"
FAULTS = (
    Fault(
        "the resource cannot be taken", "worker.rs", ", (Action::Take, State::Done)]", "]",
        {"worker_finishes": VIOLATED, "scheduler_finishes": VIOLATED},
    ),
    Fault(
        "every run ends", "worker.rs",
        "vec![(Action::Wait, State::Busy), (Action::Take, State::Done)],\n"
        "            State::Busy => vec![(Action::Retry, State::Ready)],\n"
        "            State::Done => vec![(Action::Hold, State::Done)],",
        "vec![(Action::Wait, State::Busy), (Action::Take, State::Done)],\n"
        "            State::Busy => vec![],\n"
        "            State::Done => vec![],",
        dict.fromkeys(WORKER_TESTS, NO_EXECUTIONS),
    ),
    Fault(
        "there is no initial state", "worker.rs", "vec![State::Ready]", "vec![]",
        dict.fromkeys(WORKER_TESTS, "search error: EmptyInitial"),
    ),
    Fault(
        "the limit is too small", "worker_spec.rs",
        "model_states: None", "model_states: Some(1)",
        dict.fromkeys(
            ("worker_finishes", "worker_is_never_lost"),
            "search error: LimitExceeded { resource: ModelStates, limit: 1 }",
        ),
    ),
    Fault(
        "a retry holds the message twice", "outbox.rs",
        "to(Phase::Queued, state.held, 0)", "to(Phase::Queued, 2, 0)",
        {"outbox_stays_within_capacity": VIOLATED},
    ),
    Fault(
        "a message is delivered twice", "outbox.rs",
        "to(Phase::Delivered, 0, 1)", "to(Phase::Delivered, 0, 2)",
        {"messages_are_never_duplicated": VIOLATED, "duplicates_are_retracted": VIOLATED},
    ),
    Fault(
        "no acknowledgement arrives", "outbox.rs",
        "next.push((Action::Ack, to(Phase::Delivered, 0, 1)));", "",
        {"queued_messages_are_delivered": VIOLATED, "outbox_settles_repeatedly": VIOLATED},
    ),
    Fault(
        "nothing can be queued", "outbox.rs",
        "next.push((Action::Enqueue, to(Phase::Queued, 1, 0)));", "",
        {"queued_messages_are_delivered": trigger("Unreachable", "ReachableOnFairExecution")},
    ),
    Fault(
        "the outbox cannot halt", "outbox.rs",
        "next.push((Action::Halt, to(Phase::Halted, 0, 0)));", "",
        {
            "outbox_can_halt": UNREACHABLE,
            "halted_outbox_runs_again": trigger("Unreachable", "ReachableWithoutFairContinuation"),
        },
    ),
    Fault(
        "a halted outbox can restart", "outbox.rs",
        "Phase::Halted => {}",
        "Phase::Halted => next.push((Action::Halt, to(Phase::Empty, 0, 0))),",
        {
            "halted_outbox_runs_again":
                trigger("ReachableOnFairExecution", "ReachableWithoutFairContinuation"),
        },
    ),
    Fault(
        "the outbox never counts as running", "outbox.rs",
        "Seen::Running => state.phase != Phase::Halted", "Seen::Running => false",
        {"outbox_settles_repeatedly": NO_EXECUTIONS, "halted_outbox_runs_again": NO_EXECUTIONS},
    ),
    Fault(
        "a queued outbox cannot idle", "outbox.rs", IDLE,
        "let mut next = vec![(Action::Idle, *state)];\n"
        "        if state.phase == Phase::Queued {\n            next.clear();\n        }",
        dict.fromkeys(OUTBOX_IDLING, NO_IDLE),
    ),
    Fault(
        "idling counts as an acknowledgement", "outbox.rs", IDLE,
        "let idle = if state.phase == Phase::Sending { Action::Ack } else { Action::Idle };\n"
        "        let mut next = vec![(idle, *state)];",
        {"queued_messages_are_delivered": NO_IDLE, "outbox_settles_repeatedly": NO_IDLE},
    ),
)


class Failure(Exception):
    """A required comparison could not be verified."""


def require(condition, context, message):
    if not condition:
        raise Failure(f"{context}: {message}")


def run(directory, *command, expected=0, **environment):
    try:
        result = subprocess.run(
            command, cwd=directory, capture_output=True, text=True, encoding="utf-8",
            env={**os.environ, **environment},
        )
    except OSError as error:
        raise Failure(f"{command[0]}: {error}") from error
    require(
        result.returncode == expected, " ".join(map(str, command)),
        f"expected exit {expected}, got {result.returncode}\n{result.stdout}{result.stderr}",
    )
    return result


def check_regeneration(directory):
    run(ROOT, "cargo", "build", "--quiet", "--locked", "--example", "generate",
        "--features", "generate,xiryu")

    def example(*arguments, expected=0):
        return run(
            ROOT, "cargo", "run", "--quiet", "--locked", "--example", "generate",
            "--features", "generate,xiryu", "--", *map(str, arguments), expected=expected,
        )

    for name in INPUTS:
        checked_in = GENERATED / f"{name}_spec.rs"
        text = checked_in.read_bytes()
        for _ in range(2):
            printed = example(name).stdout.encode()
            require(printed == text, checked_in, "differs from the regenerated text")
        example(name, "--check", checked_in)

    target = directory / "spec.rs"
    example("outbox", "--check", target, expected=1)
    require(not target.exists(), target, "--check created the file")
    example("outbox", "--write", target)
    outbox = (GENERATED / "outbox_spec.rs").read_bytes()
    require(target.read_bytes() == outbox, target, "--write did not create the generated text")
    example("worker", "--check", target, expected=1)
    require(target.read_bytes() == outbox, target, "--check changed the file")
    example("worker", "--write", target)
    worker = (GENERATED / "worker_spec.rs").read_bytes()
    require(target.read_bytes() == worker, target, "--write did not replace a stale file")
    for name, text in {
        "handwritten": b"#[test]\nfn by_hand() {}\n",
        "edited": worker + b"\n#[test]\nfn by_hand() {}\n",
        "not UTF-8": worker + b"// \xff\n",
    }.items():
        target.write_bytes(text)
        example("worker", "--write", target, expected=1)
        require(target.read_bytes() == text, target, f"--write replaced a file that is {name}")

    header = worker.replace(b"// Format: 1\n", b"#![allow(non_snake_case)]\n", 1)
    target.write_bytes(header)
    example("worker", "--write", target, expected=1)
    require(target.read_bytes() == header, target, "--write replaced an edited header")
    if os.name == "posix":
        # An argument that is not UTF-8 is an ordinary missing file, not a panic.
        example("worker", "--check", os.fsdecode(b"missing-\xff.rs"), expected=1)
        example(os.fsdecode(b"\xff"), expected=1)


def check_format(directory):
    # The attribute keeps the bytes stable under any project configuration.
    narrow = directory / "narrow"
    narrow.mkdir()
    (narrow / "rustfmt.toml").write_text("max_width = 60\nhard_tabs = true\n")
    attribute = "#![cfg_attr(rustfmt, rustfmt_skip)]\n"
    for name in INPUTS:
        text = (GENERATED / f"{name}_spec.rs").read_text(encoding="utf-8")
        require(text.count(attribute) == 1, name, "expected one rustfmt attribute")
        copy = narrow / f"{name}_spec.rs"
        copy.write_text(text, encoding="utf-8")
        run(narrow, "rustfmt", "--edition", "2021", copy)
        require(copy.read_text(encoding="utf-8") == text, name, "rustfmt changed the file")
        # Without it, the default style still agrees with the layout.
        plain = directory / f"{name}_plain.rs"
        plain.write_text(text.replace(attribute, ""), encoding="utf-8")
        run(directory, "rustfmt", "--edition", "2021", "--check", plain)


def crate(directory, name, features=()):
    root = directory / name
    root.mkdir()
    (root / "src").mkdir()
    (root / "Cargo.toml").write_text(
        f'[package]\nname = "{name}"\nversion = "0.0.0"\nedition = "2021"\n[workspace]\n'
        f"[dependencies.tokimori]\npath = {json.dumps(str(ROOT), ensure_ascii=False)}\n"
        f"features = {json.dumps(list(features))}\n",
        encoding="utf-8",
    )
    return root


def hostile_file(directory):
    driver = crate(directory, "driver", ["generate", "xiryu"])
    inputs = json.dumps(str(ROOT / "tests/support/generate.rs"), ensure_ascii=False)
    (driver / "src/main.rs").write_text(
        f"#[path = {inputs}]\nmod inputs;\n\n"
        "fn main() {\n"
        "    let (inventory, mapping, config) = inputs::hostile();\n"
        '    print!("{}", tokimori::generate::generate(&inventory, &mapping, &config).unwrap());\n'
        "}\n",
        encoding="utf-8",
    )
    return run(driver, "cargo", "run", "--quiet", "--offline").stdout


def outcomes(output, context):
    """Returns the failure message of each test, or None if it passed."""
    results = {}
    for name, result in re.findall(r"^test (\S+) \.\.\. (\w+)$", output, re.MULTILINE):
        require(name not in results, context, f"{name} ran twice")
        require(result in ("ok", "FAILED"), context, f"{name}: {result}")
        results[name] = None if result == "ok" else ""
    for name, message in re.findall(
        r"^---- (\S+) stdout ----\n\n?thread [^\n]* panicked at [^\n]*:\n(.*?)\n"
        r"(?:note: |stack backtrace:|\n)",
        output, re.MULTILINE | re.DOTALL,
    ):
        require(results.get(name) == "", context, f"unexpected failure section for {name}")
        results[name] = message
    return results


def violates(kind, predicates, positions, cycle):
    """Evaluates a property on an infinite execution, without Tokimori."""
    first, *rest = (HOLDS[name] for name in predicates)
    if kind == "always":
        return not all(map(first, positions))
    if kind == "never":
        return any(map(first, positions))
    if kind == "eventually":
        return not any(map(first, positions))
    if kind == "infinitely often":
        return not any(map(first, cycle))
    require(kind == "response", kind, "no evaluation on an infinite execution")
    return any(
        first(state) and not any(map(rest[0], positions[index:] + cycle))
        for index, state in enumerate(positions)
    )


def check_fairness(context, model, fault, fairness, cycle, actions):
    for kind, name in fairness:
        if kind == "justice":
            require(any(map(HOLDS[name], cycle)), context, f"{name} does not recur")
            continue
        enabled = [
            any(action == name for action, _ in successors(model, state, fault)) for state in cycle
        ]
        demanded = all(enabled) if kind == "weak" else any(enabled)
        met = not demanded or name in actions
        require(met, context, f"the cycle is not {kind}ly fair to {name}")


def parse_state(model, text, context):
    if model == "worker":
        require(text in ("Ready", "Busy", "Done", "Lost"), context, f"unreadable state {text}")
        return text
    found = re.fullmatch(r"State \{ phase: (\w+), held: (\d+), copies: (\d+) \}", text)
    require(found, context, f"unreadable state {text}")
    return found.group(1), int(found.group(2)), int(found.group(3))


def check_evidence(fault, outcome, name, message):
    """Checks a whole failure message. Returns 1 if it contains an execution."""
    context = f"{fault}: {name}"
    test = TESTS[name]
    found, *lines = message.splitlines()
    require(found == outcome, context, f"unexpected outcome\n{message}")
    require(
        lines[:3] == [
            f'  declaration: "{test.declaration}" at "{test.location}", revision "{test.revision}"',
            f"  requirements: {json.dumps(test.requirements)}",
            f"  formula: {json.dumps(test.formula)}",
        ],
        context, f"unexpected evidence\n{message}",
    )
    visits_trigger = "unexpected trigger: ReachableOnFairExecution " in outcome
    needs_execution = outcome in (VIOLATED, NO_IDLE) or visits_trigger
    require(bool(lines[3:]) == needs_execution, context, f"unexpected execution\n{message}")
    if not needs_execution:
        return 0

    # Replay complete states on the transitions above.
    title, *steps = lines[3:]
    states, actions = [], []
    for index, line in enumerate(steps):
        step = re.fullmatch(r"    \[(\d+)\] (.*?)(?: --Action\((\w+)\)-->)?", line)
        require(step and int(step.group(1)) == index, context, f"unreadable step\n{message}")
        states.append(parse_state(test.model, step.group(2), context))
        actions.append(step.group(3))
    require(states and actions.pop() is None and None not in actions, context, "steps are missing")
    require(states[0] == INITIAL[test.model], context, f"{states[0]} is not the initial state")
    for state, action, target in zip(states, actions, states[1:]):
        require(
            (action, target) in successors(test.model, state, fault), context,
            f"{state} does not reach {target} by {action}",
        )

    if outcome == NO_IDLE:
        require(title == "  replayed path:", context, f"expected a path\n{message}")
        fair = {action for kind, action in test.fairness if kind != "justice"}
        idles = any(
            target == states[-1] and action not in fair
            for action, target in successors(test.model, states[-1], fault)
        )
        require(not idles, context, "the last state can idle")
        return 1
    cycle = re.fullmatch(r"  replayed execution, repeating from \[(\d+)\]:", title)
    require(cycle, context, f"expected an infinite execution\n{message}")
    start = int(cycle.group(1))
    require(start < len(actions) and states[start] == states[-1], context, "the cycle is open")
    positions, repeated = states[:-1], states[start:-1]
    check_fairness(context, test.model, fault, test.fairness, repeated, actions[start:])
    if visits_trigger:
        trigger_holds = HOLDS[test.predicates[0]]
        require(any(map(trigger_holds, positions)), context, "the trigger does not occur")
    else:
        require(
            violates(test.kind, test.predicates, positions, repeated), context,
            f"the property holds\n{message}",
        )
    return 1


def check_forged_evidence():
    """Requires the replay above to reject plausible evidence that no model produces."""
    def message(name, outcome, execution=(), formula=None):
        test = TESTS[name]
        return "\n".join((
            outcome,
            f'  declaration: "{test.declaration}" at "{test.location}", revision "{test.revision}"',
            f"  requirements: {json.dumps(test.requirements)}",
            f"  formula: {json.dumps(formula or test.formula)}",
            *execution,
        ))

    def lasso(start, *steps):
        lines = [f"  replayed execution, repeating from [{start}]:"]
        for index, (phase, held, copies, *action) in enumerate(steps):
            arrow = f" --Action({action[0]})-->" if action else ""
            state = f"State {{ phase: {phase}, held: {held}, copies: {copies} }}"
            lines.append(f"    [{index}] {state}{arrow}")
        return lines

    retry, restart = "a retry holds the message twice", "a halted outbox can restart"
    capacity, again = "outbox_stays_within_capacity", "halted_outbox_runs_again"
    delivery, lost = "queued_messages_are_delivered", "no acknowledgement arrives"
    visited = trigger("ReachableOnFairExecution", "ReachableWithoutFairContinuation")
    queue = ("Empty", 0, 0, "Enqueue")
    forged = {
        "is not the initial state": (
            retry, VIOLATED, capacity,
            message(capacity, VIOLATED, lasso(0, ("Empty", 2, 0, "Idle"), ("Empty", 2, 0))),
        ),
        "does not reach": (
            retry, VIOLATED, capacity,
            message(capacity, VIOLATED, lasso(
                1, queue, ("Queued", 2, 0, "Idle"), ("Queued", 2, 0),
            )),
        ),
        "the trigger does not occur": (
            restart, visited, again,
            message(again, visited, lasso(0, ("Empty", 0, 0, "Idle"), ("Empty", 0, 0))),
        ),
        "running does not recur": (
            restart, visited, again,
            message(again, visited, lasso(
                1, ("Empty", 0, 0, "Halt"), ("Halted", 0, 0, "Idle"), ("Halted", 0, 0),
            )),
        ),
        "the cycle is not weakly fair to Send": (
            lost, VIOLATED, delivery,
            message(delivery, VIOLATED, lasso(
                1, queue, ("Queued", 1, 0, "Idle"), ("Queued", 1, 0),
            )),
        ),
        "the cycle is not strongly fair to Ack": (
            "no fault", VIOLATED, delivery,
            message(delivery, VIOLATED, lasso(
                1, queue, ("Queued", 1, 0, "Send"), ("Sending", 1, 0, "Fail"), ("Queued", 1, 0),
            )),
        ),
        "the property holds": (
            retry, VIOLATED, capacity,
            message(capacity, VIOLATED, lasso(0, ("Empty", 0, 0, "Idle"), ("Empty", 0, 0))),
        ),
        "unexpected evidence": (
            "every run ends", NO_EXECUTIONS, "worker_finishes",
            message("worker_finishes", NO_EXECUTIONS, formula="wrong"),
        ),
    }
    for reason, arguments in forged.items():
        try:
            check_evidence(*arguments)
        except Failure as error:
            require(reason in str(error), "forged evidence", f"expected {reason}, got {error}")
        else:
            raise Failure(f"forged evidence: accepted although {reason}")


def changed(path, *replacements):
    """Returns the text of a file with every occurrence of each text replaced outside comments."""
    lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    for old, new in replacements:
        found = [index for index, line in enumerate(lines)
                 if old in line and not line.lstrip().startswith("//")]
        require(found, path.name, f"{old} does not occur")
        for index in found:
            lines[index] = lines[index].replace(old, new)
    return "".join(lines)


class Consumer:
    """A crate that runs the generated tests. Each variant changes some files for one run."""

    def __init__(self, directory):
        self.root = crate(directory, "consumer")
        (self.root / "src/lib.rs").write_text("")
        self.tests = self.root / "tests/generated"
        shutil.copytree(GENERATED, self.tests)
        self.names = {f"{test.spec}_spec::{name}" for name, test in TESTS.items()}

    def run(self, files, *arguments, expected=0, **environment):
        originals = {}
        for name, text in files.items():
            path = self.tests / name
            originals[path] = path.read_text(encoding="utf-8") if path.exists() else None
            path.write_text(text, encoding="utf-8")
        result = run(
            self.root, "cargo", "test", "--offline", "--color", "never", "--test", "generated",
            *arguments, expected=expected, **environment,
        )
        for path, text in originals.items():
            path.unlink() if text is None else path.write_text(text, encoding="utf-8")
        return result

    def rejects(self, files, context, error):
        """Requires a compile error, so that no test can pass."""
        result = self.run(files, expected=101)
        require("test result:" not in result.stdout, context, "the tests compiled")
        require(error in result.stderr, context, f"expected {error}\n{result.stderr}")
        return result.stderr


def check_good_models(consumer, directory):
    # The satisfying models, and the same checks with text that tries to leave its place. The
    # generated modules have no prelude, so any name that depends on its surroundings is an error.
    main = (consumer.tests / "main.rs").read_text(encoding="utf-8") + "mod hostile_spec;\n"
    main = re.sub(r"^mod (\w+_spec);", r"#[no_implicit_prelude]\nmod \1;", main, flags=re.MULTILINE)
    require(main.count("no_implicit_prelude") == len(INPUTS) + 1, "main.rs", "modules not found")
    files = {"main.rs": main, "hostile_spec.rs": hostile_file(directory)}
    hostile = {name.replace("outbox_", "hostile_", 1)
               for name in consumer.names if "outbox_spec" in name}
    found = outcomes(consumer.run(files, RUSTFLAGS="-D warnings").stdout, "good models")
    require(set(found) == consumer.names | hostile, "good models", f"unexpected: {sorted(found)}")
    require(not any(found.values()), "good models", f"unexpected failures: {found}")


def check_expressions(consumer):
    """Mapped expressions can neither see a local name nor end a test."""
    outbox, worker = (consumer.tests / f"{name}_spec.rs" for name in ("outbox", "worker"))
    code = outbox.read_text(encoding="utf-8")
    code = code[:code.index("\nmod tokimori_generated {")]
    names = set()
    for group, single in re.findall(r"^    let (?:\(([^)]*)\)|(\w+)) =", code, re.MULTILINE):
        names.update(group.split(", ") if group else [single])
    require({"model", "trigger", "fairness", "evidence"} <= names, "capture", "locals not found")
    used = f"[{', '.join(sorted(names))}]"
    text = changed(
        outbox, ("capacity: 1", f"capacity: {used}"), ("Seen::In(Phase::Queued)", used),
        ("Action::Ack", used),
    )
    places = text.count(used)
    require(places == 10, "capture", f"expected 10 places, found {places}")
    errors = consumer.rejects({"outbox_spec.rs": text}, "capture", "cannot find value")
    for name in sorted(names):
        found = errors.count(f"cannot find value `{name}` in this scope")
        require(found == places, "capture", f"{name} is unresolved in {found} of {places} places")

    # A `return` can leave without a value, or with values for the whole test. The property would
    # then be true, although the resource cannot be taken.
    source = consumer.tests / "worker.rs"
    faulty = changed(source, (", (Action::Take, State::Done)]", "]"))
    everything = (
        "(Scheduler, ::tokimori::Formula::truth(), [::tokimori::Fairness::Strong(Action::Take)])"
    )
    for expression in ("Scheduler", "State::Done", "Action::Take"):
        for attempt in (
            f"if true {{ return }} else {{ {expression} }}", "{ return }",
            f"if true {{ return {everything} }} else {{ {expression} }}",
        ):
            text = changed(worker, (f"(|| {expression})", f"(|| {attempt})"))
            files = {"worker.rs": faulty, "worker_spec.rs": text}
            consumer.rejects(files, f"{attempt} in place of {expression}", "error[E0")

    # Borrowing happens after the whole expression. Adding to a reference gives a faulty model.
    addition = (
        "\nimpl std::ops::Add<bool> for Scheduler {\n    type Output = Scheduler;\n"
        "    fn add(self, _: bool) -> Scheduler {\n        self\n    }\n}\n"
    )
    files = {
        "worker.rs": source.read_text(encoding="utf-8") + addition,
        "worker_spec.rs": changed(worker, ("(|| Scheduler)", "(|| Scheduler + true)")),
    }
    consumer.run(files, "worker_spec::")


def check_names(consumer):
    """Imports and test names cannot replace a name that the generated text uses."""
    # An attribute macro that removes every test it is applied to.
    attribute = consumer.root / "attribute"
    (attribute / "src").mkdir(parents=True)
    (attribute / "Cargo.toml").write_text(
        '[package]\nname = "attribute"\nversion = "0.0.0"\nedition = "2021"\n'
        "[lib]\nproc-macro = true\n"
    )
    (attribute / "src/lib.rs").write_text(
        "use proc_macro::TokenStream;\n\n#[proc_macro_attribute]\n"
        "pub fn remove(_: TokenStream, _: TokenStream) -> TokenStream {\n"
        "    TokenStream::new()\n}\n"
    )
    with (consumer.root / "Cargo.toml").open("a", encoding="utf-8") as manifest:
        manifest.write('[dependencies.attribute]\npath = "attribute"\n')

    worker, outbox = (consumer.tests / f"{name}_spec.rs" for name in ("worker", "outbox"))
    main = (consumer.tests / "main.rs").read_text(encoding="utf-8")
    values = ("None", "Ok", "Err", "drop", "mapped")
    types = ("core", "std", "tokimori", "Option", "Result", "String", "Vec", "Debug", "Iterator",
             "PartialEq", "FnOnce", "Limits", "Model", "Evidence")
    shadow = (
        "#![allow(non_upper_case_globals)]\n"
        "pub const fn ignore_limit(_: usize) -> Option<usize> {\n    None\n}\n"
        "pub const Nothing: () = ();\npub struct Other;\n"
        "/// Method lookup prefers a method that takes the receiver by value.\n"
        "pub trait Hijack: Sized {\n"
    ) + "".join(
        f"    fn {method}<{', '.join(types)}>(self, {', '.join(f'_: {name}' for name in types)}) "
        '{\n        ::std::panic!("hijacked")\n    }\n'
        for method, types in (
            ("expect_idling", ("A", "B", "C")), ("expect_holds", ("A", "B")),
            ("expect_trigger", ("A", "B", "C")), ("expect_reachable", ("A", "B")),
        )
    ) + (
        "    fn completed<T, E>(self, _: Result<T, E>) -> T {\n"
        "        ::std::panic!(\"hijacked\")\n    }\n"
        "}\nimpl<T> Hijack for T {}\n"
    )
    imports = "use crate::shadow::{ignore_limit as Some, " + ", ".join(
        [f"Nothing as {name}" for name in values] + [f"Other as {name}" for name in types]
    ) + "};\nuse attribute::remove as test;\nuse crate::shadow::Hijack as _;\n"
    macros = "".join(
        f'macro_rules! {name} {{ ($($any:tt)*) => {{ compile_error!("{name} was replaced") }} }}\n'
        for name in ("panic", "format")
    )
    limit = "model_states: Some(100)"
    text = changed(
        outbox, (limit, limit.replace("100", "1")),
        ("use crate::outbox::", imports + "use crate::outbox::"),
    )
    files = {
        "main.rs": main.replace("mod outbox;", macros + "mod shadow;\nmod outbox;", 1),
        "shadow.rs": shadow, "outbox_spec.rs": text,
    }
    result = consumer.run(files, "outbox_spec::", expected=101)
    found = outcomes(result.stdout, "imports")
    require(len(found) == 7, "imports", f"unexpected tests: {sorted(found)}\n{result.stderr}")
    for name, message in found.items():
        limited = "search error: LimitExceeded { resource: ModelStates, limit: 1 }\n"
        require((message or "").startswith(limited), f"imports: {name}", "the limit changed")

    # A glob import provides the value that an expression names. With a capacity of zero, the
    # first message already violates the property.
    settings = (
        "pub const TOKIMORI_LIMITS: tokimori::Limits = tokimori::Limits {\n"
        "    model_states: Some(0),\n    automaton_states: None,\n    product_states: None,\n"
        "    product_edges: None,\n};\npub const LIMITS: tokimori::Limits = TOKIMORI_LIMITS;\n"
    )
    for name in ("TOKIMORI_LIMITS", "LIMITS"):
        files = {
            "main.rs": main + "mod settings;\n", "settings.rs": settings,
            "outbox_spec.rs": changed(
                outbox, ("capacity: 1", f"capacity: {name}.model_states.unwrap() as u8"),
                ("use crate::outbox::", "use crate::settings::*;\nuse crate::outbox::"),
            ),
        }
        result = consumer.run(files, "outbox_stays_within_capacity", expected=101)
        message = outcomes(result.stdout, name).get("outbox_spec::outbox_stays_within_capacity")
        require(
            (message or "").startswith(VIOLATED), name,
            f"the generated file hides the import\n{result.stderr}",
        )

    # Any valid test name works, whatever else the file calls by it.
    renamed = ("None", "Some", "Ok", "format", "drop", "test", "model", "fairness", "evidence",
               "options", "mapped", "LIMITS", "core", "std", "tokimori",
               "tokimori_generated")
    for first, second in zip(renamed, renamed[1:] + renamed[:1]):
        text = changed(
            worker, ("fn worker_finishes", f"fn {first}"),
            ("fn worker_is_never_lost", f"fn {second}"),
        )
        output = consumer.run({"worker_spec.rs": text}, "worker_spec::").stdout
        found = outcomes(output, "test names")
        expected = {f"worker_spec::{first}", f"worker_spec::{second}"}
        require(set(found) == expected, "test names", f"unexpected tests: {sorted(found)}")


def check_failed_replay(consumer):
    """A model that changes its initial state rejects its own evidence."""
    take = ", (Action::Take, State::Done)]"
    counter = (
        "{\n            use std::sync::atomic::{AtomicUsize, Ordering};\n"
        "            static CALLS: AtomicUsize = AtomicUsize::new(0);\n"
        "            match CALLS.fetch_add(1, Ordering::SeqCst) {\n"
        "                0 => vec![State::Ready],\n                _ => vec![State::Lost],\n"
        "            }\n        }"
    )
    text = changed(consumer.tests / "worker.rs", (take, "]"), ("vec![State::Ready]", counter))
    result = consumer.run({"worker.rs": text}, "worker_spec::worker_finishes", expected=101)
    message = outcomes(result.stdout, "failed replay")["worker_spec::worker_finishes"]
    lines = (message or "").splitlines()
    require(
        lines and lines[0] == "evidence does not replay: InvalidInitial"
        and re.fullmatch(r"  returned execution, repeating from \[\d+\]:", lines[4])
        and "replayed" not in message,
        "failed replay", f"unexpected message\n{message}",
    )


def check_faults(consumer):
    replayed = 0
    for fault in FAULTS:
        path = consumer.tests / fault.file
        original = path.read_text(encoding="utf-8")
        require(original.count(fault.old) == 1, fault.name, "the text to change is not unique")
        result = consumer.run({fault.file: original.replace(fault.old, fault.new)}, expected=101)
        found = outcomes(result.stdout, fault.name)
        require(set(found) == consumer.names, fault.name, f"unexpected tests\n{result.stderr}")
        failed = {name.split("::")[1]: text for name, text in found.items() if text is not None}
        require(
            set(failed) == set(fault.failures), fault.name,
            f"expected {sorted(fault.failures)} to fail, got {sorted(failed)}",
        )
        for name, message in failed.items():
            replayed += check_evidence(fault.name, fault.failures[name], name, message)
    return replayed


def main():
    try:
        check_forged_evidence()
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            check_regeneration(directory)
            check_format(directory)
            consumer = Consumer(directory)
            check_good_models(consumer, directory)
            check_expressions(consumer)
            check_names(consumer)
            check_failed_replay(consumer)
            replayed = check_faults(consumer)
    except Failure as error:
        print(error, file=sys.stderr)
        return 1
    print(json.dumps({
        "status": "passed",
        "regenerated_files": len(INPUTS),
        "generated_tests": len(TESTS),
        "faults_detected": len(FAULTS),
        "failures_checked": sum(len(fault.failures) for fault in FAULTS),
        "executions_replayed": replayed,
    }, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
