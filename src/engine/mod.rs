use std::{collections::HashMap, hash::Hash};

use crate::{
    atom, CheckError, CheckOptions, FairResponseReport, FairVerdict, Fairness, Formula, Lasso,
    Limits, Model, Path, ReplayError, Resource, ResponseReport, SearchReport, SearchResult,
    SearchStats, Step, Verdict,
};

use self::automaton::Automaton;

mod automaton;
mod product;

pub(crate) fn check<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    check_with_stats(model, property, limits).result
}

pub(crate) fn check_with_options<M: Model>(
    _model: &M,
    _property: &Formula<M::Atom>,
    _options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError> {
    todo!("implement temporal checking with options")
}

pub(crate) fn check_fair<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
    limits: Limits,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    if fairness.is_empty() {
        return check(model, property, limits).map(|verdict| match verdict {
            Verdict::Holds => FairVerdict::Holds,
            Verdict::Violated(witness) => FairVerdict::Violated(witness),
        });
    }

    let search = |property: &Formula<M::Atom>| {
        search_with_automaton(model, property, &limits, |states, automaton, stats| {
            product::find_fair_violation(model, states, automaton, &limits, stats, fairness)
        })
        .result
    };
    if let Some(witness) = search(property)? {
        return Ok(FairVerdict::Violated(witness));
    }
    if fairness
        .iter()
        .all(|assumption| !matches!(assumption, Fairness::Justice(_)))
        || search(&Formula::falsity())?.is_some()
    {
        return Ok(FairVerdict::Holds);
    }
    Ok(FairVerdict::NoFairExecutions)
}

pub(crate) fn check_fair_with_options<M: Model>(
    _model: &M,
    _property: &Formula<M::Atom>,
    _fairness: &[Fairness<M::Atom, M::Action>],
    _options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    todo!("implement fair temporal checking with options")
}

pub(crate) fn find_state<M: Model>(model: &M, target: M::Atom, limits: Limits) -> SearchResult<M> {
    find_state_with_stats(model, target, limits).result
}

enum SearchTarget<'a, M: Model> {
    Atom(M::Atom),
    Terminal(&'a dyn Fn(&M::State) -> bool),
}

fn search_model<M: Model>(
    model: &M,
    target: SearchTarget<'_, M>,
    states: &mut ModelStates<M::State>,
    stats: &mut SearchStats,
) -> SearchResult<M> {
    let mut parents: Vec<Option<(usize, M::Action)>> = vec![None; states.values.len()];
    let mut current = 0;
    loop {
        let Some(state) = states.values.get(current) else {
            return Ok(None);
        };
        if matches!(&target, SearchTarget::Atom(atom) if model.holds(state, atom)) {
            break;
        }
        let successors = model.successors(state);
        stats.model_transitions += successors.len();
        if successors.is_empty()
            && matches!(&target, SearchTarget::Terminal(unexpected) if unexpected(state))
        {
            break;
        }
        for (action, successor) in successors {
            let successor = states.register(successor)?;
            if successor == parents.len() {
                parents.push(Some((current, action)));
            }
        }
        current += 1;
    }

    let mut states_on_path = vec![states.values[current].clone()];
    let mut steps = Vec::new();
    while let Some((parent, action)) = &parents[current] {
        steps.push(Step::Action(action.clone()));
        current = *parent;
        states_on_path.push(states.values[current].clone());
    }
    states_on_path.reverse();
    steps.reverse();
    Ok(Some(Path {
        states: states_on_path,
        steps,
    }))
}

fn search_with_model_states<M: Model, T>(
    model: &M,
    limit: Option<usize>,
    search: impl FnOnce(&mut ModelStates<M::State>, &mut SearchStats) -> Result<T, CheckError>,
) -> SearchReport<T> {
    let mut states = ModelStates::new(limit);
    let mut stats = SearchStats::default();
    let result = states
        .register_initial(model.initial())
        .and_then(|()| search(&mut states, &mut stats));
    stats.model_states = states.values.len();
    SearchReport { result, stats }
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
    #[cfg(test)]
    fn from_initial(initial: Vec<S>, limit: Option<usize>) -> Result<Self, CheckError> {
        let mut states = Self::new(limit);
        states.register_initial(initial)?;
        Ok(states)
    }

    fn new(limit: Option<usize>) -> Self {
        Self {
            values: Vec::new(),
            ids: HashMap::new(),
            limit,
        }
    }

    fn register_initial(&mut self, initial: Vec<S>) -> Result<(), CheckError> {
        if initial.is_empty() {
            return Err(CheckError::EmptyInitial);
        }
        for state in initial {
            self.register(state)?;
        }
        Ok(())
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
    model: &M,
    trigger: M::Atom,
    response: M::Atom,
    limits: Limits,
) -> Result<ResponseReport<M::State, M::Action>, CheckError> {
    let property = atom(trigger.clone())
        .implies(atom(response).eventually())
        .globally();
    let verdict = check(model, &property, limits.clone())?;
    let trigger_path = find_state(model, trigger, limits)?;
    Ok(ResponseReport {
        verdict,
        trigger_path,
    })
}

pub(crate) fn check_response_fair_with_options<M: Model>(
    _model: &M,
    _trigger: M::Atom,
    _response: M::Atom,
    _fairness: &[Fairness<M::Atom, M::Action>],
    _options: CheckOptions,
) -> Result<FairResponseReport<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    todo!("implement fair response checking with options")
}

pub(crate) fn find_terminal<M: Model>(
    model: &M,
    unexpected: impl Fn(&M::State) -> bool,
    limits: Limits,
) -> SearchResult<M> {
    search_with_model_states(model, limits.model_states, |states, stats| {
        search_model(model, SearchTarget::Terminal(&unexpected), states, stats)
    })
    .result
}

pub(crate) fn replay_path<M: Model>(
    path: &Path<M::State, M::Action>,
    model: &M,
) -> Result<(), ReplayError>
where
    M::Action: PartialEq,
{
    if path.states.len().checked_sub(1) != Some(path.steps.len()) {
        return Err(ReplayError::InvalidLength);
    }
    if !model.initial().contains(&path.states[0]) {
        return Err(ReplayError::InvalidInitial);
    }
    for (index, (states, step)) in path.states.windows(2).zip(&path.steps).enumerate() {
        let state = &states[0];
        let target = &states[1];
        match step {
            Step::Action(expected) => {
                if !model
                    .successors(state)
                    .iter()
                    .any(|(action, successor)| action == expected && successor == target)
                {
                    return Err(ReplayError::InvalidStep { index });
                }
            }
            Step::Stutter if state != target || !model.successors(state).is_empty() => {
                return Err(ReplayError::InvalidStutter { index });
            }
            Step::Stutter => {}
        }
    }
    Ok(())
}

pub(crate) fn replay_lasso<M: Model>(
    lasso: &Lasso<M::State, M::Action>,
    model: &M,
) -> Result<(), ReplayError>
where
    M::Action: PartialEq,
{
    replay_path(&lasso.path, model)?;
    if lasso.loop_start >= lasso.path.steps.len() {
        return Err(ReplayError::InvalidLoopStart {
            index: lasso.loop_start,
        });
    }
    if lasso.path.states.last() != Some(&lasso.path.states[lasso.loop_start]) {
        return Err(ReplayError::LoopNotClosed);
    }
    Ok(())
}

pub(crate) fn check_with_stats<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> SearchReport<Verdict<M::State, M::Action>> {
    search_with_automaton(model, property, &limits, |states, automaton, stats| {
        product::check_with_stats(model, states, automaton, &limits, stats)
    })
}

fn search_with_automaton<M: Model, T>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: &Limits,
    search: impl FnOnce(
        &mut ModelStates<M::State>,
        &Automaton<&M::Atom>,
        &mut SearchStats,
    ) -> Result<T, CheckError>,
) -> SearchReport<T> {
    search_with_model_states(model, limits.model_states, |states, stats| {
        let automaton =
            Automaton::from_negated_with_stats(property, limits.automaton_states, stats)?;
        search(states, &automaton, stats)
    })
}

pub(crate) fn find_state_with_stats<M: Model>(
    model: &M,
    target: M::Atom,
    limits: Limits,
) -> SearchReport<Option<Path<M::State, M::Action>>> {
    search_with_model_states(model, limits.model_states, |states, stats| {
        search_model(model, SearchTarget::Atom(target), states, stats)
    })
}
