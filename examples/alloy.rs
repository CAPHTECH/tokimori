//! Reviews an Alloy assertion, checks it on a Rust model and replays two recorded Alloy traces.
//!
//! This runs without the Analyzer. Alloy 6.2.0 found the traces. `tools/check_alloy.py` repeats
//! that comparison.

use tokimori::alloy::{extract, import, Command, CommandKind, Finding, Module};
use tokimori::mapping::{validate, Idling};
use tokimori::{
    atom, check_fair_with_options, CheckOptions, FairVerdict, Fairness, TerminalSemantics,
};

#[path = "alloy/dispatch.rs"]
mod dispatch;
use dispatch::{Action, Atom, Dispatch, State, FAIR_TEXT, FILE};

/// Checks `TakenIsDelivered` for one worker and one job.
fn taken_jobs_are_delivered(fairness: &[Fairness<Atom, Action>]) -> FairVerdict<State, Action> {
    check_fair_with_options(
        &Dispatch {
            workers: 1,
            jobs: 1,
        },
        &atom(Atom::Taken)
            .implies(atom(Atom::Delivered).eventually())
            .globally(),
        fairness,
        CheckOptions {
            terminal: TerminalSemantics::InfinitePathsOnly,
            ..CheckOptions::default()
        },
    )
    .expect("finish the check")
}

fn main() {
    let command = Command {
        kind: CommandKind::Check,
        label: "TakenIsDelivered",
    };
    let extracted = |text| {
        let module = Module {
            file: FILE,
            revision: "r1",
            text,
        };
        // `wait` leaves every state unchanged.
        extract(&module, command, Idling::AtEveryState).expect("read the module")
    };

    // 1. Every declaration that the command depends on has a current review.
    let reviewed = dispatch::reviewed_mapping();
    validate(&extracted(FAIR_TEXT), &reviewed).expect("validate the reviewed mapping");
    println!("mapping: complete for {FILE}");

    // 2. The property holds on the Rust model under the mapped assumption.
    let verdict = taken_jobs_are_delivered(&[Fairness::Justice(Atom::Idle)]);
    assert_eq!(verdict, FairVerdict::Holds);
    println!("verdict: TakenIsDelivered holds under ReturnToIdle");

    // 3. Without the fact, the Analyzer and the Rust model each find a counterexample.
    assert!(matches!(
        taken_jobs_are_delivered(&[]),
        FairVerdict::Violated(_)
    ));
    let model = Dispatch {
        workers: 1,
        jobs: 1,
    };
    let counterexample = dispatch::trace(
        CommandKind::Check,
        command.label,
        1,
        &[(&[], false), (&[0], false)],
        1,
    );
    let Ok(Finding::Counterexample(lasso)) = import(
        &model,
        command,
        &counterexample,
        |v| model.states(v),
        |_| None,
    ) else {
        panic!("the Analyzer's counterexample should replay");
    };
    println!(
        "counterexample: {:?}, then back to state {}",
        lasso.path.steps, lasso.loop_start
    );

    // 4. An example found by `run` is a separate kind of finding. This one has a longer cycle.
    let recurring = Command {
        kind: CommandKind::Run,
        label: "recurring",
    };
    let example = dispatch::trace(
        recurring.kind,
        recurring.label,
        1,
        &[(&[], false), (&[0], false), (&[], true)],
        1,
    );
    let Ok(Finding::Example(lasso)) =
        import(&model, recurring, &example, |v| model.states(v), |_| None)
    else {
        panic!("the Analyzer's example should replay");
    };
    println!(
        "example: {:?}, then back to state {}",
        lasso.path.steps, lasso.loop_start
    );

    // A wider scope needs another review, even if the property is unchanged.
    let wider = FAIR_TEXT.replace(
        "check TakenIsDelivered for exactly 1 Job, exactly 1 Worker",
        "check TakenIsDelivered for exactly 1 Job, exactly 2 Worker",
    );
    for diagnostic in validate(&extracted(&wider), &reviewed).expect_err("the review is stale") {
        println!("wider: {diagnostic}");
    }
}
