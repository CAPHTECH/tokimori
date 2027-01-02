use std::collections::HashMap;

use super::parse::{Item, Parent, Scope};
use super::token::Token;

/// A signature that is not a subset signature, and its bounds in one command.
struct Node {
    abstracted: bool,
    /// The name after `extends`.
    parent: Option<usize>,
    extensions: Vec<usize>,
    /// The entry of the scope, or the bound of a static `one` or `lone`.
    number: Option<u64>,
    /// Whether the signature always has as many atoms as its number.
    exact: bool,
}

/// What holds for a signature together with everything below it.
#[derive(Clone, Default)]
struct Subtree {
    /// Whether the signature has a number or its extensions determine its size.
    bounded: bool,
    any_number: bool,
    /// The atoms that the signature must have.
    required: u64,
}

/// Checks that Alloy uses the signature bounds as written, or returns the reason why it might not.
///
/// This follows the rules in `docs/alloy.md#effective-signature-scopes`.
pub(super) fn check_effective(
    tokens: &[Token<'_>],
    items: &[&Item],
    scope: Option<&Scope>,
) -> Result<(), &'static str> {
    let mut nodes = Vec::new();
    let mut names = HashMap::new();
    for item in items.iter().copied() {
        let Some(header) = item.signature.as_ref() else {
            continue;
        };
        let parent = match header.parent {
            Parent::None => None,
            Parent::Extends(name) => Some(name),
            Parent::Subset => continue,
        };
        let multiplicity = header.multiplicity.filter(|_| !header.variable);
        let multiplicity = multiplicity.map(|index| tokens[index].text);
        for name in &item.names {
            names.insert(tokens[*name].text, nodes.len());
            nodes.push(Node {
                abstracted: header.abstracted,
                parent,
                extensions: Vec::new(),
                number: matches!(multiplicity, Some("one" | "lone")).then_some(1),
                exact: multiplicity == Some("one"),
            });
        }
    }
    for entry in scope.iter().flat_map(|scope| &scope.signatures) {
        let index = names
            .get(tokens[entry.name].text)
            .ok_or("the scope has an entry for a subset signature")?;
        let node = &mut nodes[*index];
        node.number = Some(value(tokens[entry.number].text));
        node.exact |= entry.exact;
    }
    let order = top_down(tokens, &mut nodes, &names)?;
    let general = match scope {
        Some(scope) if scope.overall.is_some() => {
            scope.overall.map(|index| value(tokens[index].text))
        }
        Some(scope) if !scope.signatures.is_empty() => None,
        _ => Some(3),
    };
    check_bounds(&nodes, &order, general)
}

/// Links each signature to its parent and returns every signature after its parent.
fn top_down(
    tokens: &[Token<'_>],
    nodes: &mut [Node],
    names: &HashMap<&str, usize>,
) -> Result<Vec<usize>, &'static str> {
    let mut order = Vec::new();
    for index in 0..nodes.len() {
        match nodes[index].parent {
            Some(name) => {
                let parent = names
                    .get(tokens[name].text)
                    .ok_or("a signature extends no extensible signature of the module")?;
                nodes[*parent].extensions.push(index);
            }
            None => order.push(index),
        }
    }
    let mut next = 0;
    while let Some(index) = order.get(next) {
        order.extend(nodes[*index].extensions.clone());
        next += 1;
    }
    if order.len() < nodes.len() {
        return Err("signatures extend each other in a cycle");
    }
    Ok(order)
}

/// Checks the shape and the number of every signature.
///
/// `general` is the number for top-level signatures without their own bound.
fn check_bounds(nodes: &[Node], order: &[usize], general: Option<u64>) -> Result<(), &'static str> {
    let mut number_above = vec![false; nodes.len()];
    for index in order {
        for extension in &nodes[*index].extensions {
            number_above[*extension] = number_above[*index] || nodes[*index].number.is_some();
        }
    }
    let mut subtrees = vec![Subtree::default(); nodes.len()];
    for index in order.iter().rev().copied() {
        let node = &nodes[index];
        let below = || node.extensions.iter().map(|e| &subtrees[*e]);
        let any_number = below().any(|subtree| subtree.any_number);
        let required = below().fold(0_u64, |sum, subtree| sum.saturating_add(subtree.required));
        let determined = node.abstracted
            && node.number.is_none()
            && !node.extensions.is_empty()
            && below().all(|subtree| subtree.bounded);

        let has_safe_shape = !node.abstracted
            || node.extensions.len() < 2
            || node.extensions.iter().all(|e| nodes[*e].number.is_some())
            || !any_number
            || (determined && !number_above[index]);
        if !has_safe_shape {
            return Err("the scope of an extension can depend on the order of the declarations");
        }

        let mut number = node.number;
        if number.is_none() && !determined && node.parent.is_none() {
            number = Some(general.ok_or("no number applies to a top-level signature")?);
        }
        if number.is_some_and(|number| number < required) {
            return Err("the extensions of a signature need more atoms than its number");
        }
        subtrees[index] = Subtree {
            bounded: node.number.is_some() || determined,
            any_number: node.number.is_some() || any_number,
            required: node.number.filter(|_| node.exact).unwrap_or(required),
        };
    }
    Ok(())
}

/// Reads a decimal number. Alloy rejects numbers far below the limit.
fn value(digits: &str) -> u64 {
    digits.parse().unwrap_or(u64::MAX)
}
