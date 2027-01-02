use std::collections::{hash_map::Entry, HashMap, HashSet};
use std::ops::Range;

use crate::alloy::{Command as Selection, CommandKind, ExtractError, Module};
use crate::mapping::{
    Assumption, Declaration, Idling, Inventory, Location, Meaning, Property, Scope, Source,
};
use crate::TerminalSemantics;

use super::parse::{parse, Command, Element, Item, ItemKind, Target};
use super::token::{source, tokenize, Token};

pub(in crate::alloy) fn extract<'a>(
    module: &Module<'a>,
    selection: Selection<'_>,
    idling: Idling,
) -> Result<Inventory<'a>, ExtractError<'a>> {
    for (field, value) in [("file", module.file), ("revision", module.revision)] {
        if value.trim().is_empty() {
            return Err(ExtractError::EmptyField { field });
        }
    }
    let tokens = tokenize(module.text);
    let elements = parse(&tokens)?;
    let names = declared_names(&tokens, &elements)?;
    check_references(&tokens, &elements, &names)?;
    let command = select(&tokens, &elements, selection)?;
    Ok(Program::new(module, &tokens, &elements).inventory(command, idling))
}

/// Each name with its token and its kind, or `None` for the label of a command with a block.
type Names<'a> = HashMap<&'a str, (usize, Option<ItemKind>)>;

fn declared_names<'a>(
    tokens: &[Token<'a>],
    elements: &[Element],
) -> Result<Names<'a>, ExtractError<'a>> {
    let mut names = Names::new();
    let mut declare = |index: usize, kind| match names.entry(tokens[index].text) {
        Entry::Vacant(entry) => {
            entry.insert((index, kind));
            Ok(())
        }
        Entry::Occupied(entry) => Err(ExtractError::DuplicateName {
            line: tokens[index].line,
            name: tokens[index].text,
            first_line: tokens[entry.get().0].line,
        }),
    };
    for element in elements {
        match element {
            Element::Item(item) => {
                for name in &item.names {
                    declare(*name, Some(item.kind))?;
                }
            }
            Element::Command(command) => {
                if let (Some(label), Target::Block(_)) = (command.label, &command.target) {
                    declare(label, None)?;
                }
            }
        }
    }
    Ok(names)
}

fn target_kind(kind: CommandKind) -> ItemKind {
    match kind {
        CommandKind::Check => ItemKind::Assertion,
        CommandKind::Run => ItemKind::Predicate,
    }
}

/// Checks the names that commands refer to.
fn check_references<'a>(
    tokens: &[Token<'a>],
    elements: &[Element],
    names: &Names<'a>,
) -> Result<(), ExtractError<'a>> {
    let refer = |index: usize, kind| match names.get(tokens[index].text) {
        Some((_, Some(declared))) if *declared == kind => Ok(()),
        _ => Err(ExtractError::UnknownName {
            line: tokens[index].line,
            name: tokens[index].text,
        }),
    };
    for element in elements {
        let Element::Command(command) = element else {
            continue;
        };
        if let Target::Name(name) = command.target {
            refer(name, target_kind(command.kind))?;
        }
        for signature in command.scope.iter().flat_map(|scope| &scope.signatures) {
            refer(*signature, ItemKind::Signature)?;
        }
    }
    Ok(())
}

fn select<'e, 'a>(
    tokens: &[Token<'a>],
    elements: &'e [Element],
    selection: Selection<'_>,
) -> Result<&'e Command, ExtractError<'a>> {
    let mut matching = elements.iter().filter_map(|element| match element {
        Element::Command(command) if command.kind == selection.kind => {
            let label = match (command.label, &command.target) {
                (Some(label), _) => label,
                (None, Target::Name(name)) => *name,
                (None, Target::Block(_)) => return None,
            };
            (tokens[label].text == selection.label).then_some(command)
        }
        _ => None,
    });
    let first = matching.next().ok_or(ExtractError::CommandNotFound)?;
    match matching.next() {
        None => Ok(first),
        Some(second) => Err(ExtractError::AmbiguousCommand {
            first_line: tokens[first.span.start].line,
            line: tokens[second.span.start].line,
        }),
    }
}

/// How much of a trace a text can observe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Temporal {
    /// One state.
    State,
    /// Later states at a fixed distance, through `after` and the prime.
    Step,
    /// Any other part of the trace.
    Trace,
}

fn operator(token: &str) -> Temporal {
    match token {
        "after" | "'" => Temporal::Step,
        "always" | "eventually" | "until" | "releases" | "historically" | "once" | "before"
        | "since" | "triggered" | ";" => Temporal::Trace,
        _ => Temporal::State,
    }
}

/// A predicate or function and everything it can depend on.
struct Callable<'p> {
    item: &'p Item,
    /// The callables that its text mentions.
    mentions: Vec<usize>,
    /// Includes the operators of the callables it depends on.
    temporal: Temporal,
}

/// What the selected command examines.
struct Goal<'p, 'a> {
    id: &'a str,
    /// The assertion or predicate, or `None` for a block.
    item: Option<&'p Item>,
    span: Range<usize>,
    body: Range<usize>,
}

struct Program<'p, 'a> {
    module: &'p Module<'a>,
    tokens: &'p [Token<'a>],
    items: Vec<&'p Item>,
    callables: Vec<Callable<'p>>,
    callable_names: HashMap<&'a str, usize>,
}

impl<'p, 'a> Program<'p, 'a> {
    fn new(module: &'p Module<'a>, tokens: &'p [Token<'a>], elements: &'p [Element]) -> Self {
        let items = elements
            .iter()
            .filter_map(|element| match element {
                Element::Item(item) => Some(item),
                Element::Command(_) => None,
            })
            .collect();
        let mut program = Program {
            module,
            tokens,
            items,
            callables: Vec::new(),
            callable_names: HashMap::new(),
        };
        program.read_callables();
        program.propagate_temporal();
        program
    }

    fn read_callables(&mut self) {
        let callable =
            |item: &&&Item| matches!(item.kind, ItemKind::Predicate | ItemKind::Function);
        let items: Vec<_> = self.items.iter().filter(callable).copied().collect();
        for (index, item) in items.iter().enumerate() {
            for name in &item.names {
                self.callable_names.insert(self.tokens[*name].text, index);
            }
        }
        for item in items {
            let text = self.texts(&item.span);
            self.callables.push(Callable {
                item,
                mentions: self.mentions(&text).collect(),
                temporal: direct_temporal(&text),
            });
        }
    }

    /// Raises each callable to the strongest operator that it depends on.
    fn propagate_temporal(&mut self) {
        let mut callers = vec![Vec::new(); self.callables.len()];
        for (caller, callable) in self.callables.iter().enumerate() {
            for callee in &callable.mentions {
                callers[*callee].push(caller);
            }
        }
        for level in [Temporal::Trace, Temporal::Step] {
            let mut pending = (0..self.callables.len())
                .filter(|index| self.callables[*index].temporal == level)
                .collect::<Vec<_>>();
            while let Some(callee) = pending.pop() {
                for caller in &callers[callee] {
                    if self.callables[*caller].temporal < level {
                        self.callables[*caller].temporal = level;
                        pending.push(*caller);
                    }
                }
            }
        }
    }

    fn texts(&self, range: &Range<usize>) -> Vec<&'a str> {
        let tokens = &self.tokens[range.clone()];
        tokens.iter().map(|token| token.text).collect()
    }

    fn mentions<'s>(&'s self, text: &'s [&'a str]) -> impl Iterator<Item = usize> + 's {
        text.iter()
            .filter_map(|word| self.callable_names.get(word).copied())
    }

    fn temporal(&self, text: &[&'a str]) -> Temporal {
        self.mentions(text)
            .map(|index| self.callables[index].temporal)
            .fold(direct_temporal(text), Temporal::max)
    }

    /// Reads `Name` or `Name[]` as a predicate without parameters that observes at most `limit`.
    fn predicate(&self, text: &[&'a str], limit: Temporal) -> Option<&'a str> {
        let ([name] | [name, "[", "]"]) = text else {
            return None;
        };
        let callable = &self.callables[*self.callable_names.get(name)?];
        let accepted = operator(name) == Temporal::State
            && callable.item.kind == ItemKind::Predicate
            && !callable.item.has_parameters
            && callable.temporal <= limit;
        accepted.then_some(*name)
    }

    fn inventory(&self, command: &'p Command, idling: Idling) -> Inventory<'a> {
        let goal = self.goal(command);
        let goal_meaning = self.goal_meaning(&goal, command.kind, idling);
        let needed = self.needed(&goal);

        let mut declarations = Vec::new();
        for item in &self.items {
            let is_goal = goal.item.is_some_and(|goal| std::ptr::eq(goal, *item));
            let meaning = if is_goal {
                Some(goal_meaning.clone())
            } else {
                self.item_meaning(item, goal.id, &needed)
            };
            let Some(meaning) = meaning else {
                continue;
            };
            for name in &item.names {
                let name = self.tokens[*name].text;
                declarations.push(self.declaration(name, &item.span, meaning.clone()));
            }
        }
        if goal.item.is_none() {
            declarations.push(self.declaration(goal.id, &goal.span, goal_meaning));
        }
        declarations.extend(self.command(command));
        Inventory {
            sources: vec![Source {
                file: self.module.file,
                revision: self.module.revision,
            }],
            declarations,
        }
    }

    fn declaration(
        &self,
        id: &'a str,
        span: &Range<usize>,
        meaning: Meaning<'a>,
    ) -> Declaration<'a> {
        Declaration {
            id,
            requirement_ids: Vec::new(),
            location: Location {
                file: self.module.file,
                line: self.tokens[span.start].line,
            },
            text: source(self.module.text, self.tokens, span),
            meaning,
        }
    }

    fn goal(&self, command: &Command) -> Goal<'p, 'a> {
        match &command.target {
            Target::Name(name) => {
                let kind = target_kind(command.kind);
                let id = self.tokens[*name].text;
                let item = self.items.iter().copied().find(|item| {
                    item.kind == kind && item.names.iter().any(|n| self.tokens[*n].text == id)
                });
                Goal {
                    id,
                    item,
                    span: item.map_or(*name..*name + 1, |item| item.span.clone()),
                    body: item.map_or(0..0, |item| item.body.clone()),
                }
            }
            Target::Block(span) => Goal {
                id: self.tokens[command.label.unwrap_or(span.start)].text,
                item: None,
                span: span.clone(),
                body: span.start + 1..span.end - 1,
            },
        }
    }

    /// Returns the predicates and functions that can affect the command.
    fn needed(&self, goal: &Goal<'_, 'a>) -> HashSet<usize> {
        let mut pending = self.mentions(&self.texts(&goal.span)).collect::<Vec<_>>();
        for item in &self.items {
            if matches!(item.kind, ItemKind::Signature | ItemKind::Fact) {
                pending.extend(self.mentions(&self.texts(&item.span)));
            }
        }
        let mut needed = HashSet::new();
        while let Some(index) = pending.pop() {
            if needed.insert(index) {
                pending.extend(&self.callables[index].mentions);
            }
        }
        needed
    }

    /// Returns the meaning of an item that is not the command's target, or `None` if the item
    /// cannot affect the command.
    fn item_meaning(
        &self,
        item: &Item,
        goal: &'a str,
        needed: &HashSet<usize>,
    ) -> Option<Meaning<'a>> {
        let name = self.tokens[*item.names.first()?].text;
        let role = match item.kind {
            ItemKind::Signature => return Some(self.signature(item)),
            ItemKind::Fact => return Some(self.fact(item, goal)),
            ItemKind::Predicate => "predicate",
            ItemKind::Function => "function",
            ItemKind::Assertion => return None,
        };
        let listed = needed.contains(self.callable_names.get(name)?);
        listed.then_some(Meaning::Fact { role })
    }

    fn signature(&self, item: &Item) -> Meaning<'a> {
        if self.temporal(&self.texts(&item.span)) == Temporal::Trace {
            return Meaning::Unsupported {
                reason: "the signature constrains more than single steps",
            };
        }
        Meaning::Fact { role: "signature" }
    }

    fn fact(&self, item: &Item, goal: &'a str) -> Meaning<'a> {
        let body = self.texts(&item.body);
        if let Some(predicate) = self.justice(&body) {
            return Meaning::Assumption {
                assumption: Assumption::Justice(predicate),
                applies_to: vec![goal],
            };
        }
        if self.temporal(&body) == Temporal::State {
            return Meaning::Fact {
                role: "initial constraint",
            };
        }
        match body.as_slice() {
            ["always", operand @ ..] if self.is_step(operand) => Meaning::Fact {
                role: "step constraint",
            },
            _ => Meaning::Unsupported {
                reason: "the fact is not an initial constraint, a step constraint or a justice assumption",
            },
        }
    }

    fn justice(&self, body: &[&'a str]) -> Option<&'a str> {
        match body {
            ["always", "eventually", operand @ ..] => self.predicate(operand, Temporal::State),
            _ => None,
        }
    }

    /// Accepts one predicate or one bracketed operand that observes at most a step.
    fn is_step(&self, operand: &[&'a str]) -> bool {
        self.predicate(operand, Temporal::Step).is_some()
            || (is_one_group(operand) && self.temporal(operand) <= Temporal::Step)
    }

    fn goal_meaning(&self, goal: &Goal<'_, 'a>, kind: CommandKind, idling: Idling) -> Meaning<'a> {
        let body = self.texts(&goal.body);
        let property = match kind {
            CommandKind::Check => self
                .assertion(&body)
                .ok_or("the assertion has no supported form over predicates of one state"),
            CommandKind::Run => self.reachability(goal, &body, idling),
        };
        match property {
            Ok(property) => Meaning::Property {
                property,
                scope: Scope {
                    terminal: TerminalSemantics::InfinitePathsOnly,
                    idling,
                },
            },
            Err(reason) => Meaning::Unsupported { reason },
        }
    }

    fn assertion(&self, body: &[&'a str]) -> Option<Property<'a>> {
        let state = |text| self.predicate(text, Temporal::State);
        match body {
            ["always", "eventually", operand @ ..] => state(operand).map(Property::InfinitelyOften),
            ["always", "(", implication @ .., ")"] => {
                let middle = implication
                    .iter()
                    .position(|token| matches!(*token, "implies" | "=>"))?;
                let (trigger, rest) = implication.split_at(middle);
                let [_, "eventually", response @ ..] = rest else {
                    return None;
                };
                Some(Property::Response {
                    trigger: state(trigger)?,
                    response: state(response)?,
                })
            }
            ["always", operand @ ..] => state(operand).map(Property::Always),
            ["eventually", operand @ ..] => state(operand).map(Property::Eventually),
            _ => None,
        }
    }

    /// Reads a `run` target. An infinite trace that satisfies the facts exists for each finite
    /// path only if every state can repeat and no fact demands recurrence.
    fn reachability(
        &self,
        goal: &Goal<'_, 'a>,
        body: &[&'a str],
        idling: Idling,
    ) -> Result<Property<'a>, &'static str> {
        let predicate = match body {
            ["eventually", operand @ ..] => self.predicate(operand, Temporal::State),
            _ => None,
        }
        .ok_or("the run target does not ask for one reachable predicate of one state")?;
        if goal.item.is_some_and(|item| item.has_parameters) {
            return Err("the run target has parameters, which need a witness");
        }
        if idling != Idling::AtEveryState {
            return Err("a finite path might not extend to the infinite trace that run asks for");
        }
        let fair = self.items.iter().any(|item| {
            item.kind == ItemKind::Fact && self.justice(&self.texts(&item.body)).is_some()
        });
        if fair {
            return Err("run asks for a fair trace, and reachability has no fairness");
        }
        Ok(Property::Reachable(predicate))
    }

    /// Lists the command and its bounds, including the ones that Alloy supplies.
    fn command(&self, command: &Command) -> [Declaration<'a>; 4] {
        let bound = |id, explicit: Option<&Range<usize>>, role, (text, default_role)| match explicit
        {
            Some(span) => self.declaration(id, span, Meaning::Fact { role }),
            None => Declaration {
                text,
                ..self.declaration(id, &command.span, Meaning::Fact { role: default_role })
            },
        };
        let role = match command.kind {
            CommandKind::Check => "check command",
            CommandKind::Run => "run command",
        };
        let scope = command.scope.as_ref();
        let sizes = scope.filter(|scope| scope.overall || !scope.signatures.is_empty());
        [
            self.declaration("$command", &command.span, Meaning::Fact { role }),
            bound(
                "$scope",
                sizes.map(|scope| &scope.span),
                "signature scope",
                (
                    "default: 3 for each top-level signature",
                    "default signature scope",
                ),
            ),
            bound(
                "$steps",
                scope.and_then(|scope| scope.steps.as_ref()),
                "time horizon",
                ("default: 1..10 steps", "default time horizon"),
            ),
            bound(
                "$int",
                scope.and_then(|scope| scope.int.as_ref()),
                "integer bitwidth",
                ("default: 4 int", "default integer bitwidth"),
            ),
        ]
    }
}

fn direct_temporal(text: &[&str]) -> Temporal {
    text.iter()
        .map(|token| operator(token))
        .fold(Temporal::State, Temporal::max)
}

/// Whether balanced text is one pair of parentheses or braces with its contents.
fn is_one_group(text: &[&str]) -> bool {
    if !matches!(text.first(), Some(&("(" | "{"))) {
        return false;
    }
    let mut depth = 0_usize;
    let end = text.iter().position(|token| {
        match *token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0
    });
    end == Some(text.len() - 1)
}
