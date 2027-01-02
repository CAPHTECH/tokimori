use super::lexer::{Kind, Token};
use super::module::is_reserved;
use super::{ErrorKind, Problem};

/// Reads the tokens of one unit or statement from left to right.
pub(super) struct Cursor<'t, 'a> {
    tokens: &'t [Token<'a>],
    /// The line of the last token that was read.
    line: usize,
}

impl<'t, 'a> Cursor<'t, 'a> {
    pub(super) fn new(tokens: &'t [Token<'a>]) -> Self {
        Self {
            tokens,
            line: tokens.first().map_or(1, |token| token.line),
        }
    }

    pub(super) fn rest(&self) -> &'t [Token<'a>] {
        self.tokens
    }

    /// The next token, or an error on the line of the last one if there is none.
    pub(super) fn next(&mut self) -> Result<Token<'a>, Problem> {
        let (token, rest) = self
            .tokens
            .split_first()
            .ok_or((self.line, ErrorKind::Syntax))?;
        self.tokens = rest;
        self.line = token.line;
        Ok(*token)
    }

    /// Reads the next token if it is this symbol.
    pub(super) fn skip(&mut self, symbol: &str) -> bool {
        let next = self.tokens.first();
        next.is_some_and(|token| token.kind == Kind::Symbol(symbol)) && self.next().is_ok()
    }

    pub(super) fn expect(&mut self, expected: Kind<'_>) -> Result<(), Problem> {
        let token = self.next()?;
        if token.kind == expected {
            Ok(())
        } else {
            Err((token.line, ErrorKind::Syntax))
        }
    }

    pub(super) fn name(&mut self) -> Result<(&'a str, usize), Problem> {
        let token = self.next()?;
        match token.kind {
            Kind::Name(name) if !is_reserved(name) => Ok((name, token.line)),
            _ => Err((token.line, ErrorKind::Syntax)),
        }
    }

    pub(super) fn end(&self) -> Result<(), Problem> {
        match self.tokens.first() {
            Some(token) => Err((token.line, ErrorKind::Syntax)),
            None => Ok(()),
        }
    }
}
