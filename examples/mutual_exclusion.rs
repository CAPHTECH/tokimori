use tokimori::{atom, check, check_fair, FairVerdict, Fairness, Model, Step, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Process {
    A,
    B,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Idle,
    Waiting,
    Holding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Request,
    Acquire,
    Release,
}

struct Lock;

impl Model for Lock {
    type State = [Phase; 2];
    type Action = (Process, Operation);
    type Atom = (Process, Phase);

    fn initial(&self) -> Vec<Self::State> {
        vec![[Phase::Idle; 2]]
    }

    fn successors(&self, state: &Self::State) -> Vec<(Self::Action, Self::State)> {
        use Operation::*;
        use Phase::*;

        let available = !state.contains(&Holding);
        [Process::A, Process::B]
            .into_iter()
            .filter_map(|process| {
                let index = process as usize;
                let (operation, phase) = match state[index] {
                    Idle => (Request, Waiting),
                    Waiting if available => (Acquire, Holding),
                    Waiting => return None,
                    Holding => (Release, Idle),
                };
                let mut next = *state;
                next[index] = phase;
                Some(((process, operation), next))
            })
            .collect()
    }

    fn holds(&self, state: &Self::State, &(process, phase): &Self::Atom) -> bool {
        state[process as usize] == phase
    }
}

fn main() {
    use Phase::{Holding, Waiting};
    use Process::{A, B};

    let exclusion = atom((A, Holding)).and(atom((B, Holding))).not().globally();
    let safety = check(&Lock, &exclusion).expect("check mutual exclusion");
    assert_eq!(safety, Verdict::Holds);
    println!("Safety holds: A and B never hold the lock at the same time");

    let progress = atom((B, Waiting))
        .implies(atom((B, Holding)).eventually())
        .globally();
    let Verdict::Violated(lasso) = check(&Lock, &progress).expect("check progress for B") else {
        panic!("expected a starvation counterexample for B");
    };
    lasso
        .replay(&Lock)
        .expect("replay starvation through loop closure");
    assert!(lasso.path.states[lasso.loop_start..]
        .iter()
        .all(|state| state[B as usize] == Waiting));
    assert!(lasso.path.steps[lasso.loop_start..].contains(&Step::Action((A, Operation::Acquire))));

    println!("Liveness fails: B waits while A repeatedly acquires the lock (no implicit fairness)");
    println!(
        "  Counterexample (repeat from position {})",
        lasso.loop_start
    );
    for (index, ([a, b], step)) in lasso.path.states.iter().zip(&lasso.path.steps).enumerate() {
        println!("    [{index}] A={a:?} B={b:?} --{step:?}-->");
    }
    let [a, b] = lasso
        .path
        .states
        .last()
        .expect("the counterexample must have a final state");
    println!("    A={a:?} B={b:?} ↩ [{}]", lasso.loop_start);

    let acquire = (B, Operation::Acquire);
    let FairVerdict::Violated(weak_lasso) =
        check_fair(&Lock, &progress, &[Fairness::Weak(acquire)]).expect("check weak fairness")
    else {
        panic!("expected starvation under weak fairness");
    };
    weak_lasso
        .replay(&Lock)
        .expect("replay the weakly fair witness through loop closure");
    let cycle_steps = &weak_lasso.path.steps[weak_lasso.loop_start..];
    let cycle_states = &weak_lasso.path.states[weak_lasso.loop_start..weak_lasso.path.steps.len()];
    let enabled_positions = cycle_states
        .iter()
        .filter(|state| {
            Lock.successors(state)
                .iter()
                .any(|(action, _)| *action == acquire)
        })
        .count();
    assert!(enabled_positions > 0 && enabled_positions < cycle_states.len());
    assert!(!cycle_steps.contains(&Step::Action(acquire)));
    assert!(cycle_states
        .iter()
        .any(|state| Lock.holds(state, &(B, Waiting))));
    assert!(cycle_states
        .iter()
        .all(|state| !Lock.holds(state, &(B, Holding))));
    println!("Weak fairness still allows starvation: B can acquire only intermittently");

    let strong =
        check_fair(&Lock, &progress, &[Fairness::Strong(acquire)]).expect("check strong fairness");
    assert_eq!(strong, FairVerdict::Holds);
    println!(
        "With strong fairness for B's acquire action, every waiting B eventually holds the lock"
    );
}
