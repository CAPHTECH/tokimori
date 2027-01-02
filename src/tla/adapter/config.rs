use super::cursor::Cursor;
use super::lexer::{span, tokens, Kind, Token};
use super::module::is_reserved;
use super::{ErrorKind, Problem};

/// Every statement word of TLC, including the unsupported ones.
const STATEMENTS: [&str; 20] = [
    "ACTION_CONSTRAINT",
    "ACTION_CONSTRAINTS",
    "ALIAS",
    "CHECK_DEADLOCK",
    "CONSTANT",
    "CONSTANTS",
    "CONSTRAINT",
    "CONSTRAINTS",
    "INIT",
    "INVARIANT",
    "INVARIANTS",
    "NEXT",
    "POSTCONDITION",
    "PROPERTIES",
    "PROPERTY",
    "SPECIFICATION",
    "SYMMETRY",
    "TYPE",
    "TYPE_CONSTRAINT",
    "VIEW",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Selection {
    Invariant,
    Property,
}

pub(super) struct Assignment<'a> {
    pub(super) name: &'a str,
    pub(super) line: usize,
    pub(super) text: &'a str,
}

pub(super) struct Config<'a> {
    /// The name of the operator and the line that selects it.
    pub(super) specification: (&'a str, usize),
    pub(super) constants: Vec<Assignment<'a>>,
    pub(super) selections: Vec<(&'a str, usize, Selection)>,
}

impl<'a> Config<'a> {
    pub(super) fn read(text: &'a str) -> Result<Self, Problem> {
        let tokens = tokens(text)?;
        let mut specification = None;
        let mut constants = Vec::new();
        let mut selections = Vec::new();
        for statement in tokens.chunk_by(|_, next| !starts_statement(next)) {
            let mut cursor = Cursor::new(statement);
            let Token { kind, line, .. } = cursor.next()?;
            match kind {
                Kind::Name("SPECIFICATION") => {
                    let operator = cursor.name()?;
                    cursor.end()?;
                    if specification.replace(operator).is_some() {
                        return Err((line, ErrorKind::Duplicate));
                    }
                }
                Kind::Name("CONSTANT" | "CONSTANTS") => {
                    one_or_more(&mut cursor, |cursor| {
                        constants.push(assignment(text, cursor)?);
                        Ok(())
                    })?;
                }
                Kind::Name("INVARIANT" | "INVARIANTS") => {
                    select(&mut cursor, Selection::Invariant, &mut selections)?;
                }
                Kind::Name("PROPERTY" | "PROPERTIES") => {
                    select(&mut cursor, Selection::Property, &mut selections)?;
                }
                _ => return Err((line, ErrorKind::Syntax)),
            }
        }
        Ok(Self {
            specification: specification.ok_or((1, ErrorKind::Missing("SPECIFICATION")))?,
            constants,
            selections,
        })
    }
}

fn starts_statement(token: &Token<'_>) -> bool {
    matches!(token.kind, Kind::Name(word) if STATEMENTS.contains(&word))
}

fn one_or_more<'t, 'a>(
    cursor: &mut Cursor<'t, 'a>,
    mut entry: impl FnMut(&mut Cursor<'t, 'a>) -> Result<(), Problem>,
) -> Result<(), Problem> {
    entry(cursor)?;
    while !cursor.rest().is_empty() {
        entry(cursor)?;
    }
    Ok(())
}

fn select<'a>(
    cursor: &mut Cursor<'_, 'a>,
    selection: Selection,
    selections: &mut Vec<(&'a str, usize, Selection)>,
) -> Result<(), Problem> {
    one_or_more(cursor, |cursor| {
        let (name, line) = cursor.name()?;
        selections.push((name, line, selection));
        Ok(())
    })
}

fn assignment<'a>(text: &'a str, cursor: &mut Cursor<'_, 'a>) -> Result<Assignment<'a>, Problem> {
    let tokens = cursor.rest();
    let (name, line) = cursor.name()?;
    cursor.expect(Kind::Symbol("="))?;
    value(cursor)?;
    let length = tokens.len() - cursor.rest().len();
    Ok(Assignment {
        name,
        line,
        text: span(text, &tokens[..length]),
    })
}

/// Reads one value. Sets can be nested to any depth.
fn value(cursor: &mut Cursor<'_, '_>) -> Result<(), Problem> {
    let mut open_sets = 0_usize;
    loop {
        let token = cursor.next()?;
        match token.kind {
            Kind::Symbol("{") => {
                open_sets += 1;
                if !cursor.skip("}") {
                    continue;
                }
                open_sets -= 1;
            }
            Kind::Name(name) if !is_reserved(name) => {}
            Kind::Number(_) | Kind::String(_) => {}
            _ => return Err((token.line, ErrorKind::Syntax)),
        }
        // A value is complete. It can be the last one of several sets.
        while open_sets > 0 && !cursor.skip(",") {
            cursor.expect(Kind::Symbol("}"))?;
            open_sets -= 1;
        }
        if open_sets == 0 {
            return Ok(());
        }
    }
}
