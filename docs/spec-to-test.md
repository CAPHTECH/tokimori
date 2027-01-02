# Writing Rust Temporal Logic Tests from xiryu Specifications

[Design overview](README.md) · [Worked example](delivery.md) · [Public API](checker.md#public-api) · [Trace export](xiryu.md)

## Principles for writing tests

The tables below cover `.dsl` files in xiryu's `state_machine` domain. For other languages, see the adapters for [TLA+](tla.md), [Quint](quint.md) and [Alloy 6](alloy.md). AI helps extract the specified properties, identify candidate mappings to the implementation, write Rust tests, and explain failures. Review decisions that change the specification's meaning or the scope of verification separately from test writing. Once the semantics and the mapping are established, the [test generator](generate.md) can write the test functions.

Each test answers two questions.

1. **Which executions should it examine?** Define the initial states, actions available to the environment, state identity, termination, and the unit of time. Write a `Model` that corresponds to the implementation and reuse it across requirements.
2. **What must hold on those executions?** Map the specification's propositions to observations in the implementation and write a Rust test function for each property. Keep the formula and its rationale fixed when a test fails.

## Workflow for people and AI

The following is the smallest translation needed for the [delivery example](delivery.md). Carry the requirement ID into the test name and diagnostics. Take the available input actions from a separately reviewed model.

```text
#: id: REQ_DELIVERY_01
leads_to state == Pending -> state == Done
    ↓
G(Pending → F Done)
    ↓
atom(Phase::Pending).implies(atom(Phase::Done).eventually()).globally()
    ↓
check(&Delivery, &response)            Main check over all paths
find_state(&Delivery, Phase::Pending)  Supplementary check for antecedent reachability
```

### 1. Inventory the specification declarations

Gather the formal specification version and source digest, logical requirement IDs, unique declaration IDs (from `#: id:` for properties and fairness, `initial` or the transition name for the other xiryu declarations), original declaration text and line numbers, the Rust module under test, and the existing tests and adapters. A requirement can have multiple declarations, so use the declaration ID to identify each mapping. List the declarations in scope and mark each one as translatable, mapping unresolved, or semantics unsupported. Limit the guarantees to what the formal declarations establish.

For example, in `leads_to state == Pending -> state == Done`, establish whether `Pending` represents one job or a nonempty queue. For multiple jobs, `G(some job accepted → F some job completed)` allows the completion of one job to discharge the obligation for another. For each ID in a finite set, check whether the matching submission and completion can be observed, including when IDs are reused. Leave the declaration pending if no matching observation can be established.

### 2. Establish how to observe the implementation

| What to check | What can go wrong |
|---|---|
| All initialization cases and the finite input range | An initial state or action that triggers a fault can be omitted. |
| The definition of a step, internal transitions, and rejection of actions | `X` or a property with a deadline can acquire a different meaning. |
| Which state variables determine the next action | Discarding budgets or unprocessed inputs can conflate states with different futures. |
| Each proposition's type, the corresponding fields or functions, and when to evaluate it | The test can confuse sending a message with the recipient receiving it. |
| Termination, wait actions, and fairness | A permitted execution that waits forever can be lost from the check. |
| Where external effects are observed | The test can pass when the state becomes `Done` even though the required output is missing. |

If a requirement covers commands or events emitted by the implementation, record the pure transition function's output in the state and expose it as a proposition. If the most recent event should not persist at a terminal state, defer the test until the observation semantics are settled. A guarantee of receipt by an external service requires evidence of receipt. A local send result alone is insufficient.

Enumerate all actions allowed by the existing implementation, even if the specification guards would exclude some of them. Verify separately whether rejected inputs truly have no effect. If the specification restricts the environment, state the restriction and its rationale. Defer all-path checking when the available observations are limited to a finite log.

### 3. Separate tests by declaration type

Apply these translation rules once the semantics have been confirmed to match. Evaluate `P` and `Q` in each state, including time 0. For these examples, register each state predicate as one typed atomic proposition.

| Meaning in the specification | Tokimori check | Notes |
|---|---|---|
| `P` holds initially | `check(m, &atom(P))` | Requires `P` in every initial state. |
| `P` holds in every reachable state | `check(m, &atom(P).globally())` | Includes the initial states. |
| Some path eventually reaches `P` | `find_state(m, P)` returns `Ok(Some(path))` | This is existential reachability. `F P` checked on every path is universal. |
| Every execution eventually reaches `P` | `check(m, &atom(P).eventually())` | A single execution that enters a cycle and never satisfies `P` violates the property. |
| Whenever `P` holds, `Q` holds now or at some later point | `G(P → F Q)` | `atom(P).implies(atom(Q).eventually()).globally()` |
| After `P`, `Q` holds at some point from the next step onward | `G(P → X F Q)` | A simultaneous response alone is insufficient. |
| `P` must hold until `Q` occurs, and `Q` must occur | `P U Q` | If `Q` already holds initially, `P` is unnecessary. |
| `P` must hold until `Q` occurs, or forever if `Q` never occurs | `P W Q` | Include a test that distinguishes it from strong until. |

For a response property with an antecedent, check the antecedent as well as the property. `check_response` reports raw antecedent reachability under the default execution scope. Use `check_response_fair` to check whether an eligible execution visits the antecedent under explicit fairness and default terminal stuttering. To exclude runs that end at a terminal state, use `check_response_fair_with_options` with `TerminalSemantics::InfinitePathsOnly`. If the antecedent is intentionally unreachable, document that assumption and its rationale before setting the expectation.

The [test generator](generate.md) has no form for bounds in steps, real-time constraints, histories and relations between states, branching temporal logic, probabilities, or unresolved quantifiers. For example, translating completion within three actions to unbounded `F` would allow completion on the fourth action. Also defer generation when the specification and implementation disagree on permitted termination, no-op transitions, or the meaning of a step. Preserve the difference between the source language's exploration depth and the temporal bounds a test is supposed to check.

#### Choose the terminal policy

Use the default `TerminalSemantics::Stutter` when a finished run should keep exposing its final observations. Use `TerminalSemantics::InfinitePathsOnly` with `check_with_options` or `check_fair_with_options` when the specification quantifies only over executions with infinitely many real transitions. This excludes runs ending in deadlock and preserves explicit wait transitions and self-loops. Check intended and unexpected stopping points with `find_terminal`, which still searches the underlying model. [Align termination with xiryu](xiryu.md#align-termination-with-xiryu)

#### Check explicit fairness assumptions

Keep the temporal formula and the assumptions separate. Use `check_fair(model, &formula, &assumptions)` for an explicitly fair property with terminal stuttering, or `check_fair_with_options` to specify the terminal policy. For checks without fairness assumptions, use `check` with the default policy or `check_with_options` for a different policy. Report an unresolved mapping if the source meaning or the required observations are unclear.

| Source condition, after alignment | Reviewed Rust mapping |
|---|---|
| `weak_fair take` | `Fairness::Weak(action)`, requiring infinitely many occurrences when `action` is eventually always enabled |
| `strong_fair take` | `Fairness::Strong(action)`, requiring infinitely many occurrences when `action` is enabled infinitely often |
| `fair P` | `Fairness::Justice(P)`, where `P` must recur infinitely often |

For a xiryu source with fairness, `tokimori::xiryu::extract_inventory` reads the declarations and the properties that each assumption covers. Write the mapping by hand and check both with `tokimori::mapping::validate`. `validate_bindings` accepts the delivery profile only. Map each fair transition to a Rust action that labels exactly that edge. [Extraction contract](xiryu.md#extract-a-fairness-aware-inventory) · [Mapping rules](mapping.md#rules)

For action fairness, compare enablement from every real outgoing transition and confirm that action equality matches the formal transition, including any payload. For justice, confirm the state observation and whether termination can make the label recur through stuttering. Replay a returned fair counterexample through its closing step and check both fairness on the cycle and the falsity of the property on the full infinite execution. [Fairness-aware checks](checker.md#fairness-aware-checks) · [Worked scheduler comparison](xiryu.md#compare-a-scheduler-with-explicit-fairness)

Expect `FairVerdict::Holds` only if the selected policy and assumptions admit an infinite execution and every such execution satisfies the property. `NoFairExecutions` means they admit none, for example if all runs end and the policy is `InfinitePathsOnly`. Record the response verdict separately from its trigger result. With `check_response_fair_with_options`, a trigger may be unreachable, reachable only on paths with no eligible continuation, or witnessed by an eligible lasso. A separate raw reachability check alone cannot establish the last case.

### 4. Review the tests

- Confirm that a reviewer can trace the requirement ID and source declaration to the test function, and trace a failure back to the original formula and the observations used. Handle each property separately when a requirement contains more than one.
- Alongside the correct example, try one minimal implementation change that a weak test might overlook. Change the relevant branch and check that the intended test fails for the expected reason. Keep the change confined to a verification copy.
- Count only completed checks with a successful verdict as successes. Replay the counterexample's actions against the system under test. Check the initial state, the result of every action, the return from the final state to the period entry, and the proposition values.
- Use `Lasso::compact` to shorten the recording of a replayable witness while preserving its execution and any fairness it satisfies. For a temporal check without fairness assumptions, `check_minimized` or `check_minimized_with_options` can select a shortest witness in the model–automaton product. Keep the formula, terminal policy, and assumptions from the original check. [Checker contract](checker.md#shortest-product-counterexamples)
- Determine whether the cause of a failure is in the implementation, the specification, the observation mapping, or the checker. Keep the actions and expected results fixed while investigating the failure.

### 5. Record evidence for each declaration

For the delivery example, run `python3 tools/harness.py example` from the repository root. Each entry in its `requirements` array identifies the original declaration with the `sha256:` digest of the extracted `delivery.dsl` in `source_version`, logical requirement ID, stable declaration ID, line, and declaration text. It names the Rust test, formula, and observations that implement the mapping. Use `tokimori::xiryu::validate_bindings` to confirm that every declaration in the [supported source profile](xiryu.md#validate-a-binding-inventory) has a matching binding. Review the recorded formula and observations against the requirement.

Read the implementation's `check_response` verdict and trigger reachability independently. The formal check covers the declared xiryu model and its reported scope. A formal trace check covers only the submitted path. Keep the assumptions, termination conventions, fairness, and exclusions with those results.

For a returned witness, use `tokimori::xiryu::export_trace` to replay it in Rust and apply the reviewed state and action mapping. Map every step, including the closing transition. Export of a terminal stutter requires a corresponding transition in the formal specification. Compare the reason for any formal trace rejection with the Rust observations and the transition mapping.

### Request template for AI

```text
Read the xiryu specification <version, domain, path, requirement ID> and Rust
implementation <module>. Use the existing Model <type name, or indicate that it
has not been created> to write Tokimori tests.
First identify the requirement ID, original property, path quantification, unit
of time, termination, fairness, input range, and the mapping from propositions
to the implementation.
For each declaration with an unclear mapping, record the reason and the
decision needed. Continue with declarations that can be translated independently.
Get successors from the implementation itself. Preserve all branches it allows
regardless of the specification's expected results.
Check the response property separately from antecedent reachability. If the
execution scope is restricted, also check whether an eligible execution
visits the antecedent. Use a correct example and a violating example to
confirm the observations.
Finally, report the declaration-to-test mapping, execution results,
counterexamples, and what remains unchecked.
```

## Generate the tests from a reviewed mapping

Write tests by hand with the tables above, or generate them with the optional `generate` Cargo
feature. `tokimori::generate` takes a `mapping::Inventory`, its reviewed `mapping::Mapping` and a
small configuration, and returns one Rust test file. It keeps the handwritten `Model`.

```text
adapter or handwritten list → Inventory ─┐
                                         ├─▶ mapping::validate ─▶ generate ─▶ Rust test functions
review of Rust observations → Mapping  ──┘
```

- The generator refuses the whole file if a declaration of the supplied inventory has a missing,
  stale or ambiguous binding or is unsupported. It cannot see a declaration that the inventory
  itself leaves out. Compare the inventory with the specification in review. Keep a handwritten
  test for a formula outside the generator's subset, and leave that declaration out of the generated
  inventory only after recording the reason.
- Each test supplies the fairness assumptions and the terminal policy of its declaration, and
  checks the expected trigger of a response separately from the verdict. A `Reachable` test uses
  neither, because it asks for a finite path and ignores the terminal policy.
- Identical inputs give identical text. A check in CI finds stale output.
- `generate` writes no files. Before you replace a file, call `status`. It reports a file as
  handwritten if the first line is not the generator's marker, and as edited if the format line is
  not a known version or the digest does not match the contents. Your command must leave such files
  alone, as the [example](../examples/generate.rs) does. An edit that also updates the digest goes
  unnoticed.

[Generated tests](generate.md) describes the supported properties, the diagnostics, the file format
and the review before generation.

### Correspondence with xiryu's lowered output

`xiryu check --domain state_machine --emit-xry delivery.xry delivery.dsl` shows how xiryu lowers a
specification. Use it to confirm the meaning of a property. The lowered output omits the
declaration ID, so the original source remains the provenance.

| `state_machine` property | Lowered Core | Main Rust check |
|---|---|---|
| `never P` | `forbid P` | G ¬P |
| `invariant P` | `forbid not (P)` | G P |
| `inevitable Q` | `eventually Q` | F Q |
| `leads_to P -> Q` | `always_eventually P -> Q` | G (P → F Q) |

`mode bmc` and `mode ltl` are bounded. Report their assurance scope separately when checking the same formula over all paths. For `ltl_complete`, consult the `Scope` field when the result is `VERIFIED`. Treat `VACUOUS` and `INCONCLUSIVE` as distinct from a satisfied property. Reachability is a separate observation used to check test effectiveness. `inevitable` expresses a different check.
