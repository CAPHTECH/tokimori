"""Run generated tests against satisfying and faulty models and check regeneration.

Needs Cargo and rustfmt. Expected outcomes follow from the requirements in
tests/support/generate.rs and from the transitions written out below.
"""

from dataclasses import dataclass, field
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


# Each test, its declaration and its requirements.
TESTS = {
    "worker_finishes": ("R-DONE", "orders.md:8", ["REQ-PROGRESS"]),
    "worker_is_never_lost": ("R-LOST", "orders.md:9", ["REQ-PROGRESS", "REQ-SAFETY"]),
    "scheduler_finishes": ("R_DONE", "scheduler.dsl:16", ["REQ-PROGRESS"]),
    "outbox_stays_within_capacity": ("P-CAPACITY", "policy.txt:4", ["REQ-SAFETY", "REQ-MEMORY"]),
    "messages_are_never_duplicated": ("P-ONCE", "policy.txt:5", ["REQ-ONCE"]),
    "duplicates_are_retracted": ("P-RETRACT", "policy.txt:6", ["REQ-ONCE"]),
    "queued_messages_are_delivered": ("O-DELIVERY", "outbox.txt:8", ["REQ-DELIVERY"]),
    "outbox_settles_repeatedly": ("O-SETTLES", "outbox.txt:10", ["REQ-DELIVERY"]),
    "halted_outbox_runs_again": ("O-RESTART", "outbox.txt:11", ["REQ-OPERATION"]),
    "outbox_can_halt": ("O-HALT", "outbox.txt:12", ["REQ-OPERATION"]),
}
MODEL = {
    name: "worker" if name.startswith(("worker", "scheduler")) else "outbox" for name in TESTS
}
SPEC = {**MODEL, "scheduler_finishes": "xiryu"}
OUTBOX_IDLING = [name for name in TESTS if MODEL[name] == "outbox" and name != "outbox_can_halt"]

# The transitions of each model, by worker state or by outbox phase.
EDGES = {
    "worker": {
        ("Ready", "Wait", "Busy"), ("Ready", "Take", "Done"), ("Busy", "Retry", "Ready"),
        ("Done", "Hold", "Done"),
    },
    "outbox": {
        ("Empty", "Enqueue", "Queued"), ("Empty", "Halt", "Halted"), ("Queued", "Send", "Sending"),
        ("Sending", "Fail", "Queued"), ("Sending", "Ack", "Delivered"),
        ("Delivered", "Enqueue", "Queued"),
        *((phase, "Idle", phase) for phase in ("Empty", "Queued", "Sending", "Delivered", "Halted")),
    },
}
INITIAL = {"worker": "Ready", "outbox": "Empty"}


@dataclass(frozen=True)
class Fault:
    """A change to one file and the tests that must fail because of it."""

    name: str
    file: str
    old: str
    new: str
    failures: dict
    removed: set = field(default_factory=set)
    added: set = field(default_factory=set)


IDLE = "let mut next = vec![(Action::Idle, *state)];"
FAULTS = (
    Fault(
        "the resource cannot be taken", "worker.rs", ", (Action::Take, State::Done)]", "]",
        {"worker_finishes": VIOLATED, "scheduler_finishes": VIOLATED}, removed={("Ready", "Take", "Done")},
    ),
    Fault(
        "every run ends", "worker.rs",
        "vec![(Action::Wait, State::Busy), (Action::Take, State::Done)],\n"
        "            State::Busy => vec![(Action::Retry, State::Ready)],\n"
        "            State::Done => vec![(Action::Hold, State::Done)],",
        "vec![(Action::Wait, State::Busy), (Action::Take, State::Done)],\n"
        "            State::Busy => vec![],\n"
        "            State::Done => vec![],",
        dict.fromkeys(
            ("worker_finishes", "worker_is_never_lost", "scheduler_finishes"), NO_EXECUTIONS
        ),
    ),
    Fault(
        "there is no initial state", "worker.rs", "vec![State::Ready]", "vec![]",
        dict.fromkeys(
            ("worker_finishes", "worker_is_never_lost", "scheduler_finishes"),
            "search error: EmptyInitial",
        ),
    ),
    Fault(
        "the limit is too small", "worker_spec.rs", "model_states: None", "model_states: Some(1)",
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
        removed={("Sending", "Ack", "Delivered")},
    ),
    Fault(
        "nothing can be queued", "outbox.rs",
        "next.push((Action::Enqueue, to(Phase::Queued, 1, 0)));", "",
        {"queued_messages_are_delivered": trigger("Unreachable", "ReachableOnFairExecution")},
        removed={("Empty", "Enqueue", "Queued")},
    ),
    Fault(
        "the outbox cannot halt", "outbox.rs",
        "next.push((Action::Halt, to(Phase::Halted, 0, 0)));", "",
        {
            "outbox_can_halt": UNREACHABLE,
            "halted_outbox_runs_again": trigger("Unreachable", "ReachableWithoutFairContinuation"),
        },
        removed={("Empty", "Halt", "Halted")},
    ),
    Fault(
        "a halted outbox can restart", "outbox.rs",
        "Phase::Halted => {}", "Phase::Halted => next.push((Action::Halt, to(Phase::Empty, 0, 0))),",
        {
            "halted_outbox_runs_again":
                trigger("ReachableOnFairExecution", "ReachableWithoutFairContinuation"),
        },
        added={("Halted", "Halt", "Empty")},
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
        dict.fromkeys(OUTBOX_IDLING, NO_IDLE), removed={("Queued", "Idle", "Queued")},
    ),
    Fault(
        "idling counts as an acknowledgement", "outbox.rs", IDLE,
        "let idle = if state.phase == Phase::Sending { Action::Ack } else { Action::Idle };\n"
        "        let mut next = vec![(idle, *state)];",
        {"queued_messages_are_delivered": NO_IDLE, "outbox_settles_repeatedly": NO_IDLE},
        removed={("Sending", "Idle", "Sending")}, added={("Sending", "Ack", "Sending")},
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


def violates(test, states, start):
    """Evaluates the requirement on a printed execution, without Tokimori."""
    def phase(state):
        found = re.search(r"phase: (\w+)", state)
        return found.group(1) if found else state

    phases = [phase(state) for state in states[:-1]]
    cycle = phases[start:]
    if test in ("worker_finishes", "scheduler_finishes"):
        return "Done" not in phases
    if test == "outbox_stays_within_capacity":
        return any(int(re.search(r"held: (\d+)", state).group(1)) > 1 for state in states)
    if test == "messages_are_never_duplicated":
        return any(int(re.search(r"copies: (\d+)", state).group(1)) > 1 for state in states)
    if test == "duplicates_are_retracted":
        return all("copies: 2" in state for state in states[start:])
    # Fairness rules out a cycle that only waits while the message could be sent.
    fair = set(cycle) != {"Queued"} and "Halted" not in cycle
    if test == "queued_messages_are_delivered":
        last = max(index for index, name in enumerate(phases) if name == "Queued")
        return fair and "Delivered" not in phases[last:] + cycle
    if test == "outbox_settles_repeatedly":
        return fair and not {"Empty", "Delivered"} & set(cycle)
    raise Failure(f"{test}: no independent evaluation")


def check_evidence(fault, test, message):
    context = f"{fault.name}: {test}"
    declaration, location, requirements = TESTS[test]
    outcome, *lines = message.splitlines()
    require(outcome == fault.failures[test], context, f"unexpected outcome\n{message}")
    revision = {"orders.md": "r3", "scheduler.dsl": "v1", "policy.txt": "2026-11", "outbox.txt": "r12"}
    require(
        lines[:2] == [
            f'  declaration: "{declaration}" at "{location}", '
            f'revision "{revision[location.split(":")[0]]}"',
            f"  requirements: {json.dumps(requirements)}",
        ] and lines[2].startswith('  formula: "'),
        context, f"unexpected evidence\n{message}",
    )
    needs_execution = outcome in (VIOLATED, NO_IDLE) or "trigger: Reachable" in outcome
    require(bool(lines[3:]) == needs_execution, context, f"unexpected execution\n{message}")
    if not needs_execution:
        return 0

    # Replay the printed execution on the transitions above.
    title, *steps = lines[3:]
    states, actions = [], []
    for index, line in enumerate(steps):
        found = re.fullmatch(r"    \[(\d+)\] (.*?)(?: --Action\((\w+)\)-->)?", line)
        require(found and int(found.group(1)) == index, context, f"unreadable step\n{message}")
        states.append(found.group(2))
        actions.append(found.group(3))
    require(None not in actions[:-1] and actions[-1] is None, context, f"bad steps\n{message}")
    module = MODEL[test]
    names = [re.sub(r"State \{ phase: (\w+),.*", r"\1", state) for state in states]
    require(names[0] == INITIAL[module], context, "starts in another state")
    edges = (EDGES[module] - fault.removed) | fault.added
    for edge in zip(names, actions, names[1:]):
        require(edge in edges, context, f"{edge} is not a transition")
    cycle = re.fullmatch(r"  replayed execution, repeating from \[(\d+)\]:", title)
    if outcome == NO_IDLE:
        require(title == "  replayed path:", context, f"expected a path\n{message}")
        require((names[-1], "Idle", names[-1]) not in edges, context, "the state can idle")
        return 1
    require(cycle and states[int(cycle.group(1))] == states[-1], context, "the cycle is open")
    require(int(cycle.group(1)) < len(states) - 1, context, "the cycle is empty")
    if outcome == VIOLATED:
        require(violates(test, states, int(cycle.group(1))), context, f"no violation\n{message}")
    return 1


def check_capture(consumer, command, tests):
    """Uses every local name of the generated tests in each position of a mapped expression."""
    path = tests / "outbox_spec.rs"
    original = path.read_text(encoding="utf-8")
    code = original[:original.index("\nmod tokimori_generated {")]
    names = set()
    for group, single in re.findall(r"^    let (?:\(([^)]*)\)|(\w+)) =", code, re.MULTILINE):
        names.update(group.split(", ") if group else [single])
    require({"model", "trigger", "fairness", "evidence"} <= names, "capture", "locals not found")
    locals_used = f"[{', '.join(sorted(names))}]"
    text = "".join(
        line if line.lstrip().startswith("//") else
        line.replace("capacity: 1", f"capacity: {locals_used}")
        .replace("Seen::In(Phase::Queued)", locals_used).replace("Action::Ack", locals_used)
        for line in original.splitlines(keepends=True)
    )
    path.write_text(text, encoding="utf-8")
    errors = run(consumer, *command, expected=101).stderr
    path.write_text(original, encoding="utf-8")
    places = text.count(locals_used)
    require(places == 10, "capture", f"expected 10 places, found {places}")
    for name in sorted(names):
        found = errors.count(f"cannot find value `{name}` in this scope")
        require(found == places, "capture", f"{name} is unresolved in {found} of {places} places")


def check_models(directory):
    consumer = crate(directory, "consumer")
    (consumer / "src/lib.rs").write_text("")
    tests = consumer / "tests/generated"
    shutil.copytree(GENERATED, tests)
    command = ("cargo", "test", "--offline", "--color", "never", "--test", "generated")
    names = {f"{SPEC[name]}_spec::{name}" for name in TESTS}

    # The satisfying models, and the same checks with text that tries to leave its place.
    main = (tests / "main.rs").read_text(encoding="utf-8")
    (tests / "main.rs").write_text(main + "mod hostile_spec;\n", encoding="utf-8")
    (tests / "hostile_spec.rs").write_text(hostile_file(directory), encoding="utf-8")
    hostile = {name.replace("outbox_", "hostile_", 1) for name in names if "outbox_spec" in name}
    found = outcomes(run(consumer, *command, RUSTFLAGS="-D warnings").stdout, "good models")
    require(set(found) == names | hostile, "good models", f"unexpected tests: {sorted(found)}")
    require(not any(found.values()), "good models", f"unexpected failures: {found}")
    (tests / "main.rs").write_text(main, encoding="utf-8")
    (tests / "hostile_spec.rs").unlink()
    check_capture(consumer, command, tests)

    replayed = 0
    for fault in FAULTS:
        path = tests / fault.file
        original = path.read_text(encoding="utf-8")
        require(original.count(fault.old) == 1, fault.name, "the text to change is not unique")
        path.write_text(original.replace(fault.old, fault.new), encoding="utf-8")
        result = run(consumer, *command, expected=101)
        path.write_text(original, encoding="utf-8")
        found = outcomes(result.stdout, fault.name)
        require(set(found) == names, fault.name, f"unexpected tests\n{result.stderr}")
        failed = {name.split("::")[1]: text for name, text in found.items() if text is not None}
        require(
            set(failed) == set(fault.failures), fault.name,
            f"expected {sorted(fault.failures)} to fail, got {sorted(failed)}",
        )
        replayed += sum(check_evidence(fault, test, text) for test, text in failed.items())
    return replayed


def main():
    try:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            check_regeneration(directory)
            check_format(directory)
            replayed = check_models(directory)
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
