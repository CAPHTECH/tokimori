# Writing Rust Temporal Logic Tests from xiryu Specifications

[Design overview](README.md) · [Worked example](delivery.md) · [Public API](checker.md#public-api) · [Trace export](xiryu.md)

## Principles for writing tests

The initial scope is `.dsl` files in xiryu's `state_machine` domain. AI helps extract the specified properties, identify candidate mappings to the implementation, write Rust tests, and explain failures. Review decisions that change the specification's meaning or the scope of verification separately from test writing. Later, a deterministic translator can target the same API wherever the semantics and mappings have been established.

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

Gather the formal specification version and source digest, logical requirement IDs, unique declaration IDs from `#: id:`, original declaration text and line numbers, the Rust module under test, and the existing tests and adapters. A requirement can have multiple declarations, so use the declaration ID to identify each mapping. List the declarations in scope and mark each one as translatable, mapping unresolved, or semantics unsupported. Limit the guarantees to what the formal declarations establish.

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
| Some path eventually reaches `P` | `find_state(m, P)` returns `Some` | This is existential reachability. `F P` checked on every path is universal. |
| Every execution eventually reaches `P` | `check(m, &atom(P).eventually())` | A single execution that enters a cycle and never satisfies `P` violates the property. |
| Whenever `P` holds, `Q` holds now or at some later point | `G(P → F Q)` | `atom(P).implies(atom(Q).eventually()).globally()` |
| After `P`, `Q` holds at some point from the next step onward | `G(P → X F Q)` | A simultaneous response alone is insufficient. |
| `P` must hold until `Q` occurs, and `Q` must occur | `P U Q` | If `Q` already holds initially, `P` is unnecessary. |
| `P` must hold until `Q` occurs, or forever if `Q` never occurs | `P W Q` | Include a test that distinguishes it from strong until. |

For a response property with an antecedent, check the antecedent as well as the property. `check_response` reports raw antecedent reachability under the default execution scope. Use `check_response_fair` to check whether an eligible execution visits the antecedent under explicit fairness and default terminal stuttering. To exclude runs that end at a terminal state, use `check_response_fair_with_options` with `TerminalSemantics::InfinitePathsOnly`. If the antecedent is intentionally unreachable, document that assumption and its rationale before setting the expectation.

The proposed automatic translator excludes bounds in steps, real-time constraints, fairness assumptions, histories and relations between states, branching temporal logic, probabilities, and unresolved quantifiers. For example, translating completion within three actions to unbounded `F` would allow completion on the fourth action. Also defer automatic translation when the specification and implementation disagree on permitted termination, no-op transitions, or the meaning of a step. Preserve the difference between the source language's exploration depth and the temporal bounds a test is supposed to check.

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

## Future automatic generation

Use the tables above and the [worked Rust example](delivery.md) to write tests today. The optional export feature consumes a Rust witness and mapping. A future generator would retain the checker's API and the handwritten `Model` and run its specification reader during generation.

```text
xiryu frontend → parsed declarations and provenance → check semantic compatibility
                                                             ↓
reviewed mapping to Rust ────────────────────────▶ determine the content of each test
                                                             ↓
                                                     Rust test functions
```

### Minimum information exchanged during generation

The following table describes the internal data model. It adds no user-authored specification files. Obtain provenance from the original tooling and Rust symbols from the reviewed mapping. Limit code generation to the reviewed mapping instead of inserting free-form Rust expressions from the formal specification.

| Information | Delivery example | Purpose |
|---|---|---|
| Domain, specification unit, declaration kind, and ID | `state_machine` / `delivery.dsl` / `leads_to` / `REQ_DELIVERY_01` | Identify the declaration uniquely. Use line numbers for diagnostics. |
| Set of requirement IDs, source file and version, and declaration location | `REQ_DELIVERY_01`, the `leads_to` declaration in `delivery.dsl` | Review changes and trace failures. |
| Check kind and syntax tree | `All(G(Implies(Pending,F(Done))))` | Keep universal LTL and `Reach(Retrying)` as different kinds of check. |
| Model and proposition mapping | `Delivery`, `Phase::Pending`, `Phase::Done` | Refer to verified Rust types and paths. |
| Semantics and scope | One job, one accepted action per step, state persists at termination, no fairness | Confirm that the model and specification have matching semantics. |
| Test role | Main check / antecedent reachability / branch reachability / transition comparison | Distinguish tests generated from the same declaration. |

The key for each generated function combines the specification unit, declaration kind, stable declaration ID, target model, and role. Supplementary checks use identifiers from the source action or model. Report any collisions when converting keys to Rust identifiers. Use the key to fix the generation order independently of timestamps and local absolute paths.

### Translating from xiryu

This proposal is based on [the observed output for the delivery example](delivery.md#verification-record). The inputs are the original `.dsl`, the domain definition, the xiryu version, and the mapping to the target Rust model. Resolve any included files at the same version.

1. Run `xiryu check --domain state_machine --emit-xry delivery.xry delivery.dsl` to inspect the specification and the lowered output. For machine processing, read the `--json` result and the exit code. The verdict and the ability to generate tests are independent. If the specification itself has a counterexample, report it first and keep the test expectation as written.
2. The proposed generator uses a pinned version of xiryu's declarative frontend to obtain the original declaration, `#: id:`, provenance, and formula. The CLI's verdict JSON alone cannot recover the formula. The observed `.xry` output contained `always_eventually` and omitted the ID. Defer generation if the lowered output cannot be traced back to its source.
3. Build typed formulas using the mapping below. The project's mapping supplies concrete associations such as `state == Pending` to `Phase::Pending`. Diagnose unsupported macros and arguments. Account explicitly for `assume` and defer declarations with fairness to reviewed, handwritten checks.
4. On a Core `.xry` file, `xiryu conformance --export-contracts - delivery.xry` helps inspect transition preconditions and postconditions. The observed output contained no list of LTL formulas. For simple equality conditions over enums, as in the delivery example, it can also support comparison of all state-action pairs. Verify any generalization to complex effects separately.
5. Emit the [main and supplementary checks](delivery.md#tests-from-the-specification). Report separately the xiryu specification verdicts, Rust transition comparisons, and Tokimori all-path checks. If the corresponding action sequence can be reconstructed, use `xiryu trace check --domain state_machine` to determine whether the counterexample is a path in the specification. A transition missing from the specification leaves the Rust implementation's violation in place.

| `state_machine` property | Lowered Core | Main Rust check |
|---|---|---|
| `never P` | `forbid P` | G ¬P |
| `invariant P` | `forbid not (P)` | G P |
| `inevitable Q` | `eventually Q` | F Q |
| `leads_to P -> Q` | `always_eventually P -> Q` | G (P → F Q) |

`mode bmc` and `mode ltl` are bounded. Report their assurance scope separately when checking the same formula over all paths. For `ltl_complete`, consult the `Scope` field when the result is `VERIFIED`. Treat `VACUOUS` and `INCONCLUSIVE` as distinct from a satisfied property. Reachability is a separate observation used to check test effectiveness. `inevitable` expresses a different check.

### Completion criteria for regeneration

- Keep the handwritten model and the generated functions in separate modules. The generator rewrites only the generated files it manages. Ordinary test runs are independent of the generator.
- Report the status and corresponding artifact for every input declaration using generated, covered by hand, or deferred. For unsupported properties, unknown schemas, missing IDs, and ambiguous mappings, report the reason and original location. Mark the result incomplete whenever a declaration is deferred.
- Confirm that identical inputs produce no diff on regeneration and that property changes, deletions, and additions produce the corresponding diffs. After a failed regeneration, treat any existing generated files as output from the previous run.
- Type-check the generated Rust and confirm that the relevant tests are registered and executed. Along with the correct version, use the [two faults](delivery.md#checking-test-sensitivity) to confirm that the expected differences are observed.

When adding support for another xiryu domain, start with the same small example. Check that the treatment of time, path quantification, termination, and assumptions agrees. Restrict automatic generation of executable tests to syntax whose semantics are already supported.
