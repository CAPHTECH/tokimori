use tokimori::{
    check_response_fair, check_response_fair_with_options, find_terminal, CheckOptions,
    FairTrigger, FairVerdict, Fairness, Model, Step, TerminalSemantics,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum State {
    Idle,
    Pending,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Observation {
    Pending,
    Done,
    Operational,
}

#[derive(Clone, Copy, Debug)]
enum Job {
    CannotSubmit,
    StopsPending,
    Completes,
}

impl Model for Job {
    type State = State;
    type Action = &'static str;
    type Atom = Observation;

    fn initial(&self) -> Vec<State> {
        vec![State::Idle]
    }

    fn successors(&self, state: &State) -> Vec<(&'static str, State)> {
        match (self, state) {
            (Self::CannotSubmit, State::Idle) => vec![("idle", State::Idle)],
            (_, State::Idle) => vec![("idle", State::Idle), ("submit", State::Pending)],
            (Self::Completes, State::Pending) => vec![("finish", State::Done)],
            (_, State::Pending) => Vec::new(),
            (_, State::Done) => vec![("idle", State::Done)],
        }
    }

    fn holds(&self, state: &State, observation: &Observation) -> bool {
        match observation {
            Observation::Pending => *state == State::Pending,
            Observation::Done => *state == State::Done,
            Observation::Operational => *state != State::Pending,
        }
    }
}

fn classify_triggers(options: &CheckOptions) {
    let assumptions = [Fairness::Justice(Observation::Operational)];

    for job in [Job::CannotSubmit, Job::StopsPending, Job::Completes] {
        let report = check_response_fair_with_options(
            &job,
            Observation::Pending,
            Observation::Done,
            &assumptions,
            options.clone(),
        )
        .expect("check the response with recurring operational states");
        assert_eq!(report.verdict, FairVerdict::Holds);

        match (job, report.trigger) {
            (Job::CannotSubmit, FairTrigger::Unreachable) => {
                println!("Submission disabled. The trigger is unreachable.");
            }
            (Job::StopsPending, FairTrigger::ReachableWithoutFairContinuation(path)) => {
                path.replay(&job).expect("replay the path to Pending");
                assert_eq!(path.states, [State::Idle, State::Pending]);
                println!("Stops pending. The trigger is reachable without a fair continuation.");
            }
            (Job::Completes, FairTrigger::ReachableOnFairExecution(lasso)) => {
                lasso.replay(&job).expect("replay the fair execution");
                assert!(lasso.path.states[..lasso.loop_start].contains(&State::Pending));
                let cycle = &lasso.path.states[lasso.loop_start..lasso.path.steps.len()];
                assert!(cycle.contains(&State::Done));
                assert!(cycle
                    .iter()
                    .any(|state| job.holds(state, &Observation::Operational)));
                println!("Completes. The trigger occurs in the prefix of a fair execution.");
            }
            (job, trigger) => panic!("unexpected trigger evidence for {job:?}: {trigger:?}"),
        }
    }
}

fn compare_terminal_policies(options: CheckOptions) {
    let job = Job::StopsPending;
    let assumptions = [Fairness::Justice(Observation::Pending)];

    let stutter = check_response_fair(&job, Observation::Pending, Observation::Done, &assumptions)
        .expect("check the response with terminal stuttering");
    let FairVerdict::Violated(witness) = stutter.verdict else {
        panic!("stuttering at Pending should violate the response under justice for Pending");
    };
    witness.replay(&job).expect("replay the terminal loop");
    assert_eq!(witness.path.states[witness.loop_start], State::Pending);
    assert_eq!(witness.path.steps[witness.loop_start..], [Step::Stutter]);
    assert!(!witness.path.states.contains(&State::Done));
    assert_eq!(
        stutter.trigger,
        FairTrigger::ReachableOnFairExecution(witness)
    );
    println!("Stutter with justice for Pending admits a fair response violation.");

    let infinite = check_response_fair_with_options(
        &job,
        Observation::Pending,
        Observation::Done,
        &assumptions,
        options,
    )
    .expect("check the response over infinite sequences of real transitions");
    assert_eq!(infinite.verdict, FairVerdict::NoFairExecutions);
    let terminal = find_terminal(&job, |state| *state == State::Pending)
        .expect("search for a terminal Pending state")
        .expect("a submission can lead to a dead end");
    terminal.replay(&job).expect("replay the dead end");
    assert_eq!(
        infinite.trigger,
        FairTrigger::ReachableWithoutFairContinuation(terminal)
    );
    println!("InfinitePathsOnly with justice for Pending admits no fair execution. Pending is still reachable.");
}

fn main() {
    let options = CheckOptions {
        terminal: TerminalSemantics::InfinitePathsOnly,
        ..CheckOptions::default()
    };

    println!("Every pending job eventually completes.");
    println!("InfinitePathsOnly with justice for Operational (Idle or Done)");
    classify_triggers(&options);
    compare_terminal_policies(options);
}
