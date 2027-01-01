# Replay and triage a counterexample

`check` returns `Ok(Verdict::Violated(lasso))` for a violating infinite execution. The options-based and fairness-aware LTL checks return `Ok(FairVerdict::Violated(lasso))` for a violating execution under the selected terminal policy and any supplied fairness assumptions. `lasso.path.states` includes the initial state and the destination of the final closing step. `lasso.path.steps[i]` connects `states[i]` to `states[i + 1]`. The repeated segment begins at `loop_start` and includes the closing action in `steps[loop_start..]`.

## Replay checklist

Use `lasso.replay(&model)` for an infinite counterexample and `path.replay(&model)` for finite evidence such as a trigger or unexpected stop. The action type must implement `PartialEq`. Replay validates the path against the model. Separately evaluate the property and confirm that the model's observations match the requirement.

1. Confirm the initial state came from the model's allowed initial states and evaluate its propositions at time zero.
2. Check `states.len() == steps.len() + 1`. For each `Step::Action`, resolve the recorded action and outcome against the implementation's actual transition and verify the next state. For `Step::Stutter`, require an empty successor set, the same state before and after, and a check that uses the stuttering policy. Replay with pure transitions or a controlled fixture.
3. Check `loop_start < steps.len()` and that the final state equals `states[loop_start]`. Include the last action in replay. For property evaluation, the last recorded state is the first state of the next cycle, so the sequence of distinct positions ends just before it. `X` from the final position reads the loop entry.
4. Check the property on the replayed word. For a response violation, identify the trigger and show that its required response occurs neither in the remaining prefix nor on the cycle. Record the requirement ID, relevant labels, action sequence, and cycle entry. Any valid witness suffices unless a separate contract promises a particular one.
5. For a fair witness, examine all cycle positions and steps, including the closing step. Weak fairness requires a disabled position or a matching step. Strong fairness requires all positions to disable the action or a matching step. Justice requires a matching state label on the cycle. Use the real successor list for enablement. Exclude the duplicated closing state when reading cycle positions.

## Shorten a witness

Use `lasso.compact(&model)` to replay and shorten a recorded witness while preserving its infinite sequence of source states and steps, including any terminal stutters. This also preserves fairness on a fair witness. The action type must implement `Eq`.

For a check without fairness assumptions, `check_minimized(&model, &formula)` can select a different violation. It minimizes the sum of prefix and cycle edges in the model–automaton product, including the closing edge. Use `check_minimized_with_options` to preserve a specified terminal policy and budget. Replay the returned lasso and evaluate the original formula on it. [Runnable example](https://github.com/CAPHTECH/tokimori/blob/v0.6.0/examples/shortest.rs)

## Assign the failure

- A valid replay with correct observations that violates the approved requirement is evidence of an implementation violation in the modeled scope.
- An invalid replay, an omitted branch, or labels that diverge from the implementation requires checking the model and mapping. If those are correct and the checker returns an invalid witness or `InvalidWitness`, save a minimal reproduction and identify it as a checker failure.
- If the witness exposes a disagreement about an allowed behavior, record a requirement ambiguity before changing the contract.
- An exhausted budget, setup failure, or a test that was skipped gives no verdict. A statistics report on an error contains counts accumulated before the search stopped. Report the response verdict alongside its trigger evidence. When a check restricts eligible executions, distinguish an unreachable trigger from a reachable trigger that has no eligible continuation.

## Check that the test is sensitive

Run the approved normal case and a minimal deliberate fault in a fixture or disposable copy. Preserve the required property and observations. For a response requirement, keep the trigger reachable in one fault but allow progress to stall. Separately suppress the trigger to make sure its reachability test catches a vacuous response result. Confirm that the observed failure has the expected reason, and keep generated witnesses separate from archived fixture traces.
