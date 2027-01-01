"""Cross-check Tokimori and xiryu on total three-state graphs and terminal controls."""

from collections import Counter
from dataclasses import dataclass
from itertools import product
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
STATES = range(3)
INITIAL, TRIGGER, GOAL = STATES
PROPERTIES = {
    "inevitable": "inevitable state == s2",
    "leads_to": "leads_to state == s1 -> state == s2",
}
EXIT_CODES = {"VERIFIED": 0, "VIOLATION": 1, "VACUOUS": 3}
LABELS = [[state == atom for atom in STATES] for state in STATES]
XIRYU_VERSION = "xiryu 0.15.0"


@dataclass(frozen=True)
class Graph:
    name: str
    rows: tuple[int, int, int]

    def successors(self, state):
        return {target for target in STATES if self.rows[state] & (1 << target)}


CONTROLS = (
    (Graph("mixed-terminal", (6, 0, 4)), "VERIFIED"),
    (Graph("explicit-loop", (6, 2, 4)), "VIOLATION"),
    (Graph("terminal-only", (2, 0, 0)), "VACUOUS"),
)


class Failure(Exception):
    """A required comparison could not be verified."""


def require(condition, context, message):
    if not condition:
        raise Failure(f"{context}: {message}")


def run_command(directory, command, input=None):
    try:
        return subprocess.run(
            command, cwd=directory, input=input, capture_output=True, text=True
        )
    except OSError as error:
        raise Failure(f"{command[0]}: {error}") from error


def read_json(text, context):
    try:
        value = json.loads(text)
    except ValueError as error:
        raise Failure(f"{context}: invalid JSON: {error}") from error
    require(isinstance(value, dict), context, "expected a JSON object")
    return value


def closure(graph, permitted, stutter):
    # Keep the relation nonreflexive unless one or more edges return to a state.
    paths = {
        state: (graph.successors(state) or ({state} if stutter else set())) & permitted
        for state in permitted
    }
    for middle in permitted:
        for source in permitted:
            if middle in paths[source]:
                paths[source].update(paths[middle])
    return paths


def reaches_cycle(paths, start):
    return start in paths and any(
        state in paths[state] for state in paths[start] | {start}
    )


def independent_result(graph, stutter):
    paths = closure(graph, set(STATES), stutter)
    reachable = paths[INITIAL] | {INITIAL}
    infinite_continuations = {state for state in reachable if reaches_cycle(paths, state)}
    if INITIAL not in infinite_continuations:
        return reachable, infinite_continuations, dict.fromkeys(PROPERTIES, "VACUOUS")
    avoiding_goal = closure(graph, {INITIAL, TRIGGER}, stutter)
    violations = {
        "inevitable": reaches_cycle(avoiding_goal, INITIAL),
        "leads_to": TRIGGER in reachable and reaches_cycle(avoiding_goal, TRIGGER),
    }
    return reachable, infinite_continuations, {
        property: "VIOLATION" if violated else "VERIFIED"
        for property, violated in violations.items()
    }


def tokimori_results(directory, graphs):
    consumer = directory / "consumer"
    src = consumer / "src"
    src.mkdir(parents=True)
    (consumer / "Cargo.toml").write_text(
        '[package]\nname = "state-machine-check"\nversion = "0.0.0"\nedition = "2021"\n'
        '[workspace]\n[dependencies]\n'
        f'tokimori.path = {json.dumps(str(ROOT), ensure_ascii=False)}\n'
        'tokimori.features = ["xiryu"]\n'
    )
    (src / "main.rs").write_bytes(Path(__file__).with_suffix(".rs").read_bytes())
    input = "".join(" ".join(map(str, graph.rows)) + "\n" for graph in graphs)
    process = run_command(consumer, ["cargo", "run", "--offline", "--quiet"], input)
    require(process.returncode == 0, "Tokimori", process.stderr.strip())
    lines = process.stdout.splitlines()
    require(len(lines) == len(graphs), "Tokimori", f"expected {len(graphs)} graph results, got {len(lines)}")
    for index, (graph, line) in enumerate(zip(graphs, lines)):
        context = f"{graph.name} {graph.rows}: Tokimori"
        row = read_json(line, context)
        require(
            set(row) == {"index", "rows", "labels", "reachable", "exports", "infinite", *PROPERTIES},
            context, "missing or unexpected result fields",
        )
        require(
            type(row["index"]) is int and row["index"] == index
            and json.dumps(row["rows"]) == json.dumps(list(graph.rows)),
            context, f"wrong graph identity: {row}",
        )
        yield row


def state_name(state):
    return f"s{state}"


def action_name(source, target):
    return f"t{source}{target}"


def replay_path(graph, context, states, actions, *, stutter):
    require(
        isinstance(states, list) and isinstance(actions, list) and len(states) == len(actions) + 1,
        context, "expected one more state than action",
    )
    require(states[0] == INITIAL, f"{context} step 0", "wrong initial state")
    for index, state in enumerate(states):
        require(type(state) is int and state in STATES, f"{context} step {index}", "invalid state label")

    trace_steps = [{"state": {"state": state_name(INITIAL)}}]
    for index, (source, target, action) in enumerate(zip(states, states[1:], actions), 1):
        successors = graph.successors(source)
        expected_edge = [source, target]
        if stutter and not successors:
            require(action is None and source == target, f"{context} step {index}", "invalid terminal stutter")
        else:
            require(
                target in successors and json.dumps(action) == json.dumps(expected_edge),
                f"{context} step {index}", f"invalid transition {action} from s{source} to s{target}",
            )
        trace_steps.append({
            "state": {"state": state_name(target)},
            "action": action_name(source, target) if action is not None else None,
        })

    return trace_steps


def replay_lasso(graph, context, witness, *, stutter):
    require(
        isinstance(witness, dict) and set(witness) == {"states", "steps", "loop_start"},
        context, f"invalid witness fields: {witness}",
    )
    states, actions, loop_start = (witness[key] for key in ("states", "steps", "loop_start"))
    trace_steps = replay_path(graph, context, states, actions, stutter=stutter)
    require(
        type(loop_start) is int and 0 <= loop_start < len(actions),
        context, f"invalid cycle entry {loop_start}",
    )
    require(states[-1] == states[loop_start], f"{context} step {len(actions)}", "cycle does not close")
    return {"loop_start": loop_start, "steps": trace_steps}


def replay(graph, property, witness, *, stutter=True):
    context = f"{graph.name} {graph.rows} / {property}"
    if not stutter:
        context += " on infinite paths only"
    trace = replay_lasso(graph, context, witness, stutter=stutter)
    states, loop_start = witness["states"], trace["loop_start"]

    # Drop the duplicate closing state, then walk backwards from the whole cycle.
    word = states[:-1]
    goal_eventually = GOAL in word[loop_start:]
    missed_trigger = False
    for state in reversed(word):
        goal_eventually |= state == GOAL
        missed_trigger |= state == TRIGGER and not goal_eventually
    violated = not goal_eventually if property == "inevitable" else missed_trigger
    require(violated, context, "counterexample satisfies the original property")
    return trace


def check_infinite_result(graph, property, result, context):
    require(
        isinstance(result, dict) and set(result) == {"status", "witness"},
        context, f"invalid infinite-path result: {result}",
    )
    status, witness = result["status"], result["witness"]
    require(status in tuple(EXIT_CODES), context, f"invalid infinite-path verdict: {status}")
    if status == "VIOLATION":
        replay(graph, property, witness, stutter=False)
    else:
        require(witness is None, context, f"unexpected witness for {status}: {witness}")
    return status


def check_fair_trigger(graph, result, reachable, infinite_continuations):
    context = f"{graph.name} {graph.rows} / infinite-path fair trigger"
    require(
        isinstance(result, dict) and set(result) == {"status", "witness"},
        context, f"invalid trigger result: {result}",
    )
    expected = "unreachable"
    if TRIGGER in reachable:
        expected = "on_fair_execution" if TRIGGER in infinite_continuations else "no_continuation"
    status, witness = result["status"], result["witness"]
    require(status == expected, context, f"expected {expected}, got {status}")
    if status == "on_fair_execution":
        replay_lasso(graph, context, witness, stutter=False)
        require(TRIGGER in witness["states"][:-1], context, "trigger absent from infinite witness")
    elif status == "no_continuation":
        require(
            isinstance(witness, dict) and set(witness) == {"states", "steps"},
            context, f"invalid finite witness: {witness}",
        )
        replay_path(graph, context, witness["states"], witness["steps"], stutter=False)
        require(witness["states"][-1] == TRIGGER, context, "finite witness does not end at trigger")
    else:
        require(witness is None, context, f"unexpected witness for unreachable trigger: {witness}")


def specifications(directory, cases):
    for graph, property in cases:
        path = directory / f"{graph.name}-{property}.dsl"
        lines = ["mode ltl_complete", "steps 6", "states s0, s1, s2", "initial s0"]
        for source in STATES:
            for target in sorted(graph.successors(source)):
                lines.append(f"transition {action_name(source, target)}: s{source} -> s{target}")
        lines.append(PROPERTIES[property])
        path.write_text("\n".join(lines) + "\n")
        yield path


def check_batch(directory, specs, expected):
    size = 50
    for start in range(0, len(specs), size):
        paths = specs[start:start + size]
        batch = {str(path): expected[path] for path in paths}
        context = f"xiryu batch {paths[0].stem} through {paths[-1].stem}"
        result = run_command(directory, [
            "xiryu", "check", "--domain", "state_machine", "--require-reference", "--json", *paths,
        ])
        report = read_json(result.stdout, context)
        expected_code = max(EXIT_CODES[status] for status in batch.values())
        require(
            report.get("schema") == "xiryu-domain-check/v1" and report.get("domain") == "state_machine"
            and type(report.get("exit_code")) is int
            and result.returncode == report["exit_code"] == expected_code,
            context, f"unexpected check exit {result.returncode}, expected {expected_code}: {result.stderr.strip()}",
        )
        rows = report.get("results")
        require(isinstance(rows, list), context, "missing result rows")
        for row in rows:
            require(isinstance(row, dict) and isinstance(row.get("spec"), str), context, "invalid result row")
            path = row["spec"]
            require(path in batch, context, f"unexpected or duplicate result for {path}")
            status = batch.pop(path)
            require(
                row.get("status") == status and type(row.get("exit_code")) is int
                and row["exit_code"] == EXIT_CODES[status] and row.get("mode") == "ltl_complete"
                and type(row.get("steps")) is int and row["steps"] == 6
                and row.get("assurance") == ("none" if status == "VACUOUS" else "declarative+tv+explore")
                and row.get("error") is None,
                Path(path).stem, f"expected {status} in ltl_complete with steps 6, got {row}",
            )
            yield Path(path), row["status"]
        require(not batch, context, f"missing results: {', '.join(Path(path).stem for path in batch)}")


def check_trace(directory, spec, property, trace):
    result = run_command(directory, [
        "xiryu", "trace", "check", "--domain", "state_machine", "--json", spec, "-",
    ], json.dumps(trace))
    context = f"{spec.stem}: xiryu trace"
    report = read_json(result.stdout, context)
    closing_step = len(trace["steps"]) - 1
    require(
        type(report.get("exit_code")) is int and result.returncode == report["exit_code"] == 1
        and report.get("schema") == "xiryu-trace-check/v1" and report.get("spec_domain") == "state_machine"
        and report.get("status") == "PROPERTY_VIOLATED"
        and report.get("check_init") is True and report.get("action_inference_used") is False
        and type(report.get("lasso_loop_start")) is int
        and report["lasso_loop_start"] == trace["loop_start"]
        and type(report.get("lasso_closure_step")) is int
        and report["lasso_closure_step"] == closing_step,
        f"{context} closing step {closing_step}", f"unexpected replay result: {report}",
    )
    violations = report.get("violated_properties")
    require(
        isinstance(violations, list) and len(violations) == 1
        and isinstance(violations[0], dict) and violations[0].get("expr") == PROPERTIES[property],
        context, f"wrong violated property: {violations}",
    )


def check(directory):
    version = run_command(directory, ["xiryu", "--version"])
    require(version.returncode == 0 and version.stdout.strip() == XIRYU_VERSION,
            "xiryu", f"expected {XIRYU_VERSION}, got {version.stdout.strip()} {version.stderr.strip()}")

    total = [Graph("g" + "".join(map(str, rows)), rows) for rows in product(range(1, 8), repeat=3)]
    graphs = total + [graph for graph, _ in CONTROLS]
    cases = [(graph, property) for graph in graphs for property in PROPERTIES]
    paths = dict(zip(cases, specifications(directory, cases)))
    controls = dict(CONTROLS)
    expected = {}
    infinite_verdicts = {}
    traces = {}
    counts = Counter()
    unmapped = 0
    for graph, observed in zip(graphs, tokimori_results(directory, graphs)):
        context = f"{graph.name} {graph.rows}"
        reachable, _, tokimori = independent_result(graph, stutter=True)
        _, infinite_continuations, xiryu = independent_result(graph, stutter=False)
        require(json.dumps(observed["labels"]) == json.dumps(LABELS), context, "wrong proposition labels")
        require(
            json.dumps(observed["reachable"]) == json.dumps([state in reachable for state in STATES]),
            context, f"wrong reachability: {observed['reachable']}",
        )
        exports = observed["exports"]
        require(isinstance(exports, dict) and set(exports) == set(PROPERTIES),
                context, f"invalid export fields: {exports}")
        infinite = observed["infinite"]
        require(isinstance(infinite, dict) and set(infinite) == {*PROPERTIES, "response", "trigger"},
                context, f"invalid infinite-path fields: {infinite}")
        check_fair_trigger(graph, infinite["trigger"], reachable, infinite_continuations)
        response = check_infinite_result(graph, "leads_to", infinite["response"], f"{context} / fair response")
        for property in PROPERTIES:
            spec = paths[graph, property]
            expected[spec] = xiryu[property]
            infinite_verdicts[spec] = check_infinite_result(graph, property, infinite[property], spec.stem)
            if property == "leads_to":
                require(response == infinite_verdicts[spec], spec.stem,
                        "infinite-path fair response verdict disagrees with check_with_options")
            witness = observed[property]
            verdict = "VERIFIED" if witness is None else "VIOLATION"
            require(verdict == tokimori[property], spec.stem, f"Tokimori expected {tokimori[property]}, got {verdict}")
            export = exports[property]
            if witness is None:
                require(export is None, spec.stem, f"unexpected export: {export}")
            else:
                trace = replay(graph, property, witness)
                first_stutter = next((i for i, step in enumerate(witness["steps"]) if step is None), None)
                if first_stutter is None:
                    require(
                        json.dumps(export, sort_keys=True) == json.dumps({"trace": trace}, sort_keys=True),
                        spec.stem, f"export disagrees with independent replay: {export}",
                    )
                    require(xiryu[property] == "VIOLATION", spec.stem, "expected a mapped violation")
                    traces[spec] = property, export["trace"]
                else:
                    require(
                        json.dumps(export) == json.dumps({"missing_step": first_stutter}),
                        spec.stem, f"expected MissingMapping(Step({first_stutter})), got {export}",
                    )
                    unmapped += 1
            if graph in controls:
                require(
                    verdict == "VIOLATION" and xiryu[property] == controls[graph],
                    spec.stem, "wrong terminal control result",
                )
            else:
                require(verdict == xiryu[property], spec.stem, "total graph oracle disagreement")
                counts[property, verdict] += 1
                if property == "leads_to" and verdict == "VERIFIED":
                    counts["reachable trigger" if TRIGGER in reachable else "unreachable trigger"] += 1

    required_counts = {
        ("inevitable", "VERIFIED"): 63,
        ("inevitable", "VIOLATION"): 280,
        ("leads_to", "VERIFIED"): 135,
        ("leads_to", "VIOLATION"): 208,
        "reachable trigger": 44,
        "unreachable trigger": 91,
    }
    witnesses = 488
    require(len(total) == 343 and counts == required_counts, "total graphs", f"wrong census: {counts}")
    require(
        sum(path.stem.startswith("g") for path in traces) == witnesses and len(traces) == witnesses + 2,
        "witnesses", f"expected {witnesses} total and 2 control witnesses, got {len(traces)}",
    )
    require(unmapped == 4, "witnesses", f"expected 4 unmapped stutters, got {unmapped}")
    for spec, verdict in check_batch(directory, list(paths.values()), expected):
        require(infinite_verdicts[spec] == verdict, spec.stem,
                f"Tokimori infinite paths got {infinite_verdicts[spec]}, xiryu got {verdict}")
    for spec, (property, trace) in traces.items():
        check_trace(directory, spec, property, trace)
    print("Total graphs: 343, agreeing verdicts: 686, witnesses replayed and checked by xiryu: 488")
    print("Satisfied: inevitable 63, leads_to 135 (trigger unreachable 91, reachable 44)")
    for graph, verdict in CONTROLS:
        print(f"Control {graph.name}: Tokimori VIOLATION, xiryu {verdict} (both properties)")
    print("Control witnesses: 6 replayed, 2 explicit-loop traces checked by xiryu, 4 unmapped stutters rejected")
    infinite_witnesses = sum(verdict == "VIOLATION" for verdict in infinite_verdicts.values())
    print(f"Infinite paths only: {len(infinite_verdicts)} verdicts agree with xiryu, "
          f"{infinite_witnesses} direct witnesses independently replayed")
    print(f"Infinite-path fair response: verdicts and trigger classifications checked on {len(graphs)} graphs")


def main():
    started = time.monotonic()
    try:
        with tempfile.TemporaryDirectory(prefix="tokimori-state-machine-") as work:
            check(Path(work))
    except (Failure, OSError) as error:
        print(error, file=sys.stderr)
        return 1
    print(f"Completed state-machine cross-check in {time.monotonic() - started:.1f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
