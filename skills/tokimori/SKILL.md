---
name: tokimori
description: Write or review Rust tests for finite-state reachability and temporal properties with Tokimori, or investigate a Tokimori counterexample. Use for requirements about state, ordering, retries, or eventual outcomes written in prose or in a xiryu specification.
---

# Tokimori

Use the Tokimori 0.7.0 public API to test reachability and linear temporal logic (LTL). Apply it when a requirement concerns paths through a finite, repeatable state model. A direct unit test usually suffices for one input and output. When the only evidence is a finite log, report what the recorded trace shows. Use xiryu only when the request names it or supplies a xiryu specification.

## Workflow

1. **Settle the contract first.** In the Boundary-Driven Development (BoDD) workflow, fix the requirement, expected results, path quantifier, step unit, observations, and assumptions before implementing the check. Supply only fairness assumptions required by the contract and choose a terminal policy that matches it. For prose requirements, quote or identify the approved statement. For formal specifications, preserve the source digest, logical requirement ID, declaration ID, original declaration, and line. Surface ambiguities that would change an expected result and continue with independent, settled cases.
2. **Write or review the model and formula separately.** Obtain transitions by calling the implementation under test. Obtain the formula and expected results from the requirement. Compare initialization, state equivalence, allowed inputs, and terminal behavior with the intended scope. Keep the agreed assumptions, enabled branches, and expected results when diagnosing failures.
3. **Verify the test and its sensitivity.** Run the project's relevant Cargo tests and confirm the intended tests actually ran. Use a known satisfying case and, when feasible, a minimal fault in a test fixture or disposable copy. For a triggered response, read the verdict and trigger evidence separately. Use `check_response_fair` for explicit fairness with default terminal stuttering. If the requirement excludes runs that end at a terminal state, use `check_response_fair_with_options` with `TerminalSemantics::InfinitePathsOnly`. Confirm whether the trigger occurs on an eligible execution. Replay a violation before assigning its cause. For a fair witness, also verify the assumptions on its complete cycle and the property on the infinite execution. Search for unexpected terminal states when the requirement restricts where execution can end.
4. **Report the result and its scope.** Give the requirement, formula or reachability query, model scope, terminal policy, assumptions, commands, and outcomes. Distinguish a temporal verdict, no fair executions, a reachability result, and an incomplete check. Report the assumptions with a fair `Holds` verdict, which requires at least one fair execution. When using a statistics report, include the completed or partial counts with its result. Classify a failure as a requirement ambiguity, model or observation mismatch, implementation violation, or checker or environment failure. In a review or investigation, keep edits within the requested scope.

## References

- [Modeling](references/modeling.md) for state, inputs, terminal behavior, limits, and a runnable test.
- [Property patterns](references/property-patterns.md) for mapping a requirement to Rust and checking for mistranslations.
- [Specification mappings](references/specification-mappings.md) for checking that every formal declaration and assumption has a current, reviewed binding.
- [xiryu integration](references/xiryu-integration.md) for tracing formal declarations and comparing model and trace results.
- [Counterexamples](references/counterexamples.md) for replay, shorter witnesses, diagnosis, and sensitivity checks.
