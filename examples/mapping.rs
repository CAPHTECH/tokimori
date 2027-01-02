//! Validates a handwritten specification mapping, checks the mapped property and replays evidence.
//!
//! The requirement list below is plain text. No specification tool or Cargo feature is involved.

use tokimori::mapping::*;
use tokimori::{
    atom, check_fair_with_options, CheckOptions, FairVerdict, Fairness, Model, TerminalSemantics,
};

const REQUIREMENTS: &str = "\
The worker starts ready.
A worker that can take the resource again and again takes it.
The worker eventually finishes.
";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum State {
    Ready,
    Busy,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Wait,
    Retry,
    Take,
    Hold,
}

struct Scheduler;

impl Model for Scheduler {
    type State = State;
    type Action = Action;
    type Atom = State;

    fn initial(&self) -> Vec<State> {
        vec![State::Ready]
    }

    fn successors(&self, state: &State) -> Vec<(Action, State)> {
        match state {
            State::Ready => vec![(Action::Wait, State::Busy), (Action::Take, State::Done)],
            State::Busy => vec![(Action::Retry, State::Ready)],
            State::Done => vec![(Action::Hold, State::Done)],
        }
    }

    fn holds(&self, state: &State, atom: &State) -> bool {
        state == atom
    }
}

const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::InfinitePathsOnly,
    idling: Idling::AsModeled,
};

fn inventory() -> Inventory<'static> {
    let file = "requirements.txt";
    let meanings = [
        ("R-START", Meaning::Fact { role: "initial" }),
        (
            "R-TAKE",
            Meaning::Assumption {
                assumption: Assumption::Strong("take the resource"),
                applies_to: vec!["R-DONE"],
            },
        ),
        (
            "R-DONE",
            Meaning::Property {
                property: Property::Eventually("finished"),
                scope: SCOPE,
            },
        ),
    ];
    // Every line needs a meaning. Otherwise an added requirement would be left out unnoticed.
    assert_eq!(REQUIREMENTS.lines().count(), meanings.len());
    Inventory {
        sources: vec![Source {
            file,
            revision: "r1",
        }],
        declarations: REQUIREMENTS
            .lines()
            .zip(meanings)
            .enumerate()
            .map(|(index, (text, (id, meaning)))| Declaration {
                id,
                requirement_ids: vec![],
                location: Location {
                    file,
                    line: index + 1,
                },
                text,
                meaning,
            })
            .collect(),
    }
}

/// What a reviewer recorded. It repeats the source text so that a later edit is detected.
fn mapping() -> Mapping<'static> {
    let reviewed = |id, line, text| Reviewed {
        id,
        location: Location {
            file: "requirements.txt",
            line,
        },
        text,
    };
    Mapping {
        model: "Scheduler",
        sources: vec![Source {
            file: "requirements.txt",
            revision: "r1",
        }],
        predicates: vec![PredicateMapping {
            predicate: "finished",
            atom: "State::Done",
            observation: "the scheduler state",
        }],
        actions: vec![ActionMapping {
            action: "take the resource",
            rust: "Action::Take",
            enabled: "a Take successor exists at Ready",
            taken: "the Take step to Done",
        }],
        tests: vec![TestBinding {
            declaration: reviewed("R-DONE", 3, "The worker eventually finishes."),
            requirement_ids: vec!["REQ-PROGRESS"],
            test: "worker_finishes",
            property: Property::Eventually("finished"),
            formula: "F Done",
            scope: SCOPE,
            assumptions: vec!["R-TAKE"],
        }],
        assumptions: vec![AssumptionBinding {
            declaration: reviewed(
                "R-TAKE",
                2,
                "A worker that can take the resource again and again takes it.",
            ),
            assumption: Assumption::Strong("take the resource"),
        }],
        facts: vec![FactBinding {
            declaration: reviewed("R-START", 1, "The worker starts ready."),
            correspondence: "Scheduler::initial returns Ready",
        }],
    }
}

fn worker_finishes(
    fairness: &[Fairness<State, Action>],
) -> Result<FairVerdict<State, Action>, tokimori::CheckError> {
    check_fair_with_options(
        &Scheduler,
        &atom(State::Done).eventually(),
        fairness,
        CheckOptions {
            terminal: SCOPE.terminal,
            ..CheckOptions::default()
        },
    )
}

fn main() {
    let inventory = inventory();
    let reviewed = mapping();

    // 1. The records are complete and consistent.
    validate(&inventory, &reviewed).expect("validate the reviewed mapping");
    println!("mapping: complete for {}", inventory.sources[0].file);

    // 2. The property holds on the Rust model under the mapped assumption.
    let verdict = worker_finishes(&[Fairness::Strong(Action::Take)]).expect("finish the check");
    assert_eq!(verdict, FairVerdict::Holds);
    println!("verdict: R-DONE holds under R-TAKE");

    // 3. Without the assumption there is a counterexample, and it replays.
    let Ok(FairVerdict::Violated(lasso)) = worker_finishes(&[]) else {
        panic!("waiting forever should violate R-DONE without R-TAKE");
    };
    lasso.replay(&Scheduler).expect("replay the counterexample");
    println!("replay: without R-TAKE, {:?} repeats", lasso.path.states);

    // Validation reports the dropped assumption. It does not depend on the verdict.
    let mut dropped = reviewed.clone();
    dropped.tests[0].assumptions.clear();
    for diagnostic in validate(&inventory, &dropped).expect_err("the assumption is missing") {
        println!("dropped: {diagnostic}");
    }

    // An edited requirement needs another review.
    let mut edited = inventory.clone();
    edited.declarations[2].text = "The worker finishes within a minute.";
    for diagnostic in validate(&edited, &reviewed).expect_err("the review is stale") {
        println!("edited: {diagnostic}");
    }

    // A meaning that cannot be represented stays visible.
    let mut unsupported = inventory;
    unsupported.declarations[1].meaning = Meaning::Unsupported {
        reason: "the constraint depends on elapsed time",
    };
    for diagnostic in validate(&unsupported, &reviewed).expect_err("the constraint is unsupported")
    {
        println!("unsupported: {diagnostic}");
    }
}
