# Compare a xiryu specification with the Rust model

Use this reference when the request asks for xiryu integration or supplies xiryu input. The Rust test can run without xiryu. Use the installed version to check specifications or traces when requested, and report which checks could be run. [Official xiryu project](https://github.com/CAPHTECH/xiryu)

## Keep the provenance

Record the specification file, version and SHA-256 digest, domain, logical requirement ID, declaration ID (from `#: id:` for properties and fairness, `initial` or the transition name otherwise), original declaration, and line. Link that record to the Rust test name, formula, and observed propositions. Use the optional feature's `validate_bindings` for an inventory in the supported `state_machine` source profile. It binds the property declarations only, and that profile excludes fairness directives. For a source with them, or to bind the initial state and transitions too, use `extract_inventory` and [validate the mapping](specification-mappings.md). Check the test, formula, and observations against the declaration during review. Use the declaration's semantics to derive the formula. CLI verdict JSON reports a result and is insufficient to reconstruct the property. Report unresolved declarations or unsupported constructs individually.

For an agreed `state_machine` mapping, `leads_to P -> Q` corresponds to `G(P → F Q)` with same-step response allowed. `check_response` checks that formula under the default stuttering policy and provides raw trigger reachability evidence. Use `check_response_fair_with_options` when termination or fairness restricts eligible executions. Verify that the Rust propositions observe the matching (request, response) pair and that the steps, initial states, and input choices agree with the specification. Confirm any other declared pattern with the applicable xiryu domain semantics before translating it.

## Keep the two scopes visible

Verify the source's mode, initial conditions, `assume` and `rule` constraints, allowed transitions, and fairness. To match xiryu LTL's exclusion of finite executions ending in deadlock, set `CheckOptions::terminal` to `TerminalSemantics::InfinitePathsOnly`. With the default `Stutter` policy, review how each reachable Rust terminal state corresponds to the formal transitions. Adding a formal loop or changing fairness requires an explicit specification-change request. An environmental restriction may narrow the Rust model only when the contract warrants it. Record the scope of a bounded xiryu search separately from a Tokimori verdict. For declared fairness, `extract_inventory` lists each assumption and the properties it covers. Review the mapping to `check_fair_with_options` after confirming that guards, action identities, labels, and terminal behavior agree. [Scheduler comparison](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/xiryu.md#compare-a-scheduler-with-explicit-fairness)

For the `state_machine` CLI, use the mode declared in the file and inspect the result and exit status. Check the installed version's CLI help if options differ.

```sh
xiryu check --domain state_machine --json spec.dsl
xiryu trace check --domain state_machine --json spec.dsl trace.json
```

Record the mode, result, reported scope, exclusions, and relevant assumptions. For `ltl_complete`, use the reported scope of `VERIFIED`. Treat `VACUOUS` or `INCONCLUSIVE` as their own outcomes. A bounded `VACUOUS` result can miss fair executions beyond the search bound. Tokimori's `NoFairExecutions` follows a completed search under the selected terminal policy and assumptions.

## Compare a specific counterexample

Replay the Rust lasso first. With the optional `xiryu` Cargo feature, use `tokimori::xiryu::export_trace` with reviewed functions that map Rust states and steps to formal state and transition names. Include the transition that closes the loop and retain its entry index. Map a Tokimori stutter only when the formal specification has a corresponding terminal self-loop. If the action mapping is ambiguous or missing, report where export stopped. [Tokimori trace export contract](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/xiryu.md)

In a Tokimori checkout, `cargo run --example delivery --features xiryu` exports the retry witness, and `python3 tools/harness.py example` checks the delivery comparison with the CLI installed. The harness links each source declaration to its Rust test, formula, and observations under `requirements`. Read the implementation verdict and trigger result separately from the formal specification and single-trace check results. Include the assumptions, termination, fairness, and exclusions when reporting those results.

`PROPERTY_VIOLATED` is evidence about the submitted formal trace. For `INVALID_TRACE`, locate the first rejected step and compare source guards, Rust behavior, assumptions, labels, and loop closure. A formal rejection leaves the Rust result intact and may expose a specification-to-model mismatch.
