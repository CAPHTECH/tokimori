use tokimori::{
    atom, check_response, check_with_stats, find_state_with_stats, find_terminal, CheckError,
    Limits, Model, Path, Resource, Verdict,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Idle,
    Pending,
    Done,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Submit,
    Finish,
}

#[derive(Clone, Copy)]
enum Delivery {
    Normal,
    RetryForever,
    CannotAccept,
    StopsUnexpectedly,
}

impl Delivery {
    fn apply(self, phase: Phase, action: Action) -> Option<Phase> {
        match (self, phase, action) {
            (Self::CannotAccept, Phase::Idle, Action::Submit) => None,
            (_, Phase::Idle, Action::Submit) => Some(Phase::Pending),
            (Self::RetryForever, Phase::Pending, Action::Finish) => Some(Phase::Pending),
            (Self::StopsUnexpectedly, Phase::Pending, Action::Finish) => Some(Phase::Stopped),
            (_, Phase::Pending, Action::Finish) => Some(Phase::Done),
            _ => None,
        }
    }
}

impl Model for Delivery {
    type State = Phase;
    type Action = Action;
    type Atom = Phase;

    fn initial(&self) -> Vec<Phase> {
        vec![Phase::Idle]
    }

    fn successors(&self, phase: &Phase) -> Vec<(Action, Phase)> {
        [Action::Submit, Action::Finish]
            .into_iter()
            .filter_map(|action| self.apply(*phase, action).map(|next| (action, next)))
            .collect()
    }

    fn holds(&self, phase: &Phase, proposition: &Phase) -> bool {
        phase == proposition
    }
}

fn print_path(label: &str, path: &Path<Phase, Action>) {
    println!("  {label}: {:?} via {:?}", path.states, path.steps);
}

fn inspect_response() {
    println!("Every pending delivery eventually completes");
    for (label, model, trigger_reachable, violates) in [
        ("Normal", Delivery::Normal, true, false),
        ("Retry forever", Delivery::RetryForever, true, true),
        ("Cannot accept", Delivery::CannotAccept, false, false),
    ] {
        println!("{label}");
        let report =
            check_response(&model, Phase::Pending, Phase::Done).expect("check the response");
        assert_eq!(report.trigger_path.is_some(), trigger_reachable);
        if let Some(path) = &report.trigger_path {
            path.replay(&model).expect("replay the trigger path");
            assert_eq!(path.states.last(), Some(&Phase::Pending));
            print_path("Trigger reachable", path);
        } else {
            println!("  Trigger unreachable");
        }

        match report.verdict {
            Verdict::Holds => {
                assert!(!violates);
                if report.trigger_path.is_none() {
                    println!("  Response holds vacuously");
                } else {
                    println!("  Response holds");
                }
            }
            Verdict::Violated(lasso) => {
                assert!(violates);
                lasso.replay(&model).expect("replay the counterexample");
                assert!(lasso.path.states[lasso.loop_start..]
                    .iter()
                    .all(|phase| *phase == Phase::Pending));
                print_path("Response violated", &lasso.path);
                println!("  Repeat from position {}", lasso.loop_start);
            }
        }
    }
}

fn inspect_termination() {
    println!("\nTerminal-state search");
    let unexpected = |phase: &Phase| phase != &Phase::Done;
    let normal = find_terminal(&Delivery::Normal, unexpected).expect("check normal termination");
    assert!(normal.is_none());

    let faulty = Delivery::StopsUnexpectedly;
    let stop = find_terminal(&faulty, unexpected)
        .expect("search for an unexpected stop")
        .expect("the faulty delivery can stop unexpectedly");
    stop.replay(&faulty).expect("replay the path to the stop");
    assert_eq!(stop.states.last(), Some(&Phase::Stopped));
    print_path("Unexpected terminal state", &stop);
}

fn inspect_search_counts() {
    println!("\nSearch statistics");
    let normal = Delivery::Normal;
    let response = atom(Phase::Pending)
        .implies(atom(Phase::Done).eventually())
        .globally();
    let temporal = check_with_stats(&normal, &response, Limits::default());
    assert!(matches!(temporal.result, Ok(Verdict::Holds)));
    println!("Completed temporal check: {:?}", temporal.stats);

    let full = find_state_with_stats(&normal, Phase::Stopped, Limits::default());
    assert!(matches!(full.result, Ok(None)));
    assert_eq!(full.stats.model_states, 3);
    assert_eq!(full.stats.model_transitions, 2);
    println!(
        "Completed reachability search (Stopped unreachable): {:?}",
        full.stats
    );

    let limited = find_state_with_stats(
        &normal,
        Phase::Stopped,
        Limits {
            model_states: Some(1),
            ..Limits::default()
        },
    );
    assert!(matches!(
        limited.result,
        Err(CheckError::LimitExceeded {
            resource: Resource::ModelStates,
            limit: 1,
        })
    ));
    assert_eq!(limited.stats.model_states, 1);
    assert_eq!(limited.stats.model_transitions, 1);
    println!(
        "Incomplete reachability search (model state limit): {:?}",
        limited.stats
    );
}

fn main() {
    inspect_response();
    inspect_termination();
    inspect_search_counts();
}
