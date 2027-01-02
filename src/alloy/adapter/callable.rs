use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::parse::{is_name, Item, ItemKind};
use super::token::{texts, Token};

/// How much of a trace a text can observe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Temporal {
    /// One state.
    State,
    /// One state and the next one.
    Step,
    /// Any other part of the trace, or possibly more than one step.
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

/// Returns the strongest operator in the text itself.
pub(super) fn direct_temporal(text: &[&str]) -> Temporal {
    text.iter()
        .map(|token| operator(token))
        .fold(Temporal::State, Temporal::max)
}

/// A predicate or function.
struct Callable {
    kind: ItemKind,
    parameters: usize,
    /// The callables that its text mentions.
    mentions: Vec<usize>,
    /// Includes the operators of the callables it depends on.
    temporal: Temporal,
}

/// The predicates and functions of a module.
pub(super) struct Callables<'a> {
    list: Vec<Callable>,
    names: HashMap<&'a str, usize>,
}

impl<'a> Callables<'a> {
    pub(super) fn new(tokens: &[Token<'a>], items: &[&Item]) -> Self {
        let declared = items
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::Predicate | ItemKind::Function))
            .flat_map(|item| item.names.iter().map(move |name| (*name, *item)))
            .collect::<Vec<_>>();
        let names = declared.iter().enumerate();
        let mut callables = Callables {
            list: Vec::new(),
            names: names
                .map(|(index, (name, _))| (tokens[*name].text, index))
                .collect(),
        };
        // The text after the name. The name itself is not a use.
        let text = |name: usize, span: &Range<usize>| texts(tokens, &(name + 1..span.end));
        for (name, item) in &declared {
            let text = text(*name, &item.span);
            let callable = Callable {
                kind: item.kind,
                parameters: count_separated(&texts(tokens, &item.parameters)),
                mentions: callables.mentions(&text).collect(),
                temporal: direct_temporal(&text),
            };
            callables.list.push(callable);
        }
        callables.propagate(Temporal::Trace);
        callables.propagate(Temporal::Step);
        let nested = declared.iter().enumerate().filter(|(index, (name, item))| {
            callables.list[*index].temporal == Temporal::Step
                && !callables.observes_one_step(&text(*name, &item.span))
        });
        for index in nested.map(|(index, _)| index).collect::<Vec<_>>() {
            callables.list[index].temporal = Temporal::Trace;
        }
        callables.propagate(Temporal::Trace);
        callables
    }

    /// Raises everything that depends on a callable of this level.
    fn propagate(&mut self, level: Temporal) {
        let mut callers = vec![Vec::new(); self.list.len()];
        for (caller, callable) in self.list.iter().enumerate() {
            for callee in &callable.mentions {
                callers[*callee].push(caller);
            }
        }
        let mut pending = (0..self.list.len())
            .filter(|index| self.list[*index].temporal == level)
            .collect::<Vec<_>>();
        while let Some(callee) = pending.pop() {
            for caller in &callers[callee] {
                if self.list[*caller].temporal < level {
                    self.list[*caller].temporal = level;
                    pending.push(*caller);
                }
            }
        }
    }

    pub(super) fn mentions<'s>(&'s self, text: &'s [&'a str]) -> impl Iterator<Item = usize> + 's {
        text.iter().filter_map(|word| self.names.get(word).copied())
    }

    /// Returns the names of the given callables and of everything they can depend on.
    pub(super) fn closure(&self, mut pending: Vec<usize>) -> HashSet<&'a str> {
        let mut reached = vec![false; self.list.len()];
        while let Some(index) = pending.pop() {
            if !reached[index] {
                reached[index] = true;
                pending.extend(&self.list[index].mentions);
            }
        }
        let names = self.names.iter().filter(|(_, index)| reached[**index]);
        names.map(|(name, _)| *name).collect()
    }

    /// Returns what a text observes, including the callables it depends on.
    pub(super) fn temporal(&self, text: &[&'a str]) -> Temporal {
        let level = self
            .mentions(text)
            .map(|index| self.list[index].temporal)
            .fold(direct_temporal(text), Temporal::max);
        if level == Temporal::Step && !self.observes_one_step(text) {
            return Temporal::Trace;
        }
        level
    }

    /// Reads `Name` or `Name[]` as a predicate without parameters that observes at most `limit`.
    pub(super) fn predicate(&self, text: &[&'a str], limit: Temporal) -> Option<&'a str> {
        let ([name] | [name, "[", "]"]) = text else {
            return None;
        };
        let callable = &self.list[*self.names.get(name)?];
        let accepted = operator(name) == Temporal::State
            && callable.kind == ItemKind::Predicate
            && callable.parameters == 0
            && callable.temporal <= limit;
        accepted.then_some(*name)
    }

    /// Whether the rules in `docs/alloy.md#one-step` exclude a nested prime or `after`. The text
    /// has no other temporal operator.
    fn observes_one_step(&self, text: &[&str]) -> bool {
        let count = |found: &dyn Fn(&str) -> bool| text.iter().filter(|word| found(word)).count();
        let after = count(&|word| word == "after");
        let other = count(&|word| word != "after" && self.is_next_state(word));
        if after > 0 {
            return after == 1 && other == 0 && !text.contains(&"let");
        }
        if other > 0 && text.contains(&"let") {
            return false;
        }
        text.iter().enumerate().all(|(index, word)| match *word {
            "'" => index > 0 && is_name(text[index - 1]) && !self.is_next_state(text[index - 1]),
            word if self.is_next_state(word) => self.is_plain_call(text, index),
            _ => true,
        })
    }

    fn is_next_state(&self, word: &str) -> bool {
        operator(word) == Temporal::Step
            || self
                .names
                .get(word)
                .is_some_and(|index| self.list[*index].temporal >= Temporal::Step)
    }

    /// Whether the callable at `index` receives every argument in the brackets after its name, and
    /// no argument is next-state. Alloy also takes arguments from `A.p`, `A.(p[B])` and
    /// `(p[B])[A]`, so a call with missing arguments is not accepted.
    fn is_plain_call(&self, text: &[&str], index: usize) -> bool {
        let before = match &text[..index] {
            [before @ .., "this", "/"] => before,
            [.., "/"] => return false,
            before => before,
        };
        if before.last() == Some(&".") {
            return false;
        }
        let mut supplied = 0;
        let mut rest = &text[index + 1..];
        while rest.first() == Some(&"[") {
            let Some(length) = self.state_arguments(rest) else {
                return false;
            };
            supplied += count_separated(&rest[1..length - 1]);
            rest = &rest[length..];
        }
        let callable = self.names.get(text[index]).map(|index| &self.list[*index]);
        callable.is_some_and(|callable| supplied >= callable.parameters)
    }

    /// Returns the length of the brackets at the start of the text, or `None` if they contain
    /// anything next-state or a quantifier, whose commas do not separate arguments.
    fn state_arguments(&self, text: &[&str]) -> Option<usize> {
        let mut depth = 0_usize;
        for (index, word) in text.iter().enumerate() {
            match *word {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                "|" if depth == 1 => return None,
                word if self.is_next_state(word) => return None,
                _ => {}
            }
            if depth == 0 {
                return Some(index + 1);
            }
        }
        None
    }
}

/// Counts the parts between the commas that are not in brackets.
fn count_separated(text: &[&str]) -> usize {
    let mut depth = 0_usize;
    let mut commas = 0;
    for word in text {
        match *word {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            "," if depth == 0 => commas += 1,
            _ => {}
        }
    }
    if text.is_empty() {
        0
    } else {
        commas + 1
    }
}
