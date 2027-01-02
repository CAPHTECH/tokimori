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
    /// The number of parameters, or `None` if their list is not simple enough to count them.
    arity: Option<usize>,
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
                arity: arity(&texts(tokens, &item.parameters)),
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
            && callable.arity == Some(0)
            && callable.temporal <= limit;
        accepted.then_some(*name)
    }

    /// Whether a text has one of the forms in `docs/alloy.md#one-step`, which cannot nest. This
    /// matters only for a text that is next-state.
    fn observes_one_step(&self, text: &[&str]) -> bool {
        let after = text.iter().filter(|word| **word == "after").count();
        let next_state = text.iter().filter(|word| self.is_next_state(word)).count();
        if after > 0 && next_state > 1 {
            return false;
        }
        text.iter().enumerate().all(|(index, word)| match *word {
            "after" => true,
            "'" => index > 0 && self.can_take_prime(text[index - 1]),
            "/" => index > 0 && text[index - 1] == "this",
            word if self.is_next_state(word) => self.is_call(text, index),
            word => is_step_token(word),
        })
    }

    fn is_next_state(&self, word: &str) -> bool {
        operator(word) == Temporal::Step
            || self
                .get(word)
                .is_some_and(|callable| callable.temporal >= Temporal::Step)
    }

    fn get(&self, word: &str) -> Option<&Callable> {
        self.names.get(word).map(|index| &self.list[*index])
    }

    fn can_take_prime(&self, word: &str) -> bool {
        let has_parameters = |callable: &Callable| callable.arity != Some(0);
        is_name(word) && !self.is_next_state(word) && !self.get(word).is_some_and(has_parameters)
    }

    /// Whether the next-state callable at `index` has no dot before it and all its arguments in
    /// the brackets after it.
    fn is_call(&self, text: &[&str], index: usize) -> bool {
        let (before, after) = (&text[..index], &text[index + 1..]);
        if let [.., "."] | [.., ".", "this", "/"] = before {
            return false;
        }
        match self.get(text[index]).and_then(|callable| callable.arity) {
            Some(0) => {
                let rest = after.strip_prefix(&["[", "]"]).unwrap_or(after);
                !matches!(rest.first(), Some(&("[" | "(" | "{")))
            }
            Some(arity) => self.is_complete(after, arity),
            None => false,
        }
    }

    /// Whether the text begins with brackets that hold one argument for each parameter, each of
    /// them built only from accepted parts of one state.
    fn is_complete(&self, text: &[&str], arity: usize) -> bool {
        if text.first() != Some(&"[") {
            return false;
        }
        // The arguments still missing in each open call, or `None` for a parenthesis.
        let mut open = vec![Some(arity)];
        let mut index = 1;
        while let Some(word) = text.get(index) {
            let next = text.get(index + 1).copied();
            let is_empty = matches!(text[index - 1], "[" | "," | "(");
            match (*word, open.last_mut()) {
                ("(", _) => open.push(None),
                (")", Some(None)) if !is_empty => {
                    open.pop();
                }
                (",", Some(Some(missing))) if !is_empty && *missing > 1 => *missing -= 1,
                ("]", Some(Some(1))) if !is_empty && next != Some("[") => {
                    open.pop();
                    if open.is_empty() {
                        return true;
                    }
                }
                ("/", _) if text[index - 1] == "this" && next.is_some_and(is_name) => {}
                ("." | "+" | "-" | "&" | "->" | "~" | "^" | "*" | "#", _) => {}
                (word, _) if is_number(word) => {}
                (word, _) if is_name(word) && !self.is_next_state(word) => {
                    match self.get(word).map_or(Some(0), |callable| callable.arity) {
                        Some(0) => {}
                        Some(arity) if next == Some("[") => {
                            open.push(Some(arity));
                            index += 1;
                        }
                        _ => return false,
                    }
                }
                _ => return false,
            }
            index += 1;
        }
        false
    }
}

/// Whether a next-state text can contain this token anywhere.
fn is_step_token(word: &str) -> bool {
    is_name(word)
        || is_number(word)
        || matches!(
            word,
            "some"
                | "lone"
                | "one"
                | "in"
                | "int"
                | "Int"
                | "var"
                | "abstract"
                | "sig"
                | "extends"
                | "pred"
                | "fun"
                | "+"
                | "-"
                | "&"
                | "."
                | ","
                | ":"
                | "|"
                | "="
                | "!"
                | "<"
                | ">"
                | "#"
                | "~"
                | "^"
                | "*"
                | "=>"
                | "->"
                | "("
                | ")"
                | "["
                | "]"
                | "{"
                | "}"
        )
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|byte| byte.is_ascii_digit())
}

/// Counts the parameters, or returns `None` if a comma might not separate two of them.
fn arity(parameters: &[&str]) -> Option<usize> {
    if parameters.is_empty() {
        return Some(0);
    }
    let accepted = |word: &&str| {
        is_name(word)
            || matches!(
                *word,
                "some" | "lone" | "one" | "int" | "Int" | "," | ":" | "." | "+" | "-" | "&" | "->"
            )
    };
    let parts = || parameters.split(|word| *word == ",");
    let is_simple = parameters.iter().all(accepted) && parts().all(|part| !part.is_empty());
    is_simple.then(|| parts().count())
}
