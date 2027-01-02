use std::collections::{HashMap, HashSet};

use crate::alloy::{Command, CommandKind, Finding, ImportError, Instance, Relation, Valuation};
use crate::{Lasso, Model, Path, Step};

pub(in crate::alloy) fn import<M: Model>(
    model: &M,
    expected: Command<'_>,
    instance: &Instance<'_>,
    state_fn: impl Fn(&Valuation<'_>) -> Vec<M::State>,
    evidence: impl Fn(usize) -> Option<M::Action>,
) -> Result<Finding<M::State, M::Action>, ImportError>
where
    M::Action: PartialEq,
{
    if instance.command != expected {
        return Err(ImportError::CommandMismatch);
    }
    check_structure(instance)?;

    let mut states = Vec::with_capacity(instance.states.len() + 1);
    for (index, valuation) in instance.states.iter().enumerate() {
        states.push(only_state(state_fn(valuation), index)?);
    }
    states.push(states[instance.loop_start].clone());

    let mut steps = Vec::with_capacity(instance.states.len());
    for (step, pair) in states.windows(2).enumerate() {
        let action = find_action(model, &pair[0], &pair[1], step, &evidence)?;
        steps.push(Step::Action(action));
    }

    let lasso = Lasso {
        path: Path { states, steps },
        loop_start: instance.loop_start,
    };
    lasso.replay(model).map_err(ImportError::Replay)?;
    Ok(match expected.kind {
        CommandKind::Check => Finding::Counterexample(lasso),
        CommandKind::Run => Finding::Example(lasso),
    })
}

fn only_state<S>(states: Vec<S>, state: usize) -> Result<S, ImportError> {
    let mut states = states.into_iter();
    match (states.next(), states.next()) {
        (None, _) => Err(ImportError::MissingState { state }),
        (Some(only), None) => Ok(only),
        (Some(_), Some(_)) => Err(ImportError::AmbiguousState { state }),
    }
}

fn find_action<M: Model>(
    model: &M,
    from: &M::State,
    to: &M::State,
    step: usize,
    evidence: impl Fn(usize) -> Option<M::Action>,
) -> Result<M::Action, ImportError>
where
    M::Action: PartialEq,
{
    let mut actions = model
        .successors(from)
        .into_iter()
        .filter(|(_, target)| target == to)
        .map(|(action, _)| action);
    let first = actions
        .next()
        .ok_or(ImportError::MissingTransition { step })?;
    match evidence(step) {
        Some(supplied) => std::iter::once(first)
            .chain(actions)
            .find(|action| *action == supplied)
            .ok_or(ImportError::ActionMismatch { step }),
        None if actions.any(|action| action != first) => Err(ImportError::AmbiguousStep { step }),
        None => Ok(first),
    }
}

/// Checks everything that the mapping functions can rely on.
fn check_structure(instance: &Instance<'_>) -> Result<(), ImportError> {
    let first = instance.states.first().ok_or(ImportError::EmptyTrace)?;
    if instance.loop_start >= instance.states.len() {
        return Err(ImportError::InvalidLoopStart {
            index: instance.loop_start,
        });
    }
    let mut atoms = HashSet::new();
    for atom in &instance.atoms {
        if !atoms.insert(*atom) {
            return Err(ImportError::DuplicateAtom {
                atom: (*atom).to_owned(),
            });
        }
    }

    let initial = first.relations.iter().map(|r| (r.name, r)).collect();
    let mut checker = Checker {
        atoms,
        first,
        initial,
        constants: HashMap::new(),
        lengths: HashMap::new(),
    };
    for (state, valuation) in instance.states.iter().enumerate() {
        checker.relations(state, valuation)?;
        for relation in &valuation.relations {
            checker.tuples(state, relation)?;
            checker.constancy(state, relation)?;
        }
    }
    Ok(())
}

struct Checker<'i, 'a> {
    atoms: HashSet<&'a str>,
    first: &'i Valuation<'a>,
    /// The relations of the first state by name.
    initial: HashMap<&'a str, &'i Relation<'a>>,
    /// The tuples of each immutable relation in the first state.
    constants: HashMap<&'a str, HashSet<&'i [&'a str]>>,
    /// The tuple length of each relation that has had a tuple.
    lengths: HashMap<&'a str, usize>,
}

impl<'i, 'a> Checker<'i, 'a> {
    fn relations(&self, state: usize, valuation: &Valuation<'a>) -> Result<(), ImportError> {
        let mut names = HashSet::new();
        for relation in &valuation.relations {
            if !names.insert(relation.name) {
                return Err(ImportError::DuplicateRelation {
                    state,
                    relation: relation.name.to_owned(),
                });
            }
        }
        let differs = |relation: &&Relation<'_>| {
            !self
                .initial
                .get(relation.name)
                .is_some_and(|initial| initial.mutable == relation.mutable)
        };
        let absent = |relation: &&Relation<'_>| !names.contains(relation.name);
        let mismatched = valuation
            .relations
            .iter()
            .find(differs)
            .or_else(|| self.first.relations.iter().find(absent));
        match mismatched {
            Some(relation) => Err(ImportError::RelationMismatch {
                state,
                relation: relation.name.to_owned(),
            }),
            None => Ok(()),
        }
    }

    fn tuples(&mut self, state: usize, relation: &Relation<'a>) -> Result<(), ImportError> {
        let Some(first) = relation.tuples.first() else {
            return Ok(());
        };
        let length = *self.lengths.entry(relation.name).or_insert(first.len());
        for tuple in &relation.tuples {
            if tuple.is_empty() || tuple.len() != length {
                return Err(ImportError::InvalidTuple {
                    state,
                    relation: relation.name.to_owned(),
                });
            }
            if let Some(atom) = tuple.iter().find(|atom| !self.atoms.contains(*atom)) {
                return Err(ImportError::UnknownAtom {
                    state,
                    relation: relation.name.to_owned(),
                    atom: (*atom).to_owned(),
                });
            }
        }
        Ok(())
    }

    fn constancy(&mut self, state: usize, relation: &'i Relation<'a>) -> Result<(), ImportError> {
        if relation.mutable {
            return Ok(());
        }
        let tuples: HashSet<_> = relation.tuples.iter().map(Vec::as_slice).collect();
        if *self
            .constants
            .entry(relation.name)
            .or_insert_with(|| tuples.clone())
            == tuples
        {
            return Ok(());
        }
        Err(ImportError::ChangedConstant {
            state,
            relation: relation.name.to_owned(),
        })
    }
}
