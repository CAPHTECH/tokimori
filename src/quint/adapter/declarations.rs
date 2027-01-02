use super::lexer::{Kind as TokenKind, Token};
use super::QuintError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Const,
    Var,
    Assume,
    Type,
    /// An `import` or an `export`.
    Import,
    PureVal,
    Val,
    Def,
    Action,
    Run,
    Temporal,
    Invariant,
    Observation,
}

pub(super) struct Declaration<'t, 'a> {
    pub(super) kind: Kind,
    /// `None` for an import, an export and an assumption without a name.
    pub(super) name: Option<&'a str>,
    pub(super) has_parameters: bool,
    /// Whether the result is annotated with exactly `: bool`.
    pub(super) is_boolean: bool,
    pub(super) line: usize,
    pub(super) text: &'a str,
    pub(super) tokens: &'t [Token<'a>],
    /// The tokens after `=`. Empty if this kind of declaration has no expression.
    pub(super) body: &'t [Token<'a>],
}

pub(super) struct Module<'t, 'a> {
    pub(super) line: usize,
    pub(super) declarations: Vec<Declaration<'t, 'a>>,
}

/// Reads the modules with this name. Other modules only need matching brackets.
pub(super) fn read_modules<'t, 'a>(
    text: &'a str,
    tokens: &'t [Token<'a>],
    name: &str,
) -> Result<Vec<Module<'t, 'a>>, QuintError> {
    let mut modules = Vec::new();
    let mut rest = tokens;
    while let Some(first) = rest.first() {
        if first.text != "module" {
            return Err(unsupported(rest, 0));
        }
        let mut last = 1;
        require_name(rest, last)?;
        while text_at(rest, last + 1) == "::" {
            last += 2;
            require_name(rest, last)?;
        }
        let open = last + 1;
        if text_at(rest, open) != "{" {
            return Err(unsupported(rest, open));
        }
        let close = open + rest[open].closing;
        if is_written_as(&rest[1..=last], name) {
            modules.push(Module {
                line: first.line,
                declarations: read_declarations(text, &rest[open + 1..close])?,
            });
        }
        rest = &rest[close + 1..];
    }
    Ok(modules)
}

/// Compares the tokens with a name that has no spaces.
fn is_written_as(tokens: &[Token<'_>], name: &str) -> bool {
    let rest = tokens
        .iter()
        .try_fold(name, |rest, token| rest.strip_prefix(token.text));
    rest == Some("")
}

fn read_declarations<'t, 'a>(
    text: &'a str,
    mut rest: &'t [Token<'a>],
) -> Result<Vec<Declaration<'t, 'a>>, QuintError> {
    let mut declarations = Vec::new();
    while let Some(first) = rest.first() {
        let head = read_head(rest)?;
        let length = declaration_length(rest, &head)?;
        let tokens = &rest[..length];
        let (annotation, body) =
            read_body(head.kind, &tokens[head.length..]).ok_or_else(|| unsupported(rest, 0))?;
        declarations.push(Declaration {
            kind: head.kind,
            name: head.name,
            has_parameters: head.has_parameters,
            is_boolean: matches!(annotation, [colon, result] if colon.text == ":" && result.text == "bool"),
            line: first.line,
            text: &text[first.start..tokens[length - 1].end()],
            tokens,
            body,
        });
        rest = &rest[length..];
        if text_at(rest, 0) == ";" {
            rest = &rest[1..];
        }
    }
    Ok(declarations)
}

/// The tokens of a declaration up to its name and parameters.
struct Head<'a> {
    kind: Kind,
    name: Option<&'a str>,
    has_parameters: bool,
    length: usize,
}

fn read_head<'a>(tokens: &[Token<'a>]) -> Result<Head<'a>, QuintError> {
    let (kind, name) = match text_at(tokens, 0) {
        "const" => (Kind::Const, 1),
        "var" => (Kind::Var, 1),
        "assume" => (Kind::Assume, 1),
        "type" => (Kind::Type, 1),
        "import" | "export" => {
            return Ok(Head {
                kind: Kind::Import,
                name: None,
                has_parameters: false,
                length: 1,
            })
        }
        "pure" => match text_at(tokens, 1) {
            "val" => (Kind::PureVal, 2),
            "def" => (Kind::Def, 2),
            _ => return Err(unsupported(tokens, 1)),
        },
        "val" => (Kind::Val, 1),
        "def" => (Kind::Def, 1),
        "action" => (Kind::Action, 1),
        "run" => (Kind::Run, 1),
        "temporal" => (Kind::Temporal, 1),
        "invariant" => (Kind::Invariant, 1),
        "observation" => (Kind::Observation, 1),
        _ => return Err(unsupported(tokens, 0)),
    };

    let mut head = Head {
        kind,
        name: None,
        has_parameters: false,
        length: name + 1,
    };
    if kind == Kind::Assume && text_at(tokens, name) == "_" {
        return Ok(head);
    }
    head.name = Some(require_name(tokens, name)?);
    match text_at(tokens, name + 1) {
        "::" => return Err(unsupported(tokens, name + 1)),
        "(" => {
            // Quint treats an empty list like no list.
            let closing = tokens[name + 1].closing;
            head.has_parameters = closing > 1;
            head.length += closing + 1;
        }
        _ => {}
    }
    Ok(head)
}

/// Finds the end of the first declaration. Only tokens outside all brackets matter.
fn declaration_length(tokens: &[Token<'_>], head: &Head<'_>) -> Result<usize, QuintError> {
    let mut index = head.length;
    let mut can_end = head.kind != Kind::Import;
    // Each `match` still needs the braces with its cases.
    let mut matches = 0_usize;
    while let Some(token) = tokens.get(index) {
        if token.text == ";" || can_end && begins_declaration(&tokens[index..]) {
            break;
        }
        if is_declaration_keyword(token.text) {
            return Err(unsupported(tokens, index));
        }
        if can_end && token.text == "{" && matches > 0 {
            matches -= 1;
        } else if can_end && head.kind != Kind::Import && begins_operand(token) {
            return Err(unsupported(tokens, index));
        }
        matches += usize::from(token.text == "match");

        let is_condition = token.text == "(" && tokens[index - 1].text == "if";
        index += token.closing;
        can_end = !is_condition && can_end_declaration(tokens, index);
        index += 1;
    }
    if can_end {
        Ok(index)
    } else {
        Err(unsupported(tokens, index - 1))
    }
}

fn begins_declaration(tokens: &[Token<'_>]) -> bool {
    match text_at(tokens, 0) {
        "invariant" | "observation" => tokens.get(1).is_some_and(Token::is_name),
        text => is_declaration_keyword(text),
    }
}

/// `nondet` begins a definition that is only supported inside brackets.
fn is_declaration_keyword(text: &str) -> bool {
    matches!(
        text,
        "const"
            | "var"
            | "assume"
            | "type"
            | "import"
            | "export"
            | "pure"
            | "val"
            | "def"
            | "action"
            | "run"
            | "temporal"
            | "nondet"
    )
}

/// Whether the token cannot continue an expression that is already complete.
fn begins_operand(token: &Token<'_>) -> bool {
    match token.kind {
        TokenKind::Name | TokenKind::Operand => true,
        TokenKind::Keyword => !matches!(
            token.text,
            "and" | "or" | "iff" | "implies" | "leadsTo" | "else"
        ),
        TokenKind::Symbol => token.text == "{",
    }
}

fn can_end_declaration(tokens: &[Token<'_>], index: usize) -> bool {
    // `import m.*` ends with a star.
    tokens[index].ends_expression() || tokens[index].text == "*" && tokens[index - 1].text == "."
}

/// Separates the type annotation from the expression after `=`. Both are empty if this kind of
/// declaration has no expression. Returns `None` if the part that must follow the head is missing.
fn read_body<'t, 'a>(
    kind: Kind,
    rest: &'t [Token<'a>],
) -> Option<(&'t [Token<'a>], &'t [Token<'a>])> {
    let next = text_at(rest, 0);
    match kind {
        Kind::Import => Some((&[], &[])),
        Kind::Const | Kind::Var => (next == ":").then_some((&[], &[])),
        Kind::Type => matches!(next, "" | "=" | "[").then_some((&[], &[])),
        Kind::Assume if next != "=" => None,
        _ if matches!(next, "=" | ":") => {
            let (equals, _) = outer(rest).find(|(_, token)| token.text == "=")?;
            Some((&rest[..equals], &rest[equals + 1..]))
        }
        _ => None,
    }
}

/// The tokens outside all brackets, with an opening bracket for each bracketed part.
pub(super) fn outer<'t, 'a>(
    tokens: &'t [Token<'a>],
) -> impl Iterator<Item = (usize, &'t Token<'a>)> {
    let mut next = 0;
    std::iter::from_fn(move || {
        let index = next;
        let token = tokens.get(index)?;
        next += token.closing + 1;
        Some((index, token))
    })
}

fn require_name<'a>(tokens: &[Token<'a>], index: usize) -> Result<&'a str, QuintError> {
    match tokens.get(index) {
        Some(token) if token.is_name() => Ok(token.text),
        _ => Err(unsupported(tokens, index)),
    }
}

fn text_at<'a>(tokens: &[Token<'a>], index: usize) -> &'a str {
    tokens.get(index).map_or("", |token| token.text)
}

/// Reports the token at the index, or the last one if the tokens end before it.
fn unsupported(tokens: &[Token<'_>], index: usize) -> QuintError {
    let token = tokens.get(index).or(tokens.last());
    QuintError::UnsupportedSyntax {
        line: token.map_or(1, |token| token.line),
    }
}
