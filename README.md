# Tokimori

Tokimori checks reachability and linear temporal logic (LTL) properties of finite-state models in Rust tests. It has no external dependencies.

Implement `Model` to expose transitions and state predicates. Given a property, `check` builds a Büchi automaton for its negation and searches the product with the model for an accepting cycle.

[Project website](https://caphtech.github.io/tokimori/)

## Use it in your tests

Add Tokimori as a crates.io development dependency in your project's `Cargo.toml`.

```toml
[dev-dependencies]
tokimori = "0.2.0"
```

If you have a Tokimori checkout alongside your Rust project, you can use a local path.

```toml
[dev-dependencies]
tokimori = { path = "../tokimori" }
```

The following example checks that every pending job eventually completes and that the pending state can be reached. To use it in your project, put it in `tests/response.rs`, replace `fn main()` with `#[test] fn response()`, and run `cargo test`.

```rust
use tokimori::{check_response, Model, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Pending,
    Done,
}

struct Job;

impl Model for Job {
    type State = Phase;
    type Action = &'static str;
    type Atom = Phase;

    fn initial(&self) -> Vec<Phase> {
        vec![Phase::Pending]
    }

    fn successors(&self, state: &Phase) -> Vec<(&'static str, Phase)> {
        match state {
            Phase::Pending => vec![("finish", Phase::Done)],
            Phase::Done => Vec::new(),
        }
    }

    fn holds(&self, state: &Phase, atom: &Phase) -> bool {
        state == atom
    }
}

fn main() {
    let report = check_response(&Job, Phase::Pending, Phase::Done)
        .expect("finish the response and trigger checks");
    assert!(matches!(report.verdict, Verdict::Holds));

    let path = report.trigger_path.expect("the pending state should be reachable");
    path.replay(&Job).expect("the trigger path should replay");
    assert_eq!(path.states, vec![Phase::Pending]);
}
```

## Read the results

- `check` checks the property on every infinite path from every initial state. `Ok(Verdict::Holds)` means it holds, `Ok(Verdict::Violated(lasso))` gives a counterexample, and `Err(_)` means the checker could not decide.
- A counterexample includes the initial state and the final step that closes the cycle. `lasso.loop_start` gives the cycle entry. The steps at `lasso.path.steps[lasso.loop_start..]` repeat. At states with no successors, `Step::Stutter` repeats the same observation.
- `check_response` checks that each trigger has a response in the same state or later. Its report contains the temporal verdict and a separate `trigger_path`. A `Holds` verdict with no trigger path means the trigger is unreachable in the model.
- `find_state` finds a shortest path to a state where a proposition holds. `find_terminal` finds a shortest path to a state that matches a predicate and has no successors. `Ok(None)` means the completed search found no match. Use a predicate such as `|state| state != &Phase::Done` to look for unexpected stops.
- `Path::replay` and `Lasso::replay` check the recorded steps against the model. The action type must implement `PartialEq`. Use the original formula to interpret a replayed violation.
- `check_with_limits` caps model states, automaton states, product states, and product edges. The bounded state and terminal searches apply the model state limit. The bounded response check applies its limits to the temporal check and then the model state limit to the separate trigger search. Exceeding a limit returns `CheckError::LimitExceeded`.
- `check_with_stats` and `find_state_with_stats` return a result and counts from that search, including partial counts on errors. The counts describe the work done on the declared model and may cover only part of it.

Provide at least one initial state and a finite set of reachable states. Tokimori assumes no implicit fairness. Waiting at a nonterminal state requires an explicit transition. Search cost depends on the reachable state space, and building the automaton can take exponential time in the size of the formula.

## Try the examples

Run the examples with Cargo from a source checkout.

```sh
git clone https://github.com/CAPHTECH/tokimori.git
cd tokimori
cargo run --example delivery
cargo run --example mutual_exclusion
cargo run --example diagnostics
```

- The delivery example distinguishes success, a violation caused by indefinite retries, and vacuous truth when the system cannot accept a job.
- The mutual exclusion example confirms that two processes never hold the lock at the same time. It also finds a counterexample in which A repeatedly acquires the lock while B keeps waiting.
- The diagnostics example reports a response verdict alongside the trigger path, replays witnesses, locates an unexpected stop, and compares counts from completed and budget-limited searches.

The delivery and mutual exclusion examples list the states and actions of a counterexample in order. In those examples, `↩ [n]` means the steps repeat from position `n`.

## Specifications with xiryu

[xiryu](https://caphtech.github.io/xiryu/) checks a formal specification against its declared state machine. With Tokimori, you express the corresponding property in Rust and check the transitions and observations of the code under test. When comparing the two, align the initial states, enabled actions, and treatment of termination. Tokimori does not require xiryu at runtime.

From the repository root, run the Rust conformance test to check the three delivery variants. Use the development harness to check the documented Rust tests and compare the returned retry counterexample with the xiryu specifications.

```sh
cargo test --test conformance delivery::
```

- [Delivery specification, Rust transitions, and counterexamples](https://github.com/CAPHTECH/tokimori/blob/main/docs/delivery.md)
- [Mapping xiryu specifications to Rust tests](https://github.com/CAPHTECH/tokimori/blob/main/docs/spec-to-test.md)
- [Checker design and public contract](https://github.com/CAPHTECH/tokimori/blob/main/docs/checker.md)
- [Development checks, including xiryu](https://github.com/CAPHTECH/tokimori/blob/main/docs/development.md)

## License

Tokimori is available under either the MIT license ([LICENSE-MIT](https://github.com/CAPHTECH/tokimori/blob/main/LICENSE-MIT)) or Apache License 2.0 ([LICENSE-APACHE](https://github.com/CAPHTECH/tokimori/blob/main/LICENSE-APACHE)), at your option.
