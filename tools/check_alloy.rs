//! Imports Analyzer traces for `check_alloy.py`. Each input line is a tab-separated record.

use std::fs;
use std::io::{self, BufRead};

use tokimori::alloy::{
    extract, import, Command, CommandKind, Finding, ImportError, Instance, Module, Relation,
    Valuation,
};
use tokimori::mapping::{Idling, Meaning};
use tokimori::{
    atom, check_fair_with_options, CheckOptions, FairVerdict, Fairness, Lasso, TerminalSemantics,
};

#[path = "../../dispatch.rs"]
mod dispatch;
use dispatch::{Action, Atom, Dispatch, State};

fn command<'a>(kind: &str, label: &'a str) -> Command<'a> {
    let kind = match kind {
        "check" => CommandKind::Check,
        "run" => CommandKind::Run,
        other => panic!("unknown kind {other}"),
    };
    Command { kind, label }
}

/// Prints the meaning of the command's target and the text of every bound.
fn inventory(text: &str, command: Command<'_>) {
    let module = Module {
        file: "dispatch.als",
        revision: "checked",
        text,
    };
    let inventory = extract(&module, command, Idling::AtEveryState).expect("read the module");
    let mut row = vec!["inventory".to_owned()];
    let command = inventory
        .declarations
        .iter()
        .position(|d| d.id == "$command");
    for declaration in &inventory.declarations[command.expect("a command")..] {
        row.push(declaration.text.replace('\n', " "));
    }
    let properties = inventory
        .declarations
        .iter()
        .filter_map(|d| match &d.meaning {
            Meaning::Property { property, .. } => Some(format!("{property:?}")),
            Meaning::Unsupported { .. } => Some("Unsupported".to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>();
    row.push(properties.join("; "));
    println!("{}", row.join("\t"));
}

/// Prints a lasso with the atoms that each part of a state stands for.
fn lasso(name: &str, lasso: &Lasso<State, Action>) {
    let state = |state: &State| {
        let held = state.held.iter().enumerate();
        let held = held.filter_map(|(w, job)| job.map(|j| format!("Worker${w}->Job${j}")));
        let done = state.done.iter().enumerate();
        let done = done
            .filter(|(_, done)| **done)
            .map(|(j, _)| format!("Job${j}"));
        held.chain(done).collect::<Vec<_>>().join(" ")
    };
    println!(
        "{name}\t{}\t{}\t{:?}",
        lasso.loop_start,
        lasso
            .path
            .states
            .iter()
            .map(state)
            .collect::<Vec<_>>()
            .join("|"),
        lasso.path.steps
    );
}

fn trace(model: &Dispatch, instance: &Instance<'_>) {
    let imported = |finish: Option<(usize, Action)>| {
        import(
            model,
            instance.command,
            instance,
            |valuation| model.states(valuation),
            |step| finish.and_then(|(at, action)| (at == step).then_some(action)),
        )
    };
    let mut result = imported(None);
    if let Err(ImportError::AmbiguousStep { step }) = result {
        println!("ambiguous\t{step}");
        // The module does not identify the worker, so each answer must work.
        assert!(imported(Some((step, Action::Finish(1)))).is_ok());
        result = imported(Some((step, Action::Finish(0))));
    }
    match result.expect("import the trace") {
        Finding::Counterexample(found) => lasso("counterexample", &found),
        Finding::Example(found) => lasso("example", &found),
    }
}

/// Checks the assertion on the Rust model.
fn verdict(model: &Dispatch, assertion: &str, fair: bool) {
    let formula = match assertion {
        "OneHolder" => atom(Atom::Exclusive).globally(),
        "TakenIsDelivered" => atom(Atom::Taken)
            .implies(atom(Atom::Delivered).eventually())
            .globally(),
        other => panic!("unknown assertion {other}"),
    };
    let fairness = fair.then_some(Fairness::Justice(Atom::Idle));
    let options = CheckOptions {
        terminal: TerminalSemantics::InfinitePathsOnly,
        ..CheckOptions::default()
    };
    let verdict = check_fair_with_options(model, &formula, fairness.as_slice(), options);
    println!(
        "verdict\t{}",
        match verdict.expect("finish the check") {
            FairVerdict::Holds => "Holds",
            FairVerdict::Violated(_) => "Violated",
            FairVerdict::NoFairExecutions => "NoFairExecutions",
        }
    );
}

fn main() {
    let input = io::stdin()
        .lock()
        .lines()
        .collect::<Result<Vec<_>, _>>()
        .expect("read the input");
    let mut lines = input
        .iter()
        .map(|line| line.split('\t').collect::<Vec<_>>());
    while let Some(line) = lines.next() {
        let workers = |text: &str| Dispatch {
            workers: text.parse().expect("a number of workers"),
            jobs: 1,
        };
        match line[..] {
            ["inventory", path, kind, label] => {
                let text = fs::read_to_string(path).expect("read the module file");
                inventory(&text, command(kind, label));
            }
            ["verdict", count, assertion, fair] => {
                verdict(&workers(count), assertion, fair == "fair");
            }
            ["trace", count, kind, label, loop_start, ref atoms @ ..] => {
                let mut instance = Instance {
                    command: command(kind, label),
                    atoms: atoms.to_vec(),
                    states: vec![],
                    loop_start: loop_start.parse().expect("a loop entry"),
                };
                for line in lines.by_ref() {
                    match line[..] {
                        ["state"] => instance.states.push(Valuation::default()),
                        ["relation", name, mutable, ref tuples @ ..] => {
                            let state = instance.states.last_mut().expect("a state");
                            state.relations.push(Relation {
                                name,
                                mutable: mutable == "var",
                                tuples: tuples.iter().map(|t| t.split(' ').collect()).collect(),
                            });
                        }
                        ["end"] => break,
                        _ => panic!("unexpected line {line:?}"),
                    }
                }
                trace(&workers(count), &instance);
            }
            _ => panic!("unexpected line {line:?}"),
        }
    }
}
