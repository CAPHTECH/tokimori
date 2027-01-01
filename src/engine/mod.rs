use std::{collections::HashMap, hash::Hash};

use crate::{CheckError, Formula, Limits, Model, Path, Resource, SearchResult, Step, Verdict};

mod automaton;
mod product;

pub(crate) fn check<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    let mut states = ModelStates::from_initial(model.initial(), limits.model_states)?;
    let automaton = automaton::Automaton::from_negated(property, limits.automaton_states)?;
    product::check(model, &mut states, &automaton, &limits)
}

pub(crate) fn find_state<M: Model>(model: &M, target: M::Atom, limits: Limits) -> SearchResult<M> {
    let mut states = ModelStates::from_initial(model.initial(), limits.model_states)?;
    let mut parents: Vec<Option<(usize, M::Action)>> = vec![None; states.values.len()];
    let mut current = 0;
    while current < states.values.len() {
        let state = &states.values[current];
        if model.holds(state, &target) {
            let mut states_on_path = vec![state.clone()];
            let mut steps = Vec::new();
            while let Some((parent, action)) = &parents[current] {
                steps.push(Step::Action(action.clone()));
                current = *parent;
                states_on_path.push(states.values[current].clone());
            }
            states_on_path.reverse();
            steps.reverse();
            return Ok(Some(Path {
                states: states_on_path,
                steps,
            }));
        }
        for (action, successor) in model.successors(state) {
            let successor = states.register(successor)?;
            if successor == parents.len() {
                parents.push(Some((current, action)));
            }
        }
        current += 1;
    }
    Ok(None)
}

fn ensure_room(count: usize, limit: Option<usize>, resource: Resource) -> Result<(), CheckError> {
    if let Some(limit) = limit.filter(|&limit| count >= limit) {
        return Err(CheckError::LimitExceeded { resource, limit });
    }
    Ok(())
}

struct ModelStates<S> {
    values: Vec<S>,
    ids: HashMap<S, usize>,
    limit: Option<usize>,
}

impl<S: Clone + Eq + Hash> ModelStates<S> {
    fn from_initial(initial: Vec<S>, limit: Option<usize>) -> Result<Self, CheckError> {
        if initial.is_empty() {
            return Err(CheckError::EmptyInitial);
        }
        let mut states = Self {
            values: Vec::new(),
            ids: HashMap::new(),
            limit,
        };
        for state in initial {
            states.register(state)?;
        }
        Ok(states)
    }

    fn register(&mut self, state: S) -> Result<usize, CheckError> {
        if let Some(&id) = self.ids.get(&state) {
            return Ok(id);
        }
        let id = self.values.len();
        ensure_room(id, self.limit, Resource::ModelStates)?;
        self.ids.insert(state.clone(), id);
        self.values.push(state);
        Ok(id)
    }
}

pub(crate) fn check_response<M: Model>(
    _model: &M,
    _trigger: M::Atom,
    _response: M::Atom,
    _limits: Limits,
) -> Result<crate::ResponseReport<M::State, M::Action>, CheckError> {
    todo!("Phase B: check the response property and trigger reachability")
}

pub(crate) fn find_terminal<M: Model>(
    _model: &M,
    _unexpected: impl Fn(&M::State) -> bool,
    _limits: Limits,
) -> SearchResult<M> {
    todo!("Phase B: find an unexpected terminal state")
}

pub(crate) fn replay_path<M: Model>(
    _path: &Path<M::State, M::Action>,
    _model: &M,
) -> Result<(), crate::ReplayError>
where
    M::Action: PartialEq,
{
    todo!("Phase B: replay the recorded path")
}

pub(crate) fn replay_lasso<M: Model>(
    _lasso: &crate::Lasso<M::State, M::Action>,
    _model: &M,
) -> Result<(), crate::ReplayError>
where
    M::Action: PartialEq,
{
    todo!("Phase B: replay the recorded lasso")
}

pub(crate) fn check_with_stats<M: Model>(
    _model: &M,
    _property: &Formula<M::Atom>,
    _limits: Limits,
) -> crate::SearchReport<Verdict<M::State, M::Action>> {
    todo!("Phase B: collect statistics during the temporal check")
}

pub(crate) fn find_state_with_stats<M: Model>(
    _model: &M,
    _target: M::Atom,
    _limits: Limits,
) -> crate::SearchReport<Option<Path<M::State, M::Action>>> {
    todo!("Phase B: collect statistics during reachability search")
}
