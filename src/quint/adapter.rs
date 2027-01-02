use std::{
    collections::{hash_map::Entry, HashMap, HashSet},
    mem, slice,
};

use crate::mapping::{
    self, Assumption, Idling, Inventory, Location, Meaning, Property, Scope, Source,
};
use crate::TerminalSemantics;

use super::{QuintError, Selection};

mod declarations;
mod lexer;
mod temporal;
mod uses;

use declarations::{Declaration, Kind, Module};
use uses::Uses;

// Quint's verifier lets every state repeat.
const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::Stutter,
    idling: Idling::AtEveryState,
};

const PARAMETERS: &str = "the definition has parameters";
const ANNOTATION: &str = "the selected val has no `: bool` annotation";
const INIT: &str = "the initial action needs a `: bool` annotation or a body that is an assignment, `all` or `any`";
const STEPS: &str = "the property observes steps or enabledness";
const FAIR: &str =
    "weakFair and strongFair need a separate definition that the property uses as a premise";
const FORM: &str = "the formula is not one of the supported forms";
const PREMISE: &str = "a premise is not a temporal definition of this module";
const PREDICATE: &str =
    "a predicate is not a val, invariant or observation of this module without parameters";
const NO_FAIRNESS: &str = "the premise is not weakFair(A, v) or strongFair(A, v)";
const NO_BRANCH: &str = "the fair action is not a branch of the step action";
const SUBSCRIPT: &str = "the fairness subscript does not list every state variable exactly once";
const STEP: &str = "the step is not `any` of distinct named actions of this module";
const CONSTANT: &str = "the constant has no value in this module";
const ASSUME: &str = "assumptions about constants are not supported";
const IMPORT: &str = "imports, exports and instances are not supported";

pub(super) fn read_inventory<'a>(
    source: Source<'a>,
    text: &'a str,
    selection: &Selection<'_>,
) -> Result<Inventory<'a>, QuintError> {
    let tokens = lexer::read_tokens(text)?;
    let mut modules = declarations::read_modules(text, &tokens, selection.module)?.into_iter();
    let module = modules.next().ok_or(QuintError::MissingModule)?;
    if let Some(second) = modules.next() {
        return Err(QuintError::DuplicateModule {
            line: second.line,
            first_line: module.line,
        });
    }

    let reader = Reader::new(&module, selection)?;
    reader.reject_undecided()?;
    reader.reject_hidden_uses()?;
    let mut declarations = Vec::new();
    for (index, declaration) in module.declarations.iter().enumerate() {
        let mut add = |id, text, meaning| {
            declarations.push(mapping::Declaration {
                id,
                requirement_ids: Vec::new(),
                location: Location {
                    file: source.file,
                    line: declaration.line,
                },
                text,
                meaning,
            });
        };
        let name = id(declaration);
        match reader.fields[index] {
            Some(Field::Excluded) => continue,
            _ => add(name, declaration.text, reader.meaning(index)),
        }
        // Validation does not compare roles, so the selected names have their own facts.
        match reader.fields[index] {
            Some(Field::Init) => add("$init", name, fact("selected initial action")),
            Some(Field::Step) => add("$step", name, fact("selected step action")),
            _ => {}
        }
    }
    Ok(Inventory {
        sources: vec![source],
        declarations,
    })
}

fn id<'a>(declaration: &Declaration<'_, 'a>) -> &'a str {
    match (declaration.kind, declaration.name) {
        (Kind::Assume, _) | (_, None) => declaration.text,
        (_, Some(name)) => name,
    }
}

/// The field of the selection that names a definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Init,
    Step,
    Properties,
    Excluded,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Field::Init => "init",
            Field::Step => "step",
            Field::Properties => "properties",
            Field::Excluded => "excluded",
        }
    }

    fn accepts(self, kind: Kind) -> bool {
        match kind {
            Kind::Action => matches!(self, Field::Init | Field::Step),
            Kind::Temporal | Kind::Invariant | Kind::Observation => {
                matches!(self, Field::Properties | Field::Excluded)
            }
            Kind::Val => self == Field::Properties,
            Kind::Run => self == Field::Excluded,
            _ => false,
        }
    }
}

/// The declarations of the selected module. The vectors have one entry for each declaration.
struct Reader<'t, 'a> {
    declarations: &'t [Declaration<'t, 'a>],
    indices: HashMap<&'a str, usize>,
    fields: Vec<Option<Field>>,
    /// Whether a selected `temporal` definition uses this one.
    used: Vec<bool>,
    /// The selected `temporal` definitions to which an assumption applies.
    applies_to: Vec<Vec<usize>>,
    observes_steps: Vec<bool>,
    /// `None` if the step is not a list of branches.
    branches: Option<HashSet<&'a str>>,
    variables: usize,
}

impl<'t, 'a> Reader<'t, 'a> {
    fn new(module: &'t Module<'t, 'a>, selection: &Selection<'_>) -> Result<Self, QuintError> {
        let declarations = &module.declarations[..];
        let indices = index_names(declarations)?;
        let fields = select(module, &indices, selection)?;
        let mut reader = Self {
            declarations,
            indices,
            fields,
            used: Vec::new(),
            applies_to: Vec::new(),
            observes_steps: Vec::new(),
            branches: None,
            variables: declarations.iter().filter(|d| d.kind == Kind::Var).count(),
        };
        reader.branches = reader.read_branches(selection.step);
        reader.observes_steps = reader.find_step_observers();
        let uses = reader.temporal_uses();
        reader.used = uses.used();
        let is_assumption: Vec<_> = (0..declarations.len())
            .map(|index| reader.used[index] && reader.fairness(index).is_ok())
            .collect();
        reader.applies_to = uses.roots_by_assumption(&is_assumption);
        Ok(reader)
    }

    fn find(&self, name: &str) -> Option<(usize, &'t Declaration<'t, 'a>)> {
        let index = *self.indices.get(name)?;
        Some((index, &self.declarations[index]))
    }

    fn is_selected(&self, index: usize) -> bool {
        self.fields[index] == Some(Field::Properties)
    }

    /// The declarations whose names occur in the body. A name that occurs twice is repeated.
    fn named_in<'s>(
        &'s self,
        declaration: &'s Declaration<'_, '_>,
    ) -> impl Iterator<Item = usize> + 's {
        declaration
            .body
            .iter()
            .filter_map(|token| self.indices.get(token.text).copied())
    }

    /// The uses of `temporal` definitions in the bodies of `temporal` definitions.
    fn temporal_uses(&self) -> Uses {
        let is_temporal = |index: usize| self.declarations[index].kind == Kind::Temporal;
        let successors = self.declarations.iter().enumerate().map(|(user, found)| {
            self.named_in(found)
                .filter(|index| is_temporal(user) && is_temporal(*index))
                .collect()
        });
        Uses {
            successors: successors.collect(),
            roots: (0..self.declarations.len())
                .filter(|index| is_temporal(*index) && self.is_selected(*index))
                .collect(),
        }
    }

    /// Marks the definitions with an operator on steps in their body or behind a value in it.
    fn find_step_observers(&self) -> Vec<bool> {
        let mut users = vec![Vec::new(); self.declarations.len()];
        let mut pending = Vec::new();
        for (user, declaration) in self.declarations.iter().enumerate() {
            for index in self.named_in(declaration) {
                if is_value(self.declarations[index].kind) {
                    users[index].push(user);
                }
            }
            if contains(declaration, &["next", "orKeep", "mustChange", "enabled"]) {
                pending.push(user);
            }
        }
        let mut observes = vec![false; users.len()];
        while let Some(index) = pending.pop() {
            if !mem::replace(&mut observes[index], true) {
                pending.append(&mut users[index]);
            }
        }
        observes
    }

    fn read_branches(&self, step: &str) -> Option<HashSet<&'a str>> {
        let (_, step) = self.find(step)?;
        let entries = temporal::braced(step.body, "any")?;
        let mut branches = HashSet::new();
        for entry in temporal::split(entries, ",") {
            let [token] = entry else { return None };
            let (index, action) = self.find(token.text)?;
            let is_branch = action.kind == Kind::Action
                && !action.has_parameters
                && self.fields[index].is_none()
                && branches.insert(token.text);
            if !is_branch {
                return None;
            }
        }
        (!step.has_parameters).then_some(branches)
    }

    /// Every property and test must be selected, used as a premise or excluded.
    fn reject_undecided(&self) -> Result<(), QuintError> {
        for (index, declaration) in self.declarations.iter().enumerate() {
            let needs_decision = Field::Excluded.accepts(declaration.kind)
                && self.fields[index].is_none()
                && !self.used[index];
            if let (true, Some(name)) = (needs_decision, declaration.name) {
                return Err(QuintError::Unselected {
                    name: name.to_owned(),
                    line: declaration.line,
                });
            }
        }
        Ok(())
    }

    fn reject_hidden_uses(&self) -> Result<(), QuintError> {
        for (index, declaration) in self.declarations.iter().enumerate() {
            if self.fields[index] == Some(Field::Excluded) {
                continue;
            }
            for token in declaration.tokens {
                let Some((used, found)) = self.find(token.text) else {
                    continue;
                };
                let is_property = declaration.kind == Kind::Temporal
                    && found.kind == Kind::Temporal
                    && used != index
                    && self.is_selected(used);
                if is_property || self.fields[used] == Some(Field::Excluded) {
                    return Err(QuintError::ConflictingSelection {
                        name: token.text.to_owned(),
                        line: token.line,
                    });
                }
            }
        }
        Ok(())
    }

    fn meaning(&self, index: usize) -> Meaning<'a> {
        let declaration = &self.declarations[index];
        let reading = match declaration.kind {
            Kind::Const => Err(CONSTANT),
            Kind::Assume => Err(ASSUME),
            Kind::Import => Err(IMPORT),
            Kind::Var => Ok(fact("variable")),
            Kind::Type => Ok(fact("type")),
            Kind::PureVal => Ok(fact("parameter")),
            // A `run` is always excluded.
            Kind::Def | Kind::Run => Ok(fact("definition")),
            Kind::Val if !self.is_selected(index) => Ok(fact("definition")),
            Kind::Action => self.action(index),
            _ if declaration.has_parameters => Err(PARAMETERS),
            Kind::Val if !declaration.is_boolean => Err(ANNOTATION),
            _ if self.is_selected(index) && self.observes_steps[index] => Err(STEPS),
            Kind::Val | Kind::Invariant => Ok(property(Property::Always(id(declaration)))),
            Kind::Observation => Ok(property(Property::Reachable(id(declaration)))),
            Kind::Temporal if self.is_selected(index) => self.property(declaration),
            Kind::Temporal => self.fairness(index).map(|assumption| Meaning::Assumption {
                assumption,
                applies_to: self.applies_to[index]
                    .iter()
                    .map(|user| id(&self.declarations[*user]))
                    .collect(),
            }),
        };
        reading.unwrap_or_else(|reason| Meaning::Unsupported { reason })
    }

    fn action(&self, index: usize) -> Result<Meaning<'a>, &'static str> {
        let action = &self.declarations[index];
        let field = self.fields[index];
        if field.is_some() && action.has_parameters {
            return Err(PARAMETERS);
        }
        if field == Some(Field::Step) {
            return self.branches.as_ref().map(|_| fact("step")).ok_or(STEP);
        }
        if field == Some(Field::Init)
            && !action.is_boolean
            && !temporal::is_plain_action(action.body)
        {
            return Err(INIT);
        }
        let is_branch = self.is_branch(id(action));
        let is_nondeterministic = contains(action, &["nondet", "oneOf", "any"]);
        Ok(fact(match (field, is_branch, is_nondeterministic) {
            (Some(_), _, false) => "initial",
            (Some(_), _, true) => "nondeterministic initial",
            (None, true, false) => "branch",
            (None, true, true) => "nondeterministic branch",
            (None, false, false) => "action",
            (None, false, true) => "nondeterministic action",
        }))
    }

    fn property(&self, declaration: &Declaration<'_, 'a>) -> Result<Meaning<'a>, &'static str> {
        if contains(declaration, &["weakFair", "strongFair"]) {
            return Err(FAIR);
        }
        let (premises, formula) = temporal::read_property(declaration.body).ok_or(FORM)?;
        if !premises.iter().all(|premise| self.is_premise(premise)) {
            return Err(PREMISE);
        }
        let is_supported = match &formula {
            Property::Response { trigger, response } => {
                self.is_predicate(trigger) && self.is_predicate(response)
            }
            Property::Always(predicate)
            | Property::Never(predicate)
            | Property::Eventually(predicate)
            | Property::InfinitelyOften(predicate) => self.is_predicate(predicate),
            Property::Reachable(_) | Property::Formula { .. } => false,
        };
        if is_supported {
            Ok(property(formula))
        } else {
            Err(PREDICATE)
        }
    }

    /// A definition cannot be its own premise, and no other selected one can be a premise.
    fn is_premise(&self, name: &str) -> bool {
        self.find(name).is_some_and(|(index, declaration)| {
            declaration.kind == Kind::Temporal && !self.is_selected(index)
        })
    }

    fn is_predicate(&self, name: &str) -> bool {
        self.find(name).is_some_and(|(_, declaration)| {
            matches!(
                declaration.kind,
                Kind::Val | Kind::Invariant | Kind::Observation
            ) && !declaration.has_parameters
        })
    }

    fn is_branch(&self, name: &str) -> bool {
        self.branches
            .as_ref()
            .is_some_and(|branches| branches.contains(name))
    }

    /// Reads a `temporal` definition that is used as a premise.
    fn fairness(&self, index: usize) -> Result<Assumption<'a>, &'static str> {
        if self.declarations[index].has_parameters {
            return Err(PARAMETERS);
        }
        let (assumption, subscript) =
            temporal::read_fairness(self.declarations[index].body).ok_or(NO_FAIRNESS)?;
        let (Assumption::Weak(action) | Assumption::Strong(action) | Assumption::Justice(action)) =
            assumption;
        if !self.is_branch(action) {
            return Err(NO_BRANCH);
        }
        if !subscript.is_some_and(|names| self.lists_every_variable(&names)) {
            return Err(SUBSCRIPT);
        }
        Ok(assumption)
    }

    fn lists_every_variable(&self, names: &[&str]) -> bool {
        let mut seen = HashSet::new();
        names.len() == self.variables
            && names.iter().all(|name| {
                seen.insert(*name)
                    && self
                        .find(name)
                        .is_some_and(|(_, declaration)| declaration.kind == Kind::Var)
            })
    }
}

fn index_names<'a>(
    declarations: &[Declaration<'_, 'a>],
) -> Result<HashMap<&'a str, usize>, QuintError> {
    let mut indices = HashMap::new();
    for (index, declaration) in declarations.iter().enumerate() {
        let Some(name) = declaration.name else {
            continue;
        };
        match indices.entry(name) {
            Entry::Vacant(entry) => {
                entry.insert(index);
            }
            Entry::Occupied(entry) => {
                return Err(QuintError::DuplicateDefinition {
                    line: declaration.line,
                    first_line: declarations[*entry.get()].line,
                });
            }
        }
    }
    Ok(indices)
}

fn select(
    module: &Module<'_, '_>,
    indices: &HashMap<&str, usize>,
    selection: &Selection<'_>,
) -> Result<Vec<Option<Field>>, QuintError> {
    let mut fields = vec![None; module.declarations.len()];
    for (field, names) in [
        (Field::Init, slice::from_ref(&selection.init)),
        (Field::Step, slice::from_ref(&selection.step)),
        (Field::Properties, selection.properties),
        (Field::Excluded, selection.excluded),
    ] {
        for &name in names {
            let Some(&index) = indices.get(name) else {
                return Err(QuintError::MissingDefinition {
                    field: field.name(),
                    name: name.to_owned(),
                    line: module.line,
                });
            };
            let declaration = &module.declarations[index];
            if !field.accepts(declaration.kind) {
                return Err(QuintError::WrongQualifier {
                    field: field.name(),
                    name: name.to_owned(),
                    line: declaration.line,
                });
            }
            if fields[index].replace(field).is_some() {
                return Err(QuintError::ConflictingSelection {
                    name: name.to_owned(),
                    line: declaration.line,
                });
            }
        }
    }
    Ok(fields)
}

/// Whether a property depends on a definition of this kind if it names it.
fn is_value(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Val | Kind::PureVal | Kind::Def | Kind::Invariant | Kind::Observation
    )
}

fn contains(declaration: &Declaration<'_, '_>, words: &[&str]) -> bool {
    declaration
        .body
        .iter()
        .any(|token| words.contains(&token.text))
}

fn fact(role: &str) -> Meaning<'_> {
    Meaning::Fact { role }
}

fn property(property: Property<'_>) -> Meaning<'_> {
    Meaning::Property {
        property,
        scope: SCOPE,
    }
}
