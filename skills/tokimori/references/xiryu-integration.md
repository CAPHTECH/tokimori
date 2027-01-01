# Compare a xiryu specification with the Rust model

Use this reference when the request asks for xiryu integration or supplies xiryu input. The Rust test can run without xiryu. Use the installed version to check specifications or traces when requested, and report which checks could be run. [Official xiryu project](https://github.com/CAPHTECH/xiryu)

## Keep the provenance

Record the specification file and version, domain, requirement ID, original declaration, and position. Link that record to the Rust test name, formula, and observed propositions. Use the declaration's semantics to derive the formula. CLI verdict JSON reports a result and is insufficient to reconstruct the property. Report unresolved declarations or unsupported constructs individually.

For an agreed `state_machine` mapping, `leads_to P -> Q` corresponds to `G(P → F Q)` with same-step response allowed. `check_response` checks that formula and provides separate trigger reachability evidence. Verify that the Rust propositions observe the matching (request, response) pair and that the steps, initial states, and input choices agree with the specification. Confirm any other declared pattern with the applicable xiryu domain semantics before translating it.

## Keep the two scopes visible

Verify the source's mode, initial conditions, `assume` and `rule` constraints, allowed transitions, and fairness. Tokimori explores all modeled paths without implicit fairness and adds a self-loop only at terminal states. xiryu LTL excludes finite executions that end in a deadlock. Report a mismatch if the formal specification lacks a loop corresponding to Tokimori’s terminal stutter. Adding a loop or changing fairness requires an explicit specification-change request. An environmental restriction may narrow the Rust model only when the contract warrants it. A bounded xiryu search or a fairness-restricted check covers its reported scope. Record that scope separately from a Tokimori verdict.

For the `state_machine` CLI, use the mode declared in the file and inspect the result and exit status. Check the installed version's CLI help if options differ.

```sh
xiryu check --domain state_machine --json spec.dsl
xiryu trace check --domain state_machine --json spec.dsl trace.json
```

Record the mode, result, reported scope, exclusions, and relevant assumptions. For `ltl_complete`, use the reported scope of `VERIFIED`. Treat `VACUOUS` or `INCONCLUSIVE` as their own outcomes.

## Compare a specific counterexample

Replay the Rust lasso first. Begin the xiryu trace with its initial state. For each subsequent state, map the action and resulting state to the source transition and fields, including the action that closes the loop. Carry over the loop entry index. Map a Tokimori stutter only when the formal specification has a corresponding terminal self-loop. If the action mapping is ambiguous or missing, report where conversion stopped. See the [Tokimori delivery trace JSON and replay commands](https://github.com/CAPHTECH/tokimori/blob/v0.2.0/docs/delivery.md#checking-the-counterexample-with-xiryu).

`PROPERTY_VIOLATED` is evidence about the submitted formal trace. For `INVALID_TRACE`, locate the first rejected step and compare source guards, Rust behavior, assumptions, labels, and loop closure. A formal rejection leaves the Rust result intact and may expose a specification-to-model mismatch.
