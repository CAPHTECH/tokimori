# Delivery Processing Example

[Design overview](README.md) · [Specification-to-test rules](spec-to-test.md) · [Checker API](checker.md#public-api)

This example handles one delivery job. After submission, processing may be deferred once. Completion means reaching `Done`. The model observes neither actual delivery to an external destination nor elapsed seconds.

## Formal specification

This example uses the `state_machine` domain of [xiryu](https://caphtech.github.io/xiryu/). Save the following block as `delivery.dsl`. It declares a single property whose declaration ID and logical requirement ID are both `REQ_DELIVERY_01`. Supplementary reachability checks for submission and retry confirm that the tests exercise those cases.

```dsl
mode ltl_complete
steps 8
states Idle, Pending, Retrying, Done
initial Idle

transition submit: Idle -> Pending
transition defer_once: Pending -> Retrying
transition finish: Pending -> Done
transition finish_retry: Retrying -> Done
transition done_loop: Done -> Done

#: id: REQ_DELIVERY_01
leads_to state == Pending -> state == Done
```

In `leads_to`, the right-hand side may hold at the same time as the left-hand side. Here, `Pending` and `Done` are mutually exclusive, so completion must occur at a later step. The `steps 8` setting applies to verification and imposes no deadline for completion.

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Pending : Submit
    Pending --> Done : Finish
    Pending --> Retrying : DeferOnce
    Retrying --> Done : Finish
    Done --> Done : Stutter
```

In xiryu, the explicit `done_loop` continues observations at `Done`. In the diagram, `Stutter` is Tokimori's synthetic repetition of the same observation at a terminal state. It is outside the application's input alphabet. The model specifies neither voluntary waiting nor fairness. To cover executions in which a user never takes the next action, add a wait action and reconsider the requirement.

## Code under test

Treat the following code as the application's `crate::delivery` module. In a real project, use its existing transition function. An AI-generated copy of the specification alone provides no basis for claiming that the production implementation was checked.

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    Idle,
    Pending,
    Retrying,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Submit,
    DeferOnce,
    Finish,
}

pub fn apply(phase: Phase, cmd: Command) -> Option<Phase> {
    use Command::*;
    use Phase::*;
    match (phase, cmd) {
        (Idle, Submit) => Some(Pending),
        (Pending, DeferOnce) => Some(Retrying),
        (Pending, Finish) => Some(Done),
        (Retrying, Finish) => Some(Done),
        _ => None,
    }
}
```

## Mapping reviewed by a human

| Specification element | Rust observation or input | Rationale |
|---|---|---|
| Initial state | `Phase::Idle` | The initial value of the single job is fixed in this example. |
| `state == X` | The current `Phase` is `X` | A single public state variable captures all information that determines future behavior. |
| `submit` / `defer_once` | `Submit` / `DeferOnce` | Try all three Rust actions in every state. Each accepted action advances one step. |
| `finish` / `finish_retry` | `Finish` | The source state determines the mapping. `Pending` maps to `finish` and `Retrying` to `finish_retry`. |
| The corresponding transition is disabled | `apply` returns `None` | This API rejects invalid input without changing state or advancing time. APIs that model failures or waiting require a different mapping. |
| `done_loop` | `Done` has no enabled actions | Enumerate any additional transitions the implementation allows and retain them in the model. |

Write this mapping once in the test module. The `impl` below is the extent of the handwritten adapter. Keep every operation result that the implementation returns, irrespective of the specification's transition table.

```rust
use crate::delivery::{apply, Command, Phase};
use tokimori::{atom, check, find_state, Model, Verdict};

struct Delivery;

impl Model for Delivery {
    type State = Phase;
    type Action = Command;
    type Atom = Phase;

    fn initial(&self) -> Vec<Phase> { vec![Phase::Idle] }

    fn successors(&self, s: &Phase) -> Vec<(Command, Phase)> {
        use Command::*;
        [Submit, DeferOnce, Finish].into_iter()
            .filter_map(|cmd| apply(*s, cmd).map(|next| (cmd, next)))
            .collect()
    }

    fn holds(&self, s: &Phase, p: &Phase) -> bool { s == p }
}
```

## Tests from the specification

Place the tests in the same module. The first three use the [public API](checker.md#public-api). The fourth is an ordinary Rust test that checks the model's connection to the implementation. In this example, propositions range over the same `Phase` type as states.

| Source | Test intent | Expected result for the correct implementation |
|---|---|---|
| REQ_DELIVERY_01 / `leads_to` | `G(Pending → F Done)` | `Holds` for both direct completion and completion after deferral. |
| Supplementary trigger check | The antecedent `Pending` is reachable. | `Submit` reaches `Pending`. |
| Supplementary branch check | At least one path reaches `Retrying`. | `Submit` followed by `DeferOnce` reaches it. Other paths may bypass retry. |
| Transition comparison | Compare acceptance, rejection, and destinations for 4 states × 3 actions. | Only `Done` has no real actions left. The specification's `done_loop` is excluded from the count of Rust actions. |

```rust
#[test]
fn req_delivery_01_complete() {
    const ID: &str = "REQ_DELIVERY_01 / delivery.dsl";
    let response = atom(Phase::Pending)
        .implies(atom(Phase::Done).eventually())
        .globally();
    let verdict = check(&Delivery, &response).expect(ID);
    assert!(
        matches!(verdict, Verdict::Holds),
        "{ID} G(Pending -> F Done) {verdict:?}"
    );
}

#[test]
fn req_delivery_01_trigger_reachable() {
    const ID: &str = "REQ_DELIVERY_01 / trigger Pending";
    assert!(
        find_state(&Delivery, Phase::Pending).expect(ID).is_some(),
        "{ID}"
    );
}

#[test]
fn delivery_retry_branch_reachable() {
    const ID: &str = "delivery.dsl / defer_once target";
    assert!(
        find_state(&Delivery, Phase::Retrying).expect(ID).is_some(),
        "{ID}"
    );
}
```

The following transition comparison can run on its own against the delivery Rust code shown above.

```rust
#[test]
fn delivery_transitions_match_spec() {
    use Command::*;
    use Phase::*;
    // Columns in order are Submit, DeferOnce, and Finish. Expected results come from the specification's transitions.
    for (s, expected) in [
        (Idle, [Some(Pending), None, None]),
        (Pending, [None, Some(Retrying), Some(Done)]),
        (Retrying, [None, None, Some(Done)]),
        (Done, [None, None, None]),
    ] {
        for (cmd, target) in [Submit, DeferOnce, Finish].into_iter().zip(expected) {
            assert_eq!(apply(s, cmd), target, "delivery.dsl {s:?} {cmd:?}");
        }
    }
}
```

## Checking test sensitivity

| Change made only to the code under test | Response property | Trigger reachability | Branch reachability | Transition comparison |
|---|---|---|---|---|
| None | Holds | Reachable | Reachable | Matches |
| Change the result of `(Retrying, Finish)` to `Some(Retrying)` | Violated | Reachable | Reachable | 1 mismatch |
| Change the result of `(Idle, Submit)` to `None` | Holds vacuously | Unreachable | Unreachable | 1 mismatch |

The first fault still allows a path to direct completion. The following is one counterexample in the model. The actual period length and entry point may vary with the Büchi automaton state.

```text
states      [Idle, Pending, Retrying, Retrying]
steps       [Submit, DeferOnce, Finish]
loop_start  2
```

The request arises at time 1. The obligation to complete remains even after `Pending` becomes false. Repeating `Finish` any number of times from time 2 never reaches `Done`. With the second fault, only `Idle` is reachable, so the antecedent never becomes true. Report the reachability failure separately from response counterexamples.

## Verification record

### Current checks

The delivery conformance test introduced in v0.1.0 checks the correct version, the retry fault, and the version that cannot accept a submission. Run `cargo test --test conformance delivery::` from the repository root.

Starting with v0.1.1, `python3 tools/harness.py example` also runs the four Rust tests shown above against the local Tokimori crate. The harness checks the DSL's reviewed initial state and five transitions, then exercises the documented response check on the correct implementation and two temporary fault variants. With submission disabled, the property holds vacuously and the trigger is unreachable. With indefinite retries, the harness exports the resulting counterexample to the xiryu trace format. The expected results for that trace are `INVALID_TRACE` against the original specification and `PROPERTY_VIOLATED` against the retry specification. The harness also checks the example JSON below against both specifications. These trace verdicts concern individual traces. See the [development harness](development.md#delivery-example) for the all-path specification checks and their expected results.

In v0.3.0, `cargo run --example delivery --features xiryu` prints the retry witness as a single JSON line using the public [trace exporter](xiryu.md#export-a-lasso). The harness also reports the source binding for `REQ_DELIVERY_01` under `requirements`. It records the Rust test, formula, and observations and distinguishes the implementation verdict and trigger reachability from the formal specification and single-trace results.

### Inspecting the Rust result in v0.2.0

Run `cargo run --example diagnostics` from the repository root to see the [diagnostics example](../examples/diagnostics.rs). It uses `check_response` to report the verdict for a similar delivery model separately from the shortest path to the trigger. The example also uses `Path::replay` and `Lasso::replay` to validate the recorded steps, `find_terminal` to look for an unexpected stop, and statistics to distinguish a completed search from one that reached its budget.

### Design-stage verification

The record below predates the implementation of the Tokimori checker.

The following procedure was verified with xiryu 0.15.0. Run it from the Tokimori repository root to extract the Markdown examples into a temporary directory. The extraction step only saves the code blocks used in the experiment. xiryu parses the specification.

```sh
work=$(mktemp -d)
awk '/^```dsl$/{p=1;next} /^```$/{p=0} p' docs/delivery.md > "$work/delivery.dsl"
awk '/^```json$/{p=1;next} /^```$/{p=0} p' docs/delivery.md > "$work/retry.json"
cd "$work" || exit 1
xiryu check --domain state_machine --emit-xry delivery.xry delivery.dsl
xiryu structure --domain state_machine --checks coverage,scc delivery.dsl
xiryu conformance --export-contracts - delivery.xry
```

```text
[xiryu] Result: VERIFIED
[xiryu] Assurance: declarative+tv+explore (shared declarative frontend lowered to .xry and BSemantics; 1-step DRAT TV passed and explicit-state explore() agreed)
[xiryu] Detail: INFINITE-STEP VERIFIED (complete LTL, steps=8); cross-checked by explicit search (4 states); 1-step TV passed (9 obligations kernel-checked in 0.00s)
[xiryu] Scope: unbounded: every fair run (complete LTL, completeness bound 8, kernel-certified); evidence: the lowered .xry passed 1-step translation validation against BSemantics (DRAT-certified) and explicit-state explore() agrees; unmodeled: finite (deadlocking) runs, anything not declared in the spec or not modeled by the DSFL, rule/assume/fairness are assumed, not checked, a mistake in the shared declarative frontend (both sides come from one parse)
```

- The correct version's `check` returned exit code 0. The initial state was `Idle`, with no additional `assume`, `rule`, or fairness declarations. All four states were reachable, there were no reachable dead ends, and the only bottom strongly connected component was the self-loop at `Done`. The guarantee covers the modeled infinite paths.
- In a copy of the specification, changing only the destination of `finish_retry` to `Retrying` produced `VIOLATION` (exit code 1). The counterexample reached `Retrying` at time 2 and remained there in a loop via `finish_retry`. In a separate copy, deleting `submit` caused execution to stop at the initial state and produced `VACUOUS` (exit code 3). This difference from Tokimori's terminal self-loop is why trigger reachability and transition comparison are checked separately.
- `--audit --audit-structure` returned PASS. An ambiguity check was also attempted. In xiryu 0.15.0 it is limited to finite safety models, so the ambiguity of this LTL example was not checked.
- The Rust example used rustc 1.99.1 and edition 2021. `apply` was executed for all 12 pairs and compared against the simple preconditions and postconditions in the exported Core, using the action mapping above. All 4 enabled cases and 8 rejected cases matched. Each modified version produced 1 mismatch. Exporting the contracts does not perform verification.
- A provisional API declaration was used to confirm that 4 tests were registered, and the transition comparison test was run. At the time, the Tokimori checker and the automatic generator were unimplemented. The table records the expected Tokimori results for response, reachability, and the counterexample.

<details>
<summary>Verdicts and assurance scopes for the two modified versions</summary>

```text
[xiryu] Result: VIOLATION
[xiryu] Assurance: declarative+tv+explore (shared declarative frontend lowered to .xry and BSemantics; 1-step DRAT TV passed and explicit-state explore() agreed)
[xiryu] Detail: cross-checked by explicit search (4 states); 1-step TV passed (9 obligations kernel-checked in 0.00s)
[xiryu] Scope: one fair 8-step lasso in the model (solver model checked against the CNF, not kernel-checked); evidence: the lowered .xry passed 1-step translation validation against BSemantics (DRAT-certified) and explicit-state explore() agrees; unmodeled: whether the implementation can take this run, anything not declared in the spec or not modeled by the DSFL, a mistake in the shared declarative frontend (both sides come from one parse)

[xiryu] Result: VACUOUS
[xiryu] Assurance: none (not a verdict)
[xiryu] Detail: no fair infinite run (lasso) with 8 transitions exists from init (kernel-certified: VERIFIED (UNSAT)), so nothing was checked against the property and VERIFIED would be meaningless. Causes: fairness that cannot hold on any loop, every run deadlocks, or `steps` too small for a fair loop. Check fair/weak_fair/strong_fair, rule and deadlocks, or increase `steps`.; cross-checked by explicit search (1 states); 1-step TV passed (8 obligations kernel-checked in 0.00s)
[xiryu] Scope: not a proof (nothing checked): no fair infinite run of 8 steps exists; unmodeled: everything: the properties were never evaluated
```

</details>

### Checking the counterexample with xiryu

In xiryu's trace format, the initial state comes first. Each subsequent state carries the action that reached it. Use the following example, saved by the procedure above, with both versions of the specification.

```json
{
  "steps": [
    {"state": {"state": "Idle"}},
    {"action": "submit", "state": {"state": "Pending"}},
    {"action": "defer_once", "state": {"state": "Retrying"}},
    {"action": "finish_retry", "state": {"state": "Retrying"}}
  ],
  "loop_start": 2
}
```

The last edge is absent from the original specification, so checking it produces `INVALID_TRACE`. In the modified retry version, that edge exists and the same sequence violates the response property, so it produces `PROPERTY_VIOLATED`. Both results concern this trace alone.

```sh
# Run in the temporary directory created above. The expected exit codes are 1, 3, 5, and 1, in order.
sed 's/finish_retry: Retrying -> Done/finish_retry: Retrying -> Retrying/' delivery.dsl > retry.dsl
sed '/transition submit:/d' delivery.dsl > missing.dsl
xiryu check --domain state_machine retry.dsl
xiryu check --domain state_machine missing.dsl
xiryu trace check --json --domain state_machine delivery.dsl retry.json
xiryu trace check --json --domain state_machine retry.dsl retry.json
```

Both trace checks report `spec_domain=state_machine` and `tv_obligations_checked=9`. Their output describes the following scopes.

```text
delivery.dsl / INVALID_TRACE
scope: not a proof: this trace is not a run of the spec (invalid at step 3), properties not judged
retry.dsl / PROPERTY_VIOLATED
scope: this one trace (4 states) is a run of the spec that violates a property, not a proof about other runs
unmodeled (both): runs other than this trace, anything not declared in the spec or not modeled by the DSFL
```
