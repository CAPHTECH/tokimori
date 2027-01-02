//! The model behind `worker_spec.rs`. A worker waits for a resource and finishes once it has it.

use tokimori::Model;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Ready,
    Busy,
    Done,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    Retry,
    Take,
    Hold,
}

pub struct Scheduler;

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
            State::Lost => vec![],
        }
    }

    fn holds(&self, state: &State, atom: &State) -> bool {
        state == atom
    }
}
