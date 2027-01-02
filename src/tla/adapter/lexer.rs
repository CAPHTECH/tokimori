use super::{ErrorKind, Problem};

/// The TLA+ tokens of two or more characters, longest first.
const SYMBOLS: &[&str] = &[
    "-+->", "<=>", ">>_", "|->", "::=", "...", "-|-", "::", "==", "]_", "{|", "|}", "<<", ">>",
    "->", "<-", "^+", "^*", "^#", "-.", "[]", "<>", "//", "/\\", "/=", "~>", "=>", "=<", "=|",
    "##", "^^", "--", "-|", "**", "++", "<:", "<=", ">=", "..", "||", "|-", "|=", "&&", "$$", "??",
    "%%", "@@", "!!", ":>", ":=",
];

/// The TLA+ tokens of one character. A backslash and a word are separate cases.
const CHARACTERS: &[u8] = b",:.()[]{}!~'/=#^-*+<>|&$?%@";

/// What can follow a backslash. Any other backslash is the set difference.
const BACKSLASHED: &str = "/ A AA E EE X approx asymp bigcirc bullet cap cdot circ cong cup div \
    doteq equiv exists forall geq gg in intersect land leq ll lnot lor neg notin o odot ominus \
    oplus oslash otimes prec preceq propto sim simeq sqcap sqcup sqsubset sqsubseteq sqsupset \
    sqsupseteq star subset subseteq succ succeq supset supseteq times union uplus wr";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind<'a> {
    /// A word with at least one letter, including the reserved words.
    Name(&'a str),
    /// A word of digits.
    Number(&'a str),
    String(&'a str),
    /// `WF_` or `SF_`. The subscript is the next token.
    Fairness(&'a str),
    /// Four or more `-`.
    Dashes,
    /// Four or more `=`.
    Equals,
    Symbol(&'a str),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Token<'a> {
    pub(super) kind: Kind<'a>,
    pub(super) line: usize,
    /// Whether the token starts in the first column.
    pub(super) first: bool,
    pub(super) start: usize,
    pub(super) end: usize,
}

impl<'a> Token<'a> {
    pub(super) fn kind(&self) -> Kind<'a> {
        self.kind
    }
}

/// The source text from the first token through the last.
pub(super) fn span<'a>(text: &'a str, tokens: &[Token<'a>]) -> &'a str {
    match tokens {
        [first, .., last] => &text[first.start..last.end],
        [only] => &text[only.start..only.end],
        [] => "",
    }
}

/// Splits a module or a configuration into tokens, as TLC does, and drops the comments.
pub(super) fn tokens(text: &str) -> Result<Vec<Token<'_>>, Problem> {
    check_line_endings(text)?;
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    let mut line = 1;
    while let Some(&byte) = bytes.get(at) {
        let rest = &text[at..];
        let end = if matches!(byte, b' ' | b'\t' | b'\r' | b'\n') {
            at + 1
        } else if rest.starts_with("\\*") {
            at + rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("(*") {
            at + block_comment(rest).ok_or((line, ErrorKind::Syntax))?
        } else {
            let (kind, length) = token(rest).ok_or((line, ErrorKind::Syntax))?;
            tokens.push(Token {
                kind,
                line,
                first: at == 0 || bytes[at - 1] == b'\n',
                start: at,
                end: at + length,
            });
            at + length
        };
        line += newlines(&bytes[at..end]);
        at = end;
    }
    Ok(tokens)
}

/// TLC ends a line at a lone CR, which would also end a `\*` comment.
fn check_line_endings(text: &str) -> Result<(), Problem> {
    let bytes = text.as_bytes();
    let lone = |&at: &usize| bytes[at] == b'\r' && bytes.get(at + 1) != Some(&b'\n');
    match (0..bytes.len()).find(lone) {
        Some(at) => Err((newlines(&bytes[..at]) + 1, ErrorKind::Syntax)),
        None => Ok(()),
    }
}

pub(super) fn newlines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&byte| byte == b'\n').count()
}

/// The length of the comment that `text` starts with, including nested comments.
fn block_comment(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut at = 0;
    while let Some(pair) = bytes.get(at..at + 2) {
        match pair {
            b"(*" => depth += 1,
            b"*)" => depth -= 1,
            _ => {
                at += 1;
                continue;
            }
        }
        at += 2;
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

/// The token that `text` starts with, and its length.
fn token(text: &str) -> Option<(Kind<'_>, usize)> {
    let first = *text.as_bytes().first()?;
    match first {
        b'"' => {
            let length = string(text)?;
            return Some((Kind::String(&text[..length]), length));
        }
        b'\\' => {
            let length = backslashed(&text[1..]) + 1;
            return Some((Kind::Symbol(&text[..length]), length));
        }
        b'_' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' => return Some(word(text)),
        b'-' | b'=' => {
            let length = run(text, |byte| byte == first);
            match (first, length) {
                (_, ..=3) => {}
                (b'-', _) => return Some((Kind::Dashes, length)),
                _ => return Some((Kind::Equals, length)),
            }
        }
        _ => {}
    }
    let length = match SYMBOLS.iter().find(|symbol| text.starts_with(**symbol)) {
        Some(symbol) => symbol.len(),
        None if CHARACTERS.contains(&first) => 1,
        None => return None,
    };
    Some((Kind::Symbol(&text[..length]), length))
}

fn run(text: &str, accept: impl Fn(u8) -> bool) -> usize {
    text.bytes().take_while(|&byte| accept(byte)).count()
}

fn word(text: &str) -> (Kind<'_>, usize) {
    if text.starts_with("WF_") || text.starts_with("SF_") {
        return (Kind::Fairness(&text[..3]), 3);
    }
    let length = run(text, |byte| byte.is_ascii_alphanumeric() || byte == b'_');
    let word = &text[..length];
    let kind = if word.bytes().any(|byte| byte.is_ascii_alphabetic()) {
        Kind::Name(word)
    } else if word.contains('_') {
        Kind::Symbol(word)
    } else {
        Kind::Number(word)
    };
    (kind, length)
}

fn string(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate().skip(1) {
        match byte {
            b'\n' => return None,
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return Some(index + 1),
            _ => {}
        }
    }
    None
}

/// The length of the longest operator or number that can follow a backslash, or zero.
fn backslashed(text: &str) -> usize {
    let operators = BACKSLASHED.split_ascii_whitespace();
    let operator = operators
        .filter(|operator| text.starts_with(operator))
        .map(str::len)
        .max()
        .unwrap_or(0);
    let base = match text.as_bytes().first() {
        Some(b'b' | b'B') => 2,
        Some(b'o' | b'O') => 8,
        Some(b'h' | b'H') => 16,
        _ => return operator,
    };
    let digits = run(&text[1..], |byte| char::from(byte).is_digit(base));
    if digits == 0 {
        operator
    } else {
        operator.max(digits + 1)
    }
}
