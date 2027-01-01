use tokimori::{atom, check, find_state, Lasso, Model, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Idle,
    Pending,
    Retrying,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    Submit,
    DeferOnce,
    Finish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    Normal,
    RetryForever,
    NeverAccept,
}

impl Delivery {
    fn apply(self, phase: Phase, command: Command) -> Option<Phase> {
        use Command::*;
        use Phase::*;

        match (phase, command) {
            (Idle, Submit) if self != Self::NeverAccept => Some(Pending),
            (Pending, DeferOnce) => Some(Retrying),
            (Pending, Finish) => Some(Done),
            (Retrying, Finish) if self == Self::RetryForever => Some(Retrying),
            (Retrying, Finish) => Some(Done),
            _ => None,
        }
    }
}

impl Model for Delivery {
    type State = Phase;
    type Action = Command;
    type Atom = Phase;

    fn initial(&self) -> Vec<Phase> {
        vec![Phase::Idle]
    }

    fn successors(&self, state: &Phase) -> Vec<(Command, Phase)> {
        use Command::*;

        [Submit, DeferOnce, Finish]
            .into_iter()
            .filter_map(|command| self.apply(*state, command).map(|next| (command, next)))
            .collect()
    }

    fn holds(&self, state: &Phase, atom: &Phase) -> bool {
        state == atom
    }
}

fn print_counterexample(lasso: &Lasso<Phase, Command>) {
    println!(
        "  Counterexample (repeat from position {})",
        lasso.loop_start
    );
    for (index, (state, step)) in lasso.path.states.iter().zip(&lasso.path.steps).enumerate() {
        println!("    [{index}] {state:?} --{step:?}-->");
    }
    let last = lasso
        .path
        .states
        .last()
        .expect("the counterexample must have a final state");
    println!("    {last:?} ↩ [{}]", lasso.loop_start);
}

#[cfg(feature = "xiryu")]
fn print_xiryu_trace(model: &Delivery, lasso: &Lasso<Phase, Command>) {
    use tokimori::{xiryu::export_trace, Step};
    use Command::*;
    use Phase::*;

    let trace = export_trace(
        model,
        lasso,
        |state| vec![format!("{state:?}")],
        |from, step, to| {
            let action = match (from, step, to) {
                (Idle, Step::Action(Submit), Pending) => "submit",
                (Pending, Step::Action(DeferOnce), Retrying) => "defer_once",
                (Pending, Step::Action(Finish), Done) => "finish",
                (Retrying, Step::Action(Finish), Done | Retrying) => "finish_retry",
                (Done, Step::Stutter, Done) => "done_loop",
                _ => return Vec::new(),
            };
            vec![action.into()]
        },
    )
    .expect("export the replayed delivery counterexample");
    println!("{trace}");
}

fn main() {
    println!("REQ_DELIVERY_01  G(Pending → F Done)");
    let response = atom(Phase::Pending)
        .implies(atom(Phase::Done).eventually())
        .globally();

    for (label, model, expected_reachable, expected_violation) in [
        ("Normal", Delivery::Normal, true, false),
        ("Retry forever", Delivery::RetryForever, true, true),
        ("Cannot accept", Delivery::NeverAccept, false, false),
    ] {
        let pending =
            find_state(&model, Phase::Pending).expect("check whether Pending is reachable");
        let verdict = check(&model, &response).expect("check the response property");
        assert_eq!(pending.is_some(), expected_reachable, "{label}");
        assert_eq!(
            matches!(&verdict, Verdict::Violated(_)),
            expected_violation,
            "{label}",
        );

        match verdict {
            Verdict::Holds if pending.is_some() => println!("{label}: Pending reached, holds"),
            Verdict::Holds => println!("{label}: Pending unreachable, vacuously holds"),
            Verdict::Violated(lasso) => {
                assert!(lasso.path.states.contains(&Phase::Pending));
                assert!(lasso.path.states[lasso.loop_start..]
                    .iter()
                    .all(|state| *state == Phase::Retrying));
                println!("{label}: Pending is reachable and the response property is violated");
                print_counterexample(&lasso);
                #[cfg(feature = "xiryu")]
                print_xiryu_trace(&model, &lasso);
            }
        }
    }
}
