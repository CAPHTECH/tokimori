use super::QuintError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Name,
    /// A literal or a built-in type.
    Operand,
    Keyword,
    Symbol,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Token<'a> {
    pub(super) kind: Kind,
    pub(super) text: &'a str,
    pub(super) start: usize,
    pub(super) line: usize,
    /// The distance from an opening bracket to its partner, and zero for any other token.
    pub(super) closing: usize,
}

impl Token<'_> {
    pub(super) fn is_name(&self) -> bool {
        self.kind == Kind::Name
    }

    /// Whether an expression can end with this token.
    pub(super) fn ends_expression(&self) -> bool {
        match self.kind {
            Kind::Name | Kind::Operand => true,
            Kind::Keyword => false,
            Kind::Symbol => matches!(self.text, ")" | "]" | "}"),
        }
    }

    pub(super) fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

// Each symbol comes after the longer ones that begin with it.
const SYMBOLS: [&str; 29] = [
    "...", "::", "->", "=>", ">=", "<=", "!=", "==", "{", "}", "(", ")", "[", "]", ":", ",", ";",
    "|", ".", "'", "^", "+", "-", "*", "/", "%", ">", "<", "=",
];

/// Separates the text into tokens and matches the brackets.
pub(super) fn read_tokens(text: &str) -> Result<Vec<Token<'_>>, QuintError> {
    let mut tokens: Vec<Token<'_>> = Vec::new();
    let mut open = Vec::new();
    let (mut start, mut line) = (0, 1);

    while start < text.len() {
        let rest = &text[start..];
        let unsupported = || QuintError::UnsupportedSyntax { line };
        let trivia = if start == 0 && rest.starts_with("#!") {
            Some(through(rest, 2, "\n"))
        } else {
            trivia_length(rest)
        };
        let length = match trivia {
            Some(length) => length.ok_or_else(unsupported)?,
            None => {
                let (kind, length) = token_length(rest).ok_or_else(unsupported)?;
                let index = tokens.len();
                let text = &rest[..length];
                tokens.push(Token {
                    kind,
                    text,
                    start,
                    line,
                    closing: 0,
                });
                match text {
                    "(" | "[" | "{" => open.push(index),
                    ")" | "]" | "}" => {
                        let partner = open.pop().ok_or_else(unsupported)?;
                        if !matches!(
                            (tokens[partner].text, text),
                            ("(", ")") | ("[", "]") | ("{", "}")
                        ) {
                            return Err(unsupported());
                        }
                        tokens[partner].closing = index - partner;
                    }
                    _ => {}
                }
                length
            }
        };
        line += rest[..length].matches('\n').count();
        start += length;
    }

    match open.last() {
        Some(&index) => Err(QuintError::UnsupportedSyntax {
            line: tokens[index].line,
        }),
        None => Ok(tokens),
    }
}

/// The length up to and including `end`, which is searched for after `skipped` bytes.
fn through(rest: &str, skipped: usize, end: &str) -> Option<usize> {
    Some(skipped + rest[skipped..].find(end)? + end.len())
}

/// The length of whitespace or a comment. The inner `None` is a comment without an end.
fn trivia_length(rest: &str) -> Option<Option<usize>> {
    let whitespace = count(rest, |byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
    if whitespace > 0 {
        Some(Some(whitespace))
    } else if rest.starts_with("//") {
        Some(through(rest, 2, "\n"))
    } else if rest.starts_with("/*") {
        Some(through(rest, 2, "*/"))
    } else {
        None
    }
}

fn token_length(rest: &str) -> Option<(Kind, usize)> {
    match rest.bytes().next()? {
        b'"' => Some((Kind::Operand, through(rest, 1, "\"")?)),
        b'0'..=b'9' => Some((Kind::Operand, integer_length(rest))),
        b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
            let length = count(rest, |byte| byte.is_ascii_alphanumeric() || byte == b'_');
            Some((word_kind(&rest[..length]), length))
        }
        _ => SYMBOLS
            .iter()
            .find(|symbol| rest.starts_with(**symbol))
            .map(|symbol| (Kind::Symbol, symbol.len())),
    }
}

fn count(rest: &str, accepts: impl Fn(u8) -> bool) -> usize {
    rest.bytes().take_while(|byte| accepts(*byte)).count()
}

fn integer_length(rest: &str) -> usize {
    if let Some(digits) = rest.strip_prefix("0x") {
        let length = digits_length(digits, |byte| byte.is_ascii_hexdigit());
        if length > 0 {
            return 2 + length;
        }
    }
    if rest.starts_with('0') {
        1
    } else {
        digits_length(rest, |byte| byte.is_ascii_digit())
    }
}

/// The length of digits that are separated by single underscores.
fn digits_length(rest: &str, is_digit: impl Fn(u8) -> bool) -> usize {
    let bytes = rest.as_bytes();
    let digit = |index: usize| bytes.get(index).is_some_and(|byte| is_digit(*byte));
    let mut length = 0;
    loop {
        if digit(length) {
            length += 1;
        } else if length > 0 && bytes.get(length) == Some(&b'_') && digit(length + 1) {
            length += 2;
        } else {
            return length;
        }
    }
}

fn word_kind(word: &str) -> Kind {
    match word {
        "true" | "false" | "int" | "str" | "bool" => Kind::Operand,
        "_" | "module" | "const" | "var" | "assume" | "type" | "val" | "def" | "pure"
        | "action" | "run" | "temporal" | "nondet" | "import" | "export" | "all" | "any" | "if"
        | "else" | "match" | "and" | "or" | "iff" | "implies" | "leadsTo" => Kind::Keyword,
        _ => Kind::Name,
    }
}
