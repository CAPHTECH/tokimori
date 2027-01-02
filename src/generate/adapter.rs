use std::fmt;

use crate::mapping::{self, Inventory, Mapping};

use super::{Config, Diagnostic, Expression, Status, FORMAT, MARKER};

mod check;
mod render;
mod runtime;
mod text;

use text::{fnv1a, Quoted};

const FORMAT_PREFIX: &str = "// Format: ";

pub(super) fn display(diagnostic: &Diagnostic<'_>, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let (problem, declaration) = match *diagnostic {
        Diagnostic::Mapping(inner) => return write!(f, "{inner}"),
        Diagnostic::InvalidImport { import } => {
            return write!(f, "invalid import {}", Quoted(import));
        }
        Diagnostic::InvalidExpression { expression } => {
            f.write_str("invalid Rust expression for ")?;
            return match expression {
                Expression::Model => f.write_str("the model"),
                Expression::Predicate(name) => write!(f, "predicate {}", Quoted(name)),
                Expression::Action(name) => write!(f, "action {}", Quoted(name)),
            };
        }
        Diagnostic::InvalidTestName { declaration, test } => {
            write!(f, "invalid test name {}", Quoted(test))?;
            ("", declaration)
        }
        Diagnostic::DuplicateTestName { declaration, test } => {
            write!(f, "duplicate test name {}", Quoted(test))?;
            ("", declaration)
        }
        Diagnostic::UnsupportedFormula { declaration } => ("unsupported formula", declaration),
        Diagnostic::MissingTrigger { declaration } => ("missing expected trigger", declaration),
        Diagnostic::DuplicateTrigger { declaration } => ("duplicate expected trigger", declaration),
        Diagnostic::UnknownTrigger { declaration } => ("unknown expected trigger", declaration),
    };
    write!(f, "{problem} (declaration {})", Quoted(declaration))
}

pub(super) fn generate<'a>(
    inventory: &Inventory<'a>,
    mapping: &Mapping<'a>,
    config: &Config<'a>,
) -> Result<String, Vec<Diagnostic<'a>>> {
    mapping::validate(inventory, mapping).map_err(|found| {
        found
            .into_iter()
            .map(Diagnostic::Mapping)
            .collect::<Vec<_>>()
    })?;
    let problems = check::check(inventory, mapping, config);
    if !problems.is_empty() {
        return Err(problems);
    }
    let body = render::render(inventory, mapping, config).map_err(|problem| vec![problem])?;
    let digest = digest_line(&body);
    Ok(format!(
        "{MARKER}\n{FORMAT_PREFIX}{FORMAT}\n{digest}\n{body}"
    ))
}

pub(super) fn status(existing: Option<&str>, generated: &str) -> Status {
    let Some(existing) = existing else {
        return Status::Missing;
    };
    if existing == generated {
        return Status::Current;
    }
    let (first, rest) = existing.split_once('\n').unwrap_or((existing, ""));
    if first != MARKER {
        return Status::Handwritten;
    }
    let unedited = rest
        .split_once('\n')
        .filter(|(format, _)| is_format_line(format))
        .and_then(|(_, rest)| rest.split_once('\n'))
        .is_some_and(|(digest, body)| digest == digest_line(body));
    if unedited {
        Status::Stale
    } else {
        Status::Edited
    }
}

/// Whether some release can have written this line. The version can have any length.
fn is_format_line(line: &str) -> bool {
    line.strip_prefix(FORMAT_PREFIX).is_some_and(|version| {
        !version.is_empty()
            && version.bytes().all(|byte| byte.is_ascii_digit())
            && (version == "0" || !version.starts_with('0'))
    })
}

fn digest_line(body: &str) -> String {
    format!("// Digest: fnv1a64:{:016x}", fnv1a(body.as_bytes()))
}
