use std::cell::Cell;
use tokimori::{
    atom, check, check_fair, check_minimized, CachedModel, FairVerdict, Fairness, Model, Verdict,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum State {
    Pending,
    ImmediateRetry,
    BackingOff,
    Retrying,
    Done,
}

#[derive(Default)]
struct Job {
    successor_calls: Cell<usize>,
}

impl Model for Job {
    type State = State;
    type Action = &'static str;
    type Atom = State;

    fn initial(&self) -> Vec<State> {
        vec![State::Pending]
    }

    fn successors(&self, state: &State) -> Vec<(&'static str, State)> {
        self.successor_calls.set(self.successor_calls.get() + 1);
        match state {
            State::Pending => vec![
                ("retry now", State::ImmediateRetry),
                ("finish", State::Done),
                ("back off", State::BackingOff),
            ],
            State::ImmediateRetry => vec![("retry now", State::ImmediateRetry)],
            State::BackingOff => vec![("retry", State::Retrying)],
            State::Retrying => vec![("back off", State::BackingOff)],
            State::Done => Vec::new(),
        }
    }

    fn holds(&self, state: &State, atom: &State) -> bool {
        state == atom
    }
}

fn main() {
    let job = Job::default();
    let cached = CachedModel::new(&job);
    let eventually_done = atom(State::Done).eventually();

    let Verdict::Violated(original) = check(&cached, &eventually_done).unwrap() else {
        panic!("retrying forever should violate eventual completion");
    };
    let Verdict::Violated(shortest) = check_minimized(&cached, &eventually_done).unwrap() else {
        panic!("the minimized check should also find a violation");
    };
    let calls = job.successor_calls.get();
    assert_eq!(calls, cached.cached_states());

    let leaves_pending = atom(State::Pending).not().next();
    assert_eq!(check(&cached, &leaves_pending), Ok(Verdict::Holds));
    assert_eq!(job.successor_calls.get(), calls);
    println!(
        "Checking a second property made no underlying successor calls ({calls} lists cached)."
    );

    // Replay against the underlying model to validate the recorded actions directly.
    original.replay(&job).unwrap();
    shortest.replay(&job).unwrap();
    assert!(!original.path.states.contains(&State::Done));
    assert_eq!(shortest.loop_start, 1);
    assert_eq!(
        shortest.path.states,
        [State::Pending, State::ImmediateRetry, State::ImmediateRetry]
    );
    println!("Ordinary counterexample: {:?}", original.path.states);
    println!(
        "Shortest product counterexample: {:?}",
        shortest.path.states
    );

    let assumptions = [Fairness::Justice(State::BackingOff)];
    let FairVerdict::Violated(mut fair) =
        check_fair(&cached, &eventually_done, &assumptions).unwrap()
    else {
        panic!("the backoff cycle should give a fair violation");
    };
    fair.replay(&job).unwrap();

    // Simulate a recording that captured one lap before marking the cycle entry.
    let cycle_len = fair.path.steps.len() - fair.loop_start;
    fair.path.states.extend_from_within(fair.loop_start + 1..);
    fair.path.steps.extend_from_within(fair.loop_start..);
    fair.loop_start += cycle_len;
    let compact = fair.compact(&job).unwrap();
    compact.replay(&job).unwrap();
    assert!(compact.path.steps.len() < fair.path.steps.len());
    assert!(!compact.path.states.contains(&State::Done));
    assert!(
        compact.path.states[compact.loop_start..compact.path.steps.len()]
            .contains(&State::BackingOff)
    );
    println!(
        "Recorded {} steps and compacted the same fair execution to {} steps.",
        fair.path.steps.len(),
        compact.path.steps.len()
    );
}
