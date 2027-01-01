# Model an implementation

- Put every value that changes future moves or observations in `State`. Equal states must expose equal propositions and the same actions and outcomes. A retry budget, queued input, or last emitted event matters when it changes any of those. Keep the reachable state space and every successor set finite.
- Return every permitted initial state from `initial`. In `successors`, enumerate environmental actions and nondeterministic outcomes in a stable order and invoke the implementation's transition function to compute successors. Include the outcome choice in `Action` when replay requires it. Apply only the environment restrictions justified by the requirement. Keep implementation transitions even when a specification guard would reject them. If the mapping is uncertain, compare acceptance, rejection, and destination states for a small state × action table against expectations derived independently from the specification.
- Evaluate typed propositions in `holds`, including at time zero. If a property concerns an emitted command or event, model the relevant output and define when it is observed or cleared. A local send result establishes only what the send operation reports. Keep exploration free of external side effects.
- Define one logical step. A rejected input with no effect and no elapsed logical time need not become an edge. Keep real waits and accepted self-loops when they are permitted. An empty successor list is terminal, and Tokimori extends it with a synthetic `Step::Stutter` self-loop. If a persisted label would misrepresent a terminal observation, settle the observation semantics before checking it.
- Use `check(&model, &formula)` for all paths and `find_state(&model, atom)` for reachability. Both are unlimited by default. Supply a `Limits` value as the third argument to `check_with_limits` or `find_state_with_limits` for a bounded search budget. `model_states`, `automaton_states`, `product_states`, and `product_edges` default to `None`. Only `model_states` applies to `find_state_with_limits`. An exhausted budget gives `CheckError::LimitExceeded`, so report the result as incomplete.

## Runnable sensitivity fixture

Requirement `QUEUE-1` says every requested job eventually completes. This fixture supplies a toy implementation and two deliberate faults for testing the model and formula. In a product test, call the product's existing transition function from the adapter. In a Rust 2021 or later project, add `tokimori = "0.1.1"` to `[dev-dependencies]`. Save this as `tests/queue_model.rs` and run `cargo test --test queue_model`.

```rust
use tokimori::{atom, check, find_state, Model, Step, Verdict};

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
    let response = atom(State::Requested)
        .implies(atom(State::Completed).eventually()).globally();
    let normal = Queue(Fixture::Normal);
    assert!(matches!(check(&normal, &response).expect("QUEUE-1"), Verdict::Holds));
    assert!(find_state(&normal, State::Requested).expect("QUEUE-1 trigger").is_some());

    let stalled = Queue(Fixture::Stalled);
    let Verdict::Violated(witness) = check(&stalled, &response).expect("QUEUE-1 fault") else {
        panic!("QUEUE-1 should fail on the stalled fixture");
    };
    assert_eq!(witness.path.states.len(), witness.path.steps.len() + 1);
    assert_eq!(witness.path.states[0], State::Idle);
    assert!(witness.loop_start < witness.path.steps.len());
    assert_eq!(witness.path.states.last(), Some(&witness.path.states[witness.loop_start]));
    for (pair, step) in witness.path.states.windows(2).zip(&witness.path.steps) {
        let Step::Action(input) = step else { panic!("stall has an enabled Tick"); };
        assert_eq!(advance(stalled.0, pair[0], *input), Some(pair[1]));
    }
    assert!(witness.path.states[witness.loop_start..].iter().all(|s| *s == State::Requested));

    let disabled = Queue(Fixture::SubmissionDisabled);
    assert!(matches!(check(&disabled, &response).expect("QUEUE-1"), Verdict::Holds));
    assert!(find_state(&disabled, State::Requested).expect("QUEUE-1 trigger").is_none());
}
```
