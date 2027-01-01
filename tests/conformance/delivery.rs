use super::{assert_check, replay_path, Expr};
use tokimori::{find_state, Model};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Idle,
    Pending,
    Retrying,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Submit,
    DeferOnce,
    Finish,
}

enum Delivery {
    Normal,
    RetryForever,
    NoSubmission,
}

impl Delivery {
    // The transition example and its two mutations from docs/delivery.md.
    fn apply(&self, phase: Phase, command: Command) -> Option<Phase> {
        use Command::*;
        use Phase::*;
        match (phase, command) {
            (Idle, Submit) if !matches!(self, Self::NoSubmission) => Some(Pending),
            (Pending, DeferOnce) => Some(Retrying),
            (Retrying, Finish) if matches!(self, Self::RetryForever) => Some(Retrying),
            (Pending | Retrying, Finish) => Some(Done),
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

    fn successors(&self, phase: &Phase) -> Vec<(Command, Phase)> {
        [Command::Submit, Command::DeferOnce, Command::Finish]
            .into_iter()
            .filter_map(|command| self.apply(*phase, command).map(|next| (command, next)))
            .collect()
    }

    fn holds(&self, phase: &Phase, atom: &Phase) -> bool {
        phase == atom
    }
}

#[test]
fn req_delivery_01_and_trigger_reachability() {
    use Expr::*;
    use Phase::*;
    let response =
        Globally(Implies(Atom(Pending).into(), Eventually(Atom(Done).into()).into()).into());

    for (model, expected, trigger, context) in [
        (Delivery::Normal, true, true, "normal processing"),
        (
            Delivery::RetryForever,
            false,
            true,
            "finish leaves the job retrying",
        ),
        (
            Delivery::NoSubmission,
            true,
            false,
            "submission is disabled",
        ),
    ] {
        assert_check(
            &model,
            &response,
            expected,
            &format!("REQ_DELIVERY_01: {context}"),
        );
        let pending = find_state(&model, Pending).unwrap();
        assert_eq!(
            pending.is_some(),
            trigger,
            "REQ_DELIVERY_01 trigger: {context}"
        );
        if let Some(path) = pending {
            replay_path(&model, &path).unwrap();
            assert_eq!(path.states.last(), Some(&Pending));
        }
    }
    let retry = find_state(&Delivery::Normal, Retrying)
        .unwrap()
        .expect("retry is possible");
    replay_path(&Delivery::Normal, &retry).unwrap();
    assert_eq!(retry.states.last(), Some(&Retrying));
}
