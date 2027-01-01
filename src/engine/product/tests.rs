use super::super::automaton::State;
use super::{check, Automaton, ModelStates};
use crate::{atom, CheckError, Lasso, Limits, Model, Path, Resource, Step, Verdict};

struct Terminal;

impl Model for Terminal {
    type State = ();
    type Action = ();
    type Atom = u8;

    fn initial(&self) -> Vec<()> {
        vec![()]
    }

    fn successors(&self, _: &()) -> Vec<((), ())> {
        Vec::new()
    }

    fn holds(&self, _: &(), atom: &u8) -> bool {
        *atom == 1
    }
}

fn automaton(initial: &[usize], nodes: &[(bool, &[usize])]) -> Automaton<&'static u8> {
    Automaton {
        initial: initial.to_vec(),
        states: nodes
            .iter()
            .map(|&(accepting, successors)| State {
                guard: Vec::new(),
                accepting,
                successors: successors.to_vec(),
            })
            .collect(),
    }
}

fn run(ba: &Automaton<&u8>, limits: Limits) -> Result<Verdict<(), ()>, CheckError> {
    let mut states = ModelStates::from_initial(Terminal.initial(), limits.model_states)?;
    check(&Terminal, &mut states, ba, &limits)
}

#[test]
fn single_accepting_visit_and_nonaccepting_cycle_are_insufficient() {
    let ba = automaton(&[0], &[(true, &[1]), (false, &[1])]);
    assert_eq!(run(&ba, Limits::default()), Ok(Verdict::Holds));
}

#[test]
fn accepting_vertex_in_a_cycle_repeats_the_full_product_cycle() {
    let ba = automaton(&[0], &[(false, &[1]), (true, &[2]), (false, &[1])]);
    assert_eq!(
        run(&ba, Limits::default()),
        Ok(Verdict::Violated(Lasso {
            path: Path {
                states: vec![(); 4],
                steps: vec![Step::Stutter; 3]
            },
            loop_start: 1,
        }))
    );
}

#[test]
fn accepting_self_loop_requires_the_guard() {
    let mut ba = automaton(&[0], &[(true, &[0])]);
    ba.states[0].guard = vec![(&1, true), (&2, false)];
    assert_eq!(
        run(&ba, Limits::default()),
        Ok(Verdict::Violated(Lasso {
            path: Path {
                states: vec![(); 2],
                steps: vec![Step::Stutter]
            },
            loop_start: 0,
        }))
    );
    ba.states[0].guard.push((&2, true));
    assert_eq!(run(&ba, Limits::default()), Ok(Verdict::Holds));
}

#[test]
fn dead_end_and_empty_initial_automata_cannot_accept() {
    let dead_end = automaton(&[0], &[(true, &[])]);
    assert_eq!(run(&dead_end, Limits::default()), Ok(Verdict::Holds));
    let empty = automaton(&[], &[(true, &[0])]);
    assert_eq!(run(&empty, Limits::default()), Ok(Verdict::Holds));
}

#[test]
fn distinct_automaton_states_count_as_distinct_product_vertices() {
    let ba = automaton(&[0], &[(true, &[1]), (false, &[0])]);
    let limits = Limits {
        model_states: Some(1),
        product_states: Some(2),
        product_edges: Some(2),
        ..Limits::default()
    };
    let verdict = run(&ba, limits.clone());
    assert!(matches!(verdict, Ok(Verdict::Violated(_))));
    assert_eq!(
        run(
            &ba,
            Limits {
                product_states: Some(1),
                ..limits.clone()
            }
        ),
        Err(CheckError::LimitExceeded {
            resource: Resource::ProductStates,
            limit: 1
        })
    );
    assert_eq!(
        run(
            &ba,
            Limits {
                product_edges: Some(1),
                ..limits
            }
        ),
        Err(CheckError::LimitExceeded {
            resource: Resource::ProductEdges,
            limit: 1
        })
    );
}

#[test]
fn independent_until_obligations_advance_distinct_acceptance_sets() -> Result<(), CheckError> {
    let first = atom(1u8).eventually().globally();
    let second = atom(2u8).eventually().globally();
    let only_first_is_fulfilled = first.clone().and(second).not();
    let ba = Automaton::from_negated(&only_first_is_fulfilled, None)?;
    assert_eq!(run(&ba, Limits::default()), Ok(Verdict::Holds));

    let second = atom(2u8).not().eventually().globally();
    let both_are_fulfilled = first.and(second).not();
    let ba = Automaton::from_negated(&both_are_fulfilled, None)?;
    assert!(matches!(
        run(&ba, Limits::default()),
        Ok(Verdict::Violated(_))
    ));
    Ok(())
}

#[test]
fn automaton_state_limit_is_inclusive() {
    let formula = atom(1u8).next().not();
    // Three states consume the X obligation, its literal, and the empty obligation.
    let ba = Automaton::from_negated(&formula, Some(3));
    assert!(matches!(ba, Ok(ba) if ba.states.len() == 3));
    assert!(matches!(
        Automaton::from_negated(&formula, Some(2)),
        Err(CheckError::LimitExceeded {
            resource: Resource::AutomatonStates,
            limit: 2
        })
    ));
}
