use tokimori::{
    atom, check_fair, check_fair_with_limits, check_with_limits, CheckError, FairVerdict, Fairness,
    Formula, Lasso, Limits, Model, Path, Resource, Step, Verdict,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Atom {
    P,
    Q,
}

// Action equality is sufficient for fairness, including when the action has a payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Acquire(u8),
    Wait,
    Back,
    Hold,
}

use Action::{Back, Hold, Wait};
use Atom::{P, Q};
use Fairness::{Justice, Strong, Weak};

const TAKE: Action = Action::Acquire(0);
const OTHER_TAKE: Action = Action::Acquire(1);
type Assumption = Fairness<Atom, Action>;
type Witness = Lasso<usize, Action>;
type VerdictResult = Result<FairVerdict<usize, Action>, CheckError>;

#[derive(Debug)]
struct Graph<'a> {
    initial: &'a [usize],
    labels: &'a [&'a [Atom]],
    edges: &'a [&'a [(Action, usize)]],
}

impl Model for Graph<'_> {
    type State = usize;
    type Action = Action;
    type Atom = Atom;

    fn initial(&self) -> Vec<usize> {
        self.initial.to_vec()
    }

    fn successors(&self, state: &usize) -> Vec<(Action, usize)> {
        self.edges[*state].to_vec()
    }

    fn holds(&self, state: &usize, atom: &Atom) -> bool {
        self.labels[*state].contains(atom)
    }
}

#[derive(Clone, Copy, Debug)]
enum Property {
    True,
    False,
    Initially(Atom),
    Eventually(Atom),
    Recurs(Atom),
    NotBothRecur(Atom, Atom),
}

impl Property {
    fn formula(self) -> Formula<Atom> {
        let recurs = |a| atom(a).eventually().globally();
        match self {
            Self::True => Formula::truth(),
            Self::False => Formula::falsity(),
            Self::Initially(a) => atom(a),
            Self::Eventually(a) => atom(a).eventually(),
            Self::Recurs(a) => recurs(a),
            Self::NotBothRecur(a, b) => recurs(a).and(recurs(b)).not(),
        }
    }

    fn holds(self, model: &Graph<'_>, witness: &Witness) -> bool {
        // Exclude the duplicate closing state. Only the actual cycle repeats.
        let word = &witness.path.states[..witness.path.steps.len()];
        let recurs = |a| {
            word[witness.loop_start..]
                .iter()
                .any(|s| model.holds(s, &a))
        };
        match self {
            Self::True => true,
            Self::False => false,
            Self::Initially(a) => model.holds(&word[0], &a),
            Self::Eventually(a) => word.iter().any(|s| model.holds(s, &a)),
            Self::Recurs(a) => recurs(a),
            Self::NotBothRecur(a, b) => !(recurs(a) && recurs(b)),
        }
    }
}

fn cycle_is_fair(model: &Graph<'_>, witness: &Witness, assumptions: &[Assumption]) -> bool {
    let states = &witness.path.states[witness.loop_start..witness.path.steps.len()];
    let steps = &witness.path.steps[witness.loop_start..];
    let enabled = |state: &usize, action| model.edges[*state].iter().any(|(a, _)| *a == action);
    let taken = |action| steps.contains(&Step::Action(action));
    assumptions.iter().all(|assumption| match *assumption {
        Weak(a) => states.iter().any(|state| !enabled(state, a)) || taken(a),
        Strong(a) => states.iter().all(|state| !enabled(state, a)) || taken(a),
        Justice(p) => states.iter().any(|s| model.holds(s, &p)),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expected {
    Holds,
    Violated,
    NoFairExecutions,
}

use Expected::{Holds, NoFairExecutions, Violated};
use Property::{Eventually, False, Initially, NotBothRecur, Recurs, True};

fn verify(
    model: &Graph<'_>,
    property: Property,
    assumptions: &[Assumption],
    verdict: VerdictResult,
    expected: Expected,
) {
    let actual = match verdict {
        Ok(FairVerdict::Holds) => Holds,
        Ok(FairVerdict::NoFairExecutions) => NoFairExecutions,
        Ok(FairVerdict::Violated(witness)) => {
            witness
                .replay(model)
                .expect("replay through the closing step");
            assert!(
                cycle_is_fair(model, &witness, assumptions),
                "unfair witness for {assumptions:?} on {model:?}: {witness:?}"
            );
            assert!(
                !property.holds(model, &witness),
                "witness satisfies {property:?} on {model:?}: {witness:?}"
            );
            Violated
        }
        Err(error) => panic!("{property:?} with {assumptions:?} on {model:?}: {error:?}"),
    };
    assert_eq!(
        actual, expected,
        "{property:?} with {assumptions:?} on {model:?}"
    );
}

fn compare(model: &Graph<'_>, property: Property, assumptions: &[Assumption], expected: Expected) {
    verify(
        model,
        property,
        assumptions,
        check_fair(model, &property.formula(), assumptions),
        expected,
    );
}

#[test]
fn aligned_scheduler() {
    // Ready and busy alternate during starvation. Only ready enables acquire.
    let mut model = Graph {
        initial: &[0],
        labels: &[&[], &[], &[P], &[Q]],
        edges: &[&[(Wait, 1), (TAKE, 2)], &[(Back, 0)], &[(Hold, 2)], &[]],
    };
    compare(&model, Eventually(P), &[], Violated);
    compare(&model, Eventually(P), &[Weak(TAKE)], Violated);
    compare(&model, Eventually(P), &[Strong(TAKE)], Holds);
    compare(&model, Eventually(P), &[Justice(P)], Holds);
    compare(&model, Eventually(P), &[Justice(Q)], NoFairExecutions);

    // With acquire enabled at both waiting positions, even weak fairness excludes starvation.
    model.edges = &[
        &[(Wait, 1), (TAKE, 2)],
        &[(Back, 0), (TAKE, 2)],
        &[(Hold, 2)],
        &[],
    ];
    compare(&model, Eventually(P), &[Weak(TAKE)], Holds);
    compare(&model, Eventually(P), &[Strong(TAKE)], Holds);
}

#[test]
fn matching_action_ignores_the_destination_but_respects_the_payload() {
    let mut model = Graph {
        initial: &[0],
        labels: &[&[], &[P]],
        edges: &[&[(TAKE, 1), (TAKE, 0)], &[]],
    };
    // The acquire self-loop fulfills the assumption for the same action leading to P.
    compare(&model, Eventually(P), &[Weak(TAKE)], Violated);
    compare(&model, Eventually(P), &[Strong(TAKE)], Violated);

    // The other acquire has a different payload. The edge leaving the cycle still enables TAKE.
    model.edges = &[&[(OTHER_TAKE, 0), (TAKE, 1)], &[]];
    compare(&model, Eventually(P), &[Weak(TAKE)], Holds);
    compare(&model, Eventually(P), &[Strong(TAKE)], Holds);
}

#[test]
fn parallel_self_loops_can_both_be_required_in_one_cycle() {
    let model = Graph {
        initial: &[0],
        labels: &[&[P]],
        edges: &[&[(Wait, 0), (TAKE, 0), (OTHER_TAKE, 0)]],
    };
    // Repeating either acquire alone violates the other action assumption.
    let assumptions = [Weak(TAKE), Strong(OTHER_TAKE), Justice(P)];
    compare(&model, False, &assumptions, Violated);
}

#[test]
fn strong_fairness_keeps_a_subcycle_with_no_enabled_state() {
    let mut model = Graph {
        initial: &[0],
        labels: &[&[], &[], &[P]],
        edges: &[&[(Wait, 1), (TAKE, 2)], &[(Back, 0), (Hold, 1)], &[]],
    };
    // The 0–1 cycle enables TAKE without taking it. The loop at 1 satisfies strong fairness.
    compare(&model, Eventually(P), &[Strong(TAKE)], Violated);
    model.edges = &[&[(Wait, 1), (TAKE, 2)], &[(Back, 0)], &[]];
    compare(&model, Eventually(P), &[Strong(TAKE)], Holds);
}

#[test]
fn strong_fairness_can_exclude_successive_subcycles() {
    let model = Graph {
        initial: &[0],
        labels: &[&[], &[], &[P]],
        edges: &[&[(Wait, 1), (TAKE, 2)], &[(OTHER_TAKE, 0), (Hold, 1)], &[]],
    };
    // Avoiding the TAKE-enabled state leaves the loop at 1. Its OTHER_TAKE action returns to 0.
    compare(&model, Eventually(P), &[Strong(TAKE)], Violated);
    compare(
        &model,
        Eventually(P),
        &[Strong(TAKE), Strong(OTHER_TAKE)],
        Holds,
    );
}

#[test]
fn justice_must_hold_jointly_on_a_single_reachable_cycle() {
    let mut model = Graph {
        initial: &[0],
        labels: &[&[], &[P], &[Q]],
        edges: &[&[(Wait, 1), (Back, 2)], &[(Hold, 1)], &[(Hold, 2)]],
    };
    // Either trap can recur, but neither execution visits both labels infinitely often.
    compare(&model, False, &[Justice(P)], Violated);
    compare(&model, False, &[Justice(Q)], Violated);
    compare(&model, False, &[Justice(P), Justice(Q)], NoFairExecutions);

    // Once the traps are connected, alternating satisfies both justice and both nested recurrences.
    model.edges = &[
        &[(Wait, 1), (Back, 2)],
        &[(Hold, 1), (Wait, 2)],
        &[(Back, 1)],
    ];
    compare(
        &model,
        NotBothRecur(P, Q),
        &[Justice(P), Justice(Q)],
        Violated,
    );
    compare(&model, NotBothRecur(P, Q), &[Strong(Back)], Violated);
}

#[test]
fn finite_prefix_does_not_discharge_fairness() {
    let model = Graph {
        initial: &[0],
        labels: &[&[Q], &[], &[P]],
        edges: &[&[(TAKE, 1)], &[(Wait, 1), (TAKE, 2)], &[]],
    };
    // The initial TAKE and Q both occur once. Skipping the enabled TAKE at 1 forever is unfair.
    compare(&model, Eventually(P), &[Weak(TAKE)], Holds);
    compare(&model, Eventually(P), &[Strong(TAKE)], Holds);
    compare(&model, False, &[Justice(Q)], NoFairExecutions);
}

#[test]
fn terminal_stutter_preserves_labels_without_enabling_actions() {
    let model = Graph {
        initial: &[0],
        labels: &[&[Q]],
        edges: &[&[]],
    };
    // Q recurs even though the only step is the synthetic stutter.
    compare(
        &model,
        False,
        &[Weak(TAKE), Strong(TAKE), Justice(Q)],
        Violated,
    );
    compare(&model, Recurs(Q), &[Justice(Q)], Holds);
    compare(&model, True, &[Justice(P)], NoFairExecutions);
}

#[test]
fn checks_initial_labels_and_all_initial_states() {
    let mut model = Graph {
        initial: &[0],
        labels: &[&[P, Q], &[Q]],
        edges: &[&[(Wait, 1)], &[]],
    };
    // The terminal satisfies justice from either initial state. P holds at time zero only at 0.
    compare(&model, Initially(P), &[Justice(Q)], Holds);
    model.initial = &[0, 1];
    compare(&model, Initially(P), &[Justice(Q)], Violated);
    model.initial = &[];
    assert_eq!(
        check_fair(&model, &Formula::truth(), &[Justice(Q)]),
        Err(CheckError::EmptyInitial)
    );
}

#[test]
fn no_assumptions_preserve_ordinary_witness_and_errors() {
    let mut model = Graph {
        initial: &[0],
        labels: &[&[P], &[]],
        edges: &[&[(Wait, 1), (Hold, 0)], &[]],
    };
    for property in [True, False, Recurs(P)] {
        for limits in [
            Limits::default(),
            Limits {
                model_states: Some(1),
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
            let formula = property.formula();
            let expected =
                check_with_limits(&model, &formula, limits.clone()).map(|verdict| match verdict {
                    Verdict::Holds => FairVerdict::Holds,
                    Verdict::Violated(witness) => FairVerdict::Violated(witness),
                });
            let actual = check_fair_with_limits(&model, &formula, &[], limits);
            assert_eq!(actual, expected);
            if matches!(&actual, Ok(FairVerdict::Violated(_))) {
                verify(&model, property, &[], actual, Violated);
            }
        }
    }
    model.initial = &[];
    assert_eq!(
        check_fair(&model, &Formula::truth(), &[]),
        Err(CheckError::EmptyInitial)
    );
}

#[test]
fn limits_apply_independently_to_the_violation_and_existence_searches() {
    let model = Graph {
        initial: &[0],
        labels: &[&[Q]],
        edges: &[&[]],
    };
    let limit = |count| Limits {
        model_states: Some(1),
        product_states: Some(count),
        ..Limits::default()
    };
    let exhausted = Err(CheckError::LimitExceeded {
        resource: Resource::ProductStates,
        limit: 1,
    });
    // False needs two product states on a terminal. Here the initial violation search exhausts.
    assert_eq!(
        check_fair_with_limits(&model, &Formula::falsity(), &[Justice(Q)], limit(1)),
        exhausted
    );
    // True has no violating run. Its independent existence search still needs both product states.
    assert_eq!(
        check_fair_with_limits(&model, &Formula::truth(), &[Justice(Q)], limit(1)),
        exhausted
    );
    assert_eq!(
        check_fair_with_limits(&model, &Formula::truth(), &[Strong(TAKE)], limit(1)),
        Ok(FairVerdict::Holds)
    );
    // Initially(Q) checks one guard. Existence search takes two vertices and reuses neither budget.
    assert_eq!(
        check_fair_with_limits(&model, &atom(Q), &[Justice(Q)], limit(2)),
        Ok(FairVerdict::Holds)
    );
    assert_eq!(
        check_fair_with_limits(&model, &atom(Q), &[Justice(P)], limit(2)),
        Ok(FairVerdict::NoFairExecutions)
    );
    verify(
        &model,
        False,
        &[Justice(Q)],
        check_fair_with_limits(&model, &Formula::falsity(), &[Justice(Q)], limit(2)),
        Violated,
    );
}

fn extensions(model: &Graph<'_>, path: &Path<usize, Action>) -> Vec<Path<usize, Action>> {
    let state = *path.states.last().unwrap();
    let mut edges: Vec<_> = model.edges[state]
        .iter()
        .map(|&(action, to)| (Step::Action(action), to))
        .collect();
    if edges.is_empty() {
        edges.push((Step::Stutter, state));
    }
    edges
        .into_iter()
        .map(|(step, to)| {
            let mut next = path.clone();
            next.steps.push(step);
            next.states.push(to);
            next
        })
        .collect()
}

fn bounded_lassos(model: &Graph<'_>) -> Vec<Witness> {
    // Two states need at most one prefix edge. A period staying on one state needs one loop.
    // A period visiting both needs one edge each way and may need one extra self-loop to take
    // the sole fairness action. Other assumptions and GF P depend only on the visited states.
    let start = Path {
        states: vec![0],
        steps: vec![],
    };
    let mut prefixes = extensions(model, &start);
    prefixes.push(start);
    let mut lassos = Vec::new();
    for prefix in prefixes {
        let loop_start = prefix.steps.len();
        let entry = prefix.states[loop_start];
        let mut paths = vec![prefix];
        for _ in 0..3 {
            paths = paths
                .iter()
                .flat_map(|path| extensions(model, path))
                .collect();
            for path in &paths {
                if path.states.last() == Some(&entry) {
                    lassos.push(Lasso {
                        path: path.clone(),
                        loop_start,
                    });
                }
            }
        }
    }
    lassos
}

#[test]
fn tiny_graphs_match_bounded_closed_walks() {
    let alphabet = [(Wait, 0), (Wait, 1), (TAKE, 0), (TAKE, 1)];
    let assumptions: &[&[Assumption]] = &[
        &[Weak(TAKE)],
        &[Strong(TAKE)],
        &[Justice(Q)],
        &[Weak(TAKE), Justice(Q)],
        &[Strong(TAKE), Justice(Q)],
        &[Justice(P), Justice(Q)],
    ];
    // All subsets of the eight possible labeled edges, with Q at 0 and P at 1.
    for bits in 0..(1 << 8) {
        let outgoing = |state: usize| {
            alphabet
                .iter()
                .enumerate()
                .filter_map(|(i, &edge)| (bits & (1 << (4 * state + i)) != 0).then_some(edge))
                .collect::<Vec<_>>()
        };
        let model = Graph {
            initial: &[0],
            labels: &[&[Q], &[P]],
            edges: &[&outgoing(0), &outgoing(1)],
        };
        let lassos = bounded_lassos(&model);
        for &assumptions in assumptions {
            let property = Recurs(P);
            let mut expected = NoFairExecutions;
            for witness in lassos
                .iter()
                .filter(|w| cycle_is_fair(&model, w, assumptions))
            {
                expected = Holds;
                if !property.holds(&model, witness) {
                    expected = Violated;
                    break;
                }
            }
            compare(&model, property, assumptions, expected);
        }
    }
}
