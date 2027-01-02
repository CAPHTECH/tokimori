# Tokimori

Tokimori checks reachability and linear temporal logic (LTL) properties of finite-state models in Rust tests. It has no external dependencies.

Implement `Model` to expose transitions and state predicates. Given a property, `check` builds a Büchi automaton for its negation and searches the product with the model for an accepting cycle.

[Project website](https://caphtech.github.io/tokimori/) · [crates.io](https://crates.io/crates/tokimori/0.7.0) · [API docs](https://docs.rs/tokimori/0.7.0/tokimori/)

## Use it in your tests

Add Tokimori as a crates.io development dependency in your project's `Cargo.toml`.

```toml
[dev-dependencies]
tokimori = "0.7.0"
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
- A counterexample includes the initial state and the final step that closes the cycle. `lasso.loop_start` gives the cycle entry. The steps at `lasso.path.steps[lasso.loop_start..]` repeat. By default, `Step::Stutter` repeats the same observation at states with no successors.
- `check_response` checks that each trigger has a response in the same state or later. Its report contains the temporal verdict and a separate `trigger_path`. A `Holds` verdict with no trigger path means the trigger is unreachable in the model.
- `find_state` finds a shortest path to a state where a proposition holds. `find_terminal` finds a shortest path to a state that matches a predicate and has no successors. `Ok(None)` means the completed search found no match. Use a predicate such as `|state| state != &Phase::Done` to look for unexpected stops.
- `Path::replay` and `Lasso::replay` check the recorded steps against the model. The action type must implement `PartialEq`. Use the original formula to interpret a replayed violation.
- `check_with_limits` caps model states, automaton states, product states, and product edges. The bounded state and terminal searches apply the model state limit. The bounded response check applies its limits to the temporal check and then the model state limit to the separate trigger search. Exceeding a limit returns `CheckError::LimitExceeded`.
- `check_with_stats` and `find_state_with_stats` return a result and counts from that search, including partial counts on errors. The counts describe the work done on the declared model and may cover only part of it.

Provide at least one initial state and a finite set of reachable states. Tokimori assumes no implicit fairness. Waiting at a nonterminal state requires an explicit transition. Search cost depends on the reachable state space, and building the automaton can take exponential time in the size of the formula.

## Choose how terminal states contribute to LTL

By default, `TerminalSemantics::Stutter` extends a run that reaches a state with no successors by repeating that state's observations. If the requirement covers only runs that continue indefinitely via real transitions, choose `TerminalSemantics::InfinitePathsOnly`. This excludes runs that end at a terminal state and preserves real self-loops.

```rust
use tokimori::{CheckOptions, TerminalSemantics};

let options = CheckOptions {
    terminal: TerminalSemantics::InfinitePathsOnly,
    ..CheckOptions::default()
};
```

Pass `options` to `check_with_options(&model, &formula, options)` or, with explicit fairness, `check_fair_with_options(&model, &formula, &assumptions, options)`. Both return a `Result` with a `FairVerdict`. `NoFairExecutions` means the selected policy and assumptions admit no infinite execution. This can happen without fairness assumptions if every run ends. `find_state` and `find_terminal` still explore the real model transitions, including branches that end.

## Check a property under fairness assumptions

Use `check_fair` when the requirement explicitly assumes a scheduling or recurrence condition. In this model the job can wait repeatedly, and `finish` is enabled at each waiting position. Weak fairness for `finish` rules out waiting forever.

```rust
use tokimori::{atom, check_fair, FairVerdict, Fairness, Model};

struct Job;

impl Model for Job {
    type State = bool;
    type Action = &'static str;
    type Atom = ();

    fn initial(&self) -> Vec<bool> {
        vec![false]
    }

    fn successors(&self, done: &bool) -> Vec<(&'static str, bool)> {
        if *done {
            Vec::new()
        } else {
            vec![("wait", false), ("finish", true)]
        }
    }

    fn holds(&self, done: &bool, _: &()) -> bool {
        *done
    }
}

fn main() {
    let eventually_done = atom(()).eventually();
    let verdict = check_fair(&Job, &eventually_done, &[Fairness::Weak("finish")])
        .expect("check job completion under weak fairness");
    assert_eq!(verdict, FairVerdict::Holds);
}
```

`Weak(action)` requires the action to be taken infinitely often if it is eventually always enabled. `Strong(action)` requires it to be taken infinitely often if it is enabled infinitely often. In the mutual exclusion example B can still starve under weak fairness because A repeatedly takes the lock, making B's acquire action unavailable at some positions. Strong fairness excludes that execution. `Justice(atom)` requires the state predicate to hold infinitely often.

A `FairVerdict::Holds` means at least one eligible infinite execution exists and every eligible execution satisfies the property. A `Violated(lasso)` gives an eligible counterexample. An empty assumption list under the default terminal policy agrees with `check`. The fairness-aware calls require actions to implement `Eq`. Terminal stuttering repeats state observations for justice and the property. A terminal state enables and takes no action. [Fairness-aware checker contract](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/checker.md#fairness-aware-checks) · [Checker benchmarks](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/benchmarks.md)

### Check whether a response trigger occurs on a fair execution

Use `check_response_fair(&model, trigger, response, &assumptions)` to check `G(trigger → F response)` and report where the trigger occurs. The report has a `verdict` and one of three `trigger` results.

| Trigger result | Evidence |
|---|---|
| `FairTrigger::Unreachable` | The trigger cannot be reached in the model. |
| `FairTrigger::ReachableWithoutFairContinuation(path)` | A finite path reaches the trigger. No eligible infinite execution visits it. |
| `FairTrigger::ReachableOnFairExecution(lasso)` | An eligible infinite execution visits the trigger in its prefix or cycle. |

Read both fields. A response can hold on every fair execution even when all paths to its trigger end or violate a fairness assumption. A violating response supplies its own trigger lasso. A search error leaves the check incomplete. Use `check_response_fair_with_limits` to set budgets with default stuttering or `check_response_fair_with_options` to set budgets and the terminal policy. Each search phase gets a fresh copy of the limits. [Runnable example](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/examples/fair_response.rs)

## Shorten counterexamples and reuse model transitions

Use `check_minimized(&model, &formula)` when a shorter counterexample would help. It minimizes the total number of prefix and cycle steps in the model–automaton product, including the closing step. The projected lasso may be longer than a shortest violation in the model alone. Use `check_minimized_with_options` to choose a terminal policy and search limits. Both checks run without fairness assumptions.

Use `lasso.compact(&model)` to replay a recorded lasso and shorten its representation. It keeps the same infinite sequence of states and steps, so it also preserves the fairness of a fair witness. Compaction requires actions to implement `Eq`.

For several checks on the same stable model, pass a single `CachedModel::new(&model)` wrapper to each check. The wrapper reuses successor lists, including empty lists at terminal states. Each check still builds its own search and applies its own limits. [Shortest counterexamples and cache contract](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/checker.md#shortest-product-counterexamples)

## Try the examples

Run the examples with Cargo from a source checkout.

```sh
git clone --branch v0.7.0 https://github.com/CAPHTECH/tokimori.git
cd tokimori
cargo run --example delivery
cargo run --example mutual_exclusion
cargo run --example diagnostics
cargo run --example fair_response
cargo run --example shortest
```

- The delivery example distinguishes success, a violation caused by indefinite retries, and vacuous truth when the system cannot accept a job.
- The mutual exclusion example checks safety and compares starvation without fairness, under weak fairness, and under strong fairness.
- The diagnostics example reports a response verdict alongside the trigger path, replays witnesses, locates an unexpected stop, and compares counts from completed and budget-limited searches.
- The fair response example distinguishes the three trigger results, compares both terminal policies, and shows how a justice assumption changes eligible executions.
- The shortest counterexample example compares competing retry cycles, compacts a recorded fair witness, and reuses a successor cache across properties.

The delivery and mutual exclusion examples list the states and actions of a counterexample in order. In those examples, `↩ [n]` means the steps repeat from position `n`.

## Connect a formal specification to Rust tests

`tokimori::mapping` is part of the default features. List the declarations of a specification as an `Inventory` and record the reviewed Rust model, observations, assumptions and test for each one as a `Mapping`. `mapping::validate` then reports listed declarations that have a missing, stale or ambiguous binding or an unsupported meaning. It cannot see a declaration that the inventory omits or a review that did not happen. A complete mapping does not show that a property holds. Run the checks separately. [Mapping contract](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/mapping.md)

Optional Cargo features read an inventory from a specification or write the tests. They add no dependencies, and none of them runs the external tool.

| Feature | What it does |
|---|---|
| `xiryu` | Extracts declarations and fairness assumptions from a `state_machine` specification, and exports traces. [Guide](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/xiryu.md) |
| `tla` | Reads a small TLA+ subset and its TLC configuration, and adds the stuttering of `[Next]_vars` to a model. [Guide](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/tla.md) |
| `quint` | Reads a strict subset of Quint 0.35.1. [Guide](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/quint.md) |
| `alloy` | Reads a documented subset of Alloy 6, and replays Analyzer traces on a model. [Guide](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/alloy.md) |
| `generate` | Returns a reproducible Rust test file for a reviewed mapping. [Guide](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/generate.md) |

The adapters report a construct outside their subset as an error or as an unsupported declaration. Check the specification with its own tool first.

```sh
cargo run --example mapping
cargo run --example generate --features generate -- worker --check tests/generated/worker_spec.rs
```

## Specifications with xiryu

[xiryu](https://caphtech.github.io/xiryu/) checks a formal specification against its declared state machine. Express the corresponding property in Rust and test the implementation through its transitions and observations. Align the initial states, enabled actions, termination, and any declared fairness conditions before comparing results. When the xiryu LTL scope excludes runs ending in deadlock, use `InfinitePathsOnly` to match that aspect of the Rust check. Supply reviewed fairness assumptions explicitly.

For trace export, enable the optional Cargo feature. Default features are empty. The `tokimori::xiryu` module adds no dependencies and ordinary Rust tests run with Cargo alone.

```toml
[dev-dependencies]
tokimori = { version = "0.7.0", features = ["xiryu"] }
```

Use `export_trace` with a reviewed mapping from Rust states and steps to formal state and transition names. The exported JSON preserves the initial state, the closing action, and the loop entry. A terminal stutter requires an explicit corresponding transition in the formal model. Use `validate_bindings` to check that each declaration in the supported delivery profile has one reviewed test binding. The profile excludes fairness declarations. [Adapter contract and scheduler comparison](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/xiryu.md)

From the repository root, run the Rust delivery tests, export the retry witness, or run the full delivery comparison with the xiryu CLI installed.

```sh
cargo test --test conformance delivery::
cargo run --example delivery --features xiryu
python3 tools/harness.py example
```

The delivery example prints the exported retry trace as a single JSON line. The harness's `requirements` report links each original declaration and source digest to its named Rust test, formula, and observations. It reports the implementation verdict and trigger reachability separately from the formal specification check and the formal check of a submitted trace. Read those results alongside their assumptions, termination rules, fairness, and exclusions.

- [Delivery specification, Rust transitions, and counterexamples](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/delivery.md)
- [Mapping xiryu specifications to Rust tests](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/spec-to-test.md)
- [Checker design and public contract](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/checker.md)
- [Development checks, including xiryu](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/development.md)

## Use the Tokimori skill

Copy the entire [Tokimori skill directory](https://github.com/CAPHTECH/tokimori/tree/v0.7.0/skills/tokimori) from the v0.7.0 source checkout into your Rust project. Use `.agents/skills/tokimori/` for Codex and invoke `$tokimori`, or use `.claude/skills/tokimori/` for Claude Code and invoke `/tokimori`. Cargo installs only the Rust dependency.

## License

Tokimori is available under either the MIT license ([LICENSE-MIT](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/LICENSE-MIT)) or Apache License 2.0 ([LICENSE-APACHE](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/LICENSE-APACHE)), at your option.
