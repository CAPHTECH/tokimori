//! A dependency-free consumer built by benchmark.py against the selected Tokimori source.

use std::env;
use std::time::Instant;

use tokimori::{
    atom, check_with_stats, find_terminal, CheckError, Formula, Lasso, Limits, Model, Resource,
    Step, Verdict,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Atom {
    Request,
    Response(usize),
}

struct Progress {
    size: usize,
    branches: usize,
    obligations: usize,
    violated: bool,
    terminal: bool,
}

impl Progress {
    fn last(&self) -> usize {
        self.size - 1
    }

    fn property(&self) -> Formula<Atom> {
        (0..self.obligations)
            .map(|i| {
                atom(Atom::Request)
                    .implies(atom(Atom::Response(i)).eventually())
                    .globally()
            })
            .reduce(Formula::and)
            .unwrap()
    }

    fn verify_terminal(&self) {
        let path = find_terminal(self, |_| true).expect("terminal search failed");
        if self.terminal {
            let path = path.expect("the last state must be a reachable terminal");
            path.replay(self).expect("terminal path failed to replay");
            assert_eq!(path.states.last(), Some(&self.last()));
            assert_eq!(path.steps.len(), self.last().div_ceil(self.branches));
        } else {
            assert!(path.is_none(), "the explicit loop has no terminal state");
        }
    }

    fn verify_violation(&self, lasso: &Lasso<usize, usize>) {
        lasso.replay(self).expect("counterexample failed to replay");
        assert_eq!(lasso.path.states[0], 0, "request must occur at time zero");
        assert!(
            lasso.path.states[lasso.loop_start..]
                .iter()
                .all(|&state| state == self.last()),
            "only the final state can repeat"
        );
        // At time zero the request triggers every obligation. The final
        // obligation has no response at any position of this repeating word.
        let missed = Atom::Response(self.obligations - 1);
        assert!(lasso
            .path
            .states
            .iter()
            .all(|state| !self.holds(state, &missed)));
        let closing = if self.terminal {
            Step::Stutter
        } else {
            Step::Action(self.last())
        };
        assert_eq!(lasso.path.steps.last(), Some(&closing));
    }
}

impl Model for Progress {
    type State = usize;
    type Action = usize;
    type Atom = Atom;

    fn initial(&self) -> Vec<Self::State> {
        vec![0]
    }

    fn successors(&self, &state: &Self::State) -> Vec<(Self::Action, Self::State)> {
        if state == self.last() && !self.terminal {
            return vec![(state, state)];
        }
        (state + 1..=state.saturating_add(self.branches).min(self.last()))
            .map(|target| (target, target))
            .collect()
    }

    fn holds(&self, &state: &Self::State, atom: &Self::Atom) -> bool {
        match *atom {
            Atom::Request => state == 0,
            Atom::Response(i) => {
                state == self.last() && !(self.violated && i + 1 == self.obligations)
            }
        }
    }
}

// On Linux wait4 may include the Python parent's pre-exec high-water mark.
#[cfg(target_os = "linux")]
fn peak_rss_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("cannot read process status");
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|kib| kib.parse().ok())
        .expect("cannot read peak RSS from process status")
}

#[cfg(not(target_os = "linux"))]
fn peak_rss_kib() -> u64 {
    0
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [mode, size, branches, obligations, verdict, ending] = args.as_slice() else {
        panic!("expected MODE SIZE BRANCHES OBLIGATIONS VERDICT ENDING");
    };
    let verify = mode == "verify";
    let automaton_only = mode == "automaton";
    assert!(verify || automaton_only || mode == "full");
    assert!(matches!(verdict.as_str(), "holds" | "violated"));
    assert!(matches!(ending.as_str(), "terminal" | "loop"));
    let model = Progress {
        size: size.parse().expect("invalid size"),
        branches: branches.parse().expect("invalid branching factor"),
        obligations: obligations.parse().expect("invalid obligation count"),
        violated: verdict == "violated",
        terminal: ending == "terminal",
    };
    assert!(model.size >= 2 && model.branches > 0 && model.obligations > 0);

    let property = model.property();
    let limits = Limits {
        product_states: automaton_only.then_some(0),
        ..Limits::default()
    };
    let started = Instant::now();
    let report = check_with_stats(&model, &property, limits);
    let elapsed = started.elapsed();

    let observed = match report.result {
        Ok(Verdict::Holds) if !automaton_only && !model.violated => "holds",
        Ok(Verdict::Violated(lasso)) if !automaton_only && model.violated => {
            if verify {
                model.verify_violation(&lasso);
            }
            "violated"
        }
        Err(CheckError::LimitExceeded {
            resource: Resource::ProductStates,
            limit: 0,
        }) if automaton_only => "product_limit",
        result => panic!("unexpected result for {mode}, expected {verdict}: {result:?}"),
    };

    if verify {
        model.verify_terminal();
    }
    let counts = report.stats;
    if automaton_only {
        assert_eq!(counts.model_states, 1);
        assert_eq!(counts.model_transitions, 0);
        assert_eq!(counts.product_states, 0);
        assert_eq!(counts.product_edges, 0);
    }
    println!(
        "{} {} {} {} {} {} {} {}",
        observed,
        elapsed.as_nanos(),
        peak_rss_kib(),
        counts.model_states,
        counts.model_transitions,
        counts.automaton_states,
        counts.product_states,
        counts.product_edges,
    );
}
