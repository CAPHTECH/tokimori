//! The Rust model of `dispatch.als`, its reviewed mapping and its trace mapping.
//!
//! The example, the conformance tests and the cross-check share this file.
#![allow(dead_code)]

use tokimori::alloy::{Command, CommandKind, Instance, Relation, Valuation};
use tokimori::mapping::*;
use tokimori::{Model, TerminalSemantics};

pub const FILE: &str = "examples/alloy/dispatch.als";
pub const TEXT: &str = include_str!("dispatch.als");
/// The module with a fairness assumption.
pub const FAIR_TEXT: &str = concat!(
    include_str!("dispatch.als"),
    "\nfact ReturnToIdle { always eventually Idle }\n"
);

/// Each worker's job and the delivered jobs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub held: Vec<Option<usize>>,
    pub done: Vec<bool>,
}

/// An event of the module. `Take` and `Recall` name the worker and the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    Take(usize, usize),
    Finish(usize),
    Recall(usize, usize),
}

/// The predicates of the module that its assertions observe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Atom {
    Exclusive,
    Taken,
    Delivered,
    Idle,
}

/// The sizes correspond to `exactly` scopes.
#[derive(Clone, Copy, Debug)]
pub struct Dispatch {
    pub workers: usize,
    pub jobs: usize,
}

impl Model for Dispatch {
    type State = State;
    type Action = Action;
    type Atom = Atom;

    fn initial(&self) -> Vec<State> {
        vec![State {
            held: vec![None; self.workers],
            done: vec![false; self.jobs],
        }]
    }

    fn successors(&self, state: &State) -> Vec<(Action, State)> {
        let mut next = vec![(Action::Wait, state.clone())];
        for worker in 0..self.workers {
            if let Some(job) = state.held[worker] {
                let mut after = state.clone();
                for held in &mut after.held {
                    if *held == Some(job) {
                        *held = None;
                    }
                }
                after.done[job] = true;
                next.push((Action::Finish(worker), after));
                continue;
            }
            for job in 0..self.jobs {
                let mut after = state.clone();
                after.held[worker] = Some(job);
                after.done[job] = false;
                let action = if state.done[job] {
                    Action::Recall(worker, job)
                } else {
                    Action::Take(worker, job)
                };
                next.push((action, after));
            }
        }
        next
    }

    fn holds(&self, state: &State, atom: &Atom) -> bool {
        match atom {
            Atom::Exclusive => (0..self.jobs)
                .all(|job| state.held.iter().filter(|held| **held == Some(job)).count() <= 1),
            Atom::Taken => state.held.iter().any(Option::is_some),
            Atom::Delivered => state.done.contains(&true),
            Atom::Idle => state.held.iter().all(Option::is_none),
        }
    }
}

const WORKERS: [&str; 2] = ["Worker$0", "Worker$1"];
const JOBS: [&str; 1] = ["Job$0"];

impl Dispatch {
    /// The reviewed mapping from Alloy atoms and relations. `Worker$i` is worker `i`, and `Job$i`
    /// is job `i`. It returns nothing for a valuation that this model cannot represent.
    pub fn states(&self, valuation: &Valuation<'_>) -> Vec<State> {
        self.state(valuation).into_iter().collect()
    }

    fn state(&self, valuation: &Valuation<'_>) -> Option<State> {
        let workers = WORKERS.get(..self.workers)?;
        let jobs = JOBS.get(..self.jobs)?;
        // The atoms of a signature, whose tuples have exactly one column.
        let atoms = |name| -> Option<Vec<&str>> {
            let tuples = valuation.get(name)?.tuples.iter();
            let mut atoms = tuples
                .map(|tuple| match tuple[..] {
                    [atom] => Some(atom),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            atoms.sort_unstable();
            Some(atoms)
        };
        if valuation.relations.len() != 4 || atoms("Worker")? != workers || atoms("Job")? != jobs {
            return None;
        }
        let worker = |atom| workers.iter().position(|name| *name == atom);
        let job = |atom| jobs.iter().position(|name| *name == atom);
        let mut state = State {
            held: vec![None; self.workers],
            done: vec![false; self.jobs],
        };
        for tuple in &valuation.get("Worker.job")?.tuples {
            let [holder, held] = tuple[..] else {
                return None;
            };
            if state.held[worker(holder)?].replace(job(held)?).is_some() {
                return None;
            }
        }
        for atom in atoms("Done")? {
            state.done[job(atom)?] = true;
        }
        Some(state)
    }
}

/// Builds an instance with one job. Each state lists the workers that hold it and whether it is
/// delivered.
pub fn trace(
    kind: CommandKind,
    label: &'static str,
    workers: usize,
    states: &[(&[usize], bool)],
    loop_start: usize,
) -> Instance<'static> {
    let relation = |name, mutable, tuples| Relation {
        name,
        mutable,
        tuples,
    };
    let job = JOBS[0];
    Instance {
        command: Command { kind, label },
        atoms: [job].iter().chain(&WORKERS[..workers]).copied().collect(),
        states: states
            .iter()
            .map(|(holders, done)| Valuation {
                relations: vec![
                    relation("Job", false, vec![vec![job]]),
                    relation(
                        "Worker",
                        false,
                        WORKERS[..workers].iter().map(|atom| vec![*atom]).collect(),
                    ),
                    relation(
                        "Worker.job",
                        true,
                        holders.iter().map(|w| vec![WORKERS[*w], job]).collect(),
                    ),
                    relation("Done", true, done.then(|| vec![job]).into_iter().collect()),
                ],
            })
            .collect(),
        loop_start,
    }
}

/// What a reviewer recorded for `check TakenIsDelivered` in `FAIR_TEXT`. It repeats the source
/// text so that a later edit is detected.
pub fn reviewed_mapping() -> Mapping<'static> {
    let reviewed = |id, line, text| Reviewed {
        id,
        location: Location { file: FILE, line },
        text,
    };
    let fact = |id, line, text, correspondence| FactBinding {
        declaration: reviewed(id, line, text),
        correspondence,
    };
    let predicate = |predicate, atom, observation| PredicateMapping {
        predicate,
        atom,
        observation,
    };
    Mapping {
        model: "Dispatch { workers: 1, jobs: 1 }",
        sources: vec![Source {
            file: FILE,
            revision: "r1",
        }],
        predicates: vec![
            predicate("Taken", "Atom::Taken", "a worker in State::held has a job"),
            predicate("Delivered", "Atom::Delivered", "a job in State::done"),
            predicate("Idle", "Atom::Idle", "no worker in State::held has a job"),
        ],
        actions: vec![],
        tests: vec![TestBinding {
            declaration: reviewed(
                "TakenIsDelivered",
                43,
                "assert TakenIsDelivered { always (Taken implies eventually Delivered) }",
            ),
            requirement_ids: vec!["REQ-DELIVERY"],
            test: "taken_jobs_are_delivered",
            property: Property::Response {
                trigger: "Taken",
                response: "Delivered",
            },
            formula: "G(Taken -> F Delivered)",
            scope: Scope {
                terminal: TerminalSemantics::InfinitePathsOnly,
                idling: Idling::AtEveryState,
            },
            assumptions: vec!["ReturnToIdle"],
        }],
        assumptions: vec![AssumptionBinding {
            declaration: reviewed(
                "ReturnToIdle",
                61,
                "fact ReturnToIdle { always eventually Idle }",
            ),
            assumption: Assumption::Justice("Idle"),
        }],
        facts: vec![
            fact("Job", 5, "sig Job {}", "indexes of State::done"),
            fact(
                "Worker",
                6,
                "sig Worker { var job: lone Job }",
                "indexes and values of State::held",
            ),
            fact("Done", 7, "var sig Done in Job {}", "State::done"),
            fact("Taken", 10, "pred Taken { some job }", "Atom::Taken"),
            fact(
                "Delivered",
                11,
                "pred Delivered { some Done }",
                "Atom::Delivered",
            ),
            fact("Idle", 12, "pred Idle { no job }", "Atom::Idle"),
            fact(
                "take",
                14,
                "pred take[w: Worker, j: Job] {\n  no w.job\n  j not in Done\n  \
                 job' = job + w -> j\n  Done' = Done\n}",
                "Action::Take",
            ),
            fact(
                "finish",
                21,
                "pred finish[w: Worker] {\n  some w.job\n  \
                 job' = job - (Worker -> w.job)\n  Done' = Done + w.job\n}",
                "Action::Finish",
            ),
            fact(
                "recall",
                26,
                "pred recall[w: Worker, j: Job] {\n  no w.job\n  j in Done\n  \
                 job' = job + w -> j\n  Done' = Done - j\n}",
                "Action::Recall",
            ),
            fact(
                "wait",
                32,
                "pred wait {\n  job' = job\n  Done' = Done\n}",
                "Action::Wait, a self-loop at every state",
            ),
            fact(
                "Start",
                37,
                "fact Start { no job and no Done }",
                "Dispatch::initial",
            ),
            fact(
                "Steps",
                38,
                "fact Steps {\n  always (wait or (some w: Worker | finish[w] or \
                 some j: Job | take[w, j] or recall[w, j]))\n}",
                "Dispatch::successors",
            ),
            fact(
                "$command",
                52,
                "check TakenIsDelivered for exactly 1 Job, exactly 1 Worker, 5 steps",
                "the test with the same sizes",
            ),
            fact(
                "$scope",
                52,
                "exactly 1 Job, exactly 1 Worker, 5 steps",
                "Dispatch { workers: 1, jobs: 1 }",
            ),
            fact(
                "$steps",
                52,
                "5 steps",
                "none, the Rust check has no horizon",
            ),
            fact(
                "$int",
                52,
                "default: 4 int",
                "none, the module uses no integers",
            ),
        ],
    }
}
