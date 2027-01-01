use std::cell::RefCell;

use tokimori::{
    atom, check, check_response, check_response_with_limits, check_with_stats, find_state,
    find_state_with_stats, find_terminal, find_terminal_with_limits, CheckError, Formula, Lasso,
    Limits, Model, Path, ReplayError, Resource, SearchStats, Step, Verdict,
};

const P: u8 = 1;
const Q: u8 = 2;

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

fn finite_path(states: &[usize], actions: &[u8]) -> Path<usize, u8> {
    Path {
        states: states.to_vec(),
        steps: actions.iter().copied().map(Step::Action).collect(),
    }
}

fn independently_replay(graph: &Graph<'_>, path: &Path<usize, u8>) {
    assert_eq!(path.states.len(), path.steps.len() + 1);
    assert!(graph.initial.contains(&path.states[0]));
    for (states, step) in path.states.windows(2).zip(&path.steps) {
        let edges = graph.edges[states[0]];
        match step {
            Step::Action(action) => assert!(edges.contains(&(*action, states[1]))),
            Step::Stutter => {
                assert!(edges.is_empty());
                assert_eq!(states[0], states[1]);
            }
        }
    }
}

fn independently_replay_lasso(graph: &Graph<'_>, lasso: &Lasso<usize, u8>) {
    independently_replay(graph, &lasso.path);
    assert!(lasso.loop_start < lasso.path.steps.len());
    assert_eq!(
        lasso.path.states.last(),
        Some(&lasso.path.states[lasso.loop_start])
    );
}

#[test]
fn response_keeps_the_temporal_verdict_and_the_independent_trigger_path() {
    let response = atom(P).implies(atom(Q).eventually()).globally();
    for (graph, expected_holds, trigger) in [
        (
            Graph {
                initial: &[0],
                labels: &[0, P, Q],
                edges: &[&[(10, 1)], &[(11, 2)], &[]],
            },
            true,
            Some(finite_path(&[0, 1], &[10])),
        ),
        (
            Graph {
                initial: &[0],
                labels: &[0, P],
                edges: &[&[], &[]],
            },
            true,
            None,
        ),
        (
            Graph {
                initial: &[0],
                labels: &[0, P],
                edges: &[&[(10, 1)], &[(11, 1)]],
            },
            false,
            Some(finite_path(&[0, 1], &[10])),
        ),
        (
            Graph {
                initial: &[0, 1],
                labels: &[0, P | Q],
                edges: &[&[], &[]],
            },
            true,
            Some(finite_path(&[1], &[])),
        ),
        (
            Graph {
                initial: &[0, 1],
                labels: &[0, P],
                edges: &[&[], &[]],
            },
            false,
            Some(finite_path(&[1], &[])),
        ),
    ] {
        let report = check_response(&graph, P, Q).unwrap();
        assert_eq!(report.trigger_path, trigger);
        assert_eq!(report.trigger_path, find_state(&graph, P).unwrap());
        assert_eq!(report.verdict, check(&graph, &response).unwrap());
        assert_eq!(matches!(report.verdict, Verdict::Holds), expected_holds);

        if let Some(path) = &report.trigger_path {
            independently_replay(&graph, path);
            assert!(graph.holds(path.states.last().unwrap(), &P));
            assert_eq!(path.replay(&graph), Ok(()));
        }
        if let Verdict::Violated(lasso) = &report.verdict {
            independently_replay_lasso(&graph, lasso);
            assert!(lasso.path.states.iter().any(|s| graph.holds(s, &P)));
            assert!(lasso.path.states.iter().all(|s| !graph.holds(s, &Q)));
            assert_eq!(lasso.replay(&graph), Ok(()));
        }
    }
}

#[test]
fn response_applies_limits_per_search_and_propagates_errors() {
    let graph = Graph {
        initial: &[0],
        labels: &[P | Q],
        edges: &[&[]],
    };
    let report = check_response_with_limits(
        &graph,
        P,
        Q,
        Limits {
            model_states: Some(1),
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(report.verdict, Verdict::Holds);
    assert_eq!(report.trigger_path, Some(finite_path(&[0], &[])));

    assert_eq!(
        check_response_with_limits(
            &graph,
            P,
            Q,
            Limits {
                automaton_states: Some(0),
                ..Limits::default()
            }
        ),
        Err(CheckError::LimitExceeded {
            resource: Resource::AutomatonStates,
            limit: 0
        })
    );

    let mut empty = graph;
    empty.initial = &[];
    assert_eq!(check_response(&empty, P, Q), Err(CheckError::EmptyInitial));
}

#[test]
fn terminal_search_only_calls_the_policy_at_reachable_dead_ends() {
    // State 3 is reached along the first branch, but state 2 is a closer terminal.
    // State 4 has a real self-loop and state 5 is unreachable.
    let graph = Graph {
        initial: &[0],
        labels: &[0; 6],
        edges: &[
            &[(10, 1), (11, 2), (12, 4)],
            &[(13, 3)],
            &[],
            &[],
            &[(14, 4)],
            &[],
        ],
    };
    assert_eq!(
        find_terminal(&graph, |_| true).unwrap(),
        Some(finite_path(&[0, 2], &[11]))
    );

    let visited = RefCell::new(Vec::new());
    let path = find_terminal(&graph, |state| {
        visited.borrow_mut().push(*state);
        *state != 2
    })
    .unwrap()
    .expect("state 2 is allowed; state 3 is an unexpected terminal");
    assert_eq!(*visited.borrow(), [2, 3]);
    assert_eq!(path, finite_path(&[0, 1, 3], &[10, 13]));
    independently_replay(&graph, &path);
    assert_eq!(path.replay(&graph), Ok(()));
    assert_eq!(
        find_terminal(&graph, |state| matches!(state, 4 | 5)).unwrap(),
        None
    );
}

#[test]
fn terminal_search_handles_initial_stops_and_model_limits() {
    let graph = Graph {
        initial: &[0],
        labels: &[Q],
        edges: &[&[]],
    };
    let path = find_terminal(&graph, |_| true)
        .unwrap()
        .expect("initial terminal");
    assert_eq!(path, finite_path(&[0], &[]));
    assert_eq!(path.replay(&graph), Ok(()));
    assert_eq!(find_terminal(&graph, |_| false).unwrap(), None);
    let limits = Limits {
        model_states: Some(1),
        automaton_states: Some(0),
        product_states: Some(0),
        product_edges: Some(0),
    };
    assert_eq!(
        find_terminal_with_limits(&graph, |_| true, limits).unwrap(),
        Some(path)
    );
    assert_eq!(
        find_terminal_with_limits(
            &graph,
            |_| true,
            Limits {
                model_states: Some(0),
                ..Limits::default()
            }
        ),
        Err(CheckError::LimitExceeded {
            resource: Resource::ModelStates,
            limit: 0
        })
    );
    let empty = Graph {
        initial: &[],
        ..graph
    };
    assert_eq!(
        find_terminal(&empty, |_| true),
        Err(CheckError::EmptyInitial)
    );
}

#[test]
fn a_real_terminal_and_an_explicit_self_loop_are_different() {
    let graph = Graph {
        initial: &[0],
        labels: &[0, 0, Q],
        edges: &[&[(10, 1), (11, 2)], &[], &[(12, 2)]],
    };
    let totalized = Graph {
        edges: &[&[(10, 1), (11, 2)], &[(13, 1)], &[(12, 2)]],
        ..graph
    };
    for (model, terminal, closing_step) in [
        (graph, Some(finite_path(&[0, 1], &[10])), Step::Stutter),
        (totalized, None, Step::Action(13)),
    ] {
        assert_eq!(find_terminal(&model, |_| true).unwrap(), terminal);
        let Verdict::Violated(lasso) = check(&model, &atom(Q).eventually()).unwrap() else {
            panic!("the branch through state 1 never reaches Q");
        };
        independently_replay_lasso(&model, &lasso);
        assert_eq!(lasso.path.steps.last(), Some(&closing_step));
        assert_eq!(lasso.replay(&model), Ok(()));
    }
}

#[test]
fn replay_validates_length_initial_state_actions_destinations_and_stutters() {
    let graph = Graph {
        initial: &[0],
        labels: &[0, 0],
        edges: &[&[(10, 1)], &[]],
    };
    assert_eq!(finite_path(&[0], &[]).replay(&graph), Ok(()));
    let mut path = finite_path(&[0, 1], &[10]);
    path.states.push(1);
    path.steps.push(Step::Stutter);
    independently_replay(&graph, &path);
    assert_eq!(path.replay(&graph), Ok(()));

    assert_eq!(
        finite_path(&[], &[]).replay(&graph),
        Err(ReplayError::InvalidLength)
    );
    assert_eq!(
        finite_path(&[1], &[]).replay(&graph),
        Err(ReplayError::InvalidInitial)
    );
    assert_eq!(
        finite_path(&[0, 1], &[99]).replay(&graph),
        Err(ReplayError::InvalidStep { index: 0 })
    );
    assert_eq!(
        finite_path(&[0, 0], &[10]).replay(&graph),
        Err(ReplayError::InvalidStep { index: 0 })
    );

    let nonterminal = Path {
        states: vec![0, 0],
        steps: vec![Step::Stutter],
    };
    assert_eq!(
        nonterminal.replay(&graph),
        Err(ReplayError::InvalidStutter { index: 0 })
    );
    path.states[2] = 0;
    assert_eq!(
        path.replay(&graph),
        Err(ReplayError::InvalidStutter { index: 1 })
    );
}

#[test]
fn lasso_replay_checks_the_closing_action_before_loop_metadata() {
    let graph = Graph {
        initial: &[0],
        labels: &[0, 0],
        edges: &[&[(10, 1)], &[(11, 1)]],
    };
    let valid = Lasso {
        path: finite_path(&[0, 1, 1], &[10, 11]),
        loop_start: 1,
    };
    independently_replay_lasso(&graph, &valid);
    assert_eq!(valid.replay(&graph), Ok(()));

    let mut malformed = valid.clone();
    malformed.loop_start = 2;
    assert_eq!(
        malformed.replay(&graph),
        Err(ReplayError::InvalidLoopStart { index: 2 })
    );
    malformed.path.steps[1] = Step::Action(99);
    assert_eq!(
        malformed.replay(&graph),
        Err(ReplayError::InvalidStep { index: 1 })
    );

    let wrong_entry = Lasso {
        loop_start: 0,
        ..valid
    };
    assert_eq!(wrong_entry.replay(&graph), Err(ReplayError::LoopNotClosed));
    let empty_cycle = Lasso {
        path: finite_path(&[0], &[]),
        loop_start: 0,
    };
    assert_eq!(
        empty_cycle.replay(&graph),
        Err(ReplayError::InvalidLoopStart { index: 0 })
    );
}

#[test]
fn reachability_stats_count_parallel_actions_and_keep_partial_counts() {
    let graph = Graph {
        initial: &[0],
        labels: &[0, 0, P],
        edges: &[&[(10, 1), (11, 1), (12, 2)], &[(13, 0)], &[]],
    };
    let limits = Limits {
        model_states: Some(3),
        automaton_states: Some(0),
        product_states: Some(0),
        product_edges: Some(0),
    };
    let complete = find_state_with_stats(&graph, P, limits.clone());
    assert_eq!(complete.result, find_state(&graph, P));
    assert_eq!(complete.result, Ok(Some(finite_path(&[0, 2], &[12]))));
    // The root returns three successors. State 1 is visited before the match at state 2.
    assert_eq!(
        complete.stats,
        SearchStats {
            model_states: 3,
            model_transitions: 4,
            ..SearchStats::default()
        }
    );

    let stopped = find_state_with_stats(
        &graph,
        P,
        Limits {
            model_states: Some(2),
            ..limits
        },
    );
    assert_eq!(
        stopped.result,
        Err(CheckError::LimitExceeded {
            resource: Resource::ModelStates,
            limit: 2
        })
    );
    // The failed insertion of state 2 still follows a call that returned all three successors.
    assert_eq!(
        stopped.stats,
        SearchStats {
            model_states: 2,
            model_transitions: 3,
            ..SearchStats::default()
        }
    );
}

#[test]
fn temporal_stats_count_synthetic_edges_but_no_model_transition_at_a_terminal() {
    let graph = Graph {
        initial: &[0],
        labels: &[0],
        edges: &[&[]],
    };
    let property = Formula::falsity();
    let report = check_with_stats(&graph, &property, Limits::default());
    assert_eq!(report.result, check(&graph, &property));
    let Verdict::Violated(lasso) = report.result.unwrap() else {
        panic!("false must be violated");
    };
    independently_replay_lasso(&graph, &lasso);
    // The true and empty automaton nodes each pair with the same terminal state.
    assert_eq!(
        report.stats,
        SearchStats {
            model_states: 1,
            model_transitions: 0,
            automaton_states: 2,
            product_states: 2,
            product_edges: 2,
        }
    );
}

#[test]
fn temporal_stats_record_guard_pruning_and_repeated_expansion() {
    let graph = Graph {
        initial: &[0],
        labels: &[0, P, 0, 0],
        edges: &[&[(10, 1), (11, 2)], &[(12, 3)], &[(13, 2)], &[]],
    };
    let property = atom(P).next();
    let report = check_with_stats(&graph, &property, Limits::default());
    assert_eq!(report.result, check(&graph, &property));
    let Verdict::Violated(lasso) = report.result.unwrap() else {
        panic!("state 2 violates X P");
    };
    independently_replay_lasso(&graph, &lasso);
    assert_eq!(lasso.path.states[1], 2);
    // X !P, !P and the empty node form the automaton. State 1 fails its guard,
    // so state 3 stays undiscovered. State 2 expands at both !P and the empty node.
    assert_eq!(
        report.stats,
        SearchStats {
            model_states: 3,
            model_transitions: 4,
            automaton_states: 3,
            product_states: 4,
            product_edges: 4,
        }
    );
}

#[test]
fn temporal_stats_count_only_successful_insertions_at_limits() {
    let graph = Graph {
        initial: &[0],
        labels: &[0; 3],
        edges: &[&[(10, 1), (11, 1), (12, 2)], &[(13, 1)], &[]],
    };
    let property = Formula::falsity();
    let unlimited = check_with_stats(&graph, &property, Limits::default());
    assert_eq!(unlimited.result, check(&graph, &property));
    // Three root edges, one real self-loop and one terminal stutter.
    assert_eq!(
        unlimited.stats,
        SearchStats {
            model_states: 3,
            model_transitions: 4,
            automaton_states: 2,
            product_states: 3,
            product_edges: 5,
        }
    );
    for (limits, resource, limit, expected) in [
        (
            Limits {
                model_states: Some(2),
                ..Limits::default()
            },
            Resource::ModelStates,
            2,
            SearchStats {
                model_states: 2,
                model_transitions: 3,
                automaton_states: 2,
                product_states: 2,
                product_edges: 2,
            },
        ),
        (
            Limits {
                automaton_states: Some(1),
                ..Limits::default()
            },
            Resource::AutomatonStates,
            1,
            SearchStats {
                model_states: 1,
                automaton_states: 1,
                ..SearchStats::default()
            },
        ),
        (
            Limits {
                product_states: Some(1),
                ..Limits::default()
            },
            Resource::ProductStates,
            1,
            SearchStats {
                model_states: 2,
                model_transitions: 3,
                automaton_states: 2,
                product_states: 1,
                product_edges: 0,
            },
        ),
        (
            Limits {
                product_edges: Some(1),
                ..Limits::default()
            },
            Resource::ProductEdges,
            1,
            SearchStats {
                model_states: 2,
                model_transitions: 3,
                automaton_states: 2,
                product_states: 2,
                product_edges: 1,
            },
        ),
    ] {
        let report = check_with_stats(&graph, &property, limits.clone());
        assert_eq!(
            report.result,
            tokimori::check_with_limits(&graph, &property, limits)
        );
        assert_eq!(
            report.result,
            Err(CheckError::LimitExceeded { resource, limit })
        );
        assert_eq!(report.stats, expected);
    }
}

#[test]
fn failed_initial_registration_preserves_the_state_already_registered() {
    let graph = Graph {
        initial: &[0, 0, 1],
        labels: &[P, 0],
        edges: &[&[], &[]],
    };
    let limits = Limits {
        model_states: Some(1),
        ..Limits::default()
    };
    let expected = SearchStats {
        model_states: 1,
        ..SearchStats::default()
    };
    let error = CheckError::LimitExceeded {
        resource: Resource::ModelStates,
        limit: 1,
    };

    let reachability = find_state_with_stats(&graph, P, limits.clone());
    assert_eq!(reachability.result, Err(error.clone()));
    assert_eq!(reachability.stats, expected);

    let temporal = check_with_stats(&graph, &Formula::falsity(), limits);
    assert_eq!(temporal.result, Err(error));
    assert_eq!(temporal.stats, expected);
}

#[test]
fn search_and_diagnostics_accept_clone_only_actions() {
    #[derive(Clone)]
    struct Action;

    struct ModelWithCloneOnlyAction;

    impl Model for ModelWithCloneOnlyAction {
        type State = bool;
        type Action = Action;
        type Atom = bool;

        fn initial(&self) -> Vec<bool> {
            vec![false]
        }

        fn successors(&self, done: &bool) -> Vec<(Action, bool)> {
            if *done {
                vec![]
            } else {
                vec![(Action, true)]
            }
        }

        fn holds(&self, state: &bool, atom: &bool) -> bool {
            state == atom
        }
    }

    let model = ModelWithCloneOnlyAction;
    assert!(matches!(
        check(&model, &atom(true).eventually()),
        Ok(Verdict::Holds)
    ));
    assert!(matches!(find_state(&model, true), Ok(Some(_))));
    assert!(matches!(check_response(&model, false, true), Ok(report)
        if matches!(report.verdict, Verdict::Holds) && report.trigger_path.is_some()));
    assert!(matches!(find_terminal(&model, |done| *done), Ok(Some(_))));
    assert!(matches!(
        check_with_stats(&model, &atom(true).eventually(), Limits::default()).result,
        Ok(Verdict::Holds)
    ));
    assert!(matches!(
        find_state_with_stats(&model, true, Limits::default()).result,
        Ok(Some(_))
    ));
}
