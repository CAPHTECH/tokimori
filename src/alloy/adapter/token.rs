use std::ops::Range;

/// What the grammar can do with a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    Number,
    Symbol,
    /// Not accepted anywhere, not even in an opaque body.
    Rejected,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Token<'a> {
    pub(super) kind: Kind,
    pub(super) text: &'a str,
    pub(super) line: usize,
    /// The byte offset of the token in the module.
    pub(super) start: usize,
}

/// Returns the source text from the first to the last token of a nonempty range.
pub(super) fn source<'a>(text: &'a str, tokens: &[Token<'a>], range: &Range<usize>) -> &'a str {
    match tokens.get(range.clone()) {
        Some([first, .., last]) => &text[first.start..last.start + last.text.len()],
        Some([only]) => only.text,
        _ => "",
    }
}

pub(super) fn texts<'a>(tokens: &[Token<'a>], range: &Range<usize>) -> Vec<&'a str> {
    let tokens = &tokens[range.clone()];
    tokens.iter().map(|token| token.text).collect()
}

/// Splits a module into tokens without comments and whitespace.
pub(super) fn tokenize(text: &str) -> Vec<Token<'_>> {
    let mut lexer = Lexer {
        text,
        position: 0,
        line: 1,
        tokens: Vec::new(),
    };
    while let Some(character) = lexer.rest().chars().next() {
        lexer.token(character);
    }
    lexer.tokens
}

struct Lexer<'a> {
    text: &'a str,
    position: usize,
    line: usize,
    tokens: Vec<Token<'a>>,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.position..]
    }

    fn token(&mut self, first: char) {
        let rest = self.rest();
        if first == '\r' || first.is_ascii_whitespace() {
            self.skip(first.len_utf8());
        } else if rest.starts_with("//") || rest.starts_with("--") {
            self.skip(rest.find('\n').unwrap_or(rest.len()));
        } else if let Some(comment) = rest.strip_prefix("/*") {
            match comment.find("*/") {
                Some(end) => self.skip(end + 4),
                None => {
                    self.push(Kind::Rejected, 2);
                    self.position = self.text.len();
                }
            }
        } else if first.is_ascii_alphanumeric() || first == '_' {
            let length = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            self.push(word_kind(&rest[..length]), length);
        } else if ["=>", "->", ".."].iter().any(|s| rest.starts_with(s)) {
            self.push(Kind::Symbol, 2);
        } else if matches!(first, '$' | '"') || !first.is_ascii() {
            self.push(Kind::Rejected, first.len_utf8());
        } else {
            self.push(Kind::Symbol, 1);
        }
    }

    fn push(&mut self, kind: Kind, length: usize) {
        self.tokens.push(Token {
            kind,
            text: &self.rest()[..length],
            line: self.line,
            start: self.position,
        });
        self.position += length;
    }

    /// Skips whitespace or a comment. A CR without LF is rejected even there, because Alloy ends
    /// a line comment at it and would read the rest of the line.
    fn skip(&mut self, length: usize) {
        let end = self.position + length;
        while let Some(offset) = self.text[self.position..end].find(['\n', '\r']) {
            self.position += offset;
            if self.rest().starts_with('\n') {
                self.line += 1;
                self.position += 1;
            } else if self.rest().starts_with("\r\n") {
                self.position += 1;
            } else {
                self.push(Kind::Rejected, 1);
            }
        }
        self.position = end;
    }
}

/// Alloy rejects a word that begins with a digit, so `2A` is neither a number nor a name.
fn word_kind(text: &str) -> Kind {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        Kind::Number
    } else if matches!(text, "seq" | "String") {
        Kind::Rejected
    } else if text.starts_with(|c: char| c.is_ascii_digit()) {
        Kind::Symbol
    } else {
        Kind::Word
    }
}
