use tokimori::{
    atom, check_minimized, check_minimized_with_options, CheckError, CheckOptions, FairVerdict,
    Formula, Lasso, Limits, Model, Path, ReplayError, Resource, Step, TerminalSemantics, Verdict,
};

struct Graph<'a> {
    initial: &'a [usize],
    edges: &'a [Vec<(u8, usize)>],
}

impl Model for Graph<'_> {
    type State = usize;
    type Action = u8;
    type Atom = usize;

    fn initial(&self) -> Vec<usize> {
        self.initial.to_vec()
    }

    fn successors(&self, state: &usize) -> Vec<(u8, usize)> {
        self.edges[*state].clone()
    }

    fn holds(&self, state: &usize, atom: &usize) -> bool {
        state == atom
    }
}

fn only_violation(verdict: Verdict<usize, u8>, graph: &Graph<'_>) -> Lasso<usize, u8> {
    let Verdict::Violated(witness) = verdict else {
        panic!("expected violation, got {verdict:?}");
    };
    assert_eq!(witness.replay(graph), Ok(()));
    witness
}

#[test]
fn minimum_cost_combines_prefix_and_cycle_and_preserves_parallel_edges() {
    let graph = Graph {
        initial: &[0],
        edges: &[
            vec![(10, 1), (11, 1), (10, 4)],
            vec![(12, 2), (13, 3)],
            vec![(14, 0)],
            vec![(15, 3), (16, 3)],
            vec![(17, 4)],
        ],
    };

    // The 0-1-2 cycle costs four edges with the transient BA root. Taking the edge
    // to 4's self-loop costs two edges, and reaching 3's self-loop costs three.
    let property = Formula::falsity();
    let witness = only_violation(check_minimized(&graph, &property).unwrap(), &graph);
    assert_eq!(witness.loop_start, 1);
    assert_eq!(witness.path.states, [0, 4, 4]);
    assert_eq!(witness.path.steps, [Step::Action(10), Step::Action(17)]);

    let graph = Graph {
        initial: graph.initial,
        edges: &[
            vec![(10, 1), (11, 1)],
            vec![(12, 2), (13, 3)],
            vec![(14, 0)],
            vec![(15, 3), (16, 3)],
        ],
    };
    let witness = only_violation(check_minimized(&graph, &property).unwrap(), &graph);
    assert_eq!(witness.loop_start, 2);
    assert_eq!(witness.path.states, [0, 1, 3, 3]);
    assert!(matches!(witness.path.steps[0], Step::Action(10 | 11)));
    assert_eq!(witness.path.steps[1], Step::Action(13));
    assert!(matches!(witness.path.steps[2], Step::Action(15 | 16)));
}

#[test]
fn minimum_cycle_can_start_at_a_nonaccepting_product_vertex() {
    let graph = Graph {
        initial: &[0],
        edges: &[vec![(10, 1)], vec![(11, 0)]],
    };
    // The negated property is G F p. At state 0, F p must be postponed. At state 1,
    // the BA can fulfill F p and visit acceptance, then return to the initial
    // postponing vertex. Starting at an accepting vertex would add a prefix step.
    let property = atom(1).eventually().globally().not();
    let witness = only_violation(check_minimized(&graph, &property).unwrap(), &graph);
    assert_eq!(witness.loop_start, 0);
    assert_eq!(witness.path.states, [0, 1, 0]);
    assert_eq!(witness.path.steps, [Step::Action(10), Step::Action(11)]);
}

#[test]
fn terminal_policies_and_multiple_initial_states_select_eligible_witnesses() {
    let graph = Graph {
        initial: &[0, 1],
        edges: &[vec![], vec![(10, 2)], vec![(11, 1)]],
    };
    let property = Formula::falsity();
    let stutter = only_violation(check_minimized(&graph, &property).unwrap(), &graph);
    assert_eq!(stutter.loop_start, 1);
    assert_eq!(stutter.path.states, [0, 0, 0]);
    assert_eq!(stutter.path.steps, [Step::Stutter, Step::Stutter]);
    assert_eq!(
        check_minimized_with_options(&graph, &property, CheckOptions::default()),
        Ok(FairVerdict::Violated(stutter))
    );

    let options = CheckOptions {
        terminal: TerminalSemantics::InfinitePathsOnly,
        ..CheckOptions::default()
    };
    let FairVerdict::Violated(real) =
        check_minimized_with_options(&graph, &property, options.clone()).unwrap()
    else {
        panic!("the real cycle is a violation");
    };
    assert_eq!(real.replay(&graph), Ok(()));
    assert_eq!(real.loop_start, 1);
    assert_eq!(real.path.states, [1, 2, 1, 2]);
    assert_eq!(
        real.path.steps,
        [Step::Action(10), Step::Action(11), Step::Action(10)]
    );
    assert_eq!(
        check_minimized_with_options(&graph, &Formula::truth(), options.clone()),
        Ok(FairVerdict::Holds)
    );
    let terminal = Graph {
        initial: &[0],
        edges: &[vec![]],
    };
    for property in [Formula::truth(), Formula::falsity()] {
        assert_eq!(
            check_minimized_with_options(&terminal, &property, options.clone()),
            Ok(FairVerdict::NoFairExecutions)
        );
    }
}

#[test]
fn minimized_search_keeps_resource_limits_and_fresh_existence_budgets() {
    let graph = Graph {
        initial: &[0],
        edges: &[vec![(10, 0)]],
    };
    let options = CheckOptions {
        terminal: TerminalSemantics::InfinitePathsOnly,
        limits: Limits {
            model_states: Some(1),
            automaton_states: Some(2),
            product_states: Some(2),
            product_edges: Some(2),
        },
    };
    assert_eq!(
        check_minimized_with_options(&graph, &Formula::truth(), options.clone()),
        Ok(FairVerdict::Holds)
    );
    for (limits, resource, limit) in [
        (
            Limits {
                model_states: Some(0),
                ..options.limits.clone()
            },
            Resource::ModelStates,
            0,
        ),
        (
            Limits {
                automaton_states: Some(1),
                ..options.limits.clone()
            },
            Resource::AutomatonStates,
            1,
        ),
        (
            Limits {
                product_states: Some(1),
                ..options.limits.clone()
            },
            Resource::ProductStates,
            1,
        ),
        (
            Limits {
                product_edges: Some(1),
                ..options.limits.clone()
            },
            Resource::ProductEdges,
            1,
        ),
    ] {
        assert_eq!(
            check_minimized_with_options(
                &graph,
                &Formula::truth(),
                CheckOptions {
                    limits,
                    ..options.clone()
                },
            ),
            Err(CheckError::LimitExceeded { resource, limit })
        );
    }
    let empty = Graph {
        initial: &[],
        edges: &[],
    };
    assert_eq!(
        check_minimized(&empty, &Formula::falsity()),
        Err(CheckError::EmptyInitial)
    );
}

fn exact_length_walk_closes(
    edges: &[Vec<(u8, usize)>],
    walk: &mut Vec<usize>,
    left: usize,
) -> bool {
    let current = *walk.last().unwrap();
    if left == 0 {
        return walk[1..walk.len() - 1].contains(&current);
    }
    // Default terminal policy repeats the terminal state.
    if edges[current].is_empty() {
        walk.push(current);
        let closes = exact_length_walk_closes(edges, walk, left - 1);
        walk.pop();
        return closes;
    }
    for &(_, target) in &edges[current] {
        walk.push(target);
        let closes = exact_length_walk_closes(edges, walk, left - 1);
        walk.pop();
        if closes {
            return true;
        }
    }
    false
}

#[test]
fn minimized_length_matches_walk_enumeration_on_all_three_state_graphs() {
    // Under falsity, the first transition leaves the transient BA root and all later
    // positions have the same accepting BA state. A product cycle can close on any
    // state seen after the first transition. Four edges suffice by the pigeonhole
    // principle, since terminal stutters make every walk extendible.
    const N: usize = 3;
    for mask in 0..1 << (N * N) {
        let edges: Vec<Vec<_>> = (0..N)
            .map(|source| {
                (0..N)
                    .filter(|&target| mask & (1 << (source * N + target)) != 0)
                    .map(|target| (target as u8, target))
                    .collect()
            })
            .collect();
        let graph = Graph {
            initial: &[0],
            edges: &edges,
        };
        let expected = (2..=N + 1)
            .find(|&length| exact_length_walk_closes(&edges, &mut vec![0], length))
            .unwrap();
        let witness = only_violation(
            check_minimized(&graph, &Formula::falsity()).unwrap(),
            &graph,
        );
        assert!(witness.loop_start >= 1, "graph {mask:#011b}");
        assert_eq!(witness.path.steps.len(), expected, "graph {mask:#011b}");
    }
}

fn lasso(states: &[usize], steps: &[Step<u8>], loop_start: usize) -> Lasso<usize, u8> {
    Lasso {
        path: Path {
            states: states.to_vec(),
            steps: steps.to_vec(),
        },
        loop_start,
    }
}

#[test]
fn compact_moves_the_entry_backward_and_rotates_the_primitive_cycle() {
    use Step::Action;

    let graph = Graph {
        initial: &[0],
        edges: &[vec![(10, 1)], vec![(11, 2)], vec![(12, 1)]],
    };
    let original = lasso(
        &[0, 1, 2, 1, 2, 1, 2],
        &[
            Action(10),
            Action(11),
            Action(12),
            Action(11),
            Action(12),
            Action(11),
        ],
        2,
    );
    let expected = lasso(&[0, 1, 2, 1], &[Action(10), Action(11), Action(12)], 1);
    let compacted = original.compact(&graph).unwrap();
    assert_eq!(compacted, expected);
    assert_eq!(compacted.replay(&graph), Ok(()));
    assert_eq!(compacted.compact(&graph), Ok(expected));
}

#[test]
fn compact_preserves_real_action_choices_and_terminal_stutters() {
    use Step::{Action, Stutter};

    let graph = Graph {
        initial: &[0, 1],
        edges: &[vec![(10, 0), (11, 0), (12, 0)], vec![]],
    };
    // This execution is fair under weak or strong fairness of actions 10 and 11.
    // The state is constant and the repeating choices must still include both actions.
    let fair = lasso(
        &[0, 0, 0, 0, 0, 0],
        &[Action(12), Action(10), Action(11), Action(10), Action(11)],
        1,
    );
    assert_eq!(
        fair.compact(&graph),
        Ok(lasso(
            &[0, 0, 0, 0],
            &[Action(12), Action(10), Action(11)],
            1
        ))
    );
    let terminal = lasso(&[1, 1, 1, 1], &[Stutter, Stutter, Stutter], 1);
    assert_eq!(terminal.compact(&graph), Ok(lasso(&[1, 1], &[Stutter], 0)));
}

#[test]
fn compact_replays_the_original_through_its_closing_step_first() {
    use Step::{Action, Stutter};

    let graph = Graph {
        initial: &[0],
        edges: &[vec![(10, 0), (11, 1)], vec![(12, 1)]],
    };
    for (input, error) in [
        (lasso(&[], &[], 0), ReplayError::InvalidLength),
        (
            lasso(&[1, 1], &[Action(12)], 0),
            ReplayError::InvalidInitial,
        ),
        (
            lasso(&[0, 0, 0], &[Action(10), Action(11)], 0),
            ReplayError::InvalidStep { index: 1 },
        ),
        (
            lasso(&[0, 0], &[Stutter], 0),
            ReplayError::InvalidStutter { index: 0 },
        ),
        (
            lasso(&[0, 0], &[Action(10)], 1),
            ReplayError::InvalidLoopStart { index: 1 },
        ),
        (lasso(&[0, 1], &[Action(11)], 0), ReplayError::LoopNotClosed),
    ] {
        assert_eq!(input.replay(&graph), Err(error.clone()));
        assert_eq!(input.compact(&graph), Err(error));
    }
}
