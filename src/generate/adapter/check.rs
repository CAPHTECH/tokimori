use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    iter,
    str::Chars,
};

use crate::mapping::{Inventory, Mapping, Meaning, Property};

use super::super::{Config, Diagnostic, Expression};
use super::text::is_hidden;

/// Strict and reserved keywords of every edition through 2024, and `_`.
const RESERVED: [&str; 53] = [
    "Self", "_", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if",
    "impl", "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub",
    "ref", "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Reports every violation of rules G2 to G6 for a valid mapping, in the documented order.
pub(super) fn check<'a>(
    inventory: &Inventory<'a>,
    mapping: &Mapping<'a>,
    config: &Config<'a>,
) -> Vec<Diagnostic<'a>> {
    let invalid = |text, expression| {
        (!is_expression(text)).then_some(Diagnostic::InvalidExpression { expression })
    };
    let mut problems = Vec::new();
    for &import in &config.imports {
        if !is_import(import) {
            problems.push(Diagnostic::InvalidImport { import });
        }
    }
    problems.extend(invalid(mapping.model, Expression::Model));
    let responses = properties(inventory, mapping, config, &mut problems);
    for row in &mapping.predicates {
        problems.extend(invalid(row.atom, Expression::Predicate(row.predicate)));
    }
    for row in &mapping.actions {
        problems.extend(invalid(row.rust, Expression::Action(row.action)));
    }
    triggers(config, &responses, &mut problems);
    problems
}

/// Checks each property in inventory order and returns the IDs of the response properties.
fn properties<'a>(
    inventory: &Inventory<'a>,
    mapping: &Mapping<'a>,
    config: &Config<'a>,
    problems: &mut Vec<Diagnostic<'a>>,
) -> HashSet<&'a str> {
    let tests: HashMap<_, _> = mapping
        .tests
        .iter()
        .map(|binding| (binding.declaration.id, binding.test))
        .collect();
    let expected: HashSet<_> = config.triggers.iter().map(|row| row.declaration).collect();
    let used = words(mapping, config);
    let mut names = HashSet::new();
    let mut responses = HashSet::new();
    for item in &inventory.declarations {
        let Meaning::Property { property, .. } = &item.meaning else {
            continue;
        };
        let declaration = item.id;
        if matches!(property, Property::Formula { .. }) {
            problems.push(Diagnostic::UnsupportedFormula { declaration });
        }
        if let Some(&test) = tests.get(declaration) {
            if !is_test_name(test) || used.contains(test) {
                problems.push(Diagnostic::InvalidTestName { declaration, test });
            } else if !names.insert(test) {
                problems.push(Diagnostic::DuplicateTestName { declaration, test });
            }
        }
        if matches!(property, Property::Response { .. }) {
            responses.insert(declaration);
            if !expected.contains(declaration) {
                problems.push(Diagnostic::MissingTrigger { declaration });
            }
        }
    }
    responses
}

/// Returns every word in a mapped expression or an import. A test with such a name would hide an
/// item that an expression takes from a glob import, or an import would give the test an alias.
fn words<'a>(mapping: &Mapping<'a>, config: &Config<'a>) -> HashSet<Cow<'a, str>> {
    let atoms = mapping.predicates.iter().map(|row| row.atom);
    let actions = mapping.actions.iter().map(|row| row.rust);
    iter::once(mapping.model)
        .chain(atoms)
        .chain(actions)
        .chain(config.imports.iter().copied())
        .flat_map(|text| text.split(|c: char| !c.is_alphanumeric() && c != '_'))
        .map(as_rust_reads_it)
        .collect()
}

/// Rust normalizes identifiers to NFC. That turns the Kelvin sign into `K`, and no other character
/// into an ASCII letter, digit or underscore. Test names have only those.
fn as_rust_reads_it(word: &str) -> Cow<'_, str> {
    if word.contains('\u{212a}') {
        word.replace('\u{212a}', "K").into()
    } else {
        word.into()
    }
}

fn triggers<'a>(
    config: &Config<'a>,
    responses: &HashSet<&'a str>,
    problems: &mut Vec<Diagnostic<'a>>,
) {
    let mut seen = HashSet::new();
    for row in &config.triggers {
        let declaration = row.declaration;
        if !responses.contains(declaration) {
            problems.push(Diagnostic::UnknownTrigger { declaration });
        } else if !seen.insert(declaration) {
            problems.push(Diagnostic::DuplicateTrigger { declaration });
        }
    }
}

fn is_import(text: &str) -> bool {
    text.strip_prefix("use ")
        .and_then(|rest| rest.strip_suffix(';'))
        .is_some_and(|tree| !tree.trim().is_empty() && is_expression(tree))
}

fn is_test_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !RESERVED.contains(&name)
}

/// Whether the text stays in the place of one expression on one line. The compiler checks the rest.
fn is_expression(text: &str) -> bool {
    let forbidden = ["//", "/*", "tokimori_generated"];
    if text.contains(is_hidden) || forbidden.iter().any(|part| text.contains(part)) {
        return false;
    }
    let mut open = Vec::new();
    let mut previous = ' ';
    let mut rest = text.chars();
    while let Some(character) = rest.next() {
        let valid = match character {
            '(' | '[' | '{' => {
                open.push(character);
                true
            }
            ')' => open.pop() == Some('('),
            ']' => open.pop() == Some('['),
            '}' => open.pop() == Some('{'),
            ',' | ';' => !open.is_empty(),
            // A raw string would end at another place than the lexer below expects.
            '"' => !matches!(previous, 'r' | '#') && skip_literal(&mut rest, '"'),
            '\'' => skip_character(&mut rest),
            _ => true,
        };
        if !valid {
            return false;
        }
        previous = character;
    }
    open.is_empty()
}

/// Skips the rest of a character literal. Returns false if the literal does not end. The quote of
/// a lifetime skips nothing.
fn skip_character(rest: &mut Chars<'_>) -> bool {
    let mut ahead = rest.clone();
    match (ahead.next(), ahead.next()) {
        (Some('\\'), _) => skip_literal(rest, '\''),
        (Some(_), Some('\'')) => {
            *rest = ahead;
            true
        }
        _ => true,
    }
}

/// Skips to the character after the closing quote. Returns false if there is none.
fn skip_literal(rest: &mut Chars<'_>, quote: char) -> bool {
    while let Some(character) = rest.next() {
        if character == '\\' {
            rest.next();
        } else if character == quote {
            return true;
        }
    }
    false
}
