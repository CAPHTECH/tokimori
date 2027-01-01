use std::{cell::RefCell, collections::HashMap, hash::Hash};

use crate::{
    atom, CheckError, CheckOptions, FairResponseReport, FairTrigger, FairVerdict, Fairness,
    Formula, Lasso, Limits, Model, Path, ReplayError, Resource, ResponseReport, SearchReport,
    SearchResult, SearchStats, Step, TerminalSemantics, Verdict,
};

use self::automaton::Automaton;

mod automaton;
mod product;

type Violation<M> = Option<Lasso<<M as Model>::State, <M as Model>::Action>>;

pub(crate) fn check<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    check_with_stats(model, property, limits).result
}

pub(crate) fn check_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError> {
    let search = |property: &Formula<M::Atom>| find_violation(model, property, &options).result;
    check_executions::<M>(
        search(property)?,
        options.terminal == TerminalSemantics::InfinitePathsOnly,
        search,
    )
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
    check_fair_with_options(
        model,
        property,
        fairness,
        CheckOptions {
            terminal: TerminalSemantics::Stutter,
            limits,
        },
    )
}

pub(crate) fn check_fair_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    let check_existence = options.terminal == TerminalSemantics::InfinitePathsOnly
        || fairness
            .iter()
            .any(|assumption| matches!(assumption, Fairness::Justice(_)));
    let search =
        |property: &Formula<M::Atom>| find_fair_violation(model, property, fairness, &options);
    check_executions::<M>(search(property)?, check_existence, search)
}

fn check_executions<M: Model>(
    violation: Violation<M>,
    check_existence: bool,
    find_execution: impl FnOnce(&Formula<M::Atom>) -> Result<Violation<M>, CheckError>,
) -> Result<FairVerdict<M::State, M::Action>, CheckError> {
    if let Some(witness) = violation {
        return Ok(FairVerdict::Violated(witness));
    }
    if check_existence && find_execution(&Formula::falsity())?.is_none() {
        return Ok(FairVerdict::NoFairExecutions);
    }
    Ok(FairVerdict::Holds)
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
    model: &M,
    trigger: M::Atom,
    response: M::Atom,
    fairness: &[Fairness<M::Atom, M::Action>],
    options: CheckOptions,
) -> Result<FairResponseReport<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    let property = atom(trigger.clone())
        .implies(atom(response).eventually())
        .globally();
    let verdict = check_fair_with_options(model, &property, fairness, options.clone())?;
    let trigger = if let FairVerdict::Violated(witness) = &verdict {
        FairTrigger::ReachableOnFairExecution(witness.clone())
    } else if let Some(path) = find_state(model, trigger.clone(), options.limits.clone())? {
        let witness = if matches!(verdict, FairVerdict::Holds) {
            find_fair_violation(model, &atom(trigger).not().globally(), fairness, &options)?
        } else {
            None
        };
        witness.map_or(
            FairTrigger::ReachableWithoutFairContinuation(path),
            FairTrigger::ReachableOnFairExecution,
        )
    } else {
        FairTrigger::Unreachable
    };
    Ok(FairResponseReport { verdict, trigger })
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
    let options = CheckOptions {
        terminal: TerminalSemantics::Stutter,
        limits,
    };
    let SearchReport { result, stats } = find_violation(model, property, &options);
    SearchReport {
        result: result.map(|witness| witness.map_or(Verdict::Holds, Verdict::Violated)),
        stats,
    }
}

fn find_violation<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: &CheckOptions,
) -> SearchReport<Violation<M>> {
    search_with_automaton(
        model,
        property,
        &options.limits,
        |states, automaton, stats| {
            product::find_violation(model, states, automaton, options, stats)
        },
    )
}

fn find_fair_violation<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
    options: &CheckOptions,
) -> Result<Violation<M>, CheckError>
where
    M::Action: Eq,
{
    if fairness.is_empty() {
        return find_violation(model, property, options).result;
    }
    search_with_automaton(
        model,
        property,
        &options.limits,
        |states, automaton, stats| {
            product::find_fair_violation(model, states, automaton, options, stats, fairness)
        },
    )
    .result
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

type SuccessorLists<M> =
    HashMap<<M as Model>::State, Vec<(<M as Model>::Action, <M as Model>::State)>>;

pub(crate) struct SuccessorCache<M: Model> {
    lists: RefCell<SuccessorLists<M>>,
}

impl<M: Model> SuccessorCache<M> {
    pub(crate) fn new() -> Self {
        Self {
            lists: RefCell::new(HashMap::new()),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.lists.get_mut().clear();
    }

    pub(crate) fn cached_states(&self) -> usize {
        self.lists.borrow().len()
    }

    pub(crate) fn get(&self, model: &M, state: &M::State) -> Vec<(M::Action, M::State)> {
        if let Some(list) = self.lists.borrow().get(state) {
            return list.clone();
        }
        let list = model.successors(state);
        self.lists.borrow_mut().insert(state.clone(), list.clone());
        list
    }
}

pub(crate) fn check_minimized<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    let violation = find_minimized_violation(model, property, &CheckOptions::default())?;
    Ok(violation.map_or(Verdict::Holds, Verdict::Violated))
}

pub(crate) fn check_minimized_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError> {
    check_executions::<M>(
        find_minimized_violation(model, property, &options)?,
        options.terminal == TerminalSemantics::InfinitePathsOnly,
        |property| find_violation(model, property, &options).result,
    )
}

fn find_minimized_violation<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: &CheckOptions,
) -> Result<Violation<M>, CheckError> {
    search_with_automaton(
        model,
        property,
        &options.limits,
        |states, automaton, stats| {
            product::find_minimized_violation(model, states, automaton, options, stats)
        },
    )
    .result
}

pub(crate) fn compact_lasso<M: Model>(
    lasso: &Lasso<M::State, M::Action>,
    model: &M,
) -> Result<Lasso<M::State, M::Action>, ReplayError>
where
    M::Action: Eq,
{
    replay_lasso(lasso, model)?;
    let Path { states, steps } = &lasso.path;
    let same_symbol =
        |left: usize, right: usize| states[left] == states[right] && steps[left] == steps[right];
    let start = lasso.loop_start;
    let period = least_period(steps.len() - start, |left, right| {
        same_symbol(start + left, start + right)
    });

    let mut loop_start = start;
    while loop_start > 0 && same_symbol(loop_start - 1, loop_start - 1 + period) {
        loop_start -= 1;
    }
    let end = loop_start + period;
    Ok(Lasso {
        path: Path {
            states: states[..=end].to_vec(),
            steps: steps[..end].to_vec(),
        },
        loop_start,
    })
}

fn least_period(length: usize, same_symbol: impl Fn(usize, usize) -> bool) -> usize {
    // The KMP prefix table records the longest proper prefix that is also a suffix.
    let mut borders = vec![0; length];
    for index in 1..length {
        let mut matched = borders[index - 1];
        while matched > 0 && !same_symbol(index, matched) {
            matched = borders[matched - 1];
        }
        if same_symbol(index, matched) {
            matched += 1;
        }
        borders[index] = matched;
    }
    let period = length - borders[length - 1];
    if length.is_multiple_of(period) {
        period
    } else {
        length
    }
}
