use std::collections::{HashMap, HashSet};

use super::cursor::Cursor;
use super::lexer::{newlines, span, tokens, Kind, Token};
use super::{ErrorKind, Problem};

const LIBRARY: [&str; 4] = ["Naturals", "Integers", "Sequences", "FiniteSets"];

/// The words that no body can contain.
const UNIT_WORDS: [&str; 16] = [
    "ASSUME",
    "ASSUMPTION",
    "AXIOM",
    "CONSTANT",
    "CONSTANTS",
    "COROLLARY",
    "EXTENDS",
    "INSTANCE",
    "LEMMA",
    "LOCAL",
    "MODULE",
    "PROPOSITION",
    "RECURSIVE",
    "THEOREM",
    "VARIABLE",
    "VARIABLES",
];

/// The level of an operator, in increasing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Level {
    State,
    Action,
    Temporal,
}

pub(super) struct Definition<'a> {
    pub(super) name: &'a str,
    pub(super) line: usize,
    pub(super) text: &'a str,
    pub(super) body: Vec<Token<'a>>,
}

#[derive(Default)]
pub(super) struct Module<'a> {
    pub(super) text: &'a str,
    /// Each constant and the line that declares it.
    pub(super) constants: Vec<(&'a str, usize)>,
    pub(super) variables: HashSet<&'a str>,
    pub(super) definitions: Vec<Definition<'a>>,
    indices: HashMap<&'a str, usize>,
    names: HashSet<&'a str>,
    extends: bool,
}

impl<'a> Module<'a> {
    pub(super) fn read(text: &'a str) -> Result<Self, Problem> {
        let tokens = tokens(text)?;
        let mut units = tokens.chunk_by(|_, next| !next.first);
        header(text, units.next().unwrap_or_default())?;

        let mut module = Self {
            text,
            ..Self::default()
        };
        while let Some(unit) = units.next() {
            let mut cursor = Cursor::new(unit);
            if unit[0].kind != Kind::Equals {
                module.unit(unit)?;
                continue;
            }
            cursor.next()?;
            cursor.end()?;
            return match units.next() {
                Some(unit) => Cursor::new(unit).end().map(|()| module),
                None => Ok(module),
            };
        }
        Err((1, ErrorKind::Missing("====")))
    }

    fn unit(&mut self, unit: &[Token<'a>]) -> Result<(), Problem> {
        let mut cursor = Cursor::new(unit);
        let Token { kind, line, .. } = cursor.next()?;
        match kind {
            Kind::Dashes => cursor.end(),
            Kind::Name("EXTENDS") => {
                if self.extends {
                    return Err((line, ErrorKind::Duplicate));
                }
                self.extends = true;
                let modules = names(&mut cursor)?;
                match modules.iter().find(|(name, _)| !LIBRARY.contains(name)) {
                    Some(&(_, line)) => Err((line, ErrorKind::Syntax)),
                    None => Ok(()),
                }
            }
            Kind::Name("CONSTANT" | "CONSTANTS") => {
                for (name, line) in names(&mut cursor)? {
                    self.declare(name, line)?;
                    self.constants.push((name, line));
                }
                Ok(())
            }
            Kind::Name("VARIABLE" | "VARIABLES") => {
                for (name, line) in names(&mut cursor)? {
                    self.declare(name, line)?;
                    self.variables.insert(name);
                }
                Ok(())
            }
            Kind::Name(name) if !is_reserved(name) => {
                cursor.expect(Kind::Symbol("=="))?;
                let body = cursor.rest();
                // Report an empty body.
                cursor.next()?;
                check_body(body)?;
                self.declare(name, line)?;
                self.indices.insert(name, self.definitions.len());
                self.definitions.push(Definition {
                    name,
                    line,
                    text: span(self.text, unit),
                    body: body.to_vec(),
                });
                Ok(())
            }
            _ => Err((line, ErrorKind::Syntax)),
        }
    }

    fn declare(&mut self, name: &'a str, line: usize) -> Result<(), Problem> {
        if self.names.insert(name) {
            Ok(())
        } else {
            Err((line, ErrorKind::Duplicate))
        }
    }

    /// The index of the definition with this name.
    pub(super) fn find(&self, name: &str) -> Option<usize> {
        self.indices.get(name).copied()
    }

    /// The definitions whose names occur in the body of this one.
    fn references<'s>(&'s self, index: usize) -> impl Iterator<Item = usize> + 's {
        let body = self.definitions[index].body.iter();
        body.filter_map(|token| match token.kind {
            Kind::Name(name) => self.find(name),
            _ => None,
        })
    }

    /// Marks the definitions that the roots reach by name.
    pub(super) fn reached(&self, roots: impl Iterator<Item = usize>) -> Vec<bool> {
        let mut reached = vec![false; self.definitions.len()];
        let mut pending: Vec<_> = roots.collect();
        while let Some(index) = pending.pop() {
            if !reached[index] {
                reached[index] = true;
                pending.extend(self.references(index));
            }
        }
        reached
    }

    /// The level of each definition, including the operators that it names.
    pub(super) fn levels(&self) -> Vec<Level> {
        let mut users = vec![Vec::new(); self.definitions.len()];
        for user in 0..self.definitions.len() {
            for used in self.references(user) {
                users[used].push(user);
            }
        }
        let own: Vec<_> = self
            .definitions
            .iter()
            .map(|definition| own_level(&definition.body))
            .collect();
        let mut levels = vec![Level::State; own.len()];
        for level in [Level::Temporal, Level::Action] {
            let mut pending: Vec<_> = (0..own.len())
                .filter(|&index| own[index] == level)
                .collect();
            while let Some(index) = pending.pop() {
                if levels[index] < level {
                    levels[index] = level;
                    pending.extend(&users[index]);
                }
            }
        }
        levels
    }
}

fn is_reserved(word: &str) -> bool {
    UNIT_WORDS.contains(&word) || matches!(word, "LET" | "IN")
}

/// Checks `---- MODULE Name ----`.
fn header(text: &str, unit: &[Token<'_>]) -> Result<(), Problem> {
    let mut kinds = unit.iter().map(Token::kind);
    if kinds.next() != Some(Kind::Dashes) || kinds.next() != Some(Kind::Name("MODULE")) {
        return Err((1, ErrorKind::Missing("MODULE")));
    }
    let Token {
        first, start, line, ..
    } = unit[0];
    if !first {
        return Err((line, ErrorKind::Syntax));
    }
    check_preamble(&text[..start])?;
    let mut cursor = Cursor::new(unit);
    cursor.expect(Kind::Dashes)?;
    cursor.expect(Kind::Name("MODULE"))?;
    name(&mut cursor)?;
    cursor.expect(Kind::Dashes)?;
    cursor.end()
}

/// TLC takes the first header in the file, even inside a comment.
fn check_preamble(text: &str) -> Result<(), Problem> {
    let mut words = text.match_indices("MODULE");
    match words.find(|(at, _)| text[..*at].trim_end().ends_with("----")) {
        Some((at, _)) => {
            let line = newlines(&text.as_bytes()[..at]) + 1;
            Err((line, ErrorKind::Syntax))
        }
        None => Ok(()),
    }
}

fn name<'a>(cursor: &mut Cursor<'_, 'a>) -> Result<(&'a str, usize), Problem> {
    let (name, line) = cursor.name()?;
    if is_reserved(name) {
        Err((line, ErrorKind::Syntax))
    } else {
        Ok((name, line))
    }
}

/// Reads the rest of the unit as one or more names with commas between them.
fn names<'a>(cursor: &mut Cursor<'_, 'a>) -> Result<Vec<(&'a str, usize)>, Problem> {
    let mut names = vec![name(cursor)?];
    while cursor.skip(",") {
        names.push(name(cursor)?);
    }
    cursor.end()?;
    Ok(names)
}

/// Rejects what would be another unit, and pairs each `LET` with its `IN`.
fn check_body(body: &[Token<'_>]) -> Result<(), Problem> {
    let mut open_lets = 0_usize;
    let mut previous = None;
    for token in body {
        let fits = match token.kind {
            Kind::Dashes | Kind::Equals => false,
            Kind::Name("LET") => {
                open_lets += 1;
                true
            }
            Kind::Name("IN") if open_lets > 0 => {
                open_lets -= 1;
                true
            }
            Kind::Name(word) => word != "IN" && !UNIT_WORDS.contains(&word),
            Kind::Symbol("==") => {
                let named = matches!(previous, Some(Kind::Name(name)) if !is_reserved(name));
                open_lets > 0 && named
            }
            _ => true,
        };
        if !fits {
            return Err((token.line, ErrorKind::Syntax));
        }
        previous = Some(token.kind);
    }
    match body.last() {
        Some(last) if open_lets > 0 => Err((last.line, ErrorKind::Syntax)),
        _ => Ok(()),
    }
}

fn own_level(body: &[Token<'_>]) -> Level {
    let levels = body.iter().map(|token| match token.kind {
        Kind::Fairness(_) | Kind::Symbol("[]" | "<>" | "~>" | "-+->" | "\\EE" | "\\AA") => {
            Level::Temporal
        }
        Kind::Symbol("'" | "\\cdot") | Kind::Name("UNCHANGED" | "ENABLED") => Level::Action,
        _ => Level::State,
    });
    levels.max().unwrap_or(Level::State)
}
