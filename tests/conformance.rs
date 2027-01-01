#[path = "conformance/delivery.rs"]
mod delivery;
#[path = "conformance/oracle.rs"]
mod oracle;

use oracle::{at_start, formulas, letter_holds, public_formula, words, Expr, Letter, Word, P, Q};
use std::fmt::Debug;
use tokimori::{
    check, check_with_limits, find_state, find_state_with_limits, CheckError, Lasso, Limits, Model,
    Path, Resource, Step, Verdict,
};

struct Graph {
    initial: Vec<usize>,
    labels: Vec<u8>,
    edges: Vec<Vec<(usize, usize)>>,
}

impl Graph {
    fn new(initial: &[usize], labels: &[u8], edges: &[&[(usize, usize)]]) -> Self {
        assert_eq!(labels.len(), edges.len());
        Self {
            initial: initial.to_vec(),
            labels: labels.to_vec(),
            edges: edges.iter().map(|row| row.to_vec()).collect(),
        }
    }

    fn cycle(labels: &[u8], loop_start: usize) -> Self {
        let edges = (1..labels.len())
            .chain([loop_start])
            .enumerate()
            .map(|(source, target)| vec![(source, target)])
            .collect();
        Self {
            initial: vec![0],
            labels: labels.to_vec(),
            edges,
        }
    }
}

impl Model for Graph {
    type State = usize;
    type Action = usize;
    type Atom = Letter;

    fn initial(&self) -> Vec<usize> {
        self.initial.clone()
    }

    fn successors(&self, state: &usize) -> Vec<(usize, usize)> {
        self.edges[*state].clone()
    }

    fn holds(&self, state: &usize, atom: &Letter) -> bool {
        letter_holds(&self.labels[*state], atom)
    }
}

fn replay_path<M: Model>(model: &M, path: &Path<M::State, M::Action>) -> Result<(), String>
where
    M::Action: PartialEq,
{
    if path.states.len() != path.steps.len() + 1 {
        return Err("path must store the initial state and every destination".into());
    }
    if !model.initial().contains(&path.states[0]) {
        return Err("path does not start in a model initial state".into());
    }
    for (i, (states, step)) in path.states.windows(2).zip(&path.steps).enumerate() {
        let outgoing = model.successors(&states[0]);
        let valid = match step {
            Step::Action(action) => outgoing
                .iter()
                .any(|(a, to)| a == action && to == &states[1]),
            Step::Stutter => outgoing.is_empty() && states[0] == states[1],
        };
        if !valid {
            return Err(format!("invalid path step at index {i}"));
        }
    }
    Ok(())
}

fn verify_verdict<M: Model>(
    model: &M,
    expr: &Expr<M::Atom>,
    expected_holds: bool,
    verdict: &Verdict<M::State, M::Action>,
) -> Result<(), String>
where
    M::Action: PartialEq,
{
    match verdict {
        Verdict::Holds if expected_holds => Ok(()),
        Verdict::Holds => Err("expected a violation, got Holds".into()),
        Verdict::Violated(Lasso { path, loop_start }) => {
            replay_path(model, path)?;
            if *loop_start >= path.steps.len() {
                return Err("loop_start is outside the nonempty period".into());
            }
            if path.states.last() != Some(&path.states[*loop_start]) {
                return Err("closing step does not return to the loop start".into());
            }
            // The final state duplicates the first letter of the next period.
            let word = &path.states[..path.steps.len()];
            if at_start(expr, word, *loop_start, |state, atom| {
                model.holds(state, atom)
            }) {
                return Err("replayed counterexample satisfies the original property".into());
            }
            if expected_holds {
                return Err("expected Holds, got a violation".into());
            }
            Ok(())
        }
    }
}

fn assert_check<M: Model>(model: &M, expr: &Expr<M::Atom>, expected: bool, context: &str)
where
    M::State: Debug,
    M::Action: Debug + PartialEq,
{
    let verdict =
        check(model, &public_formula(expr)).unwrap_or_else(|error| panic!("{context}: {error:?}"));
    if let Err(error) = verify_verdict(model, expr, expected, &verdict) {
        panic!("{context}: {error}; {verdict:?}");
    }
}

#[test]
fn every_documented_model_and_formula_matches_the_independent_oracle() {
    let formulas = formulas();
    for word in words() {
        let Word { labels, loop_start } = &word;
        let graph = Graph::cycle(labels, *loop_start);
        for (name, expr, _) in &formulas {
            let expected = at_start(expr, labels, *loop_start, letter_holds);
            assert_check(&graph, expr, expected, &format!("{name} on {word:?}"));
        }
    }
}

#[test]
fn all_branches_and_initial_states_but_only_reachable_ones() {
    let expr = Expr::Eventually(Expr::Atom(Letter::P).into());
    let mut graph = Graph::new(
        &[0],
        &[0, P, 0, 0],
        &[&[(10, 1), (11, 2)], &[(12, 1)], &[(13, 2)], &[(14, 3)]],
    );
    assert_check(&graph, &expr, false, "the second branch can avoid p");
    graph.edges[0].reverse();
    assert_check(
        &graph,
        &expr,
        false,
        "branch order does not affect the verdict",
    );
    graph.edges[0].remove(0);
    assert_check(
        &graph,
        &expr,
        true,
        "unreachable violating cycles do not count",
    );
    graph.initial.push(3);
    assert_check(&graph, &expr, false, "one bad initial state suffices");
    graph.initial.reverse();
    assert_check(
        &graph,
        &expr,
        false,
        "initial enumeration order does not affect the verdict",
    );
}

#[test]
fn initial_label_next_and_terminal_stutter() {
    use Expr::*;
    let p = || Atom(Letter::P).into();
    let graph = Graph::new(&[0], &[P, 0, P], &[&[(10, 1)], &[(11, 2)], &[]]);
    for (expr, expected) in [
        (Atom(Letter::P), true),
        (Next(p()), false),
        (Next(Next(p()).into()), true),
        (Next(Next(Next(p()).into()).into()), true),
        (Eventually(Globally(p()).into()), true),
        (Globally(p()), false),
    ] {
        assert_check(
            &graph,
            &expr,
            expected,
            &format!("{expr:?} on p, ∅, p then terminal"),
        );
    }
    let reaches_p = Graph::new(&[0], &[0, P], &[&[(10, 1)], &[]]);
    assert_check(
        &reaches_p,
        &Eventually(p()),
        true,
        "no stuttering before the enabled operation",
    );
}

#[test]
fn contradictions_and_empty_obligations_are_distinct() {
    use Expr::*;
    let p = || Atom(Letter::P).into();
    let graph = Graph::cycle(&[P], 0);
    assert_check(
        &graph,
        &Or(p(), Not(p()).into()),
        true,
        "a contradictory negation",
    );
    assert_check(
        &graph,
        &And(p(), Not(p()).into()),
        false,
        "a falsifiable property",
    );
    assert_check(
        &graph,
        &Not(Next(p()).into()),
        false,
        "the negation accepts after X p is discharged",
    );
    assert_check(
        &graph,
        &Next(Truth.into()),
        true,
        "true on every next state",
    );
}

#[test]
fn release_dual_and_same_instant_response() {
    use Expr::*;
    let p = || Atom(Letter::P).into();
    let q = || Atom(Letter::Q).into();
    let not_release = Not(Release(p(), q()).into());
    assert_check(
        &Graph::cycle(&[Q], 0),
        &not_release,
        false,
        "release may postpone forever",
    );
    assert_check(
        &Graph::cycle(&[P, Q], 1),
        &not_release,
        true,
        "release requires q also at time zero",
    );

    let graph = Graph::cycle(&[P | Q, 0], 1);
    let response = Globally(Implies(p(), Eventually(q()).into()).into());
    let later_response = Globally(Implies(p(), Next(Eventually(q()).into()).into()).into());
    assert_check(&graph, &response, true, "p and q co-occur once");
    assert_check(&graph, &later_response, false, "q never recurs after p");
}

#[test]
fn multiple_eventualities_must_each_be_fulfilled_repeatedly() {
    use Expr::*;
    let repeatedly = |letter| Globally(Eventually(Atom(letter).into()).into());
    let not_both = Not(And(repeatedly(Letter::P).into(), repeatedly(Letter::Q).into()).into());
    assert_check(
        &Graph::cycle(&[P, Q], 0),
        &not_both,
        false,
        "the loop alternates both obligations",
    );
    assert_check(
        &Graph::cycle(&[Q, P], 1),
        &not_both,
        true,
        "q occurs only before the loop",
    );
    assert_check(
        &Graph::cycle(&[P, Q], 1),
        &not_both,
        true,
        "p occurs only before the loop",
    );
}

#[test]
fn an_empty_initial_set_is_an_error() {
    let graph = Graph::new(&[], &[P], &[&[]]);
    assert_eq!(
        check(&graph, &public_formula(&Expr::Truth)),
        Err(CheckError::EmptyInitial)
    );
    assert_eq!(find_state(&graph, Letter::P), Err(CheckError::EmptyInitial));
}

#[test]
fn find_state_searches_breadth_first_from_every_initial_state() {
    let mut graph = Graph::new(
        &[0],
        &[0, 0, 0, 0, Q, Q, P],
        &[
            &[(10, 1), (11, 2)],
            &[(12, 3)],
            &[(13, 5)],
            &[(14, 4)],
            &[],
            &[(15, 0)],
            &[],
        ],
    );
    let shortest = find_state(&graph, Letter::Q)
        .unwrap()
        .expect("q is reachable");
    replay_path(&graph, &shortest).unwrap();
    assert_eq!(shortest.states, [0, 2, 5]);
    assert_eq!(find_state(&graph, Letter::P), Ok(None));

    graph.initial.push(5);
    let initial = find_state(&graph, Letter::Q)
        .unwrap()
        .expect("q is initial");
    assert_eq!(
        initial,
        Path {
            states: vec![5],
            steps: vec![]
        }
    );
}

#[test]
fn model_state_limit_is_inclusive_and_revisits_do_not_count() {
    let graph = Graph::new(&[0, 0], &[0, 0, P], &[&[(10, 1), (11, 1)], &[(12, 0)], &[]]);
    let exact = Limits {
        model_states: Some(2),
        ..Limits::default()
    };
    let too_small = Limits {
        model_states: Some(1),
        ..Limits::default()
    };
    let limit_error = CheckError::LimitExceeded {
        resource: Resource::ModelStates,
        limit: 1,
    };

    let unrelated_limits = Limits {
        automaton_states: Some(0),
        product_states: Some(0),
        product_edges: Some(0),
        ..exact.clone()
    };
    assert_eq!(
        find_state_with_limits(&graph, Letter::P, unrelated_limits),
        Ok(None)
    );
    assert_eq!(
        find_state_with_limits(&graph, Letter::P, too_small.clone()),
        Err(limit_error.clone())
    );

    let expr = Expr::Falsity;
    let formula = public_formula(&expr);
    let verdict = check_with_limits(&graph, &formula, exact).unwrap();
    verify_verdict(&graph, &expr, false, &verdict).unwrap();
    assert_eq!(
        check_with_limits(&graph, &formula, too_small),
        Err(limit_error)
    );
}

#[test]
fn each_search_resource_reports_its_own_zero_budget() {
    let graph = Graph::cycle(&[0], 0);
    let formula = public_formula(&Expr::Falsity);
    let default = Limits::default();
    assert_eq!(
        default,
        Limits {
            model_states: None,
            automaton_states: None,
            product_states: None,
            product_edges: None
        }
    );
    for (resource, limits) in [
        (
            Resource::ModelStates,
            Limits {
                model_states: Some(0),
                ..default.clone()
            },
        ),
        (
            Resource::AutomatonStates,
            Limits {
                automaton_states: Some(0),
                ..default.clone()
            },
        ),
        (
            Resource::ProductStates,
            Limits {
                product_states: Some(0),
                ..default.clone()
            },
        ),
        (
            Resource::ProductEdges,
            Limits {
                product_edges: Some(0),
                ..default.clone()
            },
        ),
    ] {
        assert_eq!(
            check_with_limits(&graph, &formula, limits),
            Err(CheckError::LimitExceeded { resource, limit: 0 })
        );
    }
}
