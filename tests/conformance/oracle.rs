//! Direct semantics over a finite prefix and a nonempty period.
use tokimori::{atom, Formula};

#[derive(Debug)]
pub enum Expr<A> {
    Truth,
    Falsity,
    Atom(A),
    Not(Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Implies(Box<Self>, Box<Self>),
    Next(Box<Self>),
    Eventually(Box<Self>),
    Globally(Box<Self>),
    Until(Box<Self>, Box<Self>),
    WeakUntil(Box<Self>, Box<Self>),
    Release(Box<Self>, Box<Self>),
}

pub fn public_formula<A: Clone>(expr: &Expr<A>) -> Formula<A> {
    use Expr::*;
    match expr {
        Truth => Formula::truth(),
        Falsity => Formula::falsity(),
        Atom(a) => atom(a.clone()),
        Not(a) => public_formula(a).not(),
        And(a, b) => public_formula(a).and(public_formula(b)),
        Or(a, b) => public_formula(a).or(public_formula(b)),
        Implies(a, b) => public_formula(a).implies(public_formula(b)),
        Next(a) => public_formula(a).next(),
        Eventually(a) => public_formula(a).eventually(),
        Globally(a) => public_formula(a).globally(),
        Until(a, b) => public_formula(a).until(public_formula(b)),
        WeakUntil(a, b) => public_formula(a).weak_until(public_formula(b)),
        Release(a, b) => public_formula(a).release(public_formula(b)),
    }
}

fn fixed_point(next: &[usize], initial: bool, update: impl Fn(usize, bool) -> bool) -> Vec<bool> {
    let mut current = vec![initial; next.len()];
    loop {
        let after: Vec<_> = next
            .iter()
            .enumerate()
            .map(|(i, &j)| update(i, current[j]))
            .collect();
        if current == after {
            return current;
        }
        current = after;
    }
}

fn values<A>(expr: &Expr<A>, next: &[usize], holds: &impl Fn(usize, &A) -> bool) -> Vec<bool> {
    use Expr::*;
    let eval = |sub: &Expr<A>| values(sub, next, holds);
    match expr {
        Truth => vec![true; next.len()],
        Falsity => vec![false; next.len()],
        Atom(a) => (0..next.len()).map(|i| holds(i, a)).collect(),
        Not(a) => eval(a).into_iter().map(|value| !value).collect(),
        And(a, b) | Or(a, b) | Implies(a, b) => {
            let combine: fn(bool, bool) -> bool = match expr {
                And(..) => |a, b| a && b,
                Or(..) => |a, b| a || b,
                _ => |a, b| !a || b,
            };
            eval(a)
                .into_iter()
                .zip(eval(b))
                .map(|(a, b)| combine(a, b))
                .collect()
        }
        Next(a) => {
            let current = eval(a);
            next.iter().map(|&i| current[i]).collect()
        }
        Eventually(a) => {
            let current = eval(a);
            fixed_point(next, false, |i, future| current[i] || future)
        }
        Globally(a) => {
            let current = eval(a);
            fixed_point(next, true, |i, future| current[i] && future)
        }
        Until(a, b) => {
            let (left, right) = (eval(a), eval(b));
            fixed_point(next, false, |i, future| right[i] || (left[i] && future))
        }
        WeakUntil(a, b) => {
            let (left, right) = (eval(a), eval(b));
            fixed_point(next, true, |i, future| right[i] || (left[i] && future))
        }
        Release(a, b) => {
            let (left, right) = (eval(a), eval(b));
            fixed_point(next, true, |i, future| right[i] && (left[i] || future))
        }
    }
}

pub fn at_start<S, A>(
    expr: &Expr<A>,
    word: &[S],
    loop_start: usize,
    holds: impl Fn(&S, &A) -> bool,
) -> bool {
    assert!(loop_start < word.len());
    let next: Vec<_> = (1..word.len()).chain([loop_start]).collect();
    values(expr, &next, &|i, atom| holds(&word[i], atom))[0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Letter {
    P,
    Q,
}

pub const P: u8 = 1;
pub const Q: u8 = 2;

pub fn letter_holds(label: &u8, letter: &Letter) -> bool {
    label
        & match letter {
            Letter::P => P,
            Letter::Q => Q,
        }
        != 0
}

#[derive(Debug)]
pub struct Word {
    pub labels: Vec<u8>,
    pub loop_start: usize,
}

pub fn words() -> Vec<Word> {
    let mut words = Vec::new();
    for n in 1..=3 {
        for assignment in 0..4_u8.pow(n) {
            let labels: Vec<_> = (0..n).map(|i| (assignment >> (2 * i)) & 3).collect();
            for loop_start in 0..labels.len() {
                words.push(Word {
                    labels: labels.clone(),
                    loop_start,
                });
            }
        }
    }
    words
}

pub fn formulas() -> [(&'static str, Expr<Letter>, usize); 10] {
    use Expr::*;
    let p = || Atom(Letter::P).into();
    let q = || Atom(Letter::Q).into();
    [
        ("X p", Next(p()), 114),
        ("F p", Eventually(p()), 34),
        ("G p", Globally(p()), 194),
        ("p U q", Until(p(), q()), 80),
        ("p W q", WeakUntil(p(), q()), 74),
        ("¬(p W q)", Not(WeakUntil(p(), q()).into()), 154),
        ("p R q", Release(p(), q()), 148),
        ("G F p", Globally(Eventually(p()).into()), 70),
        ("F G p", Eventually(Globally(p()).into()), 158),
        (
            "G(p → F q)",
            Globally(Implies(p(), Eventually(q()).into()).into()),
            50,
        ),
    ]
}

#[test]
fn formula_census_matches_the_design() {
    let words = words();
    assert_eq!(
        (1..=3)
            .map(|n| words.iter().filter(|w| w.labels.len() == n).count())
            .collect::<Vec<_>>(),
        [4, 32, 192]
    );
    for (name, expr, expected_false) in formulas() {
        let actual_false = words
            .iter()
            .filter(|word| !at_start(&expr, &word.labels, word.loop_start, letter_holds))
            .count();
        assert_eq!(actual_false, expected_false, "{name}");
    }
}

#[test]
fn known_words_check_time_and_fixpoint_semantics() {
    use Expr::*;
    let p = || Atom(Letter::P).into();
    let q = || Atom(Letter::Q).into();
    for (labels, loop_start, expr, expected) in [
        (&[P, 0, P][..], 2, Atom(Letter::P), true),
        (&[P, 0, P], 2, Next(p()), false),
        (&[P, 0], 0, Next(Next(p()).into()), true),
        (&[0, P], 1, Next(Next(p()).into()), true),
        (&[P], 0, Until(p(), q()), false),
        (&[P], 0, WeakUntil(p(), q()), true),
        (&[Q], 0, Release(p(), q()), true),
        (&[P, Q], 1, Release(p(), q()), false),
        (&[P | Q, 0], 1, Release(p(), q()), true),
        (
            &[P | Q, 0],
            1,
            Globally(Implies(p(), Eventually(q()).into()).into()),
            true,
        ),
    ] {
        assert_eq!(
            at_start(&expr, labels, loop_start, letter_holds),
            expected,
            "{expr:?} at {labels:?} looping to {loop_start}"
        );
    }
}

#[test]
fn the_verdict_comparison_detects_wrong_individual_answers() {
    use super::{verify_verdict, Graph};
    use tokimori::{Lasso, Path, Step, Verdict};

    let graph = Graph::cycle(&[0], 0);
    let p = Expr::Atom(Letter::P);
    let witness = Verdict::Violated(Lasso {
        path: Path {
            states: vec![0, 0],
            steps: vec![Step::Action(0)],
        },
        loop_start: 0,
    });
    assert_eq!(verify_verdict(&graph, &p, false, &witness), Ok(()));
    assert_eq!(
        verify_verdict(&graph, &p, false, &Verdict::Holds),
        Err("expected a violation, got Holds".into())
    );
    assert_eq!(
        verify_verdict(&graph, &Expr::Truth, true, &witness),
        Err("replayed counterexample satisfies the original property".into())
    );
}

#[test]
fn witness_replay_rejects_corruption_including_the_closing_action() {
    use super::{verify_verdict, Graph};
    use tokimori::{Lasso, Path, Step, Verdict};

    let graph = Graph::new(&[0], &[0, 0], &[&[(10, 1)], &[(11, 1)]]);
    let valid = Lasso {
        path: Path {
            states: vec![0, 1, 1],
            steps: vec![Step::Action(10), Step::Action(11)],
        },
        loop_start: 1,
    };
    let check = |lasso| verify_verdict(&graph, &Expr::Falsity, false, &Verdict::Violated(lasso));
    assert_eq!(check(valid.clone()), Ok(()));

    let mut corrupted = valid.clone();
    corrupted.path.steps[1] = Step::Action(12);
    assert_eq!(check(corrupted), Err("invalid path step at index 1".into()));

    let mut corrupted = valid.clone();
    corrupted.path.steps[1] = Step::Stutter;
    assert_eq!(check(corrupted), Err("invalid path step at index 1".into()));

    let mut corrupted = valid.clone();
    corrupted.path.states[0] = 1;
    assert_eq!(
        check(corrupted),
        Err("path does not start in a model initial state".into())
    );

    let mut corrupted = valid.clone();
    corrupted.path.states.pop();
    assert_eq!(
        check(corrupted),
        Err("path must store the initial state and every destination".into())
    );
    assert_eq!(
        check(Lasso {
            loop_start: 0,
            ..valid.clone()
        }),
        Err("closing step does not return to the loop start".into())
    );
    assert_eq!(
        check(Lasso {
            loop_start: 2,
            ..valid
        }),
        Err("loop_start is outside the nonempty period".into())
    );
}
