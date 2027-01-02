use std::collections::{HashMap, HashSet};

use super::cursor::Cursor;
use super::lexer::{newlines, span, tokens, Kind, Token};
use super::{ErrorKind, Problem};

const LIBRARY: [&str; 4] = ["Naturals", "Integers", "Sequences", "FiniteSets"];

/// The reserved words that no body can contain. The first ones start a unit, and the others belong to
/// proofs and to those units.
const FORBIDDEN_WORDS: [&str; 38] = [
    "ASSUME",
    "ASSUMPTION",
    "AXIOM",
    "CONSTANT",
    "CONSTANTS",
    "COROLLARY",
    "EXTENDS",
    "HIDE",
    "INSTANCE",
    "LEMMA",
    "LOCAL",
    "MODULE",
    "PROPOSITION",
    "RECURSIVE",
    "THEOREM",
    "USE",
    "VARIABLE",
    "VARIABLES",
    "ACTION",
    "BY",
    "DEF",
    "DEFINE",
    "DEFS",
    "HAVE",
    "NEW",
    "OBVIOUS",
    "OMITTED",
    "ONLY",
    "PICK",
    "PROOF",
    "PROVE",
    "QED",
    "STATE",
    "SUFFICES",
    "TAKE",
    "TEMPORAL",
    "WITH",
    "WITNESS",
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
        header(text, &tokens)?;
        let mut cursor = Cursor::new(units.next().unwrap_or_default());
        cursor.expect(Kind::Dashes)?;
        cursor.expect(Kind::Name("MODULE"))?;
        cursor.name()?;
        cursor.expect(Kind::Dashes)?;
        cursor.end()?;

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

    /// The definition that this name refers to in the body of `user`, which is an earlier one.
    pub(super) fn find_before(&self, user: usize, name: &str) -> Option<usize> {
        self.find(name).filter(|&used| used < user)
    }

    /// The definitions that the body of this one refers to.
    fn references<'s>(&'s self, user: usize) -> impl Iterator<Item = usize> + 's {
        let body = self.definitions[user].body.iter();
        body.filter_map(move |token| match token.kind {
            Kind::Name(name) => self.find_before(user, name),
            _ => None,
        })
    }

    /// Marks the definitions that the roots reach by reference.
    pub(super) fn reached(&self, roots: impl Iterator<Item = usize>) -> Vec<bool> {
        let mut reached = vec![false; self.definitions.len()];
        for root in roots {
            reached[root] = true;
        }
        // Every user of a definition comes after it.
        for user in (0..reached.len()).rev() {
            if reached[user] {
                for used in self.references(user) {
                    reached[used] = true;
                }
            }
        }
        reached
    }

    /// The level of each definition, including its references.
    pub(super) fn levels(&self) -> Vec<Level> {
        let mut levels = Vec::with_capacity(self.definitions.len());
        for (index, definition) in self.definitions.iter().enumerate() {
            let used = self.references(index).map(|used| levels[used]);
            let level = used.fold(own_level(&definition.body), Level::max);
            levels.push(level);
        }
        levels
    }
}

/// Whether the word cannot be a name.
pub(super) fn is_reserved(word: &str) -> bool {
    FORBIDDEN_WORDS.contains(&word) || matches!(word, "LET" | "IN")
}

/// Checks that TLC reads the module from the first two tokens, `---- MODULE`.
fn header(text: &str, tokens: &[Token<'_>]) -> Result<(), Problem> {
    let [row, module, ..] = tokens else {
        return Err((1, ErrorKind::Missing("MODULE")));
    };
    if row.kind != Kind::Dashes || module.kind != Kind::Name("MODULE") {
        return Err((1, ErrorKind::Missing("MODULE")));
    }
    check_preamble(&text[..row.start])?;
    if !row.first || text[row.end..module.start].contains(|c| c != ' ') {
        return Err((row.line, ErrorKind::Syntax));
    }
    Ok(())
}

/// TLC takes the first row that only spaces separate from `MODULE`, even inside a comment.
fn check_preamble(text: &str) -> Result<(), Problem> {
    let mut words = text.match_indices("MODULE");
    let header = words.find(|&(at, _)| text[..at].trim_end_matches(' ').ends_with("----"));
    match header {
        Some((at, _)) => {
            let line = newlines(&text.as_bytes()[..at]) + 1;
            Err((line, ErrorKind::Syntax))
        }
        None => Ok(()),
    }
}

/// Reads the rest of the unit as one or more names with commas between them.
fn names<'a>(cursor: &mut Cursor<'_, 'a>) -> Result<Vec<(&'a str, usize)>, Problem> {
    let mut names = vec![cursor.name()?];
    while cursor.skip(",") {
        names.push(cursor.name()?);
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
            Kind::Name(word) => word != "IN" && !FORBIDDEN_WORDS.contains(&word),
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
        Kind::Symbol("'" | "\\cdot" | "]_" | ">>_") | Kind::Name("UNCHANGED" | "ENABLED") => {
            Level::Action
        }
        _ => Level::State,
    });
    levels.max().unwrap_or(Level::State)
}
