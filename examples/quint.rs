//! Reads `examples/quint/delivery.qnt`, validates its mapping and checks the mapped properties.
//!
//! Run it with `cargo run --example quint --features quint`. No Quint installation is needed.
//! `tools/check_quint.py` compares the printed verdicts with Quint's model checkers.

use tokimori::mapping::{validate, Meaning, Property};
use tokimori::quint::read_inventory;
use tokimori::{
    atom, check_fair_with_options, find_state, CheckOptions, FairVerdict, Fairness, Formula, Lasso,
    Step,
};

#[path = "quint/review.rs"]
mod review;

use review::{
    Action, Atom, Delivery, DeliveryModel, SCOPE, SELECTION, SOURCE, STRONG, WEAK, WITHOUT_RESUME,
};

type Verdict = FairVerdict<Delivery, Action>;

fn check(formula: Formula<Atom>, fairness: &[Fairness<Atom, Action>]) -> Verdict {
    let options = CheckOptions {
        terminal: SCOPE.terminal,
        ..CheckOptions::default()
    };
    check_fair_with_options(&DeliveryModel, &formula, fairness, options).expect("finish the check")
}

/// Replays a witness on the model, then drives the implementation through its cycle twice.
fn replay(lasso: &Lasso<Delivery, Action>) {
    lasso.replay(&DeliveryModel).expect("replay the witness");
    let steps = &lasso.path.steps;
    let mut delivery = Delivery::new();
    for (index, step) in (0..steps.len())
        .chain(lasso.loop_start..steps.len())
        .map(|index| (index, &steps[index]))
    {
        let Step::Action(action) = step else {
            panic!("every state has a real step, so the checker adds none");
        };
        assert!(delivery.apply(*action), "{action:?} is enabled");
        assert_eq!(delivery, lasso.path.states[index + 1]);
    }
}

fn main() {
    let inventory =
        read_inventory(SOURCE, review::SPECIFICATION, &SELECTION).expect("read the source");
    validate(&inventory, &review::mapping()).expect("validate the reviewed mapping");
    println!(
        "mapping: {} declarations of {} are bound",
        inventory.declarations.len(),
        SOURCE.file
    );

    for declaration in &inventory.declarations {
        let Meaning::Property { property, .. } = &declaration.meaning else {
            continue;
        };
        let id = declaration.id;
        if let Property::Reachable(_) = property {
            let path = find_state(&DeliveryModel, Atom::Retrying)
                .expect("finish the search")
                .expect("a retry is reachable");
            path.replay(&DeliveryModel).expect("replay the path");
            println!("verdict: {id} reachable");
            continue;
        }
        let verdict = match id {
            "loggedInRange" => check(atom(Atom::LoggedInRange).globally(), &[]),
            "neverRetried" => check(atom(Atom::NeverRetried).globally(), &[]),
            "deliveredWhenStrong" => check(atom(Atom::Delivered).eventually(), STRONG),
            "deliveredWhenWeak" => check(atom(Atom::Delivered).eventually(), WEAK),
            "pendingIsDelivered" => check(
                atom(Atom::Pending)
                    .implies(atom(Atom::Delivered).eventually())
                    .globally(),
                STRONG,
            ),
            "staysDelivered" => check(atom(Atom::Delivered).eventually().globally(), STRONG),
            "deliveredWithoutResume" => check(atom(Atom::Delivered).eventually(), WITHOUT_RESUME),
            _ => panic!("{id} has no test"),
        };
        match verdict {
            FairVerdict::Holds => println!("verdict: {id} holds"),
            FairVerdict::Violated(lasso) => {
                replay(&lasso);
                let actions = &lasso.path.steps[lasso.loop_start..];
                println!("verdict: {id} violated");
                println!("replayed: {id} repeats {actions:?}");
            }
            FairVerdict::NoFairExecutions => println!("verdict: {id} has no fair execution"),
        }
    }
}
