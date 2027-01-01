use tokimori::{
    atom, check_fair_with_limits, check_fair_with_options, check_response_fair,
    check_response_fair_with_limits, check_response_fair_with_options, check_with_limits,
    check_with_options, find_state, find_terminal, CheckError, CheckOptions, FairResponseReport,
    FairTrigger, FairVerdict, Fairness, Formula, Lasso, Limits, Model, Path, Resource, Step,
    TerminalSemantics::{self, InfinitePathsOnly, Stutter},
};

use Fairness::{Justice, Strong, Weak};

const TRIGGER: u8 = 1;
const RESPONSE: u8 = 2;
const J1: u8 = 4;
const J2: u8 = 8;
const WAIT: u8 = 0;
const TAKE: u8 = 1;
const OTHER: u8 = 2;

struct Graph<'a> {
    initial: &'a [usize],
    labels: &'a [u8],
    edges: &'a [&'a [(u8, usize)]],
}

impl Model for Graph<'_> {
    type State = usize;
    type Action = u8;
    type Atom = u8;

    fn initial(&self) -> Vec<usize> {
        self.initial.to_vec()
    }

    fn successors(&self, state: &usize) -> Vec<(u8, usize)> {
        self.edges[*state].to_vec()
    }

    fn holds(&self, state: &usize, atom: &u8) -> bool {
        self.labels[*state] & atom != 0
    }
}

type Witness = Lasso<usize, u8>;
type Assumption = Fairness<u8, u8>;
type Report = FairResponseReport<usize, u8>;

fn options(terminal: TerminalSemantics) -> CheckOptions {
    CheckOptions {
        terminal,
        ..CheckOptions::default()
    }
}

fn replay_path(graph: &Graph<'_>, path: &Path<usize, u8>, terminal: TerminalSemantics) {
    assert_eq!(path.states.len(), path.steps.len() + 1);
    assert!(graph.initial.contains(&path.states[0]));
    for (states, step) in path.states.windows(2).zip(&path.steps) {
        let from = states[0];
        let to = states[1];
        match step {
            Step::Action(action) => assert!(graph.edges[from].contains(&(*action, to))),
            Step::Stutter => {
                assert_eq!(terminal, Stutter);
                assert_eq!(from, to);
                assert!(graph.edges[from].is_empty());
            }
        }
    }
    assert_eq!(path.replay(graph), Ok(()));
}

fn replay_fair<'a>(
    graph: &Graph<'_>,
    witness: &'a Witness,
    terminal: TerminalSemantics,
    fairness: &[Assumption],
) -> &'a [usize] {
    replay_path(graph, &witness.path, terminal);
    let len = witness.path.steps.len();
    assert!(witness.loop_start < len);
    assert_eq!(
        witness.path.states[len],
        witness.path.states[witness.loop_start]
    );
    assert_eq!(witness.replay(graph), Ok(()));
    let word = &witness.path.states[..len];
    let cycle = &word[witness.loop_start..];
    let enabled = |state: usize, action| graph.edges[state].iter().any(|edge| edge.0 == action);
    let taken = |action| witness.path.steps[witness.loop_start..].contains(&Step::Action(action));
    for assumption in fairness {
        match *assumption {
            Weak(action) => {
                assert!(cycle.iter().any(|&state| !enabled(state, action)) || taken(action));
            }
            Strong(action) => {
                assert!(cycle.iter().all(|&state| !enabled(state, action)) || taken(action));
            }
            Justice(atom) => assert!(cycle.iter().any(|state| graph.holds(state, &atom))),
        }
    }
    word
}

fn fair_trigger<'a>(
    graph: &Graph<'_>,
    report: &'a Report,
    terminal: TerminalSemantics,
    fairness: &[Assumption],
) -> &'a Witness {
    let FairTrigger::ReachableOnFairExecution(witness) = &report.trigger else {
        panic!(
            "expected a fair trigger execution, got {:?}",
            report.trigger
        );
    };
    let word = replay_fair(graph, witness, terminal, fairness);
    assert!(word.iter().any(|state| graph.holds(state, &TRIGGER)));
    // Any response on the cycle answers every trigger. Otherwise each trigger needs a response
    // at its own position or later in the finite word.
    let response_on_cycle = word[witness.loop_start..]
        .iter()
        .any(|state| graph.holds(state, &RESPONSE));
    let violation = !response_on_cycle
        && word.iter().enumerate().any(|(i, state)| {
            graph.holds(state, &TRIGGER)
                && word[i..].iter().all(|state| !graph.holds(state, &RESPONSE))
        });
    match &report.verdict {
        FairVerdict::Violated(counterexample) => {
            assert_eq!(counterexample, witness);
            assert!(violation);
        }
        FairVerdict::Holds => assert!(!violation),
        FairVerdict::NoFairExecutions => panic!("the replayed execution is fair"),
    }
    witness
}

fn trigger_without_continuation(
    graph: &Graph<'_>,
    report: Report,
    verdict: FairVerdict<usize, u8>,
    states: &[usize],
) {
    assert_eq!(report.verdict, verdict);
    let FairTrigger::ReachableWithoutFairContinuation(path) = report.trigger else {
        panic!("expected a raw trigger path, got {:?}", report.trigger);
    };
    assert_eq!(path.states, states);
    assert!(path
        .steps
        .iter()
        .all(|step| matches!(step, Step::Action(_))));
    replay_path(graph, &path, InfinitePathsOnly);
    assert!(graph.holds(path.states.last().unwrap(), &TRIGGER));
}

fn response_property() -> Formula<u8> {
    atom(TRIGGER)
        .implies(atom(RESPONSE).eventually())
        .globally()
}

#[test]
fn terminal_policy_excludes_only_finite_branches() {
    let mut graph = Graph {
        initial: &[0],
        labels: &[0, TRIGGER, RESPONSE],
        edges: &[&[(WAIT, 1), (TAKE, 2)], &[], &[(OTHER, 2)]],
    };
    let eventual_response = atom(RESPONSE).eventually();
    let FairVerdict::Violated(witness) =
        check_with_options(&graph, &eventual_response, CheckOptions::default()).unwrap()
    else {
        panic!("the terminal branch never responds");
    };
    let word = replay_fair(&graph, &witness, Stutter, &[]);
    assert!(word.iter().all(|state| !graph.holds(state, &RESPONSE)));
    assert!(witness.path.steps.contains(&Step::Stutter));
    assert_eq!(
        check_with_options(&graph, &eventual_response, options(InfinitePathsOnly)),
        Ok(FairVerdict::Holds)
    );
    let raw = find_state(&graph, TRIGGER).unwrap().unwrap();
    let terminal = find_terminal(&graph, |_| true).unwrap().unwrap();
    assert_eq!(raw, terminal);
    assert_eq!(raw.states, [0, 1]);
    replay_path(&graph, &raw, InfinitePathsOnly);
    let fair = check_response_fair_with_options(
        &graph,
        TRIGGER,
        RESPONSE,
        &[],
        options(InfinitePathsOnly),
    )
    .unwrap();
    trigger_without_continuation(&graph, fair, FairVerdict::Holds, &[0, 1]);

    // The explicit loop retains the offending branch in infinite-path mode.
    graph.edges = &[&[(WAIT, 1), (TAKE, 2)], &[(OTHER, 1)], &[(OTHER, 2)]];
    let FairVerdict::Violated(witness) =
        check_with_options(&graph, &eventual_response, options(InfinitePathsOnly)).unwrap()
    else {
        panic!("the real loop never responds");
    };
    let word = replay_fair(&graph, &witness, InfinitePathsOnly, &[]);
    assert!(word.iter().all(|state| !graph.holds(state, &RESPONSE)));
    assert_eq!(find_terminal(&graph, |_| true), Ok(None));
    let fair = check_response_fair_with_options(
        &graph,
        TRIGGER,
        RESPONSE,
        &[],
        options(InfinitePathsOnly),
    )
    .unwrap();
    assert!(matches!(fair.verdict, FairVerdict::Violated(_)));
    fair_trigger(&graph, &fair, InfinitePathsOnly, &[]);
}

#[test]
fn terminal_only_model_has_no_eligible_infinite_execution_without_stuttering() {
    let graph = Graph {
        initial: &[0],
        labels: &[TRIGGER],
        edges: &[&[]],
    };
    let property = atom(TRIGGER).next();
    for fairness in [
        vec![],
        vec![Weak(TAKE), Strong(TAKE)],
        vec![Justice(TRIGGER)],
    ] {
        assert_eq!(
            check_fair_with_options(&graph, &property, &fairness, options(InfinitePathsOnly)),
            Ok(FairVerdict::NoFairExecutions)
        );
        let report = check_response_fair_with_options(
            &graph,
            TRIGGER,
            RESPONSE,
            &fairness,
            options(InfinitePathsOnly),
        )
        .unwrap();
        trigger_without_continuation(&graph, report, FairVerdict::NoFairExecutions, &[0]);
    }
    assert_eq!(
        check_with_options(&graph, &property, options(Stutter)),
        Ok(FairVerdict::Holds)
    );
    let fairness = [Justice(TRIGGER), Weak(TAKE), Strong(TAKE)];
    let report = check_response_fair(&graph, TRIGGER, RESPONSE, &fairness).unwrap();
    assert!(matches!(report.verdict, FairVerdict::Violated(_)));
    let witness = fair_trigger(&graph, &report, Stutter, &fairness);
    assert!(witness.path.steps.iter().all(|step| *step == Step::Stutter));
}

#[test]
fn time_zero_and_simultaneous_response_are_read_on_all_initial_states() {
    let mut graph = Graph {
        initial: &[0, 1],
        labels: &[0, TRIGGER | RESPONSE, J1],
        edges: &[&[(WAIT, 2)], &[(TAKE, 2)], &[(WAIT, 2)]],
    };
    let fairness = [Justice(J1)];
    let opt = options(InfinitePathsOnly);
    let report =
        check_response_fair_with_options(&graph, TRIGGER, RESPONSE, &fairness, opt.clone())
            .unwrap();
    assert_eq!(report.verdict, FairVerdict::Holds);
    let witness = fair_trigger(&graph, &report, InfinitePathsOnly, &fairness);
    assert_eq!(witness.path.states[0], 1);
    assert!(witness.loop_start > 0);
    assert!(witness.path.states[witness.loop_start..]
        .iter()
        .all(|state| !graph.holds(state, &TRIGGER)));

    // Removing only the simultaneous response creates an unanswered time-zero obligation.
    graph.labels = &[0, TRIGGER, J1];
    let report =
        check_response_fair_with_options(&graph, TRIGGER, RESPONSE, &fairness, opt.clone())
            .unwrap();
    assert!(matches!(report.verdict, FairVerdict::Violated(_)));
    let witness = fair_trigger(&graph, &report, InfinitePathsOnly, &fairness);
    assert_eq!(witness.path.states[0], 1);

    let FairVerdict::Violated(witness) =
        check_fair_with_options(&graph, &atom(TRIGGER).not(), &fairness, opt).unwrap()
    else {
        panic!("the second initial state is a fair counterexample");
    };
    let word = replay_fair(&graph, &witness, InfinitePathsOnly, &fairness);
    assert!(graph.holds(&word[0], &TRIGGER));
}

#[test]
fn raw_shortest_trigger_can_be_confined_to_an_unfair_branch() {
    let graph = Graph {
        initial: &[0],
        labels: &[0, TRIGGER | J1, J1, J2, TRIGGER],
        edges: &[
            &[(WAIT, 4), (WAIT, 2)],
            &[(WAIT, 1)],
            &[(WAIT, 3)],
            &[(WAIT, 2)],
            &[(WAIT, 1)],
        ],
    };
    // The trigger branch visits J1 forever. The disjoint 2–3 cycle satisfies both assumptions.
    let fairness = [Justice(J1), Justice(J2)];
    let report = check_response_fair(&graph, TRIGGER, RESPONSE, &fairness).unwrap();
    trigger_without_continuation(&graph, report, FairVerdict::Holds, &[0, 4]);

    let fairness = [Justice(J1)];
    let report = check_response_fair(&graph, TRIGGER, RESPONSE, &fairness).unwrap();
    assert!(matches!(report.verdict, FairVerdict::Violated(_)));
    fair_trigger(&graph, &report, Stutter, &fairness);
}

#[test]
fn justice_assumptions_must_share_an_execution() {
    let graph = Graph {
        initial: &[0, 1],
        labels: &[J1, J2 | TRIGGER],
        edges: &[&[(WAIT, 0)], &[(WAIT, 1)]],
    };
    let fairness = [Justice(J1), Justice(J2)];
    let report = check_response_fair(&graph, TRIGGER, RESPONSE, &fairness).unwrap();
    trigger_without_continuation(&graph, report, FairVerdict::NoFairExecutions, &[1]);

    // Removing all triggers gives a different trigger result, even with the same empty fair set.
    let graph = Graph {
        labels: &[J1, J2],
        ..graph
    };
    for (fairness, verdict) in [
        (&fairness[..], FairVerdict::NoFairExecutions),
        (&[][..], FairVerdict::Holds),
    ] {
        let report = check_response_fair(&graph, TRIGGER, RESPONSE, fairness).unwrap();
        assert_eq!(report.verdict, verdict);
        assert_eq!(report.trigger, FairTrigger::Unreachable);
    }
}

#[test]
fn fair_trigger_search_can_pass_a_shorter_unfair_trigger() {
    let graph = Graph {
        initial: &[0, 1],
        labels: &[TRIGGER, 0, TRIGGER, RESPONSE | J1],
        edges: &[&[(WAIT, 0)], &[(WAIT, 2)], &[(TAKE, 3)], &[(WAIT, 3)]],
    };
    // The initial trigger at 0 has no fair continuation, but the later trigger at 2 does.
    let fairness = [Justice(J1)];
    let report = check_response_fair(&graph, TRIGGER, RESPONSE, &fairness).unwrap();
    assert_eq!(report.verdict, FairVerdict::Holds);
    let witness = fair_trigger(&graph, &report, Stutter, &fairness);
    assert_eq!(witness.path.states[0], 1);
    assert!(witness.path.states[..witness.loop_start].contains(&2));
    assert!(witness.path.states[witness.loop_start..]
        .iter()
        .all(|&state| state == 3));
}

#[test]
fn action_fairness_uses_all_real_edges_and_distinguishes_weak_and_strong() {
    let mut graph = Graph {
        initial: &[0],
        labels: &[TRIGGER, 0, RESPONSE],
        edges: &[&[(WAIT, 1), (TAKE, 2)], &[(WAIT, 0)], &[(WAIT, 2)]],
    };
    // TAKE is enabled intermittently on the wait cycle and is always disabled at state 2.
    for (fairness, violated) in [
        (Weak(TAKE), true),
        (Strong(TAKE), false),
        (Strong(OTHER), true),
    ] {
        let assumptions = [fairness];
        let report = check_response_fair_with_options(
            &graph,
            TRIGGER,
            RESPONSE,
            &assumptions,
            options(InfinitePathsOnly),
        )
        .unwrap();
        assert_eq!(matches!(report.verdict, FairVerdict::Violated(_)), violated);
        fair_trigger(&graph, &report, InfinitePathsOnly, &assumptions);
    }

    // TAKE now stays enabled on the wait cycle. Weak fairness requires an exit to the response.
    graph.edges = &[
        &[(WAIT, 1), (TAKE, 2)],
        &[(WAIT, 0), (TAKE, 2)],
        &[(WAIT, 2)],
    ];
    let assumptions = [Weak(TAKE)];
    let report = check_response_fair(&graph, TRIGGER, RESPONSE, &assumptions).unwrap();
    assert_eq!(report.verdict, FairVerdict::Holds);
    fair_trigger(&graph, &report, Stutter, &assumptions);
}

#[test]
fn empty_initial_states_are_an_error_under_both_policies() {
    let graph = Graph {
        initial: &[],
        labels: &[],
        edges: &[],
    };
    for terminal in [Stutter, InfinitePathsOnly] {
        let opt = options(terminal);
        assert_eq!(
            check_with_options(&graph, &Formula::truth(), opt.clone()),
            Err(CheckError::EmptyInitial)
        );
        assert_eq!(
            check_fair_with_options(&graph, &Formula::truth(), &[Justice(J1)], opt.clone()),
            Err(CheckError::EmptyInitial)
        );
        assert_eq!(
            check_response_fair_with_options(&graph, TRIGGER, RESPONSE, &[], opt),
            Err(CheckError::EmptyInitial)
        );
    }
}

#[test]
fn empty_assumptions_preserve_witnesses_and_errors_for_each_policy() {
    let graph = Graph {
        initial: &[0],
        labels: &[TRIGGER],
        edges: &[&[(WAIT, 0)]],
    };
    let property = response_property();
    for terminal in [Stutter, InfinitePathsOnly] {
        for limits in [
            Limits::default(),
            Limits {
                model_states: Some(0),
                ..Limits::default()
            },
            Limits {
                automaton_states: Some(0),
                ..Limits::default()
            },
            Limits {
                product_states: Some(0),
                ..Limits::default()
            },
            Limits {
                product_edges: Some(0),
                ..Limits::default()
            },
        ] {
            let opt = CheckOptions {
                terminal,
                limits: limits.clone(),
            };
            let ordinary = check_with_options(&graph, &property, opt.clone());
            let fair = check_fair_with_options(&graph, &property, &[], opt.clone());
            assert_eq!(fair, ordinary);
            if terminal == Stutter {
                let legacy = check_fair_with_limits(&graph, &property, &[], limits.clone());
                assert_eq!(fair, legacy);
                assert_eq!(
                    check_response_fair_with_options(&graph, TRIGGER, RESPONSE, &[], opt.clone()),
                    check_response_fair_with_limits(&graph, TRIGGER, RESPONSE, &[], limits)
                );
            }
            match fair {
                Ok(FairVerdict::Violated(witness)) => {
                    let report =
                        check_response_fair_with_options(&graph, TRIGGER, RESPONSE, &[], opt)
                            .unwrap();
                    assert_eq!(report.verdict, FairVerdict::Violated(witness));
                    fair_trigger(&graph, &report, terminal, &[]);
                }
                Err(error) => assert_eq!(
                    check_response_fair_with_options(&graph, TRIGGER, RESPONSE, &[], opt),
                    Err(error)
                ),
                other => panic!("the explicit trigger loop cannot respond: {other:?}"),
            }
        }
    }
}

#[test]
fn existence_search_has_its_own_limits() {
    let graph = Graph {
        initial: &[0],
        labels: &[J1],
        edges: &[&[(WAIT, 0)]],
    };
    let opt = |terminal, count| CheckOptions {
        terminal,
        limits: Limits {
            product_states: Some(count),
            ..Limits::default()
        },
    };
    let exhausted = Err(CheckError::LimitExceeded {
        resource: Resource::ProductStates,
        limit: 1,
    });

    // Truth has no violating product. Falsity needs two product states to find the real loop.
    assert_eq!(
        check_with_options(&graph, &Formula::truth(), opt(Stutter, 1)),
        Ok(FairVerdict::Holds)
    );
    assert_eq!(
        check_with_options(&graph, &Formula::truth(), opt(InfinitePathsOnly, 1)),
        exhausted
    );
    assert_eq!(
        check_fair_with_options(&graph, &Formula::truth(), &[Justice(J1)], opt(Stutter, 1)),
        exhausted
    );

    // The initial label rules out a violation in one product state. Existence needs two more.
    assert_eq!(
        check_with_options(&graph, &atom(J1), opt(InfinitePathsOnly, 2)),
        Ok(FairVerdict::Holds)
    );
    assert_eq!(
        check_fair_with_options(&graph, &atom(J1), &[Justice(J1)], opt(Stutter, 2)),
        Ok(FairVerdict::Holds)
    );
}

#[test]
fn fair_trigger_search_applies_its_own_limits_and_propagates_errors() {
    let graph = Graph {
        initial: &[0],
        labels: &[TRIGGER | RESPONSE],
        edges: &[&[(WAIT, 0)]],
    };
    let limits = |count| Limits {
        model_states: Some(1),
        product_edges: Some(count),
        ..Limits::default()
    };
    // A simultaneous response blocks the violating branch after the unguarded postponement edges.
    assert_eq!(
        check_fair_with_limits(&graph, &response_property(), &[], limits(2)),
        Ok(FairVerdict::Holds)
    );
    let exhausted = CheckError::LimitExceeded {
        resource: Resource::ProductEdges,
        limit: 2,
    };
    // Finding a trigger on an execution additionally follows the matching branch into a loop.
    assert_eq!(
        check_with_limits(&graph, &atom(TRIGGER).not().globally(), limits(2)),
        Err(exhausted.clone())
    );
    assert_eq!(
        check_response_fair_with_limits(&graph, TRIGGER, RESPONSE, &[], limits(2)),
        Err(exhausted)
    );

    let report =
        check_response_fair_with_limits(&graph, TRIGGER, RESPONSE, &[], limits(4)).unwrap();
    assert_eq!(report.verdict, FairVerdict::Holds);
    fair_trigger(&graph, &report, Stutter, &[]);
}

#[test]
fn ordinary_options_accept_clone_only_actions() {
    #[derive(Clone)]
    struct Action;

    struct RealLoop;

    impl Model for RealLoop {
        type State = ();
        type Action = Action;
        type Atom = ();

        fn initial(&self) -> Vec<()> {
            vec![()]
        }

        fn successors(&self, (): &()) -> Vec<(Action, ())> {
            vec![(Action, ())]
        }

        fn holds(&self, (): &(), (): &()) -> bool {
            true
        }
    }

    // The real loop supplies an infinite word on which false is false at time zero.
    let Ok(FairVerdict::Violated(witness)) =
        check_with_options(&RealLoop, &Formula::falsity(), options(InfinitePathsOnly))
    else {
        panic!("false has a counterexample on the real loop");
    };
    assert!(witness.loop_start < witness.path.steps.len());
    assert_eq!(witness.path.states.len(), witness.path.steps.len() + 1);
    assert!(witness
        .path
        .steps
        .iter()
        .all(|step| matches!(step, Step::Action(Action))));
}
