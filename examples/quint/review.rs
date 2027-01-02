//! The implementation, its model and the reviewed mapping for `delivery.qnt`.
//!
//! The example and the conformance tests share this file. The mapping was written from the Quint
//! source by hand and does not call the adapter.
#![allow(dead_code)]

use tokimori::mapping::*;
use tokimori::quint::Selection;
use tokimori::{Fairness, Lasso, Model, Step, TerminalSemantics};

pub const SPECIFICATION: &str = include_str!("delivery.qnt");
pub const SOURCE: Source<'static> = Source {
    file: "examples/quint/delivery.qnt",
    revision: "r1",
};
pub const SELECTION: Selection<'static> = Selection {
    module: "delivery",
    init: "init",
    step: "step",
    properties: &[
        "loggedInRange",
        "neverRetried",
        "retrying",
        "deliveredWhenStrong",
        "deliveredWhenWeak",
        "pendingIsDelivered",
        "staysDelivered",
        "deliveredWithoutResume",
    ],
    excluded: &["completesTest"],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Pending,
    Retrying,
    Delivered,
}

/// The implementation under test.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Delivery {
    pub phase: Phase,
    pub logged: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Complete,
    Retry,
    Resume,
    /// Quint lets every state repeat. This step stands for that and is no Quint branch.
    Idle,
}

impl Delivery {
    pub const MAX_LOGGED: u8 = 1;

    pub fn new() -> Self {
        Self {
            phase: Phase::Pending,
            logged: 0,
        }
    }

    /// Applies an action, or returns `false` and changes nothing if it is not enabled.
    pub fn apply(&mut self, action: Action) -> bool {
        match (action, self.phase) {
            (Action::Complete, Phase::Pending) => self.phase = Phase::Delivered,
            (Action::Retry, Phase::Pending) => {
                self.phase = Phase::Retrying;
                self.logged = Self::MAX_LOGGED.min(self.logged + 1);
            }
            (Action::Resume, Phase::Retrying) => self.phase = Phase::Pending,
            (Action::Idle, _) => {}
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Atom {
    Pending,
    Delivered,
    Retrying,
    LoggedInRange,
    NeverRetried,
}

/// Every action of the implementation, with `Idle` at every state.
pub struct DeliveryModel;

impl Model for DeliveryModel {
    type State = Delivery;
    type Action = Action;
    type Atom = Atom;

    fn initial(&self) -> Vec<Delivery> {
        vec![Delivery::new()]
    }

    fn successors(&self, state: &Delivery) -> Vec<(Action, Delivery)> {
        [
            Action::Complete,
            Action::Retry,
            Action::Resume,
            Action::Idle,
        ]
        .into_iter()
        .filter_map(|action| {
            let mut next = state.clone();
            next.apply(action).then_some((action, next))
        })
        .collect()
    }

    fn holds(&self, state: &Delivery, atom: &Atom) -> bool {
        match atom {
            Atom::Pending => state.phase == Phase::Pending,
            Atom::Delivered => state.phase == Phase::Delivered,
            Atom::Retrying => state.phase == Phase::Retrying,
            Atom::LoggedInRange => state.logged <= Delivery::MAX_LOGGED,
            Atom::NeverRetried => state.logged == 0,
        }
    }
}

/// Every state that the model reaches, in the order of a breadth-first search.
pub fn reachable() -> Vec<Delivery> {
    let mut states = DeliveryModel.initial();
    let mut next = 0;
    while let Some(state) = states.get(next).cloned() {
        for (_, target) in DeliveryModel.successors(&state) {
            if !states.contains(&target) {
                states.push(target);
            }
        }
        next += 1;
    }
    states
}

/// The atom for a source predicate, as in the mapping.
fn atom_of(predicate: &str) -> Atom {
    match predicate {
        "pending" => Atom::Pending,
        "delivered" => Atom::Delivered,
        "retrying" => Atom::Retrying,
        "loggedInRange" => Atom::LoggedInRange,
        "neverRetried" => Atom::NeverRetried,
        _ => panic!("{predicate} has no atom"),
    }
}

/// Whether the execution violates the property. Reads the states without the checker.
pub fn violates(lasso: &Lasso<Delivery, Action>, property: &Property<'_>) -> bool {
    let holds = |state: &Delivery, predicate: &str| DeliveryModel.holds(state, &atom_of(predicate));
    let states = &lasso.path.states[..];
    let cycle = &states[lasso.loop_start..];
    match *property {
        Property::Always(p) => states.iter().any(|state| !holds(state, p)),
        Property::Never(p) => states.iter().any(|state| holds(state, p)),
        Property::Eventually(p) => !states.iter().any(|state| holds(state, p)),
        Property::InfinitelyOften(p) => !cycle.iter().any(|state| holds(state, p)),
        Property::Response { trigger, response } => {
            !cycle.iter().any(|state| holds(state, response))
                && (0..states.len()).any(|index| {
                    holds(&states[index], trigger)
                        && !states[index..].iter().any(|state| holds(state, response))
                })
        }
        Property::Reachable(_) | Property::Formula { .. } => panic!("no execution violates it"),
    }
}

/// Whether the execution satisfies every assumption. Reads the cycle without the checker.
pub fn is_fair(lasso: &Lasso<Delivery, Action>, fairness: &[Fairness<Atom, Action>]) -> bool {
    let cycle = lasso.loop_start..lasso.path.steps.len();
    let takes = |action| lasso.path.steps[cycle.clone()].contains(&Step::Action(action));
    let enables = |state: &Delivery, action| state.clone().apply(action);
    let states = &lasso.path.states[cycle.clone()];
    fairness.iter().all(|assumption| match *assumption {
        Fairness::Weak(action) => takes(action) || !states.iter().all(|s| enables(s, action)),
        Fairness::Strong(action) => takes(action) || !states.iter().any(|s| enables(s, action)),
        Fairness::Justice(atom) => states.iter().any(|s| DeliveryModel.holds(s, &atom)),
    })
}

/// `completeStrong` and `resumeWeak`.
pub const STRONG: &[Fairness<Atom, Action>] = &[
    Fairness::Strong(Action::Complete),
    Fairness::Weak(Action::Resume),
];
/// `completeWeak` and `resumeWeak`.
pub const WEAK: &[Fairness<Atom, Action>] = &[
    Fairness::Weak(Action::Complete),
    Fairness::Weak(Action::Resume),
];

/// `completeStrong`.
pub const WITHOUT_RESUME: &[Fairness<Atom, Action>] = &[Fairness::Strong(Action::Complete)];

/// Quint's executions. Every state can repeat, and a state without a step repeats forever.
pub const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::Stutter,
    idling: Idling::AtEveryState,
};

fn reviewed(id: &'static str, line: usize, text: &'static str) -> Reviewed<'static> {
    Reviewed {
        id,
        location: Location {
            file: SOURCE.file,
            line,
        },
        text,
    }
}

/// What a reviewer recorded after comparing `delivery.qnt` with the implementation above.
pub fn mapping() -> Mapping<'static> {
    let response = Property::Response {
        trigger: "pending",
        response: "delivered",
    };
    let (strong, weak) = (
        vec!["completeStrong", "resumeWeak"],
        vec!["completeWeak", "resumeWeak"],
    );
    let test = |declaration, requirement, test, property, formula, assumptions| TestBinding {
        declaration,
        requirement_ids: vec![requirement],
        test,
        property,
        formula,
        scope: SCOPE,
        assumptions,
    };
    let assumption = |declaration, assumption| AssumptionBinding {
        declaration,
        assumption,
    };
    let fact = |declaration, correspondence| FactBinding {
        declaration,
        correspondence,
    };
    let predicate = |predicate, atom, observation| PredicateMapping {
        predicate,
        atom,
        observation,
    };
    Mapping {
        model: "DeliveryModel",
        sources: vec![SOURCE],
        predicates: vec![
            predicate("pending", "Atom::Pending", "Delivery::phase"),
            predicate("delivered", "Atom::Delivered", "Delivery::phase"),
            predicate("neverRetried", "Atom::NeverRetried", "Delivery::logged"),
            predicate("loggedInRange", "Atom::LoggedInRange", "Delivery::logged"),
            predicate("retrying", "Atom::Retrying", "Delivery::phase"),
        ],
        actions: vec![
            ActionMapping {
                action: "complete",
                rust: "Action::Complete",
                enabled: "apply returns true at Pending",
                taken: "the step to Delivered",
            },
            ActionMapping {
                action: "resume",
                rust: "Action::Resume",
                enabled: "apply returns true at Retrying",
                taken: "the step to Pending",
            },
        ],
        tests: vec![
            test(
                reviewed("deliveredWhenStrong", 54, "temporal deliveredWhenStrong =\n    completeStrong and resumeWeak implies eventually(delivered)"),
                "REQ-DELIVERY",
                "deliveredWhenStrong",
                Property::Eventually("delivered"),
                "F Delivered",
                strong.clone(),
            ),
            test(
                reviewed("deliveredWhenWeak", 56, "temporal deliveredWhenWeak =\n    completeWeak and resumeWeak implies eventually(delivered)"),
                "REQ-DELIVERY",
                "deliveredWhenWeak",
                Property::Eventually("delivered"),
                "F Delivered",
                weak,
            ),
            test(
                reviewed("pendingIsDelivered", 58, "temporal pendingIsDelivered =\n    completeStrong and resumeWeak implies always(pending implies eventually(delivered))"),
                "REQ-DELIVERY",
                "pendingIsDelivered",
                response,
                "G(Pending -> F Delivered)",
                strong.clone(),
            ),
            test(
                reviewed("staysDelivered", 60, "temporal staysDelivered =\n    completeStrong and resumeWeak implies always(eventually(delivered))"),
                "REQ-DELIVERY",
                "staysDelivered",
                Property::InfinitelyOften("delivered"),
                "G F Delivered",
                strong,
            ),
            test(
                reviewed("deliveredWithoutResume", 63, "temporal deliveredWithoutResume = completeStrong implies eventually(delivered)"),
                "REQ-DELIVERY",
                "deliveredWithoutResume",
                Property::Eventually("delivered"),
                "F Delivered",
                vec!["completeStrong"],
            ),
            test(
                reviewed("neverRetried", 15, "val neverRetried: bool = logged == 0"),
                "REQ-NO-RETRY",
                "neverRetried",
                Property::Always("neverRetried"),
                "G NeverRetried",
                vec![],
            ),
            test(
                reviewed("loggedInRange", 46, "invariant loggedInRange = 0 <= logged and logged <= MAX_LOGGED"),
                "REQ-LOG",
                "loggedInRange",
                Property::Always("loggedInRange"),
                "G LoggedInRange",
                vec![],
            ),
            test(
                reviewed("retrying", 48, "observation retrying = phase == \"Retrying\""),
                "REQ-RETRY",
                "retrying",
                Property::Reachable("retrying"),
                "reachable Retrying",
                vec![],
            ),
        ],
        assumptions: vec![
            assumption(
                reviewed("completeStrong", 50, "temporal completeStrong = strongFair(complete, (phase, logged))"),
                Assumption::Strong("complete"),
            ),
            assumption(
                reviewed("completeWeak", 51, "temporal completeWeak = weakFair(complete, (phase, logged))"),
                Assumption::Weak("complete"),
            ),
            assumption(
                reviewed("resumeWeak", 52, "temporal resumeWeak = weakFair(resume, (phase, logged))"),
                Assumption::Weak("resume"),
            ),
        ],
        facts: vec![
            fact(
                reviewed("MAX_LOGGED", 7, "pure val MAX_LOGGED = 1"),
                "Delivery::MAX_LOGGED",
            ),
            fact(reviewed("phase", 10, "var phase: str"), "Delivery::phase"),
            fact(reviewed("logged", 11, "var logged: int"), "Delivery::logged"),
            fact(
                reviewed("pending", 13, "val pending = phase == \"Pending\""),
                "Atom::Pending",
            ),
            fact(
                reviewed("delivered", 14, "val delivered = phase == \"Delivered\""),
                "Atom::Delivered",
            ),
            fact(
                reviewed("init", 17, "action init = all {\n    phase' = \"Pending\",\n    logged' = 0,\n  }"),
                "Delivery::new",
            ),
            fact(
                reviewed("complete", 22, "action complete = all {\n    phase == \"Pending\",\n    phase' = \"Delivered\",\n    logged' = logged,\n  }"),
                "Action::Complete leaves logged unchanged",
            ),
            fact(
                reviewed("retry", 28, "action retry = all {\n    phase == \"Pending\",\n    phase' = \"Retrying\",\n    logged' = if (logged < MAX_LOGGED) logged + 1 else logged,\n  }"),
                "Action::Retry",
            ),
            fact(
                reviewed("resume", 34, "action resume = all {\n    phase == \"Retrying\",\n    phase' = \"Pending\",\n    logged' = logged,\n  }"),
                "Action::Resume leaves logged unchanged",
            ),
            fact(
                reviewed("step", 40, "action step = any {\n    complete,\n    retry,\n    resume,\n  }"),
                "DeliveryModel::successors offers these three actions and Idle",
            ),
            fact(
                reviewed("$init", 17, "init"),
                "DeliveryModel::initial returns only Delivery::new",
            ),
            fact(reviewed("$step", 40, "step"), "DeliveryModel::successors"),
        ],
    }
}
