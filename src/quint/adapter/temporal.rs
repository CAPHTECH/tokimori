use std::collections::HashSet;

use crate::mapping::{Assumption, Property};

use super::declarations::outer;
use super::lexer::Token;

/// Reads `property` or `premises implies property`, where the premises are distinct names.
pub(super) fn read_property<'a>(body: &[Token<'a>]) -> Option<(Vec<&'a str>, Property<'a>)> {
    match split(without_parentheses(body), "implies")[..] {
        [property] => Some((Vec::new(), read_conclusion(property)?)),
        [premises, property] => Some((read_premises(premises)?, read_conclusion(property)?)),
        // `implies` associates to the left, so the first ones are no list of premises.
        _ => None,
    }
}

fn read_premises<'a>(tokens: &[Token<'a>]) -> Option<Vec<&'a str>> {
    let tokens = without_parentheses(tokens);
    let names = match braced(tokens, "and") {
        Some(entries) => split(entries, ",").into_iter().map(name).collect(),
        None => read_conjunction(tokens),
    }?;
    let mut seen = HashSet::new();
    names.iter().all(|name| seen.insert(*name)).then_some(names)
}

/// Reads names joined by `and`. The brackets are already matched.
fn read_conjunction<'a>(tokens: &[Token<'a>]) -> Option<Vec<&'a str>> {
    let mut names = Vec::new();
    let mut needs_name = true;
    for token in tokens {
        match token.text {
            "(" if needs_name => {}
            ")" if !needs_name => {}
            "and" if !needs_name => needs_name = true,
            text if needs_name && token.is_name() => {
                names.push(text);
                needs_name = false;
            }
            _ => return None,
        }
    }
    (!needs_name).then_some(names)
}

fn read_conclusion<'a>(tokens: &[Token<'a>]) -> Option<Property<'a>> {
    let tokens = without_parentheses(tokens);
    if let [trigger, response] = split(tokens, "leadsTo")[..] {
        return Some(Property::Response {
            trigger: name(trigger)?,
            response: name(response)?,
        });
    }
    match call(tokens)? {
        ("always", argument) => read_always(argument),
        ("eventually", argument) => name(argument).map(Property::Eventually),
        _ => None,
    }
}

fn read_always<'a>(argument: &[Token<'a>]) -> Option<Property<'a>> {
    let argument = without_parentheses(argument);
    if let Some(predicate) = name(argument) {
        return Some(Property::Always(predicate));
    }
    if let [trigger, response] = split(argument, "implies")[..] {
        let ("eventually", response) = call(without_parentheses(response))? else {
            return None;
        };
        return Some(Property::Response {
            trigger: name(trigger)?,
            response: name(response)?,
        });
    }
    match call(argument)? {
        ("not", argument) => name(argument).map(Property::Never),
        ("eventually", argument) => name(argument).map(Property::InfinitelyOften),
        _ => None,
    }
}

/// Reads `weakFair(A, v)` or `strongFair(A, v)` and returns the names in `v`, if it only has names.
pub(super) fn read_fairness<'a>(
    body: &[Token<'a>],
) -> Option<(Assumption<'a>, Option<Vec<&'a str>>)> {
    let (function, arguments) = call(without_parentheses(body))?;
    let [action, subscript] = split(arguments, ",")[..] else {
        return None;
    };
    let assumption = match function {
        "weakFair" => Assumption::Weak(name(action)?),
        "strongFair" => Assumption::Strong(name(action)?),
        _ => return None,
    };
    let elements = without_trailing_comma(without_parentheses(subscript));
    Some((
        assumption,
        split(elements, ",").into_iter().map(name).collect(),
    ))
}

/// Reads `keyword { ... }` and returns the tokens in the braces.
pub(super) fn braced<'t, 'a>(tokens: &'t [Token<'a>], keyword: &str) -> Option<&'t [Token<'a>]> {
    match tokens {
        [first, open, entries @ .., _]
            if first.text == keyword && open.text == "{" && open.closing == entries.len() + 1 =>
        {
            Some(without_trailing_comma(entries))
        }
        _ => None,
    }
}

/// Whether the form of an action shows that it is Boolean: an assignment, `all` or `any`.
pub(super) fn is_plain_action(body: &[Token<'_>]) -> bool {
    let body = without_brackets(body, &["(", "{"]);
    match body {
        [variable, prime, equals, value @ ..]
            if variable.is_name() && prime.text == "'" && equals.text == "=" =>
        {
            !has_weaker_operator(value)
        }
        _ => braced(body, "all").or(braced(body, "any")).is_some(),
    }
}

/// Whether an operator ends the assigned value. `x' = 0 -> 1` is a pair with an assignment in it.
fn has_weaker_operator(value: &[Token<'_>]) -> bool {
    outer(value)
        // The rest belongs to the last branch or to the lambda.
        .take_while(|(_, token)| !matches!(token.text, "if" | "=>"))
        .any(|(index, token)| match token.text {
            "->" | "=" => true,
            "and" | "or" | "iff" | "leadsTo" | "implies" => is_infix(&value[..index]),
            _ => false,
        })
}

/// Tells `p and q` from `and { p, q }` and `p.and(q)` by the tokens before the operator.
fn is_infix(before: &[Token<'_>]) -> bool {
    match before {
        [.., last] if last.text == "." => false,
        [.., dot, _] if dot.text == "." => true,
        [.., last] => last.ends_expression(),
        [] => false,
    }
}

fn call<'t, 'a>(tokens: &'t [Token<'a>]) -> Option<(&'a str, &'t [Token<'a>])> {
    match tokens {
        [function, open, arguments @ .., _]
            if function.is_name() && open.text == "(" && open.closing == arguments.len() + 1 =>
        {
            Some((function.text, without_trailing_comma(arguments)))
        }
        _ => None,
    }
}

fn name<'a>(tokens: &[Token<'a>]) -> Option<&'a str> {
    match without_parentheses(tokens) {
        [token] if token.is_name() => Some(token.text),
        _ => None,
    }
}

/// Removes the parentheses around all tokens, which can also be those of a tuple.
fn without_parentheses<'t, 'a>(tokens: &'t [Token<'a>]) -> &'t [Token<'a>] {
    without_brackets(tokens, &["("])
}

fn without_brackets<'t, 'a>(mut tokens: &'t [Token<'a>], opening: &[&str]) -> &'t [Token<'a>] {
    while let [open, inner @ .., _] = tokens {
        if !opening.contains(&open.text) || open.closing != inner.len() + 1 {
            break;
        }
        tokens = inner;
    }
    tokens
}

fn without_trailing_comma<'t, 'a>(tokens: &'t [Token<'a>]) -> &'t [Token<'a>] {
    match tokens {
        [entries @ .., comma] if comma.text == "," => entries,
        _ => tokens,
    }
}

/// Splits at every separator outside all brackets. There is always at least one part.
pub(super) fn split<'t, 'a>(tokens: &'t [Token<'a>], separator: &str) -> Vec<&'t [Token<'a>]> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, _) in outer(tokens).filter(|(_, token)| token.text == separator) {
        parts.push(&tokens[start..index]);
        start = index + 1;
    }
    parts.push(&tokens[start..]);
    parts
}
