//! The model behind `outbox_spec.rs`. An outbox retries one message until it is acknowledged,
//! and any state can idle.

use tokimori::Model;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Empty,
    Queued,
    Sending,
    Delivered,
    Halted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct State {
    phase: Phase,
    held: u8,
    copies: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Idle,
    Enqueue,
    Send,
    Fail,
    Ack,
    Halt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seen {
    In(Phase),
    Running,
    Settled,
    WithinCapacity,
    Duplicated,
    Retracted,
}

pub struct Outbox {
    pub capacity: u8,
}

impl Model for Outbox {
    type State = State;
    type Action = Action;
    type Atom = Seen;

    fn initial(&self) -> Vec<State> {
        vec![State {
            phase: Phase::Empty,
            held: 0,
            copies: 0,
        }]
    }

    fn successors(&self, state: &State) -> Vec<(Action, State)> {
        let to = |phase, held, copies| State {
            phase,
            held,
            copies,
        };
        let mut next = vec![(Action::Idle, *state)];
        match state.phase {
            Phase::Empty => {
                next.push((Action::Enqueue, to(Phase::Queued, 1, 0)));
                next.push((Action::Halt, to(Phase::Halted, 0, 0)));
            }
            Phase::Queued => next.push((Action::Send, to(Phase::Sending, state.held, 0))),
            Phase::Sending => {
                next.push((Action::Fail, to(Phase::Queued, state.held, 0)));
                next.push((Action::Ack, to(Phase::Delivered, 0, 1)));
            }
            Phase::Delivered => next.push((Action::Enqueue, to(Phase::Queued, 1, 0))),
            Phase::Halted => {}
        }
        next
    }

    fn holds(&self, state: &State, seen: &Seen) -> bool {
        match seen {
            Seen::In(phase) => state.phase == *phase,
            Seen::Running => state.phase != Phase::Halted,
            Seen::Settled => matches!(state.phase, Phase::Empty | Phase::Delivered),
            Seen::WithinCapacity => state.held <= self.capacity,
            Seen::Duplicated => state.copies > 1,
            Seen::Retracted => state.copies == 0,
        }
    }
}
