use std::collections::{hash_map::Entry, HashMap, HashSet};

use crate::{mapping::Property, Lasso, Model, Step};

use super::{Binding, BindingError, ExportError, MappingLocation, Source};

pub(super) fn export_trace<M: Model>(
    model: &M,
    lasso: &Lasso<M::State, M::Action>,
    state_fn: impl Fn(&M::State) -> Vec<String>,
    transition_fn: impl Fn(&M::State, &Step<M::Action>, &M::State) -> Vec<String>,
) -> Result<String, ExportError>
where
    M::Action: PartialEq,
{
    lasso.replay(model).map_err(ExportError::Replay)?;

    let mut json = String::from(r#"{"steps":["#);
    for (index, state) in lasso.path.states.iter().enumerate() {
        if index == 0 {
            json.push('{');
        } else {
            let step = index - 1;
            let names = transition_fn(&lasso.path.states[step], &lasso.path.steps[step], state);
            json.push_str(r#",{"action":"#);
            push_json_string(
                &mut json,
                mapping_name(&names, MappingLocation::Step(step))?,
            );
            json.push(',');
        }

        let names = state_fn(state);
        json.push_str(r#""state":{"state":"#);
        push_json_string(
            &mut json,
            mapping_name(&names, MappingLocation::State(index))?,
        );
        json.push_str("}}");
    }
    json.push_str(r#"],"loop_start":"#);
    json.push_str(&lasso.loop_start.to_string());
    json.push('}');
    Ok(json)
}

fn mapping_name(names: &[String], location: MappingLocation) -> Result<&str, ExportError> {
    match names {
        [] => Err(ExportError::MissingMapping(location)),
        [name] if name.trim().is_empty() => Err(ExportError::BlankMapping(location)),
        [name] => Ok(name),
        _ => Err(ExportError::AmbiguousMapping(location)),
    }
}

fn push_json_string(json: &mut String, value: &str) {
    json.push('"');
    for character in value.chars() {
        let escape = match character {
            '"' => r#"\""#,
            '\\' => r"\\",
            '\x08' => r"\b",
            '\x0c' => r"\f",
            '\n' => r"\n",
            '\r' => r"\r",
            '\t' => r"\t",
            '\0'..='\x1f' => {
                json.push_str(&format!(r"\u{:04x}", character as u32));
                continue;
            }
            _ => {
                json.push(character);
                continue;
            }
        };
        json.push_str(escape);
    }
    json.push('"');
}

pub(super) fn validate_bindings(
    source: &Source<'_>,
    bindings: &[Binding<'_>],
) -> Result<(), BindingError> {
    if let Some(field) = blank_source_field(source) {
        return Err(BindingError::EmptySourceField { field });
    }

    let mut declarations = read_declarations(source.text)?;
    for (index, binding) in bindings.iter().enumerate() {
        for (field, value) in [
            ("requirement_id", binding.requirement_id),
            ("declaration_id", binding.declaration_id),
            ("declaration", binding.declaration),
            ("test_name", binding.test_name),
            ("rust_formula", binding.rust_formula),
            ("observations", binding.observations),
        ] {
            if value.trim().is_empty() {
                return Err(BindingError::EmptyBindingField { index, field });
            }
        }

        let declaration = declarations
            .get_mut(binding.declaration_id)
            .ok_or(BindingError::UnknownDeclaration { index })?;
        if binding.line != declaration.line || binding.declaration != declaration.text {
            return Err(BindingError::StaleDeclaration {
                index,
                expected_line: declaration.line,
            });
        }
        if declaration.bound {
            return Err(BindingError::DuplicateBinding { index });
        }
        declaration.bound = true;
    }

    if let Some(line) = declarations
        .values()
        .filter(|declaration| !declaration.bound)
        .map(|declaration| declaration.line)
        .min()
    {
        return Err(BindingError::UnboundDeclaration { line });
    }
    Ok(())
}

pub(super) fn blank_source_field(source: &Source<'_>) -> Option<&'static str> {
    [("file", source.file), ("version", source.version)]
        .into_iter()
        .find(|(_, value)| value.trim().is_empty())
        .map(|(field, _)| field)
}

struct Declaration<'a> {
    line: usize,
    text: &'a str,
    bound: bool,
}

fn read_declarations(text: &str) -> Result<HashMap<&str, Declaration<'_>>, BindingError> {
    let mut headers = HashSet::new();
    let mut declarations = HashMap::<_, Declaration<'_>>::new();
    let mut annotation = None;

    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let form = parse_line(raw).ok_or(BindingError::UnsupportedLine { line })?;
        match (form, annotation.take()) {
            (Line::Property(_), previous) => {
                let (_, id) = previous.ok_or(BindingError::MissingDeclarationId { line })?;
                match declarations.entry(id) {
                    Entry::Vacant(entry) => {
                        entry.insert(Declaration {
                            line,
                            text: raw,
                            bound: false,
                        });
                    }
                    Entry::Occupied(entry) => {
                        return Err(BindingError::DuplicateDeclarationId {
                            line,
                            first_line: entry.get().line,
                        });
                    }
                }
            }
            (_, Some((line, _))) => return Err(BindingError::UnsupportedLine { line }),
            (Line::Annotation(id), None) => annotation = Some((line, id)),
            (Line::Header(directive, _), None) => {
                if !headers.insert(directive) {
                    return Err(BindingError::UnsupportedLine { line });
                }
            }
            (Line::Ignored | Line::Transition { .. }, None) => {}
        }
    }

    if let Some((line, _)) = annotation {
        return Err(BindingError::UnsupportedLine { line });
    }
    if let Some(directive) = missing_directive(&headers) {
        return Err(BindingError::MissingDirective { directive });
    }
    if declarations.is_empty() {
        return Err(BindingError::NoDeclarations);
    }
    Ok(declarations)
}

pub(super) fn missing_directive(headers: &HashSet<&'static str>) -> Option<&'static str> {
    ["mode", "steps", "states", "initial"]
        .into_iter()
        .find(|directive| !headers.contains(directive))
}

pub(super) enum Line<'a> {
    Ignored,
    /// The directive and its argument.
    Header(&'static str, &'a str),
    Transition {
        name: &'a str,
        from: &'a str,
        to: &'a str,
    },
    Annotation(&'a str),
    Property(Property<'a>),
}

/// Reads one line of the delivery profile.
pub(super) fn parse_line(raw: &str) -> Option<Line<'_>> {
    let line = raw.trim();
    if line.is_empty() || (line.starts_with('#') && !line.starts_with("#:")) {
        return Some(Line::Ignored);
    }

    let (keyword, arguments) = split_keyword(line);
    if keyword == "states" {
        return (arguments.contains(',') && state_names(arguments).all(identifier))
            .then_some(Line::Header("states", arguments));
    }

    match (keyword, tokens(arguments).as_slice()) {
        ("mode", [mode @ "ltl_complete"]) => Some(Line::Header("mode", mode)),
        ("steps", [count]) if count.bytes().all(|digit| digit.is_ascii_digit()) => {
            Some(Line::Header("steps", count))
        }
        ("initial", [state]) if identifier(state) => Some(Line::Header("initial", state)),
        ("transition", [label, from, "->", to]) if identifier(from) && identifier(to) => {
            let name = label.strip_suffix(':').filter(|name| identifier(name))?;
            Some(Line::Transition { name, from, to })
        }
        ("#:", ["id:", id]) if identifier(id) => Some(Line::Annotation(id)),
        ("leads_to", ["state", "==", trigger, "->", "state", "==", response])
            if identifier(trigger) && identifier(response) =>
        {
            Some(Line::Property(Property::Response { trigger, response }))
        }
        ("inevitable", ["state", "==", state]) if identifier(state) => {
            Some(Line::Property(Property::Eventually(state)))
        }
        _ => None,
    }
}

/// Splits a trimmed line after its first word. The arguments are empty if there is only one word.
pub(super) fn split_keyword(line: &str) -> (&str, &str) {
    line.split_once([' ', '\t']).unwrap_or((line, ""))
}

pub(super) fn tokens(arguments: &str) -> Vec<&str> {
    arguments
        .split([' ', '\t'])
        .filter(|token| !token.is_empty())
        .collect()
}

/// The names in the argument of `states`.
pub(super) fn state_names(arguments: &str) -> impl Iterator<Item = &str> {
    arguments.split(',').map(str::trim)
}

pub(super) fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}
