# Translate a requirement to a property

Record the original requirement, its path quantifier, the trigger and response observations, and the unit of time. `P` and `Q` below denote values of the model's atom type. `check` evaluates the formula from time zero on every infinite model path, with terminal stuttering and no implicit fairness. Formula combinators consume their operands. Clone a formula before reuse.

| Requirement | Rust expression or query | Sanity check |
|---|---|---|
| `P` holds initially | `check(&model, &atom(P))` | Try two permitted initial states when possible. One initial violation is enough. |
| `P` holds at every step | `atom(P).globally()` | The initial state counts. |
| Some execution can reach `P` | `find_state(&model, P)` | `Ok(Some(path))` establishes reachability. `Ok(None)` means no path was found in the completed search. |
| Every execution eventually reaches `P` | `atom(P).eventually()` | An execution that avoids `P` forever violates it even if another execution reaches `P`. |
| Whenever `P` holds, `Q` holds now or later | `check_response(&model, P, Q)` or `atom(P).implies(atom(Q).eventually()).globally()` | A response in the same state counts. Read the trigger path separately from the verdict. |
| Whenever `P` holds, `Q` holds strictly later | `atom(P).implies(atom(Q).eventually().next()).globally()` | A simultaneous response with no later `Q` violates it. |
| `P` holds until `Q`, and `Q` must occur | `atom(P).until(atom(Q))` | Break it with a loop that maintains `P` but never reaches `Q`. |
| `P` holds until `Q`, or forever if `Q` never occurs | `atom(P).weak_until(atom(Q))` | The same loop is allowed here. |
| `Q` holds through the first suitable `P`, or forever | `atom(P).release(atom(Q))` | `Q` must hold at the position where `P` releases it. |

Pass a constructed formula to `check(&model, &formula)`. Use `not`, `and`, `or`, `implies`, and `next` to combine observations. Use `Formula::truth()` and `Formula::falsity()` for constants.

## Explicit fairness assumptions

Use `check_fair(&model, &formula, &assumptions)` for a property quantified over fair executions. Supply only assumptions stated or agreed in the requirement. Use `Fairness::Weak(action)` when an action that is eventually always enabled must occur infinitely often, `Fairness::Strong(action)` when an action enabled infinitely often must occur infinitely often, and `Fairness::Justice(atom)` when a state proposition must recur infinitely often. Action values must implement `Eq` and match real model transitions. Include all outgoing transitions when determining enablement.

Expect `FairVerdict::Holds` only when there is a fair execution and all fair executions satisfy the property. Record `NoFairExecutions` explicitly if the assumptions admit none. Check antecedent reachability and unexpected terminals separately. Those model searches can return paths with no fair continuation. At a terminal state, stuttering repeats state labels for justice and enables or takes no action. [Checker contract](https://github.com/CAPHTECH/tokimori/blob/v0.4.0/docs/checker.md#fairness-aware-checks)

## Common mistranslations

- A successful example proves only that the example can happen. Check whether the requirement says some path, every path, or every trigger on every path.
- Keep each request tied to its own response. “Some job eventually completed” can accidentally discharge every job's obligation. If IDs can be reused, ensure the observation distinguishes lifetimes.
- Check `P` and `Q` at the same time when simultaneous response is permitted. Check a separate `P`-only step and a terminal state when testing `next`. A terminal label persists under stuttering.
- Use an agreed finite counter or an independently specified bad-state predicate for a step deadline. Real-time guarantees, unmodeled fairness, branching-time requirements, and missing correlations need a separate modeling decision. Unbounded `eventually()` has no deadline. A search budget caps the checker’s work.
- Reachability of a trigger rules out vacuity from an absent trigger. Vary the trigger and response together and separately to check for other vacuity or weak observations.
