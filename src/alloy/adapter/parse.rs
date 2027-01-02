use std::collections::HashSet;
use std::ops::Range;

use crate::alloy::{CommandKind, ExtractError};

use super::token::{Kind, Token};

/// The words that a `Name` cannot be, apart from the rejected tokens.
const RESERVED: [&str; 26] = [
    "module", "open", "enum", "private", "let", "var", "abstract", "one", "lone", "some", "sig",
    "extends", "in", "fact", "pred", "fun", "assert", "check", "run", "for", "but", "exactly",
    "expect", "steps", "int", "Int",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemKind {
    Signature,
    Fact,
    Predicate,
    Function,
    Assertion,
}

/// What precedes the body of a signature declaration.
#[derive(Debug)]
pub(super) struct Signature {
    pub(super) abstracted: bool,
    pub(super) variable: bool,
    /// The token `one`, `lone` or `some`.
    pub(super) multiplicity: Option<usize>,
    pub(super) parent: Parent,
}

#[derive(Debug)]
pub(super) enum Parent {
    None,
    Extends(usize),
    /// The signature is declared with `in`.
    Subset,
}

/// A declaration. Every position and range counts tokens.
#[derive(Debug)]
pub(super) struct Item {
    pub(super) kind: ItemKind,
    /// A signature declaration can have several names.
    pub(super) names: Vec<usize>,
    pub(super) span: Range<usize>,
    /// The contents of the parameter brackets.
    pub(super) parameters: Range<usize>,
    /// The contents of the last body, without its braces.
    pub(super) body: Range<usize>,
    /// Present exactly for a signature.
    pub(super) signature: Option<Signature>,
}

#[derive(Debug)]
pub(super) enum Target {
    Name(usize),
    /// A block, including its braces.
    Block(Range<usize>),
}

#[derive(Debug)]
pub(super) struct Command {
    pub(super) kind: CommandKind,
    pub(super) label: Option<usize>,
    pub(super) target: Target,
    pub(super) scope: Option<Scope>,
    pub(super) span: Range<usize>,
}

#[derive(Debug, Default)]
pub(super) struct Scope {
    pub(super) span: Range<usize>,
    /// The number for all signatures.
    pub(super) overall: Option<usize>,
    pub(super) signatures: Vec<Entry>,
    pub(super) steps: Option<Range<usize>>,
    pub(super) int: Option<Range<usize>>,
}

/// The bound of one signature.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) name: usize,
    pub(super) number: usize,
    pub(super) exact: bool,
}

#[derive(Debug)]
pub(super) enum Element {
    Item(Item),
    Command(Command),
}

type Parsed<'a, T> = Result<T, ExtractError<'a>>;

/// Whether a word can be a `Name`.
pub(super) fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic()) && !RESERVED.contains(&text)
}

/// Reads every item and command in source order.
pub(super) fn parse<'a>(tokens: &[Token<'a>]) -> Parsed<'a, Vec<Element>> {
    let mut parser = Parser { tokens, next: 0 };
    if parser.eat("module") {
        parser.name()?;
        while parser.eat("/") {
            parser.name()?;
        }
    }
    let mut elements = Vec::new();
    while parser.next < tokens.len() {
        elements.push(parser.element()?);
    }
    Ok(elements)
}

struct Parser<'t, 'a> {
    tokens: &'t [Token<'a>],
    next: usize,
}

impl<'a> Parser<'_, 'a> {
    /// Returns the text of the next token, or an empty text at the end.
    fn peek(&self) -> &'a str {
        self.peek_at(0)
    }

    fn peek_at(&self, offset: usize) -> &'a str {
        self.tokens
            .get(self.next + offset)
            .map_or("", |token| token.text)
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.peek() == text;
        self.next += usize::from(found);
        found
    }

    fn expect(&mut self, text: &str) -> Parsed<'a, ()> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    /// Reports the next token, or the last one if the text ends here.
    fn unexpected(&self) -> ExtractError<'a> {
        self.unsupported(self.next)
    }

    fn unsupported(&self, index: usize) -> ExtractError<'a> {
        let token = self.tokens.get(index).or(self.tokens.last());
        ExtractError::Unsupported {
            line: token.map_or(1, |token| token.line),
            token: token.map_or("", |token| token.text),
        }
    }

    fn is_name(&self, index: usize) -> bool {
        self.tokens
            .get(index)
            .is_some_and(|token| token.kind == Kind::Word && is_name(token.text))
    }

    fn name(&mut self) -> Parsed<'a, usize> {
        if !self.is_name(self.next) {
            return Err(self.unexpected());
        }
        self.next += 1;
        Ok(self.next - 1)
    }

    fn is_number(&self) -> bool {
        self.tokens
            .get(self.next)
            .is_some_and(|token| token.kind == Kind::Number)
    }

    fn number(&mut self) -> Parsed<'a, &'a str> {
        let number = self.peek();
        if !self.is_number() {
            return Err(self.unexpected());
        }
        self.next += 1;
        Ok(number)
    }

    /// Reads balanced brackets and returns the range of their contents.
    fn brackets(&mut self, open: &str) -> Parsed<'a, Range<usize>> {
        let opening = self.next;
        self.expect(open)?;
        let mut closers = vec![closer(open)];
        let mut rejected = None;
        while let Some(token) = self.tokens.get(self.next) {
            match token.text {
                _ if token.kind == Kind::Rejected => {
                    rejected = rejected.or(Some(self.next));
                }
                "(" | "[" | "{" => closers.push(closer(token.text)),
                ")" | "]" | "}" if closers.pop() != Some(token.text) => {
                    return Err(self.unsupported(rejected.unwrap_or(self.next)));
                }
                _ => {}
            }
            self.next += 1;
            if closers.is_empty() {
                return match rejected {
                    Some(index) => Err(self.unsupported(index)),
                    None => Ok(opening + 1..self.next - 1),
                };
            }
        }
        // The opening bracket comes before any rejected token.
        Err(self.unsupported(opening))
    }

    fn element(&mut self) -> Parsed<'a, Element> {
        match self.peek() {
            "fact" => self.fact().map(Element::Item),
            "pred" => self.predicate().map(Element::Item),
            "fun" => self.function().map(Element::Item),
            "assert" => self.assertion().map(Element::Item),
            "var" | "abstract" | "one" | "lone" | "some" | "sig" => {
                self.signature().map(Element::Item)
            }
            _ => self.command().map(Element::Command),
        }
    }

    fn signature(&mut self) -> Parsed<'a, Item> {
        let start = self.next;
        let (mut variable, mut abstracted, mut multiplicity) = (None, None, None);
        while !self.eat("sig") {
            let seen = match self.peek() {
                "var" => &mut variable,
                "abstract" => &mut abstracted,
                "one" | "lone" | "some" => &mut multiplicity,
                _ => return Err(self.unexpected()),
            };
            if seen.replace(self.next).is_some() {
                return Err(self.unexpected());
            }
            self.next += 1;
        }
        let mut names = vec![self.name()?];
        while self.eat(",") {
            names.push(self.name()?);
        }
        let mut parent = Parent::None;
        if self.eat("extends") {
            parent = Parent::Extends(self.name()?);
        } else if self.eat("in") {
            parent = Parent::Subset;
            self.name()?;
            while self.eat("+") {
                self.name()?;
            }
        }
        let mut body = self.brackets("{")?;
        if self.peek() == "{" {
            body = self.brackets("{")?;
        }
        Ok(Item {
            kind: ItemKind::Signature,
            names,
            span: start..self.next,
            parameters: start..start,
            body,
            signature: Some(Signature {
                abstracted: abstracted.is_some(),
                variable: variable.is_some(),
                multiplicity,
                parent,
            }),
        })
    }

    fn fact(&mut self) -> Parsed<'a, Item> {
        let start = self.next;
        self.next += 1;
        let name = self.name()?;
        self.item(ItemKind::Fact, start, name, start..start)
    }

    fn assertion(&mut self) -> Parsed<'a, Item> {
        let start = self.next;
        self.next += 1;
        let name = self.name()?;
        self.item(ItemKind::Assertion, start, name, start..start)
    }

    fn predicate(&mut self) -> Parsed<'a, Item> {
        let start = self.next;
        self.next += 1;
        let name = self.name()?;
        let parameters = self.parameters()?;
        self.item(ItemKind::Predicate, start, name, parameters)
    }

    fn function(&mut self) -> Parsed<'a, Item> {
        let start = self.next;
        self.next += 1;
        let name = self.name()?;
        let parameters = self.parameters()?;
        self.expect(":")?;
        let result = self.next;
        while self.next == result || self.peek() != "{" {
            match self.tokens.get(self.next) {
                Some(token) if token.kind != Kind::Rejected && token.text != "{" => self.next += 1,
                _ => return Err(self.unexpected()),
            }
        }
        self.item(ItemKind::Function, start, name, parameters)
    }

    fn parameters(&mut self) -> Parsed<'a, Range<usize>> {
        if self.peek() == "[" {
            self.brackets("[")
        } else {
            Ok(self.next..self.next)
        }
    }

    /// Reads the body, which ends the item.
    fn item(
        &mut self,
        kind: ItemKind,
        start: usize,
        name: usize,
        parameters: Range<usize>,
    ) -> Parsed<'a, Item> {
        let body = self.brackets("{")?;
        Ok(Item {
            kind,
            names: vec![name],
            span: start..self.next,
            parameters,
            body,
            signature: None,
        })
    }

    fn command(&mut self) -> Parsed<'a, Command> {
        let start = self.next;
        let mut label = None;
        if self.is_name(start) {
            label = Some(self.name()?);
            self.expect(":")?;
        }
        let kind = if self.eat("check") {
            CommandKind::Check
        } else if self.eat("run") {
            CommandKind::Run
        } else {
            return Err(self.unexpected());
        };
        let target = if self.peek() == "{" {
            let block = self.next;
            self.brackets("{")?;
            Target::Block(block..self.next)
        } else {
            Target::Name(self.name()?)
        };
        let scope = if self.eat("for") {
            Some(self.scope()?)
        } else {
            None
        };
        if self.eat("expect") && !self.eat("0") && !self.eat("1") {
            return Err(self.unexpected());
        }
        Ok(Command {
            kind,
            label,
            target,
            scope,
            span: start..self.next,
        })
    }

    fn scope(&mut self) -> Parsed<'a, Scope> {
        let start = self.next;
        let mut scope = Scope::default();
        if self.is_number() && !self.number_begins_entry() {
            scope.overall = Some(self.next);
            self.next += 1;
        }
        if scope.overall.is_none() || self.eat("but") {
            let mut names = HashSet::new();
            self.entry(&mut scope, &mut names)?;
            while self.eat(",") {
                self.entry(&mut scope, &mut names)?;
            }
        }
        scope.span = start..self.next;
        Ok(scope)
    }

    /// Distinguishes `2 A` from the number `2` before the next command `A: …`.
    fn number_begins_entry(&self) -> bool {
        matches!(self.peek_at(1), ".." | "int" | "Int" | "steps")
            || (self.is_name(self.next + 1) && self.peek_at(2) != ":")
    }

    /// Reads one entry. An entry that repeats an earlier one or has no valid horizon is reported
    /// at its first token.
    fn entry(&mut self, scope: &mut Scope, names: &mut HashSet<&'a str>) -> Parsed<'a, ()> {
        let start = self.next;
        let exactly = self.eat("exactly");
        let number = self.next;
        let low = self.number()?;
        let mut high = low;
        let range = !exactly && self.eat("..");
        if range {
            high = self.number()?;
        }
        let accepted = if self.eat("steps") {
            let valid = magnitude(low) > magnitude("0") && magnitude(low) <= magnitude(high);
            valid && scope.steps.replace(start..self.next).is_none()
        } else if range {
            return Err(self.unexpected());
        } else if !exactly && (self.eat("int") || self.eat("Int")) {
            scope.int.replace(start..self.next).is_none()
        } else {
            let name = self.peek();
            scope.signatures.push(Entry {
                name: self.name()?,
                number,
                exact: exactly,
            });
            names.insert(name)
        };
        if accepted {
            Ok(())
        } else {
            Err(self.unsupported(start))
        }
    }
}

fn closer(open: &str) -> &'static str {
    match open {
        "(" => ")",
        "[" => "]",
        _ => "}",
    }
}

/// Orders decimal numbers of any length.
fn magnitude(number: &str) -> (usize, &str) {
    let digits = number.trim_start_matches('0');
    (digits.len(), digits)
}
