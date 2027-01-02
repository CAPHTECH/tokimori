# Model an implementation

- Put every value that changes future moves or observations in `State`. Equal states must expose equal propositions and the same actions and outcomes. A retry budget, queued input, or last emitted event matters when it changes any of those. Keep the reachable state space and every successor set finite.
- Return every permitted initial state from `initial`. In `successors`, enumerate environmental actions and nondeterministic outcomes in a stable order and invoke the implementation's transition function to compute successors. Include the outcome choice in `Action` when replay requires it. Apply only the environment restrictions justified by the requirement. Keep implementation transitions even when a specification guard would reject them. If the mapping is uncertain, compare acceptance, rejection, and destination states for a small state × action table against expectations derived independently from the specification.
- Evaluate typed propositions in `holds`, including at time zero. If a property concerns an emitted command or event, model the relevant output and define when it is observed or cleared. A local send result establishes only what the send operation reports. Keep exploration free of external side effects.
- Define one logical step. A rejected input with no effect and no elapsed logical time need not become an edge. Keep real waits and accepted self-loops when they are permitted. An empty successor list marks a terminal state. The default `TerminalSemantics::Stutter` extends a run at that state with a synthetic `Step::Stutter` self-loop. Use `TerminalSemantics::InfinitePathsOnly` when the requirement covers only infinite sequences of real transitions. Settle how labels are observed at termination before checking the requirement.
- Use `check(&model, &formula)` for all paths and `find_state(&model, atom)` for reachability. Both are unlimited by default. Supply a `Limits` value as the third argument to `check_with_limits` or `find_state_with_limits` for a bounded search budget. `model_states`, `automaton_states`, `product_states`, and `product_edges` default to `None`. Only `model_states` applies to `find_state_with_limits`. Use `check_with_options(&model, &formula, options)` to set `CheckOptions { terminal, limits }`. Its defaults are stuttering and unlimited search. An exhausted budget gives `CheckError::LimitExceeded`, so report the result as incomplete.
- Use `check_response(&model, trigger, response)` for a response verdict with separate trigger evidence. `check_response_with_limits` checks the formula first and then searches for the trigger using the model state limit. Use `find_terminal(&model, |state| ...)` to find a shortest path to a matching state with no successors. Use `find_terminal_with_limits` to bound that search by model states. Both the terminal query and `find_state` search the underlying model regardless of the temporal execution scope.
- Use `check_with_stats(&model, &formula, limits)` and `find_state_with_stats(&model, atom, limits)` to inspect the work of a search. Report both `result` and `stats`. The state and edge counters count successful registrations. `model_transitions` counts generated real successors, including successors generated again during product expansion. Counts can be partial on an error or when a query reaches its target early.
- Pass a shared `CachedModel::new(&model)` wrapper to several checks when the model's successor lists are stable and expensive to compute. Each search applies its own limits and counts the full successor lists it receives, including cache hits. The wrapper retains one list per requested state, including empty lists. `clear` discards those lists. [Cache contract](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/checker.md#reusing-model-successors)

## Runnable sensitivity fixture

Requirement `QUEUE-1` says every requested job eventually completes. This fixture supplies a toy implementation and two deliberate faults for testing the model and formula. In a product test, call the product's existing transition function from the adapter. In a Rust 2021 or later project, add `tokimori = "0.7.0"` to `[dev-dependencies]`. Save this as `tests/queue_model.rs` and run `cargo test --test queue_model`.

```rust
use tokimori::{check_response, find_state_with_stats, find_terminal, CheckError, Limits, Model, Resource, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum State { Idle, Requested, Completed }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input { Submit, Tick }

#[derive(Clone, Copy)]
enum Fixture { Normal, Stalled, SubmissionDisabled }

fn advance(fixture: Fixture, state: State, input: Input) -> Option<State> {
    match (fixture, state, input) {
        (Fixture::SubmissionDisabled, State::Idle, Input::Submit) => None,
        (_, State::Idle, Input::Submit) => Some(State::Requested),
        (Fixture::Stalled, State::Requested, Input::Tick) => Some(State::Requested),
        (_, State::Requested, Input::Tick) => Some(State::Completed),
        _ => None,
    }
}

struct Queue(Fixture);

impl Model for Queue {
    type State = State;
    type Action = Input;
    type Atom = State;

    fn initial(&self) -> Vec<State> { vec![State::Idle] }

    fn successors(&self, state: &State) -> Vec<(Input, State)> {
        [Input::Submit, Input::Tick].into_iter()
            .filter_map(|input| advance(self.0, *state, input).map(|next| (input, next)))
            .collect()
    }

    fn holds(&self, state: &State, proposition: &State) -> bool { state == proposition }
}

#[test]
fn queue_1_completion_and_trigger() {
    let normal = Queue(Fixture::Normal);
    let report = check_response(&normal, State::Requested, State::Completed).expect("QUEUE-1");
    assert!(matches!(report.verdict, Verdict::Holds));
    let trigger = report.trigger_path.expect("a request is possible");
    trigger.replay(&normal).expect("replay the request");
    assert_eq!(trigger.states.last(), Some(&State::Requested));

    let stalled = Queue(Fixture::Stalled);
    let report = check_response(&stalled, State::Requested, State::Completed)
        .expect("QUEUE-1 fault");
    assert!(report.trigger_path.is_some());
    let Verdict::Violated(witness) = report.verdict else {
        panic!("QUEUE-1 should fail on the stalled fixture");
    };
    witness.replay(&stalled).expect("replay the stalled cycle");
    assert!(witness.path.states[witness.loop_start..].iter().all(|s| *s == State::Requested));

    let disabled = Queue(Fixture::SubmissionDisabled);
    let report = check_response(&disabled, State::Requested, State::Completed)
        .expect("QUEUE-1 disabled submission");
    assert!(matches!(report.verdict, Verdict::Holds));
    assert!(report.trigger_path.is_none());
}

#[test]
fn queue_diagnostics() {
    let disabled = Queue(Fixture::SubmissionDisabled);
    let stop = find_terminal(&disabled, |state| state != &State::Completed)
        .expect("search for an unexpected stop")
        .expect("Idle is an unexpected terminal state in this fixture");
    stop.replay(&disabled).expect("replay the unexpected stop");
    assert_eq!(stop.states, vec![State::Idle]);

    let normal = Queue(Fixture::Normal);
    let limited = find_state_with_stats(&normal, State::Completed, Limits {
        model_states: Some(1),
        ..Limits::default()
    });
    assert!(matches!(limited.result, Err(CheckError::LimitExceeded {
        resource: Resource::ModelStates,
        limit: 1,
    })));
    assert_eq!(limited.stats.model_states, 1);
}
```
