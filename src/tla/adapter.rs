use std::collections::{HashMap, HashSet};

use crate::mapping::{self, Declaration, Idling, Inventory, Location, Meaning, Property, Scope};
use crate::{Model, TerminalSemantics};

use super::{Action, Error, ErrorKind, Source};

use config::{Assignment, Config, Selection};
use lexer::{Kind, Token};
use module::{Definition, Level, Module};
use specification::{Conjunct, Specification};

mod config;
mod cursor;
mod lexer;
mod module;
mod specification;

const FORM: &str = "the property form is not supported";
const OPERAND: &str = "the property operand is not a state predicate";

/// A problem on a one-based line of the source being read.
type Problem = (usize, ErrorKind);

pub(super) fn successors<M: Model>(
    model: &M,
    state: &M::State,
) -> Vec<(Action<M::Action>, M::State)> {
    let changes = model.successors(state).into_iter();
    changes
        .filter(|(_, target)| target != state)
        .map(|(action, target)| (Action::Step(action), target))
        .chain([(Action::Stutter, state.clone())])
        .collect()
}

pub(super) fn inventory<'a>(
    module_source: &Source<'a>,
    config_source: &Source<'a>,
) -> Result<Inventory<'a>, Error<'a>> {
    let in_module = |problem| located(module_source, problem);
    let in_config = |problem| located(config_source, problem);

    let module = Module::read(module_source.text).map_err(in_module)?;
    let config = Config::read(config_source.text).map_err(in_config)?;
    check_assignments(&module, &config.constants).map_err(in_config)?;
    check_constants(&module, &config.constants).map_err(in_module)?;

    let (name, line) = config.specification;
    let root = module
        .find(name)
        .ok_or_else(|| in_config((line, ErrorKind::Undefined)))?;
    let levels = module.levels();
    let specification = Specification::read(&module, root, &levels).map_err(in_module)?;
    let roles = specification.roles();
    let selected = select(&module, &roles, &config.selections).map_err(in_config)?;

    let reached = module.reached(selected.keys().copied().chain([root]));
    let properties: Vec<_> = (0..module.definitions.len())
        .filter(|index| selected.contains_key(index))
        .map(|index| module.definitions[index].name)
        .collect();

    let mut declarations = Vec::new();
    for (index, definition) in module.definitions.iter().enumerate() {
        if !reached[index] {
            continue;
        }
        let meaning = match selected.get(&index) {
            Some(Selection::Invariant) => invariant(definition, levels[index]),
            Some(Selection::Property) => property(&module, index, &levels),
            None => Meaning::Fact {
                role: roles.get(&index).copied().unwrap_or("operator"),
            },
        };
        declarations.push(declaration(
            module_source,
            definition.name,
            definition.line,
            definition.text,
            meaning,
        ));
        if index == root {
            let meanings = specification.assumptions(&module, &properties);
            let conjuncts = specification.conjuncts.iter().zip(meanings);
            declarations.extend(conjuncts.map(|(conjunct, meaning)| {
                let Conjunct { line, text, .. } = *conjunct;
                declaration(module_source, text, line, text, meaning)
            }));
        }
    }
    declarations.extend(config.constants.iter().map(|constant| {
        let Assignment { name, line, text } = *constant;
        let meaning = Meaning::Fact { role: "constant" };
        declaration(config_source, name, line, text, meaning)
    }));

    Ok(Inventory {
        sources: [module_source, config_source]
            .map(|source| mapping::Source {
                file: source.file,
                revision: source.revision,
            })
            .to_vec(),
        declarations,
    })
}

fn located<'a>(source: &Source<'a>, (line, kind): Problem) -> Error<'a> {
    Error {
        location: Location {
            file: source.file,
            line,
        },
        kind,
    }
}

fn declaration<'a>(
    source: &Source<'a>,
    id: &'a str,
    line: usize,
    text: &'a str,
    meaning: Meaning<'a>,
) -> Declaration<'a> {
    Declaration {
        id,
        requirement_ids: Vec::new(),
        location: Location {
            file: source.file,
            line,
        },
        text,
        meaning,
    }
}

/// Every assignment names a declared constant once.
fn check_assignments(module: &Module<'_>, assignments: &[Assignment<'_>]) -> Result<(), Problem> {
    let declared: HashSet<_> = module.constants.iter().map(|&(name, _)| name).collect();
    let mut assigned = HashSet::new();
    for assignment in assignments {
        if !declared.contains(assignment.name) {
            return Err((assignment.line, ErrorKind::Undefined));
        }
        if !assigned.insert(assignment.name) {
            return Err((assignment.line, ErrorKind::Duplicate));
        }
    }
    Ok(())
}

/// Every declared constant has an assignment.
fn check_constants(module: &Module<'_>, assignments: &[Assignment<'_>]) -> Result<(), Problem> {
    let assigned: HashSet<_> = assignments.iter().map(|constant| constant.name).collect();
    let mut constants = module.constants.iter();
    match constants.find(|(name, _)| !assigned.contains(name)) {
        Some(&(_, line)) => Err((line, ErrorKind::Unassigned)),
        None => Ok(()),
    }
}

/// Resolves the selected operators to definitions without another role.
fn select(
    module: &Module<'_>,
    roles: &HashMap<usize, &str>,
    selections: &[(&str, usize, Selection)],
) -> Result<HashMap<usize, Selection>, Problem> {
    let mut selected = HashMap::new();
    for &(name, line, selection) in selections {
        let index = module.find(name).ok_or((line, ErrorKind::Undefined))?;
        if roles.contains_key(&index) || selected.insert(index, selection).is_some() {
            return Err((line, ErrorKind::Duplicate));
        }
    }
    Ok(selected)
}

fn invariant<'a>(definition: &Definition<'a>, level: Level) -> Meaning<'a> {
    if level == Level::State {
        holds(Property::Always(definition.name))
    } else {
        Meaning::Unsupported { reason: OPERAND }
    }
}

fn property<'a>(module: &Module<'a>, index: usize, levels: &[Level]) -> Meaning<'a> {
    use Kind::{Name, Symbol};
    // No supported form has more than three tokens.
    let body = module.definitions[index].body.iter();
    let kinds: Vec<_> = body.take(4).map(Token::kind).collect();
    let (property, operands) = match *kinds.as_slice() {
        [Symbol("[]"), Name(p)] => (Property::Always(p), [p, p]),
        [Symbol("[]"), Symbol("~"), Name(p)] => (Property::Never(p), [p, p]),
        [Symbol("<>"), Name(p)] => (Property::Eventually(p), [p, p]),
        [Symbol("[]"), Symbol("<>"), Name(p)] => (Property::InfinitelyOften(p), [p, p]),
        [Name(trigger), Symbol("~>"), Name(response)] => (
            Property::Response { trigger, response },
            [trigger, response],
        ),
        _ => return Meaning::Unsupported { reason: FORM },
    };
    let is_predicate = |name| {
        module
            .find_before(index, name)
            .is_some_and(|operand| levels[operand] == Level::State)
    };
    if operands.into_iter().all(is_predicate) {
        holds(property)
    } else {
        Meaning::Unsupported { reason: OPERAND }
    }
}

fn holds(property: Property<'_>) -> Meaning<'_> {
    Meaning::Property {
        property,
        scope: Scope {
            terminal: TerminalSemantics::Stutter,
            idling: Idling::AtEveryState,
        },
    }
}
