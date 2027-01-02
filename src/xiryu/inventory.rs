use std::collections::{hash_map::Entry, HashMap, HashSet};

use crate::{
    mapping::{self, Assumption, Declaration, Idling, Inventory, Location, Meaning, Scope},
    TerminalSemantics,
};

use super::{
    adapter::{self, Line},
    ExtractError, Source,
};

const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::InfinitePathsOnly,
    idling: Idling::AsModeled,
};

pub(super) fn extract<'a>(source: &Source<'a>) -> Result<Inventory<'a>, ExtractError> {
    if let Some(field) = adapter::blank_source_field(source) {
        return Err(ExtractError::EmptySourceField { field });
    }

    let mut reader = Reader::new(source.file);
    let mut annotation = None;
    for (index, raw) in source.text.lines().enumerate() {
        let line = index + 1;
        let form = parse_line(raw).ok_or(ExtractError::UnsupportedLine { line })?;
        match (form, annotation.take()) {
            (Form::Declared(declared), previous) => {
                let (_, id) = previous.ok_or(ExtractError::MissingDeclarationId { line })?;
                reader.declared(id, line, raw, declared)?;
            }
            (_, Some((line, _))) => return Err(ExtractError::UnsupportedLine { line }),
            (Form::Annotation(id), None) => annotation = Some((line, id)),
            (Form::Header(directive, argument), None) => {
                reader.header(directive, argument, line, raw)?;
            }
            (Form::Transition { name, from, to }, None) => {
                reader.states_used.extend([(line, from), (line, to)]);
                reader.declare(name, line, raw, Meaning::Fact { role: "transition" })?;
                reader.transitions.insert(name);
            }
            (Form::Ignored, None) => {}
        }
    }
    if let Some((line, _)) = annotation {
        return Err(ExtractError::UnsupportedLine { line });
    }

    Ok(Inventory {
        sources: vec![mapping::Source {
            file: source.file,
            revision: source.version,
        }],
        declarations: reader.finish()?,
    })
}

enum Form<'a> {
    Ignored,
    Header(&'static str, &'a str),
    Transition {
        name: &'a str,
        from: &'a str,
        to: &'a str,
    },
    Annotation(&'a str),
    Declared(Declared<'a>),
}

/// A property or fairness declaration, which needs an annotation.
enum Declared<'a> {
    Property(mapping::Property<'a>),
    Assumption(Assumption<'a>),
    UnsupportedProperty(&'static str),
    UnsupportedAssumption(&'static str),
}

fn parse_line(raw: &str) -> Option<Form<'_>> {
    // Refused in comments too, because these characters can hide a directive.
    if raw
        .chars()
        .any(|c| (c.is_control() && c != '\t') || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return None;
    }
    Some(match adapter::parse_line(raw) {
        Some(Line::Ignored) => Form::Ignored,
        Some(Line::Header(directive, argument)) => Form::Header(directive, argument),
        Some(Line::Transition { name, from, to }) => Form::Transition { name, from, to },
        Some(Line::Annotation(id)) => Form::Annotation(id),
        Some(Line::Property(property)) => Form::Declared(Declared::Property(property)),
        None => Form::Declared(parse_declared(raw.trim())?),
    })
}

/// Reads a declaration that the delivery profile does not support.
fn parse_declared(line: &str) -> Option<Declared<'_>> {
    use Declared::{UnsupportedAssumption, UnsupportedProperty};

    let (keyword, arguments) = adapter::split_keyword(line);
    Some(match keyword {
        "fair" => match adapter::tokens(arguments).as_slice() {
            ["state", "==", state] if adapter::identifier(state) => {
                Declared::Assumption(Assumption::Justice(state))
            }
            _ => UnsupportedAssumption("`fair` is supported only as `fair state == X`"),
        },
        "weak_fair" => match single_name(arguments) {
            Some(name) => Declared::Assumption(Assumption::Weak(name)),
            None => UnsupportedAssumption("`weak_fair` is supported only for one transition name"),
        },
        "strong_fair" => match single_name(arguments) {
            Some(name) => Declared::Assumption(Assumption::Strong(name)),
            None => {
                UnsupportedAssumption("`strong_fair` is supported only for one transition name")
            }
        },
        "inevitable" => {
            UnsupportedProperty("`inevitable` is supported only as `inevitable state == X`")
        }
        "leads_to" => UnsupportedProperty(
            "`leads_to` is supported only as `leads_to state == X -> state == Y`",
        ),
        "eventually" => {
            UnsupportedProperty("`eventually` is not supported, use `inevitable state == X`")
        }
        "always_eventually" => UnsupportedProperty(
            "`always_eventually` is not supported, use `leads_to state == X -> state == Y`",
        ),
        "never" | "invariant" | "forbid" => {
            UnsupportedProperty("xiryu does not check safety properties in `mode ltl_complete`")
        }
        _ => return None,
    })
}

fn single_name(arguments: &str) -> Option<&str> {
    let name = arguments.trim_matches([' ', '\t']);
    adapter::identifier(name).then_some(name)
}

/// Collects the declarations in source order. Names are checked at the end, because the source
/// can use a name before it declares it.
struct Reader<'a> {
    file: &'a str,
    declarations: Vec<Declaration<'a>>,
    /// The line of each declaration ID.
    lines: HashMap<&'a str, usize>,
    properties: Vec<&'a str>,
    headers: HashSet<&'static str>,
    states: HashSet<&'a str>,
    transitions: HashSet<&'a str>,
    states_used: Vec<(usize, &'a str)>,
    transitions_used: Vec<(usize, &'a str)>,
}

impl<'a> Reader<'a> {
    fn new(file: &'a str) -> Self {
        Self {
            file,
            declarations: Vec::new(),
            lines: HashMap::new(),
            properties: Vec::new(),
            headers: HashSet::new(),
            states: HashSet::new(),
            transitions: HashSet::new(),
            states_used: Vec::new(),
            transitions_used: Vec::new(),
        }
    }

    fn header(
        &mut self,
        directive: &'static str,
        argument: &'a str,
        line: usize,
        text: &'a str,
    ) -> Result<(), ExtractError> {
        if !self.headers.insert(directive) {
            return Err(ExtractError::UnsupportedLine { line });
        }
        match directive {
            "states" => {
                if !adapter::state_names(argument).all(|state| self.states.insert(state)) {
                    return Err(ExtractError::UnsupportedLine { line });
                }
            }
            "initial" => {
                self.states_used.push((line, argument));
                self.declare("initial", line, text, Meaning::Fact { role: "initial" })?;
            }
            _ => {}
        }
        Ok(())
    }

    fn declared(
        &mut self,
        id: &'a str,
        line: usize,
        text: &'a str,
        declared: Declared<'a>,
    ) -> Result<(), ExtractError> {
        let meaning = match declared {
            Declared::Property(property) => {
                self.properties.push(id);
                match property {
                    mapping::Property::Eventually(state) => self.states_used.push((line, state)),
                    mapping::Property::Response { trigger, response } => {
                        self.states_used.extend([(line, trigger), (line, response)])
                    }
                    _ => {}
                }
                Meaning::Property {
                    property,
                    scope: SCOPE,
                }
            }
            Declared::Assumption(assumption) => {
                match assumption {
                    Assumption::Justice(state) => self.states_used.push((line, state)),
                    Assumption::Weak(name) | Assumption::Strong(name) => {
                        self.transitions_used.push((line, name));
                    }
                }
                Meaning::Assumption {
                    assumption,
                    applies_to: Vec::new(),
                }
            }
            Declared::UnsupportedProperty(reason) => {
                self.properties.push(id);
                Meaning::Unsupported { reason }
            }
            Declared::UnsupportedAssumption(reason) => Meaning::Unsupported { reason },
        };
        self.declare(id, line, text, meaning)
    }

    fn declare(
        &mut self,
        id: &'a str,
        line: usize,
        text: &'a str,
        meaning: Meaning<'a>,
    ) -> Result<(), ExtractError> {
        match self.lines.entry(id) {
            Entry::Vacant(entry) => entry.insert(line),
            Entry::Occupied(entry) => {
                return Err(ExtractError::DuplicateDeclarationId {
                    line,
                    first_line: *entry.get(),
                });
            }
        };
        self.declarations.push(Declaration {
            id,
            requirement_ids: Vec::new(),
            location: Location {
                file: self.file,
                line,
            },
            text,
            meaning,
        });
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<Declaration<'a>>, ExtractError> {
        if let Some(directive) = adapter::missing_directive(&self.headers) {
            return Err(ExtractError::MissingDirective { directive });
        }
        if self.properties.is_empty() {
            return Err(ExtractError::NoProperties);
        }
        if let Some(line) = undeclared(&self.states_used, &self.states) {
            return Err(ExtractError::UndeclaredState { line });
        }
        if let Some(line) = undeclared(&self.transitions_used, &self.transitions) {
            return Err(ExtractError::UndeclaredTransition { line });
        }

        // xiryu applies each fairness declaration to every property in the file.
        for declaration in &mut self.declarations {
            if let Meaning::Assumption { applies_to, .. } = &mut declaration.meaning {
                applies_to.clone_from(&self.properties);
            }
        }
        Ok(self.declarations)
    }
}

/// The line of the first use of an undeclared name.
fn undeclared(used: &[(usize, &str)], declared: &HashSet<&str>) -> Option<usize> {
    used.iter()
        .find(|(_, name)| !declared.contains(name))
        .map(|&(line, _)| line)
}
