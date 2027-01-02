//! Conformance tests for `docs/mapping.md`. Each expectation names the rule it comes from.

use tokimori::mapping::{Category::*, *};
use tokimori::TerminalSemantics;

#[path = "support/mapping.rs"]
mod support;

use support::{assert_shared_controls, rows, standalone, Row};

/// Edits the valid fixture and returns the diagnostics.
fn edited(edit: impl FnOnce(&mut Inventory<'static>, &mut Mapping<'static>)) -> Vec<Row<'static>> {
    let (mut inventory, mut mapping) = standalone();
    edit(&mut inventory, &mut mapping);
    rows(&inventory, &mapping)
}

const START: usize = 0;
const TAKE: usize = 1;
const LOST: usize = 3;

const TAKE_ID: Option<&str> = Some("R-TAKE");
const DONE_ID: Option<&str> = Some("R-DONE");
const LOST_ID: Option<&str> = Some("R-LOST");
const DONE_TEST: Option<&str> = Some("worker_finishes");
const LOST_TEST: Option<&str> = Some("worker_is_never_lost");

#[test]
fn standalone_mapping_satisfies_the_shared_controls() {
    let (inventory, mapping) = standalone();
    assert_eq!(validate(&inventory, &mapping), Ok(()));
    assert_shared_controls(&inventory, &mapping);
}

#[test]
fn i1_inventory_values_are_nonblank() {
    assert_eq!(
        edited(|i, m| {
            i.sources[0].revision = " ";
            m.sources[0].revision = "r3";
        }),
        [(Invalid, row("inventory.sources", 0, "revision"), None, None)]
    );
    type Edit = fn(&mut Declaration<'static>);
    let cases: [(usize, &str, Edit); 9] = [
        (LOST, "text", |d| d.text = "\t"),
        (LOST, "line", |d| d.location.line = 0),
        (START, "role", |d| d.meaning = Meaning::Fact { role: "" }),
        (LOST, "predicate", |d| {
            d.meaning = property(Property::Never(""))
        }),
        (LOST, "formula", |d| {
            d.meaning = property(Property::Formula {
                text: "",
                predicates: vec!["lost"],
            })
        }),
        (LOST, "predicates", |d| {
            d.meaning = property(Property::Formula {
                text: "G !lost",
                predicates: vec!["lost", ""],
            })
        }),
        (TAKE, "applies_to", |d| {
            d.meaning = Meaning::Assumption {
                assumption: Assumption::Strong("take"),
                applies_to: vec!["R-DONE", ""],
            }
        }),
        (TAKE, "action", |d| {
            d.meaning = Meaning::Assumption {
                assumption: Assumption::Strong(" "),
                applies_to: vec!["R-DONE"],
            }
        }),
        (TAKE, "predicate", |d| {
            d.meaning = Meaning::Assumption {
                assumption: Assumption::Justice(""),
                applies_to: vec!["R-DONE"],
            }
        }),
    ];
    for (index, field, edit) in cases {
        let found = edited(|i, _| edit(&mut i.declarations[index]));
        let id = standalone().0.declarations[index].id;
        assert!(
            found.contains(&(Invalid, Subject::Field(field), Some(id), None)),
            "{field}: {found:?}"
        );
        assert_eq!(
            found.iter().filter(|row| row.0 == Invalid).count(),
            1,
            "{field}"
        );
    }

    // A blank ID leaves the declaration unnamed but still located.
    let (mut inventory, mapping) = standalone();
    inventory.declarations[LOST].id = "";
    let diagnostics = validate(&inventory, &mapping).unwrap_err();
    assert_eq!(diagnostics[0].category, Invalid);
    assert_eq!(
        diagnostics[0].subject,
        row("inventory.declarations", LOST, "id")
    );
    assert_eq!(diagnostics[0].declaration, None);
    assert_eq!(
        diagnostics[0].location,
        Some(inventory.declarations[LOST].location)
    );
}

fn row(list: &'static str, index: usize, field: &'static str) -> Subject<'static> {
    Subject::Row { list, index, field }
}

fn property(property: Property<'static>) -> Meaning<'static> {
    let Meaning::Property { scope, .. } = standalone().0.declarations[LOST].meaning.clone() else {
        unreachable!()
    };
    Meaning::Property { property, scope }
}

#[test]
fn i2_an_empty_or_propertyless_inventory_is_incomplete() {
    assert_eq!(
        rows(&Inventory::default(), &Mapping::default()),
        [
            (Missing, Subject::Field("sources"), None, None),
            (Missing, Subject::Field("properties"), None, None),
            (Invalid, Subject::Field("model"), None, None),
        ]
    );
    assert_eq!(
        edited(|i, m| {
            i.declarations.truncate(1);
            m.tests.clear();
            m.assumptions.clear();
            m.predicates.clear();
            m.actions.clear();
        }),
        [(Missing, Subject::Field("properties"), None, None)]
    );
}

#[test]
fn i3_i4_sources_and_declaration_ids_are_unique_and_known() {
    assert_eq!(
        edited(|i, _| i.sources.push(i.sources[0])),
        [(Duplicate, Subject::Source("orders.md"), None, None)]
    );
    // The first declaration is used. The later one is reported at its own location.
    let (mut inventory, mapping) = standalone();
    let mut repeated = inventory.declarations[LOST].clone();
    repeated.location.line = 20;
    repeated.text = "Another wording.";
    inventory.declarations.push(repeated);
    assert_eq!(
        validate(&inventory, &mapping),
        Err(vec![Diagnostic {
            category: Duplicate,
            subject: Subject::Declaration,
            declaration: LOST_ID,
            location: Some(Location {
                file: "orders.md",
                line: 20
            }),
            test: None,
        }])
    );
    // A later declaration reports its own blank fields at its own location.
    inventory.declarations.last_mut().unwrap().text = "";
    let found = validate(&inventory, &mapping).unwrap_err();
    assert_eq!(
        found
            .iter()
            .map(|d| (d.category, d.subject, d.location.unwrap().line))
            .collect::<Vec<_>>(),
        [
            (Invalid, Subject::Field("text"), 20),
            (Duplicate, Subject::Declaration, 20),
        ]
    );
    assert_eq!(
        edited(|i, m| {
            i.declarations[LOST].location.file = "other.md";
            m.tests[1].declaration.location.file = "other.md";
        }),
        [(Unknown, Subject::Source("other.md"), LOST_ID, None)]
    );
}

#[test]
fn i5_formulas_list_each_predicate_once() {
    let formula = |predicates: Vec<&'static str>| Property::Formula {
        text: "finished U lost",
        predicates,
    };
    let with = |predicates: Vec<&'static str>| {
        edited(|i, m| {
            i.declarations[LOST].meaning = property(formula(predicates.clone()));
            m.tests[1].property = formula(predicates.clone());
        })
    };
    assert_eq!(with(vec!["finished", "lost"]), []);
    assert_eq!(
        with(vec!["lost", "finished", "lost"]),
        [(Duplicate, Subject::Predicate("lost"), LOST_ID, None)]
    );
    assert_eq!(
        with(vec![]),
        [
            (Missing, Subject::Field("predicates"), LOST_ID, None),
            (Unknown, Subject::Predicate("lost"), None, None),
        ]
    );
}

#[test]
fn i6_assumptions_name_the_properties_they_cover() {
    let applies_to = |ids: Vec<&'static str>| {
        edited(|i, _| {
            i.declarations[TAKE].meaning = Meaning::Assumption {
                assumption: Assumption::Strong("take"),
                applies_to: ids,
            }
        })
    };
    assert_eq!(
        applies_to(vec![]),
        [
            (Missing, Subject::Field("applies_to"), TAKE_ID, None),
            (
                Mismatched,
                Subject::Assumption("R-TAKE"),
                DONE_ID,
                DONE_TEST
            ),
        ]
    );
    for (id, category) in [
        ("R-GONE", Unknown),
        ("R-START", Mismatched),
        ("R-TAKE", Mismatched),
    ] {
        assert_eq!(
            applies_to(vec!["R-DONE", id]),
            [(category, Subject::AppliesTo(id), TAKE_ID, None)]
        );
    }
    assert_eq!(
        applies_to(vec!["R-DONE", "R-DONE"]),
        [(Duplicate, Subject::AppliesTo("R-DONE"), TAKE_ID, None)]
    );
    // Widening the declared scope exposes each test that lacks the assumption.
    assert_eq!(
        applies_to(vec!["R-DONE", "R-LOST"]),
        [(Missing, Subject::Assumption("R-TAKE"), LOST_ID, LOST_TEST)]
    );
}

#[test]
fn i7_an_unsupported_declaration_always_fails() {
    let unsupported = Meaning::Unsupported {
        reason: "a past-time operator",
    };
    // Its binding, if any, is not evidence and is not reported again.
    assert_eq!(
        edited(|i, _| i.declarations[LOST].meaning = unsupported.clone()),
        [(Unsupported, Subject::Declaration, LOST_ID, None)]
    );
    assert_eq!(
        edited(|i, m| {
            i.declarations[LOST].meaning = unsupported.clone();
            m.tests.truncate(1);
        }),
        [(Unsupported, Subject::Declaration, LOST_ID, None)]
    );
    assert_eq!(
        edited(|i, _| {
            i.declarations[LOST].meaning = Meaning::Unsupported { reason: "" };
        }),
        [
            (Invalid, Subject::Field("reason"), LOST_ID, None),
            (Unsupported, Subject::Declaration, LOST_ID, None),
        ]
    );
}

#[test]
fn m1_mapping_values_are_nonblank() {
    type Edit = fn(&mut Mapping<'static>);
    let cases: [(&str, Option<&str>, Option<&str>, Edit); 8] = [
        ("model", None, None, |m| m.model = " "),
        ("text", DONE_ID, DONE_TEST, |m| {
            m.tests[0].declaration.text = ""
        }),
        ("file", DONE_ID, DONE_TEST, |m| {
            m.tests[0].declaration.location.file = ""
        }),
        ("line", DONE_ID, DONE_TEST, |m| {
            m.tests[0].declaration.location.line = 0
        }),
        ("requirement_ids", DONE_ID, DONE_TEST, |m| {
            m.tests[0].requirement_ids[0] = ""
        }),
        ("test", DONE_ID, None, |m| m.tests[0].test = ""),
        ("formula", DONE_ID, DONE_TEST, |m| m.tests[0].formula = ""),
        ("correspondence", Some("R-START"), None, |m| {
            m.facts[0].correspondence = ""
        }),
    ];
    for (field, declaration, test, edit) in cases {
        assert_eq!(
            edited(|_, m| edit(m)),
            [(Invalid, Subject::Field(field), declaration, test)],
            "{field}"
        );
    }
    // Rows have no declaration ID, so the diagnostic gives their position.
    assert_eq!(
        edited(|_, m| {
            m.sources[0].revision = "";
            m.predicates[1].atom = "";
            m.predicates[1].observation = "";
            m.actions[0].rust = "";
            m.actions[0].enabled = "";
            m.actions[0].taken = "";
        }),
        [
            (Invalid, row("mapping.sources", 0, "revision"), None, None),
            (Invalid, row("mapping.predicates", 1, "atom"), None, None),
            (
                Invalid,
                row("mapping.predicates", 1, "observation"),
                None,
                None
            ),
            (Invalid, row("mapping.actions", 0, "rust"), None, None),
            (Invalid, row("mapping.actions", 0, "enabled"), None, None),
            (Invalid, row("mapping.actions", 0, "taken"), None, None),
        ]
    );
    assert_eq!(
        edited(|_, m| m.actions[0].action = ""),
        [
            (Invalid, row("mapping.actions", 0, "action"), None, None),
            (Missing, Subject::Action("take"), TAKE_ID, None),
        ]
    );
    // A blank ID identifies nothing, so its declaration also lacks a binding.
    assert_eq!(
        edited(|_, m| m.tests[0].declaration.id = ""),
        [
            (Invalid, row("mapping.tests", 0, "id"), None, DONE_TEST),
            (Missing, Subject::Declaration, DONE_ID, None),
        ]
    );
}

#[test]
fn m2_reviewed_sources_match_the_inventory() {
    let extra = Source {
        file: "notes.md",
        revision: "r1",
    };
    let subject = Subject::Source("orders.md");
    assert_eq!(
        edited(|_, m| m.sources.clear()),
        [(Missing, subject, None, None)]
    );
    assert_eq!(
        edited(|_, m| m.sources.push(extra)),
        [(Unknown, Subject::Source("notes.md"), None, None)]
    );
    assert_eq!(
        edited(|_, m| m.sources.push(m.sources[0])),
        [(Duplicate, subject, None, None)]
    );
    assert_eq!(
        edited(|i, _| i.sources[0].revision = "r4"),
        [(Stale, subject, None, None)]
    );
    // Sources match by file in any order. Listed sources are reported before missing ones.
    let other = Source {
        file: "limits.md",
        revision: "r1",
    };
    assert_eq!(
        edited(|i, m| {
            i.sources.push(other);
            m.sources.insert(0, other);
        }),
        []
    );
    let (mut inventory, mut mapping) = standalone();
    inventory.sources.push(other);
    mapping.sources.insert(0, other);
    assert_shared_controls(&inventory, &mapping);
    assert_eq!(
        edited(|i, m| {
            i.sources.insert(0, other);
            i.sources[1].revision = "r4";
            m.sources.push(extra);
        }),
        [
            (Stale, subject, None, None),
            (Unknown, Subject::Source("notes.md"), None, None),
            (Missing, Subject::Source("limits.md"), None, None),
        ]
    );
}

#[test]
fn m3_bindings_refer_to_a_declaration_of_their_kind() {
    assert_eq!(
        edited(|_, m| m.tests[1].declaration.id = "R-GONE"),
        [
            (Unknown, Subject::Declaration, Some("R-GONE"), LOST_TEST),
            (Missing, Subject::Declaration, LOST_ID, None),
        ]
    );
    // A fact binding is not evidence for a property.
    assert_eq!(
        edited(|_, m| {
            let binding = m.tests.remove(1);
            m.facts.push(FactBinding {
                declaration: binding.declaration,
                correspondence: "Scheduler never builds Lost",
            });
        }),
        [
            (Mismatched, Subject::Binding, LOST_ID, None),
            (Missing, Subject::Declaration, LOST_ID, None),
        ]
    );
    // A binding of the wrong kind does not displace the right one, before or after it.
    assert_eq!(
        edited(|_, m| {
            let mut test = m.tests[0].clone();
            test.declaration = m.assumptions[0].declaration;
            test.test = "misplaced";
            m.tests.push(test);
            m.facts.push(FactBinding {
                declaration: m.assumptions[0].declaration,
                correspondence: "the Take action",
            });
        }),
        [
            (Mismatched, Subject::Binding, TAKE_ID, Some("misplaced")),
            (Mismatched, Subject::Binding, TAKE_ID, None),
        ]
    );
}

#[test]
fn m4_m5_bindings_are_current_and_unique() {
    assert_eq!(
        edited(|i, _| i.declarations[TAKE].text = "Revised text."),
        [(Stale, Subject::Declaration, TAKE_ID, None)]
    );
    assert_eq!(
        edited(|_, m| m.tests[1].declaration.location.file = "moved.md"),
        [(Stale, Subject::Declaration, LOST_ID, LOST_TEST)]
    );
    assert_eq!(
        edited(|_, m| {
            let mut second = m.tests[1].clone();
            second.test = "another_test";
            second.property = Property::Always("lost");
            m.tests.push(second);
        }),
        [(
            Duplicate,
            Subject::Declaration,
            LOST_ID,
            Some("another_test")
        )]
    );
    assert_eq!(
        edited(|_, m| m.assumptions.push(m.assumptions[0])),
        [(Duplicate, Subject::Declaration, TAKE_ID, None)]
    );
}

#[test]
fn m6_every_declaration_has_a_binding() {
    assert_eq!(
        edited(|_, m| {
            m.tests.clear();
            m.assumptions.clear();
            m.facts.clear();
        }),
        ["R-START", "R-TAKE", "R-DONE", "R-LOST"].map(|id| (
            Missing,
            Subject::Declaration,
            Some(id),
            None
        ))
    );
}

#[test]
fn m7_m8_tests_check_the_declared_property_and_scope() {
    // The other universal forms, and the existential one, differ from Eventually.
    for property in [
        Property::Always("finished"),
        Property::InfinitelyOften("finished"),
        Property::Reachable("finished"),
        Property::Eventually("lost"),
    ] {
        assert_eq!(
            edited(|_, m| m.tests[0].property = property),
            [(Mismatched, Subject::Property, DONE_ID, DONE_TEST)]
        );
    }
    assert_eq!(
        edited(|_, m| {
            m.tests[0].scope = Scope {
                terminal: TerminalSemantics::Stutter,
                idling: Idling::AtEveryState,
            };
            m.tests[0].requirement_ids.clear();
            m.tests[1].requirement_ids.push("REQ-SAFETY");
        }),
        [
            (Mismatched, Subject::Terminal, DONE_ID, DONE_TEST),
            (Mismatched, Subject::Idling, DONE_ID, DONE_TEST),
            (
                Missing,
                Subject::Field("requirement_ids"),
                DONE_ID,
                DONE_TEST
            ),
            (
                Duplicate,
                Subject::Field("requirement_ids"),
                LOST_ID,
                LOST_TEST
            ),
        ]
    );
}

#[test]
fn m7_formulas_match_as_recorded() {
    let formula = |text, predicates: &[&'static str]| Property::Formula {
        text,
        predicates: predicates.to_vec(),
    };
    for (text, predicates) in [
        ("finished U lost", vec!["finished"]),
        ("finished U lost", vec!["lost", "finished"]),
        ("finished U lost", vec!["finished", "lost", "lost"]),
        ("finished W lost", vec!["finished", "lost"]),
    ] {
        assert_eq!(
            edited(|i, m| {
                i.declarations[LOST].meaning =
                    property(formula("finished U lost", &["finished", "lost"]));
                m.tests[1].property = formula(text, &predicates);
            }),
            [(Mismatched, Subject::Property, LOST_ID, LOST_TEST)],
            "{text} {predicates:?}"
        );
    }
}

#[test]
fn m7_a_blank_entry_does_not_hide_another_difference() {
    let blank = (Invalid, Subject::Field("predicates"), LOST_ID, None::<&str>);
    let mismatch = (Mismatched, Subject::Property, LOST_ID, LOST_TEST);
    for (recorded, reviewed, expected) in [
        (vec!["finished", ""], vec!["finished", "lost"], vec![blank]),
        (
            vec!["finished", ""],
            vec!["other", "lost"],
            vec![blank, mismatch],
        ),
        (
            vec!["finished", ""],
            vec!["finished", "lost", "other"],
            vec![blank, mismatch],
        ),
    ] {
        let found = edited(|i, m| {
            i.declarations[LOST].meaning = property(Property::Formula {
                text: "finished U lost",
                predicates: recorded,
            });
            m.tests[1].property = Property::Formula {
                text: "finished U lost",
                predicates: reviewed,
            };
            // Unused rows are outside this test.
            m.predicates.truncate(1);
        });
        assert_eq!(found, expected);
    }
}

#[test]
fn m8_tests_name_the_recorded_requirements() {
    let recorded = Subject::Field("requirement_ids");
    for ids in [
        vec!["REQ-SAFETY"],
        vec!["REQ-UNRELATED"],
        vec!["REQ-SAFETY", "REQ-PROGRESS", "REQ-UNRELATED"],
    ] {
        assert_eq!(
            edited(|_, m| m.tests[1].requirement_ids = ids),
            [(Mismatched, recorded, LOST_ID, LOST_TEST)]
        );
    }
    // A blank ID matches any entry of the other list, and the number of entries still counts.
    let blank = (Invalid, recorded, LOST_ID, LOST_TEST);
    for (ids, expected) in [
        (vec!["REQ-SAFETY", ""], vec![blank]),
        (
            vec!["REQ-SAFETY", "REQ-PROGRESS", ""],
            vec![blank, (Mismatched, recorded, LOST_ID, LOST_TEST)],
        ),
        (
            vec![""],
            vec![blank, (Mismatched, recorded, LOST_ID, LOST_TEST)],
        ),
    ] {
        assert_eq!(edited(|_, m| m.tests[1].requirement_ids = ids), expected);
    }
    let declared = (Invalid, recorded, LOST_ID, None);
    assert_eq!(
        edited(|i, _| i.declarations[LOST].requirement_ids = vec!["REQ-SAFETY", ""]),
        [declared]
    );
    assert_eq!(
        edited(|i, _| i.declarations[LOST].requirement_ids = vec![""]),
        [declared, (Mismatched, recorded, LOST_ID, LOST_TEST)]
    );
    // The source records none for R-DONE, so the reviewer supplies them.
    assert_eq!(
        edited(|_, m| m.tests[0].requirement_ids = vec!["REQ-REVIEWED"]),
        []
    );
    assert_eq!(
        edited(|i, _| i.declarations[LOST].requirement_ids.push("REQ-SAFETY")),
        [(Duplicate, recorded, LOST_ID, None)]
    );
}

#[test]
fn reachability_takes_no_fairness_assumption() {
    // R-DONE becomes existential, so strong fairness can no longer apply to it.
    let reachable = Property::Reachable("finished");
    let take = Subject::Assumption("R-TAKE");
    let with = |supplied: Vec<&'static str>| {
        edited(|i, m| {
            i.declarations[2].meaning = property(reachable.clone());
            m.tests[0].property = reachable.clone();
            m.tests[0].assumptions = supplied;
        })
    };
    let target = (Mismatched, Subject::AppliesTo("R-DONE"), TAKE_ID, None);
    assert_eq!(with(vec![]), [target]);
    assert_eq!(
        with(vec!["R-TAKE"]),
        [target, (Mismatched, take, DONE_ID, DONE_TEST)]
    );
}

#[test]
fn m9_tests_supply_exactly_the_applicable_assumptions() {
    let supplied = |ids: Vec<&'static str>| edited(|_, m| m.tests[0].assumptions = ids);
    let take = Subject::Assumption("R-TAKE");
    assert_eq!(supplied(vec![]), [(Missing, take, DONE_ID, DONE_TEST)]);
    assert_eq!(
        supplied(vec!["R-TAKE", "R-TAKE"]),
        [(Duplicate, take, DONE_ID, DONE_TEST)]
    );
    for (id, category) in [("R-GONE", Unknown), ("R-LOST", Mismatched)] {
        assert_eq!(
            supplied(vec!["R-TAKE", id]),
            [(category, Subject::Assumption(id), DONE_ID, DONE_TEST)]
        );
    }
    // Moving the assumption to the wrong property is both a loss and an addition.
    assert_eq!(
        edited(|_, m| {
            m.tests[0].assumptions.clear();
            m.tests[1].assumptions.push("R-TAKE");
        }),
        [
            (Missing, take, DONE_ID, DONE_TEST),
            (Mismatched, take, LOST_ID, LOST_TEST),
        ]
    );
}

#[test]
fn m10_assumption_bindings_keep_the_kind_and_target() {
    for assumption in [
        Assumption::Weak("take"),
        Assumption::Justice("take"),
        Assumption::Strong("hold"),
    ] {
        assert_eq!(
            edited(|_, m| m.assumptions[0].assumption = assumption),
            [(Mismatched, Subject::Assumption("R-TAKE"), TAKE_ID, None)]
        );
    }
}

#[test]
fn m11_m12_each_predicate_and_action_in_use_has_one_row() {
    let finished = Subject::Predicate("finished");
    let take = Subject::Action("take");
    assert_eq!(
        edited(|_, m| {
            m.predicates.remove(0);
            m.actions.clear();
        }),
        [
            (Missing, finished, DONE_ID, DONE_TEST),
            (Missing, take, TAKE_ID, None),
        ]
    );
    assert_eq!(
        edited(|_, m| {
            m.predicates.push(PredicateMapping {
                observation: "the same atom, described again",
                ..m.predicates[0]
            });
            m.actions.push(ActionMapping {
                rust: "Action::Hold",
                ..m.actions[0]
            });
        }),
        [
            (Duplicate, finished, DONE_ID, DONE_TEST),
            (Ambiguous, take, TAKE_ID, None),
        ]
    );
    assert_eq!(
        edited(|_, m| {
            m.predicates.push(PredicateMapping {
                predicate: "waiting",
                ..m.predicates[0]
            });
            m.actions.push(ActionMapping {
                action: "hold",
                rust: "Action::Hold",
                ..m.actions[0]
            });
        }),
        [
            (Unknown, Subject::Predicate("waiting"), None, None),
            (Unknown, Subject::Action("hold"), None, None),
        ]
    );
    // Each affected declaration is named. Justice uses predicates.
    assert_eq!(
        edited(|i, m| {
            i.declarations[TAKE].meaning = Meaning::Assumption {
                assumption: Assumption::Justice("finished"),
                applies_to: vec!["R-DONE"],
            };
            m.assumptions[0].assumption = Assumption::Justice("finished");
            m.predicates.remove(0);
            m.actions.clear();
        }),
        [
            (Missing, finished, TAKE_ID, None),
            (Missing, finished, DONE_ID, DONE_TEST),
        ]
    );
}

#[test]
fn m13_distinct_actions_keep_distinct_rust_actions() {
    let with = |rust: &'static str| {
        edited(|i, m| {
            let mut declaration = i.declarations[TAKE].clone();
            declaration.id = "R-HOLD";
            declaration.location.line = 6;
            declaration.text = "A worker that can hold keeps holding.";
            declaration.meaning = Meaning::Assumption {
                assumption: Assumption::Weak("hold"),
                applies_to: vec!["R-DONE"],
            };
            m.assumptions.push(AssumptionBinding {
                declaration: Reviewed {
                    id: declaration.id,
                    location: declaration.location,
                    text: declaration.text,
                },
                assumption: Assumption::Weak("hold"),
            });
            i.declarations.push(declaration);
            m.tests[0].assumptions.push("R-HOLD");
            m.actions[0].rust = rust;
            m.actions.push(ActionMapping {
                action: "hold",
                ..m.actions[0]
            });
        })
    };
    let take = standalone().1.actions[0].rust;
    assert_eq!(
        with(take),
        [(Ambiguous, Subject::Action("hold"), Some("R-HOLD"), None)]
    );
    // Two blank expressions are invalid, and not the same Rust action.
    assert_eq!(
        with(""),
        [0, 1].map(|index| (Invalid, row("mapping.actions", index, "rust"), None, None))
    );
}

#[test]
fn diagnostics_follow_the_documented_order() {
    let found = edited(|i, m| {
        i.declarations[START].text = "";
        i.declarations[LOST].meaning = Meaning::Unsupported { reason: "scope" };
        m.model = "";
        m.sources[0].revision = "r2";
        m.tests[0].declaration.line_up();
        m.tests[0].scope.terminal = TerminalSemantics::Stutter;
        m.assumptions.clear();
        m.predicates.clear();
    });
    assert_eq!(
        found,
        [
            (Invalid, Subject::Field("text"), Some("R-START"), None),
            (Unsupported, Subject::Declaration, LOST_ID, None),
            (Invalid, Subject::Field("model"), None, None),
            (Stale, Subject::Source("orders.md"), None, None),
            (Stale, Subject::Declaration, DONE_ID, DONE_TEST),
            (Mismatched, Subject::Terminal, DONE_ID, DONE_TEST),
            (Missing, Subject::Declaration, TAKE_ID, None),
            (Missing, Subject::Predicate("finished"), DONE_ID, DONE_TEST),
        ]
    );
}

trait LineUp {
    fn line_up(&mut self);
}

impl LineUp for Reviewed<'_> {
    fn line_up(&mut self) {
        self.location.line += 1;
    }
}

#[test]
fn diagnostics_have_a_one_line_text_form() {
    let location = Some(Location {
        file: "orders.md",
        line: 8,
    });
    let full = Diagnostic {
        category: Missing,
        subject: Subject::Assumption("R-TAKE"),
        declaration: DONE_ID,
        location,
        test: Some("done_eventually"),
    };
    assert_eq!(
        full.to_string(),
        "orders.md:8: missing assumption `R-TAKE` (declaration `R-DONE`, test `done_eventually`)"
    );
    let bare = |category, subject| {
        Diagnostic {
            category,
            subject,
            declaration: None,
            location: None,
            test: None,
        }
        .to_string()
    };
    for (category, subject, expected) in [
        (Invalid, Subject::Field("model"), "invalid field `model`"),
        (Stale, Subject::Source("a.md"), "stale source `a.md`"),
        (
            Invalid,
            row("mapping.actions", 1, "taken"),
            "invalid `mapping.actions[1].taken`",
        ),
        (Invalid, Subject::Field("a\nb"), r"invalid field `a\nb`"),
        (
            Unknown,
            Subject::Predicate("two\nlines \u{1b}é\u{2028}\u{2029}"),
            r"unknown predicate `two\nlines \u{1b}é\u{2028}\u{2029}`",
        ),
        (Unknown, Subject::Declaration, "unknown declaration"),
        (Mismatched, Subject::Binding, "mismatched binding kind"),
        (Mismatched, Subject::Property, "mismatched property"),
        (Mismatched, Subject::Terminal, "mismatched terminal policy"),
        (Mismatched, Subject::Idling, "mismatched idling policy"),
        (
            Duplicate,
            Subject::AppliesTo("P"),
            "duplicate target property `P`",
        ),
        (
            Ambiguous,
            Subject::Predicate("p"),
            "ambiguous predicate `p`",
        ),
        (Unsupported, Subject::Action("a"), "unsupported action `a`"),
    ] {
        assert_eq!(bare(category, subject), expected);
    }
    let declaration_only = Diagnostic { test: None, ..full };
    assert!(declaration_only
        .to_string()
        .ends_with("`R-TAKE` (declaration `R-DONE`)"));
    let test_only = Diagnostic {
        declaration: None,
        location: None,
        ..full
    };
    assert_eq!(
        test_only.to_string(),
        "missing assumption `R-TAKE` (test `done_eventually`)"
    );
}
