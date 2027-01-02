//! Checks Rust models under the fairness assumptions extracted from xiryu specifications.
//!
//! Prints one line for each comparison case in `docs/xiryu.md`. Given a directory, it also writes
//! each specification and the trace of each counterexample for `tools/check_xiryu_fairness.py`.

use std::{error::Error, fmt::Debug, fs, path::PathBuf};

use tokimori::mapping::{Assumption, Inventory, Meaning, Property};
use tokimori::xiryu::{export_trace, extract_inventory, Source};
use tokimori::{
    atom, check_fair_with_options, CheckError, CheckOptions, FairVerdict, Fairness, Formula,
    Limits, Model, Step, TerminalSemantics,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum State {
    Ready,
    Busy,
    Done,
    Never,
}

/// Each action labels one edge of a machine, like a named transition in xiryu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Wait,
    Rush,
    Back,
    Take,
    Hold,
}

use Action::{Back, Hold, Rush, Take, Wait};
use State::{Busy, Done, Never, Ready};

struct Machine {
    spec: &'static str,
    initial: State,
    edges: &'static [(State, Action, State)],
}

impl Model for Machine {
    type State = State;
    type Action = Action;
    type Atom = State;

    fn initial(&self) -> Vec<State> {
        vec![self.initial]
    }

    fn successors(&self, state: &State) -> Vec<(Action, State)> {
        self.edges
            .iter()
            .filter(|(source, _, _)| source == state)
            .map(|(_, action, target)| (*action, *target))
            .collect()
    }

    fn holds(&self, state: &State, atom: &State) -> bool {
        state == atom
    }
}

const SCHEDULER: Machine = Machine {
    spec: "\
states ready, busy, done, never
initial ready
transition wait: ready -> busy
transition back: busy -> ready
transition take: ready -> done
transition hold: done -> done
",
    initial: Ready,
    edges: &[
        (Ready, Wait, Busy),
        (Busy, Back, Ready),
        (Ready, Take, Done),
        (Done, Hold, Done),
    ],
};

/// Waiting leaves `take` enabled, so weak fairness is enough.
const PATIENT: Machine = Machine {
    spec: "\
states ready, done
initial ready
transition wait: ready -> ready
transition take: ready -> done
transition hold: done -> done
",
    initial: Ready,
    edges: &[
        (Ready, Wait, Ready),
        (Ready, Take, Done),
        (Done, Hold, Done),
    ],
};

/// Two transitions share their source and destination.
const PARALLEL: Machine = Machine {
    spec: "\
states ready, busy, done
initial ready
transition wait: ready -> busy
transition rush: ready -> busy
transition back: busy -> ready
transition take: ready -> done
transition hold: done -> done
",
    initial: Ready,
    edges: &[
        (Ready, Wait, Busy),
        (Ready, Rush, Busy),
        (Busy, Back, Ready),
        (Ready, Take, Done),
        (Done, Hold, Done),
    ],
};

/// The worker stops at `done`.
const TERMINAL: Machine = Machine {
    spec: "\
states ready, busy, done
initial ready
transition wait: ready -> busy
transition back: busy -> ready
transition take: ready -> done
",
    initial: Ready,
    edges: &[
        (Ready, Wait, Busy),
        (Busy, Back, Ready),
        (Ready, Take, Done),
    ],
};

/// Every run visits `done` once and then waits at `ready` forever.
const RELAPSE: Machine = Machine {
    spec: "\
states ready, busy, done
initial busy
transition take: busy -> done
transition back: done -> ready
transition wait: ready -> ready
",
    initial: Busy,
    edges: &[
        (Busy, Take, Done),
        (Done, Back, Ready),
        (Ready, Wait, Ready),
    ],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Holds,
    Violated,
    NoFairExecutions,
    Inconclusive,
}

use Outcome::{Holds, Inconclusive, NoFairExecutions, Violated};

struct Case {
    name: &'static str,
    machine: &'static Machine,
    fairness: &'static str,
    property: &'static str,
    /// The bound of xiryu's search. It does not limit the Rust search.
    steps: usize,
    /// The limit of the Rust search.
    model_states: Option<usize>,
    expected: Outcome,
}

const INEVITABLE: &str = "#: id: R_DONE\ninevitable state == done\n";
const RESPONSE: &str = "#: id: R_ANSWER\nleads_to state == ready -> state == done\n";
const WEAK_TAKE: &str = "#: id: A_TAKE\nweak_fair take\n";
const STRONG_TAKE: &str = "#: id: A_TAKE\nstrong_fair take\n";
const JUST_DONE: &str = "#: id: A_DONE\nfair state == done\n";
const JUST_NEVER: &str = "#: id: A_NEVER\nfair state == never\n";
const STRONG_PARALLEL: &str = "#: id: A_WAIT\nstrong_fair wait\n#: id: A_RUSH\nstrong_fair rush\n";

const fn case(
    name: &'static str,
    machine: &'static Machine,
    fairness: &'static str,
    expected: Outcome,
) -> Case {
    Case {
        name,
        machine,
        fairness,
        property: INEVITABLE,
        steps: 20,
        model_states: None,
        expected,
    }
}

const CASES: [Case; 15] = [
    case("none", &SCHEDULER, "", Violated),
    case("weak_take", &SCHEDULER, WEAK_TAKE, Violated),
    case("strong_take", &SCHEDULER, STRONG_TAKE, Holds),
    case("justice_done", &SCHEDULER, JUST_DONE, Holds),
    case("justice_never", &SCHEDULER, JUST_NEVER, NoFairExecutions),
    Case {
        property: RESPONSE,
        ..case("response", &SCHEDULER, STRONG_TAKE, Holds)
    },
    case("patient_none", &PATIENT, "", Violated),
    case("patient_weak", &PATIENT, WEAK_TAKE, Holds),
    case("parallel", &PARALLEL, STRONG_PARALLEL, Violated),
    case("terminal", &TERMINAL, STRONG_TAKE, NoFairExecutions),
    // Visiting `done` once satisfies `inevitable` and leaves a later `ready` unanswered.
    case("relapse_inevitable", &RELAPSE, "", Holds),
    Case {
        property: RESPONSE,
        ..case("relapse_response", &RELAPSE, "", Violated)
    },
    // One of the two searches stops early below, so the results are not comparable.
    Case {
        steps: 1,
        ..case("one_step", &SCHEDULER, STRONG_TAKE, Holds)
    },
    Case {
        steps: 3,
        ..case("three_steps", &SCHEDULER, STRONG_TAKE, Holds)
    },
    Case {
        model_states: Some(1),
        ..case("rust_limit", &SCHEDULER, STRONG_TAKE, Inconclusive)
    },
];

// The reviewed correspondence between the names in the specifications and the Rust model.

fn state(name: &str) -> State {
    match name {
        "ready" => Ready,
        "busy" => Busy,
        "done" => Done,
        "never" => Never,
        _ => panic!("no Rust state for {name}"),
    }
}

fn action(name: &str) -> Action {
    match name {
        "wait" => Wait,
        "rush" => Rush,
        "back" => Back,
        "take" => Take,
        "hold" => Hold,
        _ => panic!("no Rust action for {name}"),
    }
}

/// The ID and meaning of the extracted property, and the input of a fair check.
type Requirement<'a> = (
    &'a str,
    Property<'a>,
    Formula<State>,
    Vec<Fairness<State, Action>>,
);

fn requirement<'a>(inventory: &Inventory<'a>) -> Requirement<'a> {
    let mut properties = Vec::new();
    let mut fairness = Vec::new();
    for declaration in &inventory.declarations {
        match &declaration.meaning {
            Meaning::Property { property, scope } => {
                assert_eq!(scope.terminal, TerminalSemantics::InfinitePathsOnly);
                let formula = match property {
                    Property::Eventually(goal) => atom(state(goal)).eventually(),
                    Property::Response { trigger, response } => atom(state(trigger))
                        .implies(atom(state(response)).eventually())
                        .globally(),
                    other => panic!("no Rust formula for {other:?}"),
                };
                properties.push((declaration.id, property.clone(), formula));
            }
            Meaning::Assumption { assumption, .. } => fairness.push(match assumption {
                Assumption::Justice(name) => Fairness::Justice(state(name)),
                Assumption::Weak(name) => Fairness::Weak(action(name)),
                Assumption::Strong(name) => Fairness::Strong(action(name)),
            }),
            Meaning::Fact { .. } => {}
            Meaning::Unsupported { reason } => panic!("{}: {reason}", declaration.id),
        }
    }
    assert_eq!(properties.len(), 1, "each case has one property");
    let (id, property, formula) = properties.remove(0);
    (id, property, formula, fairness)
}

fn name(value: &dyn Debug) -> Vec<String> {
    vec![format!("{value:?}").to_lowercase()]
}

fn main() -> Result<(), Box<dyn Error>> {
    let directory = std::env::args_os().nth(1).map(PathBuf::from);
    for case in &CASES {
        let text = format!(
            "mode ltl_complete\nsteps {}\n{}{}{}",
            case.steps, case.machine.spec, case.fairness, case.property
        );
        let file = format!("{}.dsl", case.name);
        let source = Source {
            file: &file,
            version: "example",
            text: &text,
        };
        let inventory = extract_inventory(&source).map_err(|error| format!("{file}: {error:?}"))?;
        let (id, property, formula, fairness) = requirement(&inventory);

        let options = CheckOptions {
            terminal: TerminalSemantics::InfinitePathsOnly,
            limits: Limits {
                model_states: case.model_states,
                ..Limits::default()
            },
        };
        let mut trace = None;
        let outcome = match check_fair_with_options(case.machine, &formula, &fairness, options) {
            Ok(FairVerdict::Holds) => Holds,
            Ok(FairVerdict::NoFairExecutions) => NoFairExecutions,
            Ok(FairVerdict::Violated(lasso)) => {
                // Export replays the counterexample against the Rust model first.
                let exported = export_trace(
                    case.machine,
                    &lasso,
                    |state| name(state),
                    |_, step, _| match step {
                        Step::Action(action) => name(action),
                        Step::Stutter => vec![],
                    },
                );
                trace = Some(exported.map_err(|error| format!("{file}: {error:?}"))?);
                Violated
            }
            Err(CheckError::LimitExceeded { .. }) => Inconclusive,
            Err(error) => return Err(format!("{file}: {error:?}").into()),
        };
        println!(
            "{}: {id} {property:?} InfinitePathsOnly {fairness:?} -> {outcome:?}",
            case.name
        );
        assert_eq!(outcome, case.expected, "{}", case.name);

        if let Some(directory) = &directory {
            fs::write(directory.join(&file), &text)?;
            if let Some(trace) = trace {
                fs::write(directory.join(case.name).with_extension("json"), trace)?;
            }
        }
    }
    Ok(())
}
