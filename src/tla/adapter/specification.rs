use std::collections::{HashMap, HashSet};

use crate::mapping::{Assumption, Meaning};

use super::cursor::Cursor;
use super::lexer::{span, Kind, Token};
use super::module::{Definition, Level, Module};
use super::{ErrorKind, Problem};

/// The parts of `Init /\ [][Next]_vars /\ fairness ...`. The operators are definition indices.
pub(super) struct Specification<'t, 'a> {
    root: usize,
    initial: usize,
    next: usize,
    variables: usize,
    /// The named disjuncts of the next-state relation. Empty if it is not a list of names.
    disjuncts: Vec<usize>,
    pub(super) conjuncts: Vec<Conjunct<'t, 'a>>,
}

/// One `WF_subscript(argument)` or `SF_subscript(argument)`.
pub(super) struct Conjunct<'t, 'a> {
    pub(super) line: usize,
    pub(super) text: &'a str,
    tokens: &'t [Token<'a>],
    fairness: fn(&'a str) -> Assumption<'a>,
    subscript: &'a str,
    argument: &'t [Token<'a>],
}

/// A name and the line on which it occurs.
type Reference<'a> = (&'a str, usize);

impl<'t, 'a> Specification<'t, 'a> {
    pub(super) fn read(
        module: &'t Module<'a>,
        root: usize,
        levels: &[Level],
    ) -> Result<Self, Problem> {
        let definition = &module.definitions[root];
        let malformed = (definition.line, ErrorKind::Specification);
        let ([initial, next, variables], conjuncts) =
            shape(module.text, &definition.body).map_err(|_| malformed)?;

        let initial = resolve(module, root, initial)?;
        let next = resolve(module, root, next)?;
        let variables = resolve(module, root, variables)?;
        if initial == next || initial == variables || next == variables {
            return Err(malformed);
        }
        let problem = |index: usize, kind| Err((module.definitions[index].line, kind));
        if !lists_every_variable(&module.definitions[variables], &module.variables) {
            return problem(variables, ErrorKind::Variables);
        }
        if levels[initial] > Level::State {
            return problem(initial, ErrorKind::Level);
        }
        if levels[next] > Level::Action {
            return problem(next, ErrorKind::Level);
        }
        check_distinct(&conjuncts)?;

        let disjuncts = named_disjuncts(&module.definitions[next].body).into_iter();
        Ok(Self {
            root,
            initial,
            next,
            variables,
            disjuncts: disjuncts
                .map(|name| resolve(module, next, name))
                .collect::<Result<_, _>>()?,
            conjuncts,
        })
    }

    /// The fact role of each definition that is a part of the specification.
    pub(super) fn roles(&self) -> HashMap<usize, &'static str> {
        let mut roles: HashMap<_, _> = self.disjuncts.iter().map(|&i| (i, "action")).collect();
        roles.extend([
            (self.next, "next"),
            (self.initial, "initial"),
            (self.variables, "variables"),
            (self.root, "specification"),
        ]);
        roles
    }

    /// Returns the meaning of each conjunct for these selected properties.
    pub(super) fn assumptions(
        &self,
        module: &Module<'a>,
        properties: &[&'a str],
    ) -> Vec<Meaning<'a>> {
        let disjuncts: HashSet<_> = self.disjuncts.iter().copied().collect();
        let conjuncts = self.conjuncts.iter();
        conjuncts
            .map(
                |conjunct| match self.fair_action(module, &disjuncts, conjunct) {
                    Ok(action) => Meaning::Assumption {
                        assumption: (conjunct.fairness)(action),
                        applies_to: properties.to_vec(),
                    },
                    Err(reason) => Meaning::Unsupported { reason },
                },
            )
            .collect()
    }

    /// The action that the conjunct names, or the reason that its meaning is unsupported.
    fn fair_action(
        &self,
        module: &Module<'a>,
        disjuncts: &HashSet<usize>,
        conjunct: &Conjunct<'_, 'a>,
    ) -> Result<&'a str, &'static str> {
        if module.find(conjunct.subscript) != Some(self.variables) {
            return Err("the fairness subscript differs from the next-state subscript");
        }
        let &[Token {
            kind: Kind::Name(action),
            ..
        }] = conjunct.argument
        else {
            return Err("the fairness argument is not an operator name");
        };
        match module.find(action) {
            Some(index) if index == self.next => {
                Err("the fairness argument is the whole next-state relation")
            }
            Some(index) if disjuncts.contains(&index) => Ok(action),
            _ => Err("the fairness argument is not a named disjunct of the next-state relation"),
        }
    }
}

/// Reads the names of `Init`, `Next` and `vars`, and the fairness conjuncts.
fn shape<'t, 'a>(
    text: &'a str,
    body: &'t [Token<'a>],
) -> Result<([Reference<'a>; 3], Vec<Conjunct<'t, 'a>>), Problem> {
    let mut cursor = Cursor::new(body);
    cursor.skip("/\\");
    let initial = cursor.name()?;
    for symbol in ["/\\", "[]", "["] {
        cursor.expect(Kind::Symbol(symbol))?;
    }
    let next = cursor.name()?;
    cursor.expect(Kind::Symbol("]_"))?;
    let variables = cursor.name()?;

    let mut conjuncts = Vec::new();
    while !cursor.rest().is_empty() {
        cursor.expect(Kind::Symbol("/\\"))?;
        conjuncts.push(conjunct(text, &mut cursor)?);
    }
    Ok(([initial, next, variables], conjuncts))
}

fn conjunct<'t, 'a>(
    text: &'a str,
    cursor: &mut Cursor<'t, 'a>,
) -> Result<Conjunct<'t, 'a>, Problem> {
    let tokens = cursor.rest();
    let Token { kind, line, .. } = cursor.next()?;
    let fairness = match kind {
        Kind::Fairness("WF_") => Assumption::Weak,
        Kind::Fairness(_) => Assumption::Strong,
        _ => return Err((line, ErrorKind::Syntax)),
    };
    let (subscript, _) = cursor.name()?;
    cursor.expect(Kind::Symbol("("))?;

    let argument = cursor.rest();
    let mut length = 0;
    let mut open = 1_usize;
    while open > 0 {
        match cursor.next()?.kind {
            Kind::Symbol("(") => open += 1,
            Kind::Symbol(")") => open -= 1,
            _ => {}
        }
        length += 1;
    }
    let argument = &argument[..length - 1];
    if argument.is_empty() {
        return Err((line, ErrorKind::Syntax));
    }
    let tokens = &tokens[..tokens.len() - cursor.rest().len()];
    Ok(Conjunct {
        line,
        text: span(text, tokens),
        tokens,
        fairness,
        subscript,
        argument,
    })
}

/// Finds the definition that a name in the body of `user` refers to.
fn resolve(
    module: &Module<'_>,
    user: usize,
    (name, line): Reference<'_>,
) -> Result<usize, Problem> {
    module
        .find_before(user, name)
        .ok_or((line, ErrorKind::Undefined))
}

/// Whether the body is `<<v1, ..., vn>>` with each declared variable once.
fn lists_every_variable(definition: &Definition<'_>, variables: &HashSet<&str>) -> bool {
    use Kind::{Name, Symbol};
    let kinds: Vec<_> = definition.body.iter().map(Token::kind).collect();
    let [Symbol("<<"), entries @ .., Symbol(">>")] = kinds.as_slice() else {
        return false;
    };
    let mut listed = HashSet::new();
    // Each variable comes with the comma after it, except the last one.
    let separated = entries.chunks(2).all(|entry| match entry {
        [Name(name), Symbol(",")] | [Name(name)] => {
            variables.contains(name) && listed.insert(*name)
        }
        _ => false,
    });
    separated && entries.len() % 2 == 1 && listed.len() == variables.len()
}

/// The names in a body of the form `A \/ B ...`, or nothing for another form.
fn named_disjuncts<'a>(body: &[Token<'a>]) -> Vec<Reference<'a>> {
    let mut cursor = Cursor::new(body);
    cursor.skip("\\/");
    let mut names = Vec::new();
    loop {
        match cursor.name() {
            Ok(name) => names.push(name),
            Err(_) => return Vec::new(),
        }
        if cursor.rest().is_empty() {
            return names;
        }
        if !cursor.skip("\\/") {
            return Vec::new();
        }
    }
}

/// Rejects conjuncts that differ at most in blank space and comments.
fn check_distinct(conjuncts: &[Conjunct<'_, '_>]) -> Result<(), Problem> {
    let mut seen = HashSet::new();
    for conjunct in conjuncts {
        let kinds: Vec<_> = conjunct.tokens.iter().map(Token::kind).collect();
        if !seen.insert(kinds) {
            return Err((conjunct.line, ErrorKind::Duplicate));
        }
    }
    Ok(())
}
