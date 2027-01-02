//! The portable mapping fixture and the negative controls shared by every adapter.
//!
//! The expected diagnostics come from the rules in `docs/mapping.md`.
#![allow(dead_code)]

use tokimori::mapping::*;
use tokimori::TerminalSemantics;

pub type Row<'a> = (Category, Subject<'a>, Option<&'a str>, Option<&'a str>);

const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::InfinitePathsOnly,
    idling: Idling::AsModeled,
};
const SOURCE: Source<'static> = Source {
    file: "orders.md",
    revision: "r3",
};

/// A worker that acquires a contended resource and eventually finishes. Written by hand from a
/// plain-language requirement list, with no adapter.
pub fn standalone() -> (Inventory<'static>, Mapping<'static>) {
    let declaration = |id, line, text, meaning| Declaration {
        id,
        requirement_ids: match id {
            "R-LOST" => vec!["REQ-SAFETY", "REQ-PROGRESS"],
            _ => vec![],
        },
        location: Location {
            file: SOURCE.file,
            line,
        },
        text,
        meaning,
    };
    let inventory = Inventory {
        sources: vec![SOURCE],
        declarations: vec![
            declaration(
                "R-START",
                3,
                "The worker starts ready.",
                Meaning::Fact { role: "initial" },
            ),
            declaration(
                "R-TAKE",
                5,
                "A worker that can take the resource again and again takes it.",
                Meaning::Assumption {
                    assumption: Assumption::Strong("take"),
                    applies_to: vec!["R-DONE"],
                },
            ),
            declaration(
                "R-DONE",
                8,
                "The worker eventually finishes.",
                Meaning::Property {
                    property: Property::Eventually("finished"),
                    scope: SCOPE,
                },
            ),
            declaration(
                "R-LOST",
                9,
                "The worker is never lost.",
                Meaning::Property {
                    property: Property::Never("lost"),
                    scope: SCOPE,
                },
            ),
        ],
    };
    let reviewed = |index: usize| {
        let Declaration {
            id, location, text, ..
        } = inventory.declarations[index];
        Reviewed { id, location, text }
    };
    let mapping = Mapping {
        model: "Scheduler",
        sources: vec![SOURCE],
        predicates: vec![
            PredicateMapping {
                predicate: "finished",
                atom: "State::Done",
                observation: "the worker's current state",
            },
            PredicateMapping {
                predicate: "lost",
                atom: "State::Lost",
                observation: "the worker's current state",
            },
        ],
        actions: vec![ActionMapping {
            action: "take",
            rust: "Action::Take",
            enabled: "a Take successor at Ready",
            taken: "the Take step to Done",
        }],
        tests: vec![
            TestBinding {
                declaration: reviewed(2),
                requirement_ids: vec!["REQ-PROGRESS"],
                test: "worker_finishes",
                property: Property::Eventually("finished"),
                formula: "F Done",
                scope: SCOPE,
                assumptions: vec!["R-TAKE"],
            },
            TestBinding {
                declaration: reviewed(3),
                requirement_ids: vec!["REQ-PROGRESS", "REQ-SAFETY"],
                test: "worker_is_never_lost",
                property: Property::Never("lost"),
                formula: "G !Lost",
                scope: SCOPE,
                assumptions: vec![],
            },
        ],
        assumptions: vec![AssumptionBinding {
            declaration: reviewed(1),
            assumption: Assumption::Strong("take"),
        }],
        facts: vec![FactBinding {
            declaration: reviewed(0),
            correspondence: "Scheduler::initial returns Ready",
        }],
    };
    (inventory, mapping)
}

pub fn rows<'a>(inventory: &Inventory<'a>, mapping: &Mapping<'a>) -> Vec<Row<'a>> {
    match validate(inventory, mapping) {
        Ok(()) => vec![],
        Err(diagnostics) => {
            assert!(!diagnostics.is_empty(), "an error lists its diagnostics");
            for diagnostic in &diagnostics {
                // A diagnostic that names one current declaration carries its location.
                let mut named = inventory
                    .declarations
                    .iter()
                    .filter(|d| Some(d.id) == diagnostic.declaration);
                if let (Some(current), None) = (named.next(), named.next()) {
                    assert_eq!(diagnostic.location, Some(current.location));
                } else if diagnostic.declaration.is_none() {
                    assert!(matches!(
                        (diagnostic.subject, diagnostic.location),
                        (_, None)
                            | (
                                Subject::Row {
                                    list: "inventory.declarations",
                                    ..
                                },
                                Some(_)
                            )
                    ));
                }
            }
            diagnostics
                .iter()
                .map(|d| (d.category, d.subject, d.declaration, d.test))
                .collect()
        }
    }
}

/// Changes one fact at a time and requires exactly the matching diagnostic.
///
/// Requires a valid pair with a property that has an assumption. Adapters pass the inventory
/// they extracted from their own source.
pub fn assert_shared_controls<'a>(inventory: &Inventory<'a>, mapping: &Mapping<'a>) {
    use Category::*;
    assert_eq!(rows(inventory, mapping), [], "the fixture must be valid");

    let index = mapping
        .tests
        .iter()
        .position(|test| !test.assumptions.is_empty())
        .expect("a property with an assumption");
    let property = mapping.tests[index].declaration.id;
    let test = mapping.tests[index].test;
    let assumption = mapping.tests[index].assumptions[0];
    let bound = (Some(property), Some(test));

    let changed = |edit: &dyn Fn(&mut Mapping<'a>)| {
        let mut mapping = mapping.clone();
        edit(&mut mapping);
        rows(inventory, &mapping)
    };

    // Missing evidence.
    assert_eq!(
        changed(&|m| m.tests.retain(|test| test.declaration.id != property)),
        [(Missing, Subject::Declaration, Some(property), None)]
    );
    // A declaration or a source that changed after review.
    let other_than = |current: &str| {
        if current == "earlier" {
            "older"
        } else {
            "earlier"
        }
    };
    assert_eq!(
        changed(&|m| {
            let text = &mut m.tests[index].declaration.text;
            *text = other_than(text);
        }),
        [(Stale, Subject::Declaration, bound.0, bound.1)]
    );
    assert_eq!(
        changed(&|m| m.tests[index].declaration.location.line += 1),
        [(Stale, Subject::Declaration, bound.0, bound.1)]
    );
    assert_eq!(
        changed(&|m| {
            let revision = &mut m.sources[0].revision;
            *revision = other_than(revision);
        }),
        [(Stale, Subject::Source(mapping.sources[0].file), None, None)]
    );
    // A dropped assumption.
    assert_eq!(
        changed(&|m| m.tests[index].assumptions.retain(|id| *id != assumption)),
        [(Missing, Subject::Assumption(assumption), bound.0, bound.1)]
    );
    // An assumption supplied to a property it does not cover.
    if let Some(other) = mapping
        .tests
        .iter()
        .position(|test| !test.assumptions.contains(&assumption))
    {
        let binding = &mapping.tests[other];
        assert_eq!(
            changed(&|m| m.tests[other].assumptions.push(assumption)),
            [(
                Mismatched,
                Subject::Assumption(assumption),
                Some(binding.declaration.id),
                Some(binding.test)
            )]
        );
    }
    // A fairness constraint of another strength.
    let row = mapping
        .assumptions
        .iter()
        .position(|binding| binding.declaration.id == assumption)
        .expect("a binding for the assumption");
    assert_eq!(
        changed(&|m| {
            let constraint = &mut m.assumptions[row].assumption;
            *constraint = match *constraint {
                Assumption::Strong(action) => Assumption::Weak(action),
                Assumption::Weak(action) => Assumption::Strong(action),
                Assumption::Justice(predicate) => Assumption::Weak(predicate),
            };
        }),
        [(
            Mismatched,
            Subject::Assumption(assumption),
            Some(assumption),
            None
        )]
    );
    // Another execution scope.
    assert_eq!(
        changed(&|m| {
            let terminal = &mut m.tests[index].scope.terminal;
            *terminal = match *terminal {
                TerminalSemantics::Stutter => TerminalSemantics::InfinitePathsOnly,
                TerminalSemantics::InfinitePathsOnly => TerminalSemantics::Stutter,
            };
        }),
        [(Mismatched, Subject::Terminal, bound.0, bound.1)]
    );
    assert_eq!(
        changed(&|m| {
            let idling = &mut m.tests[index].scope.idling;
            *idling = match *idling {
                Idling::AsModeled => Idling::AtEveryState,
                Idling::AtEveryState => Idling::AsModeled,
            };
        }),
        [(Mismatched, Subject::Idling, bound.0, bound.1)]
    );
    // An assumption whose meaning is not supported.
    let mut unsupported = inventory.clone();
    let declaration = unsupported
        .declarations
        .iter_mut()
        .find(|declaration| declaration.id == assumption)
        .unwrap();
    declaration.meaning = Meaning::Unsupported {
        reason: "no equivalent constraint",
    };
    assert_eq!(
        rows(&unsupported, mapping),
        [(Unsupported, Subject::Declaration, Some(assumption), None)]
    );
}
