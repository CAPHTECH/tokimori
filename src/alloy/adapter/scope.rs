use std::collections::HashMap;

use super::parse::{Item, Parent, Scope};
use super::token::Token;

/// A signature that is not a subset signature, and its bounds in one command.
struct Node<'p> {
    item: &'p Item,
    extensions: Vec<usize>,
    /// The entry of the scope, or the bound of a static `one` or `lone`.
    number: Option<u64>,
    /// Whether the signature always has as many atoms as its number.
    exact: bool,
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
        if matches!(header.parent, Parent::Subset) {
            continue;
        }
        let multiplicity = header.multiplicity.filter(|_| !header.variable);
        let multiplicity = multiplicity.map(|index| tokens[index].text);
        for name in &item.names {
            names.insert(tokens[*name].text, nodes.len());
            nodes.push(Node {
                item,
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
    nodes: &mut [Node<'_>],
    names: &HashMap<&str, usize>,
) -> Result<Vec<usize>, &'static str> {
    let mut order = Vec::new();
    for index in 0..nodes.len() {
        match parent(nodes[index].item) {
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

fn parent(item: &Item) -> Option<usize> {
    match item.signature.as_ref()?.parent {
        Parent::Extends(name) => Some(name),
        _ => None,
    }
}

/// Compares each signature's number with the atoms that it must have, from the extensions up.
///
/// `general` is the number for top-level signatures without their own bound.
fn check_bounds(
    nodes: &[Node<'_>],
    order: &[usize],
    general: Option<u64>,
) -> Result<(), &'static str> {
    let mut bounded = vec![false; nodes.len()];
    let mut required = vec![0_u64; nodes.len()];
    for index in order.iter().rev().copied() {
        let node = &nodes[index];
        let extensions = node.extensions.iter().copied();
        let with_bound = extensions.clone().filter(|e| bounded[*e]).count();
        let abstracted = node.item.signature.as_ref().is_some_and(|s| s.abstracted);
        if abstracted && with_bound > 0 && with_bound < node.extensions.len() {
            return Err("an abstract signature has extensions with and without their own bound");
        }
        // Depending on the order of the declarations, Alloy can derive the bound of such an
        // extension from the parent's number before it considers the extension's own extensions.
        let derived = extensions.clone().any(|e| nodes[e].number.is_none());
        if abstracted && node.number.is_some() && with_bound > 1 && derived {
            return Err("an abstract signature can limit an extension without its own number");
        }
        let determined = abstracted && with_bound > 0;
        bounded[index] = node.number.is_some() || determined;

        let mut number = node.number;
        if !bounded[index] && parent(node.item).is_none() {
            number = general;
            if number.is_none() {
                return Err("no number applies to a top-level signature");
            }
        }
        let atoms = extensions.fold(0_u64, |sum, e| sum.saturating_add(required[e]));
        if number.is_some_and(|number| number < atoms) {
            return Err("the extensions of a signature need more atoms than its number");
        }
        required[index] = match number {
            Some(number) if node.exact => number,
            _ => atoms,
        };
    }
    Ok(())
}

/// Reads a decimal number. Alloy rejects numbers far below the limit.
fn value(digits: &str) -> u64 {
    digits.parse().unwrap_or(u64::MAX)
}
