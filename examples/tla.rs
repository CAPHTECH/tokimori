//! Reads a TLA+ module, validates its reviewed mapping and checks the matching Rust model.
//!
//! Run it with `cargo run --example tla --features tla`. It needs no TLA+ tool.
//! `tools/check_tla.py` compares the printed results with TLC.

use tokimori::mapping::*;
use tokimori::tla::{inventory, Action, Source as Text, Stuttering};
use tokimori::{
    atom, check_fair, FairVerdict, Fairness, Formula, Lasso, Model, Step, TerminalSemantics,
};

pub const MODULE: Text<'static> = Text {
    file: "Scheduler.tla",
    revision: "r1",
    text: include_str!("tla/Scheduler.tla"),
};

/// The configuration whose mapping is reviewed below.
pub const STRONG: Text<'static> = Text {
    file: "Strong.cfg",
    revision: "r1",
    text: include_str!("tla/Strong.cfg"),
};

/// Each configuration and whether its properties hold. TLC gives the same results.
pub const CASES: [(Text<'static>, bool); 6] = [
    (
        Text {
            file: "Safety.cfg",
            revision: "r1",
            text: include_str!("tla/Safety.cfg"),
        },
        true,
    ),
    (
        Text {
            file: "Unfinished.cfg",
            revision: "r1",
            text: include_str!("tla/Unfinished.cfg"),
        },
        false,
    ),
    (
        Text {
            file: "NoFairness.cfg",
            revision: "r1",
            text: include_str!("tla/NoFairness.cfg"),
        },
        false,
    ),
    (
        Text {
            file: "WeakRecovers.cfg",
            revision: "r1",
            text: include_str!("tla/WeakRecovers.cfg"),
        },
        true,
    ),
    (
        Text {
            file: "Weak.cfg",
            revision: "r1",
            text: include_str!("tla/Weak.cfg"),
        },
        false,
    ),
    (STRONG, true),
];

/// The constant `Jobs` in every configuration.
pub const JOBS: u8 = 2;

/// Exactly the variables in the tuple `vars`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub pending: u8,
    pub busy: bool,
}

/// One value for each named disjunct of `Next`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Occupy,
    Release,
    Run,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Atom {
    WithinBatch,
    Unfinished,
    Finished,
    Occupied,
    Free,
}

/// The scheduler without stuttering. Its final state is terminal.
pub struct Scheduler;

impl Model for Scheduler {
    type State = State;
    type Action = Command;
    type Atom = Atom;

    fn initial(&self) -> Vec<State> {
        vec![State {
            pending: JOBS,
            busy: false,
        }]
    }

    fn successors(&self, &State { pending, busy }: &State) -> Vec<(Command, State)> {
        let mut successors = Vec::new();
        if pending > 0 && !busy {
            successors.push((
                Command::Occupy,
                State {
                    pending,
                    busy: true,
                },
            ));
        }
        if busy {
            successors.push((
                Command::Release,
                State {
                    pending,
                    busy: false,
                },
            ));
        }
        if pending > 0 && !busy {
            successors.push((
                Command::Run,
                State {
                    pending: pending - 1,
                    busy,
                },
            ));
        }
        successors
    }

    fn holds(&self, state: &State, atom: &Atom) -> bool {
        match atom {
            Atom::WithinBatch => state.pending <= JOBS,
            Atom::Unfinished => state.pending > 0,
            Atom::Finished => state.pending == 0,
            Atom::Occupied => state.busy,
            Atom::Free => !state.busy,
        }
    }
}

const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::Stutter,
    idling: Idling::AtEveryState,
};

/// What a reviewer recorded for `Strong.cfg`. It repeats the source text, so a later edit to any
/// definition is reported.
pub fn mapping() -> Mapping<'static> {
    let reviewed = |file, id, line, text| Reviewed {
        id,
        location: Location { file, line },
        text,
    };
    let fact = |id, line, text, correspondence| FactBinding {
        declaration: reviewed(MODULE.file, id, line, text),
        correspondence,
    };
    let predicate = |predicate, atom, observation| PredicateMapping {
        predicate,
        atom,
        observation,
    };
    let action = |action, rust, enabled, taken| ActionMapping {
        action,
        rust,
        enabled,
        taken,
    };
    let test = |id, line, text, requirement, property, formula| TestBinding {
        declaration: reviewed(MODULE.file, id, line, text),
        requirement_ids: vec![requirement],
        test: "every_configuration_matches_tlc",
        property,
        formula,
        scope: SCOPE,
        assumptions: vec!["WF_vars(Release)", "SF_vars(Run)"],
    };
    Mapping {
        model: "Stuttering::new(&Scheduler)",
        sources: [MODULE, STRONG]
            .map(|Text { file, revision, .. }| Source { file, revision })
            .to_vec(),
        predicates: vec![
            predicate("WithinBatch", "Atom::WithinBatch", "State::pending"),
            predicate("Finished", "Atom::Finished", "State::pending"),
            predicate("Occupied", "Atom::Occupied", "State::busy"),
            predicate("Free", "Atom::Free", "State::busy"),
        ],
        actions: vec![
            action(
                "Release",
                "Action::Step(Command::Release)",
                "a Release successor with another state, while busy",
                "the Release step",
            ),
            action(
                "Run",
                "Action::Step(Command::Run)",
                "a Run successor with another state, while free with pending jobs",
                "the Run step",
            ),
        ],
        tests: vec![
            test(
                "WithinBatch",
                52,
                r"WithinBatch == pending \in 0..Jobs",
                "REQ-BATCH",
                Property::Always("WithinBatch"),
                "G WithinBatch",
            ),
            test(
                "Completes",
                58,
                "Completes == <>Finished",
                "REQ-PROGRESS",
                Property::Eventually("Finished"),
                "F Finished",
            ),
            test(
                "Recovers",
                59,
                "Recovers == Occupied ~> Free",
                "REQ-PROGRESS",
                Property::Response {
                    trigger: "Occupied",
                    response: "Free",
                },
                "G(Occupied -> F Free)",
            ),
        ],
        assumptions: vec![
            AssumptionBinding {
                declaration: reviewed(MODULE.file, "WF_vars(Release)", 48, "WF_vars(Release)"),
                assumption: Assumption::Weak("Release"),
            },
            AssumptionBinding {
                declaration: reviewed(MODULE.file, "SF_vars(Run)", 49, "SF_vars(Run)"),
                assumption: Assumption::Strong("Run"),
            },
        ],
        facts: vec![
            fact(
                "vars",
                9,
                "vars == <<pending, busy>>",
                "State has exactly these two fields",
            ),
            fact(
                "Init",
                11,
                "Init ==\n    /\\ pending = Jobs\n    /\\ busy = FALSE",
                "Scheduler::initial",
            ),
            fact(
                "Occupy",
                15,
                "Occupy ==\n    /\\ pending > 0\n    /\\ ~busy\n    /\\ busy' = TRUE\n    \
                 /\\ UNCHANGED pending",
                "the Command::Occupy successor",
            ),
            fact(
                "Release",
                21,
                "Release ==\n    /\\ busy\n    /\\ busy' = FALSE\n    /\\ UNCHANGED pending",
                "the Command::Release successor",
            ),
            fact(
                "Run",
                26,
                "Run ==\n    /\\ pending > 0\n    /\\ ~busy\n    /\\ pending' = pending - 1\n    \
                 /\\ UNCHANGED busy",
                "the Command::Run successor",
            ),
            fact(
                "Next",
                32,
                r"Next == Occupy \/ Release \/ Run",
                "Scheduler::successors returns every command that is possible",
            ),
            fact(
                "StrongSpec",
                45,
                "StrongSpec ==\n    /\\ Init\n    /\\ [][Next]_vars\n    /\\ WF_vars(Release)\n    \
                 /\\ SF_vars(Run)",
                "Stuttering::new(&Scheduler) with both assumptions",
            ),
            fact("Finished", 54, "Finished == pending = 0", "Atom::Finished"),
            fact("Occupied", 55, "Occupied == busy", "Atom::Occupied"),
            fact("Free", 56, "Free == ~busy", "Atom::Free"),
            FactBinding {
                declaration: reviewed(STRONG.file, "Jobs", 2, "Jobs = 2"),
                correspondence: "JOBS",
            },
        ],
    }
}

fn observed(predicate: &str) -> Formula<Atom> {
    atom(match predicate {
        "WithinBatch" => Atom::WithinBatch,
        "Unfinished" => Atom::Unfinished,
        "Finished" => Atom::Finished,
        "Occupied" => Atom::Occupied,
        "Free" => Atom::Free,
        other => panic!("no atom for {other}"),
    })
}

fn formula(property: &Property<'_>) -> Formula<Atom> {
    match property {
        Property::Always(predicate) => observed(predicate).globally(),
        Property::Eventually(predicate) => observed(predicate).eventually(),
        Property::Response { trigger, response } => observed(trigger)
            .implies(observed(response).eventually())
            .globally(),
        other => panic!("no formula for {other:?}"),
    }
}

fn command(action: &str) -> Action<Command> {
    Action::Step(match action {
        "Occupy" => Command::Occupy,
        "Release" => Command::Release,
        "Run" => Command::Run,
        other => panic!("no command for {other}"),
    })
}

/// The assumptions in the inventory that apply to one property.
pub fn assumptions<'a>(inventory: &Inventory<'a>, property: &str) -> Vec<Assumption<'a>> {
    let declarations = inventory.declarations.iter();
    declarations
        .filter_map(|declaration| match &declaration.meaning {
            Meaning::Assumption {
                assumption,
                applies_to,
            } => applies_to.contains(&property).then_some(*assumption),
            _ => None,
        })
        .collect()
}

/// Checks each property that the configuration selects, under the assumptions in the inventory.
pub fn verdicts<'a>(
    inventory: &Inventory<'a>,
) -> Vec<(&'a str, FairVerdict<State, Action<Command>>)> {
    inventory
        .declarations
        .iter()
        .filter_map(|declaration| match &declaration.meaning {
            Meaning::Property { property, scope } => Some((declaration.id, property, scope)),
            Meaning::Unsupported { reason } => panic!("{}: {reason}", declaration.id),
            _ => None,
        })
        .map(|(id, property, scope)| {
            assert_eq!(
                *scope, SCOPE,
                "check_fair on a Stuttering model has this scope"
            );
            let fairness: Vec<_> = assumptions(inventory, id)
                .into_iter()
                .map(|assumption| match assumption {
                    Assumption::Weak(action) => Fairness::Weak(command(action)),
                    Assumption::Strong(action) => Fairness::Strong(command(action)),
                    Assumption::Justice(_) => panic!("TLA+ fairness names an action"),
                })
                .collect();
            let verdict = check_fair(&Stuttering::new(&Scheduler), &formula(property), &fairness);
            (id, verdict.expect("finish the check"))
        })
        .collect()
}

fn show(state: &State) -> String {
    let busy = if state.busy { "TRUE" } else { "FALSE" };
    format!("<<{}, {busy}>>", state.pending)
}

fn arrow(action: &Action<Command>, target: &State) -> String {
    match action {
        Action::Step(command) => format!(" -{command:?}-> {}", show(target)),
        Action::Stutter => format!(" -Stutter-> {}", show(target)),
    }
}

fn trace(lasso: &Lasso<State, Action<Command>>) -> String {
    let mut text = show(&lasso.path.states[0]);
    for (step, target) in lasso.path.steps.iter().zip(&lasso.path.states[1..]) {
        let Step::Action(action) = step else {
            panic!("a Stuttering model has no terminal state");
        };
        text += &arrow(action, target);
    }
    format!("{text}, repeating from state {}", lasso.loop_start + 1)
}

fn main() {
    let model = Stuttering::new(&Scheduler);

    // 1. The records for one configuration are complete and consistent.
    let strong = inventory(&MODULE, &STRONG).expect("read the module and its configuration");
    validate(&strong, &mapping()).expect("validate the reviewed mapping");
    println!("mapping: complete for {} with {}", MODULE.file, STRONG.file);

    // 2. The Rust model has these states and transitions. Compare them with TLC's graph.
    let mut states = model.initial();
    for state in &states {
        println!("initial: {}", show(state));
    }
    let mut next = 0;
    while let Some(&state) = states.get(next) {
        for (action, target) in model.successors(&state) {
            println!("edge: {}{}", show(&state), arrow(&action, &target));
            if !states.contains(&target) {
                states.push(target);
            }
        }
        next += 1;
    }

    // 3. Each selected property has the expected verdict, and each violation replays.
    for (config, holds) in CASES {
        let inventory = inventory(&MODULE, &config).expect("read the configuration");
        for (id, verdict) in verdicts(&inventory) {
            println!(
                "assumed: {} {id} {:?}",
                config.file,
                assumptions(&inventory, id)
            );
            match verdict {
                FairVerdict::Holds => println!("{}: {id} holds", config.file),
                FairVerdict::Violated(lasso) => {
                    lasso.replay(&model).expect("replay the counterexample");
                    println!("{}: {id} violated by {}", config.file, trace(&lasso));
                    assert!(!holds, "{} should hold", config.file);
                    continue;
                }
                FairVerdict::NoFairExecutions => panic!("action fairness admits an execution"),
            }
            assert!(holds, "{} should be violated", config.file);
        }
    }

    // 4. A dropped assumption and an edited action are reported.
    let mut dropped = mapping();
    dropped.tests[1].assumptions.pop();
    for diagnostic in validate(&strong, &dropped).expect_err("the assumption is missing") {
        println!("dropped: {diagnostic}");
    }
    let text = MODULE.text.replace("/\\ ~busy", "/\\ busy = FALSE");
    let edited = Text {
        text: &text,
        ..MODULE
    };
    let edited = inventory(&edited, &STRONG).expect("read the edited module");
    for diagnostic in validate(&edited, &mapping()).expect_err("the review is stale") {
        println!("edited: {diagnostic}");
    }
}
