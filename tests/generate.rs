//! Conformance tests for `docs/generate.md`. Each expectation names the rule it comes from.
//!
//! `tests/generated/` runs the generated tests, and `tools/check_generate.py` runs them against
//! faulty models.
#![cfg(feature = "generate")]

use tokimori::generate::{Diagnostic::*, *};
use tokimori::mapping::{
    self, validate, Assumption, Category, Inventory, Mapping, Meaning, Property, Subject,
};
use tokimori::{Limits, TerminalSemantics};

#[path = "support/generate.rs"]
mod support;

use support::mapping::assert_shared_controls;
use support::{hostile, outbox, worker, Input};

const WORKER: &str = include_str!("generated/worker_spec.rs");
const OUTBOX: &str = include_str!("generated/outbox_spec.rs");
/// The attribute before each generated test.
const TEST: &str = "\n#[::core::prelude::v1::test]\n";

fn text((inventory, mapping, config): &Input) -> String {
    generate(inventory, mapping, config).expect("valid inputs")
}

/// The same generator reads an inventory that an adapter extracted.
#[cfg(feature = "xiryu")]
#[test]
fn a_xiryu_inventory_reproduces_its_checked_in_file() {
    let input = support::xiryu();
    assert_shared_controls(&input.0, &input.1);
    assert_eq!(text(&input), include_str!("generated/xiryu_spec.rs"));
}

/// Edits the outbox inputs and returns the diagnostics.
fn rejected(
    edit: impl FnOnce(&mut Inventory<'static>, &mut Mapping<'static>, &mut Config<'static>),
) -> Vec<Diagnostic<'static>> {
    let (mut inventory, mut mapping, mut config) = outbox();
    edit(&mut inventory, &mut mapping, &mut config);
    generate(&inventory, &mapping, &config).unwrap_err()
}

#[test]
fn identical_inputs_reproduce_the_checked_in_files() {
    assert_eq!(text(&worker()), WORKER);
    assert_eq!(text(&outbox()), OUTBOX);
}

#[test]
fn the_inputs_satisfy_the_shared_mapping_controls() {
    for (inventory, mapping, _) in [worker(), outbox()] {
        assert_shared_controls(&inventory, &mapping);
    }
}

#[test]
fn the_order_of_reviewed_rows_has_no_effect() {
    let (inventory, mut mapping, mut config) = outbox();
    mapping.sources.reverse();
    mapping.predicates.reverse();
    mapping.actions.reverse();
    mapping.tests.reverse();
    mapping.assumptions.reverse();
    for test in &mut mapping.tests {
        test.assumptions.reverse();
    }
    config.triggers.reverse();
    assert_eq!(text(&(inventory, mapping, config)), OUTBOX);
}

#[test]
fn the_inventory_decides_the_order_of_the_tests() {
    let (mut inventory, mapping, config) = worker();
    inventory.declarations.swap(2, 3);
    let generated = text(&(inventory, mapping, config));
    let position = |name: &str| generated.find(&format!("fn {name}()")).unwrap();
    assert!(position("worker_is_never_lost") < position("worker_finishes"));
}

#[test]
fn limits_and_terminal_policies_are_written_out() {
    let (mut inventory, mut mapping, mut config) = worker();
    config.limits = Limits {
        model_states: Some(1),
        automaton_states: Some(2),
        product_states: Some(3),
        product_edges: Some(4),
    };
    let Meaning::Property { scope, .. } = &mut inventory.declarations[3].meaning else {
        unreachable!()
    };
    scope.terminal = TerminalSemantics::Stutter;
    mapping.tests[1].scope.terminal = TerminalSemantics::Stutter;
    let generated = text(&(inventory, mapping, config));
    assert!(generated.contains(
        "
        model_states: Some(1),
        automaton_states: Some(2),
        product_states: Some(3),
        product_edges: Some(4),
"
    ));
    let (finishes, lost) = generated.split_once("fn worker_is_never_lost").unwrap();
    assert!(finishes.contains("terminal: ::tokimori::TerminalSemantics::InfinitePathsOnly,"));
    assert!(lost.contains("terminal: ::tokimori::TerminalSemantics::Stutter,"));
}

/// Rule G1. The mapping diagnostics come back unchanged and alone.
#[test]
fn every_mapping_diagnostic_is_returned() {
    type Edit = fn(&mut Inventory<'static>, &mut Mapping<'static>);
    let cases: [(&str, Edit); 8] = [
        ("an omitted property", |_, m| {
            m.tests.remove(0);
        }),
        ("an omitted fact", |_, m| m.facts.clear()),
        ("a changed source", |i, _| i.sources[1].revision = "r13"),
        ("a changed declaration", |i, _| {
            i.declarations[7].text = "Every message is delivered.";
        }),
        ("a missing predicate", |_, m| {
            m.predicates.remove(0);
        }),
        ("an ambiguous action", |_, m| {
            m.actions[1].rust = m.actions[0].rust;
        }),
        ("an unsupported declaration", |i, _| {
            i.declarations[9].meaning = Meaning::Unsupported { reason: "a bound" };
        }),
        ("several at once", |i, m| {
            m.tests.remove(0);
            m.facts.clear();
            i.sources[1].revision = "r13";
        }),
    ];
    for (name, edit) in cases {
        let (mut inventory, mut mapping, mut config) = outbox();
        edit(&mut inventory, &mut mapping);
        // These problems stay unreported until the mapping is valid.
        config.triggers.clear();
        config.imports.push("not an import");
        let expected = validate(&inventory, &mapping).expect_err(name);
        let expected: Vec<_> = expected.into_iter().map(Mapping).collect();
        let found = generate(&inventory, &mapping, &config).expect_err(name);
        assert_eq!(found, expected, "{name}");
    }

    // Fairness cannot apply to reachability, so the generator never has to drop it.
    let found = rejected(|i, m, _| {
        let Meaning::Assumption { applies_to, .. } = &mut i.declarations[4].meaning else {
            unreachable!()
        };
        applies_to.push("O-HALT");
        m.tests[6].assumptions.push("O-OPERATED");
    });
    assert!(found.iter().any(|diagnostic| matches!(
        diagnostic,
        Mapping(mapping::Diagnostic {
            category: Category::Mismatched,
            subject: Subject::AppliesTo("O-HALT"),
            ..
        })
    )));
}

/// Rule G2.
#[test]
fn imports_are_single_use_items() {
    for import in [
        "",
        "use ;",
        "use a::B",
        "pub use a::B;",
        "mod a;",
        "use a::B; fn c() {}",
        "use a::B; use c::D;",
        "use a::{B;",
        "use a::B, c::D;",
        "use a::B; // c",
        "use a::B;\n",
        "use a::\nB;",
        "use a::\u{202e}B;",
        "use a::tokimori_generated;",
        "use self::tokimori_generated::*;",
    ] {
        assert_eq!(
            rejected(|_, _, c| c.imports = vec![import]),
            [InvalidImport { import }],
            "{import:?}"
        );
    }
    let (inventory, mapping, mut config) = outbox();
    config.imports = vec!["use z::*;", "use a::{B, c::D as _};"];
    assert!(text(&(inventory, mapping, config))
        .contains("\n\nuse z::*;\nuse a::{B, c::D as _};\n\n// Declaration: "));

    // Without imports there is one blank line.
    let (inventory, mapping, mut config) = outbox();
    config.imports.clear();
    assert!(text(&(inventory, mapping, config)).contains("rustfmt_skip)]\n\n// Declaration: "));
}

/// Rule G3.
#[test]
fn expressions_cannot_leave_their_place() {
    for expression in [
        "a, b",
        "a; b",
        "a) + (b",
        "(a]",
        "(a",
        "a // b",
        "a /* b",
        "a */ /* b",
        "\"a",
        "\"a\\\"",
        "'\\n",
        "a\nb",
        "a\tb",
        "a\u{202e}b",
        "a\u{200b}b",
        "r\"a\"",
        "r#\"a\"#",
        "\"http://a\"",
        "tokimori_generated::LIMITS",
        "self::tokimori_generated::LIMITS.model_states",
        "format!(\"{tokimori_generated}\")",
    ] {
        assert_eq!(
            rejected(|_, m, _| m.model = expression),
            [InvalidExpression {
                expression: Expression::Model
            }],
            "{expression:?}"
        );
        assert_eq!(
            rejected(|_, m, _| m.predicates[3].atom = expression),
            [InvalidExpression {
                expression: Expression::Predicate("queued")
            }],
            "{expression:?}"
        );
        assert_eq!(
            rejected(|_, m, _| m.actions[1].rust = expression),
            [InvalidExpression {
                expression: Expression::Action("ack")
            }],
            "{expression:?}"
        );
    }
    for expression in [
        "Seen::In(Phase::Queued)",
        "Queue::<u8>::new(1, [2, 3])",
        "{ let a = 1; a }",
        "\"a; b, (c\"",
        "\"a\\\"(\"",
        "b\"(\"",
        "'('",
        "'\"'",
        "'\\''",
        "'\\u{28}'",
        "Tag::<'static>(a)",
        "\"配達\"",
        "a + b",
    ] {
        let (inventory, mut mapping, config) = outbox();
        mapping.predicates[3].atom = expression;
        let generated = text(&(inventory, mapping, config));
        assert!(
            generated.contains(&format!(
                "        // Trigger\n        tokimori_generated::mapped(|| {expression}),\n"
            )),
            "{expression:?}"
        );
    }
}

/// A mapped expression sees no local name and no generated item, and a `return` in it can only give
/// its own value. The script compiles such expressions.
#[test]
fn mapped_expressions_are_isolated() {
    let (inventory, mut mapping, config) = outbox();
    mapping.model = "MAPPED { model }";
    for row in &mut mapping.predicates {
        row.atom = "MAPPED(trigger, property)";
    }
    (mapping.actions[0].rust, mapping.actions[1].rust) = ("MAPPED(0)", "MAPPED(1)");
    let generated = text(&(inventory, mapping, config));
    let (head, tests) = generated.split_once(TEST).unwrap();
    let (tests, module) = tests.split_once("\nmod tokimori_generated {").unwrap();
    let mut count = 0;
    for test in tests.split(TEST) {
        let (_, body) = test.split_once("() {\n").unwrap();
        let (body, _) = body.split_once("\n}\n").unwrap();
        // The first statement binds them all at once. Nothing is bound before or within it.
        let (first, rest) = body.split_once("\n    );\n").expect("one first statement");
        let bound = first.strip_prefix("    let (model, ").expect(first);
        let (_, values) = bound.split_once(") = (\n").expect(first);
        assert!(!values.contains("let "), "{first}");
        assert!(!rest.contains("MAPPED"), "{rest}");
        // Each one is alone in its closure.
        for line in values.lines().filter(|line| line.contains("MAPPED")) {
            let (_, value) = line
                .split_once("tokimori_generated::mapped(|| ")
                .expect(line);
            let expression = value.trim_end_matches(',').trim_end_matches(')');
            assert!(
                [
                    "MAPPED { model }",
                    "MAPPED(trigger, property",
                    "MAPPED(0",
                    "MAPPED(1"
                ]
                .contains(&expression),
                "{line}"
            );
        }
        count += 1;
    }
    assert_eq!(count, 7);

    // Next to the imports there are only the tests and the module. G3 and G5 keep their names out of
    // the expressions, so a glob import provides every other name.
    let items = |text: &str| -> Vec<String> {
        let code = |line: &&str| !line.starts_with([' ', '/', '#', '}']) && !line.is_empty();
        text.lines().filter(code).map(str::to_string).collect()
    };
    assert_eq!(
        items(head),
        ["use crate::outbox::{Action, Outbox, Phase, Seen};"]
    );
    for item in items(tests) {
        assert!(item.starts_with("fn ") && item.ends_with("() {"), "{item}");
    }
    assert_eq!(items(module), [""; 0]);
}

/// Each assumption has its own comment, with the action it constrains.
#[test]
fn an_action_is_shown_for_each_assumption_that_uses_it() {
    let (mut inventory, mut mapping, config) = outbox();
    let mut declaration = inventory.declarations[5].clone();
    declaration.id = "O-RESEND";
    declaration.location.line = 7;
    declaration.meaning = Meaning::Assumption {
        assumption: Assumption::Strong("send"),
        applies_to: vec!["O-DELIVERY"],
    };
    let mut binding = mapping.assumptions[1];
    binding.declaration.id = declaration.id;
    binding.declaration.location = declaration.location;
    binding.assumption = Assumption::Strong("send");
    inventory.declarations.insert(6, declaration);
    mapping.assumptions.push(binding);
    mapping.tests[3].assumptions.push("O-RESEND");
    let generated = text(&(inventory, mapping, config));
    let action = "// Action \"send\": Action::Send, enabled by \"a Send successor at Queued\", \
                  taken by \"the Send step to Sending\"\n";
    assert!(generated.contains(&format!(
        "// Assumption \"O-SEND\": weak \"send\"\n{action}\
         // Assumption \"O-RESEND\": strong \"send\"\n{action}// Assumption \"O-ACK\""
    )));
}

/// Rule G4.
#[test]
fn free_form_formulas_have_no_check() {
    let formula = Property::Formula {
        text: "settled U halted",
        predicates: vec!["settled", "halted"],
    };
    assert_eq!(
        rejected(|i, m, _| {
            let Meaning::Property { property, .. } = &mut i.declarations[8].meaning else {
                unreachable!()
            };
            *property = formula.clone();
            m.tests[4].property = formula;
        }),
        [UnsupportedFormula {
            declaration: "O-SETTLES"
        }]
    );
}

/// Rule G5.
#[test]
fn test_names_are_unique_plain_identifiers() {
    for test in [
        "1st",
        "a-b",
        "a b",
        " a",
        "a::b",
        "r#match",
        "match",
        "Self",
        "async",
        "gen",
        "yield",
        "_",
        "配達",
        "a() {}\nfn b",
    ] {
        assert_eq!(
            rejected(|_, m, _| m.tests[1].test = test),
            [InvalidTestName {
                declaration: "P-ONCE",
                test
            }],
            "{test:?}"
        );
    }
    for test in [
        "_a",
        "union",
        "a1",
        "A_b",
        "model",
        "None",
        "TOKIMORI_LIMITS",
        "tokimori_generated",
    ] {
        let (inventory, mut mapping, config) = outbox();
        mapping.tests[1].test = test;
        let generated = text(&(inventory, mapping, config));
        assert!(generated.contains(&format!("{TEST}fn {test}() {{\n")));
    }

    // A test hides an item of the same name from a glob import. This holds for each position and
    // for a name captured by a format string.
    for expression in [
        "messages_are_never_duplicated",
        "a::messages_are_never_duplicated(1)",
        "r#messages_are_never_duplicated",
        "format!(\"{messages_are_never_duplicated}\")",
    ] {
        let hidden = [InvalidTestName {
            declaration: "P-ONCE",
            test: "messages_are_never_duplicated",
        }];
        assert_eq!(rejected(|_, m, _| m.model = expression), hidden);
        for index in 0..8 {
            assert_eq!(
                rejected(|_, m, _| m.predicates[index].atom = expression),
                hidden
            );
        }
        for index in 0..2 {
            assert_eq!(
                rejected(|_, m, _| m.actions[index].rust = expression),
                hidden
            );
        }
    }
    // An import can give the test another name, which an expression could then use.
    for import in [
        "use self::messages_are_never_duplicated as limit;",
        "use self::{a, messages_are_never_duplicated as limit};",
        "use crate::outbox_spec::r#messages_are_never_duplicated as limit;",
        "use a::messages_are_never_duplicated;",
    ] {
        let hidden = [InvalidTestName {
            declaration: "P-ONCE",
            test: "messages_are_never_duplicated",
        }];
        assert_eq!(rejected(|_, _, c| c.imports.push(import)), hidden);
    }
    let (inventory, mapping, mut config) = outbox();
    config
        .imports
        .push("use a::messages_are_never_duplicated2 as limit;");
    text(&(inventory, mapping, config));
    for expression in [
        "messages_are_never_duplicated2",
        "xmessages_are_never_duplicated",
        "messages_are_never",
        "配messages_are_never_duplicated",
    ] {
        let (inventory, mut mapping, config) = outbox();
        mapping.model = expression;
        text(&(inventory, mapping, config));
    }

    // Rust reads the Kelvin sign as `K`, so `\u{212a}` names the test.
    let kelvin = [InvalidTestName {
        declaration: "P-ONCE",
        test: "K",
    }];
    for (expression, import) in [
        ("\u{212a}", "use z::*;"),
        ("Outbox", "use self::\u{212a} as limit;"),
    ] {
        let found = rejected(|_, m, c| {
            m.tests[1].test = "K";
            m.model = expression;
            c.imports.push(import);
        });
        assert_eq!(found, kelvin);
    }

    // The later declaration in the inventory is the duplicate, wherever its row is.
    let duplicate = |reverse: bool| {
        rejected(|_, m, _| {
            m.tests[3].test = m.tests[1].test;
            if reverse {
                m.tests.reverse();
            }
        })
    };
    for reverse in [false, true] {
        assert_eq!(
            duplicate(reverse),
            [DuplicateTestName {
                declaration: "O-DELIVERY",
                test: "messages_are_never_duplicated"
            }]
        );
    }
}

/// Rule G6.
#[test]
fn each_response_has_one_expected_trigger() {
    let (retract, delivery) = ("P-RETRACT", "O-DELIVERY");
    assert_eq!(
        rejected(|_, _, c| c.triggers.retain(|row| row.declaration != delivery)),
        [MissingTrigger {
            declaration: delivery
        }]
    );
    // A repeated row is rejected even if it agrees.
    assert_eq!(
        rejected(|_, _, c| c.triggers.push(c.triggers[1])),
        [DuplicateTrigger {
            declaration: retract
        }]
    );
    // An unknown ID, a property without a trigger and a declaration of another kind.
    for declaration in ["", "O-GONE", "O-HALT", "O-START"] {
        assert_eq!(
            rejected(|_, _, c| c.triggers.push(ExpectedTrigger {
                declaration,
                trigger: Trigger::Unreachable
            })),
            [UnknownTrigger { declaration }]
        );
    }

    // The expectation reaches the generated test.
    for (trigger, name) in [
        (Trigger::Unreachable, "Unreachable"),
        (
            Trigger::ReachableWithoutFairContinuation,
            "ReachableWithoutFairContinuation",
        ),
        (
            Trigger::ReachableOnFairExecution,
            "ReachableOnFairExecution",
        ),
    ] {
        let (inventory, mapping, mut config) = outbox();
        config.triggers[0].trigger = trigger;
        let generated = text(&(inventory, mapping, config));
        let (_, test) = generated
            .split_once("fn queued_messages_are_delivered()")
            .unwrap();
        let (test, _) = test.split_once("\n}\n").unwrap();
        assert!(test.ends_with(&format!(
            "evidence.expect_trigger(&model, report.trigger, \"{name}\");"
        )));
    }
}

#[test]
fn all_problems_are_reported_in_the_documented_order() {
    let found = rejected(|_, m, c| {
        c.imports.insert(0, "use a");
        c.imports.push("use b");
        m.model = "a;";
        m.tests[6].test = "fn";
        m.tests[3].test = "_";
        m.tests[2].test = m.tests[0].test;
        m.actions[0].rust = "(";
        m.predicates[0].atom = ")";
        m.predicates[7].atom = "]";
        c.triggers.remove(0);
        c.triggers.push(c.triggers[0]);
        c.triggers.insert(
            0,
            ExpectedTrigger {
                declaration: "O-GONE",
                trigger: Trigger::Unreachable,
            },
        );
    });
    let invalid = |expression| InvalidExpression { expression };
    assert_eq!(
        found,
        [
            InvalidImport { import: "use a" },
            InvalidImport { import: "use b" },
            invalid(Expression::Model),
            DuplicateTestName {
                declaration: "P-RETRACT",
                test: "outbox_stays_within_capacity"
            },
            InvalidTestName {
                declaration: "O-DELIVERY",
                test: "_"
            },
            MissingTrigger {
                declaration: "O-DELIVERY"
            },
            InvalidTestName {
                declaration: "O-HALT",
                test: "fn"
            },
            invalid(Expression::Predicate("within capacity")),
            invalid(Expression::Predicate("running")),
            invalid(Expression::Action("send")),
            UnknownTrigger {
                declaration: "O-GONE"
            },
            DuplicateTrigger {
                declaration: "P-RETRACT"
            },
        ]
    );
}

/// Text from the specification can only appear inside one quoted, escaped string.
#[test]
fn specification_text_stays_inside_comments_and_literals() {
    const QUOTED: &str = "a\\\"; */ \\\\\\r\\n}\\nfn b() {}\\t\\u{0}\\u{7f}\\u{85}\\u{ad}\\u{61c}\
         \\u{200b}\\u{200f}\\u{2028}\\u{202e}\\u{2060}\\u{2069}\\u{206f}\\u{feff}\\u{e0001}\
         \\u{e007f} {x} 配達 é 🦀";

    let plain = text(&outbox());
    let generated = text(&hostile());

    // The same lines are code and the same lines are comments.
    assert_eq!(generated.lines().count(), plain.lines().count());
    for (line, before) in generated.lines().zip(plain.lines()) {
        assert!(!line.contains(|c: char| c.is_control()), "{line:?}");
        // The location in the evidence puts the file and the line into one literal.
        let location = format!("\"{QUOTED}:");
        let code = line
            .replace(&format!("\"{QUOTED}\""), "")
            .replace(&location, "");
        assert!(!code.contains("fn b") && !code.contains('配'), "{line:?}");
        assert_eq!(
            line.trim_start().starts_with("//"),
            before.trim_start().starts_with("//"),
            "{line:?}"
        );
    }
    // The texts, observations and facts are still there.
    assert!(generated.matches(QUOTED).count() > 50);
}

#[test]
fn status_protects_handwritten_and_edited_files() {
    use Status::*;

    let (inventory, mapping, mut config) = outbox();
    config.limits = Limits::default();
    let other = text(&(inventory, mapping, config));
    assert_ne!(other, OUTBOX);

    let with = |from: &str, to: &str| OUTBOX.replacen(from, to, 1);
    let cases = [
        ("no file", None, Missing),
        ("the same bytes", Some(OUTBOX.to_string()), Current),
        ("other inputs", Some(other), Stale),
        // The digest covers everything after its own line.
        (
            "an unknown format",
            Some(with("// Format: 1\n", "// Format: 2\n")),
            Edited,
        ),
        (
            "an added test",
            Some(format!("{OUTBOX}\nfn a() {{}}\n")),
            Edited,
        ),
        ("a removed line", Some(with("//\n", "")), Edited),
        (
            "a changed character",
            Some(with("G F Settled", "G F settled")),
            Edited,
        ),
        ("a removed digest", Some(with("// Digest: ", "// ")), Edited),
        ("only the marker", Some(format!("{MARKER}\n")), Edited),
        // A conversion to CRLF changes the marker line itself.
        (
            "other line endings",
            Some(OUTBOX.replace('\n', "\r\n")),
            Handwritten,
        ),
        ("no marker", Some(with(MARKER, "")), Handwritten),
        ("a marker below", Some(format!("\n{OUTBOX}")), Handwritten),
        (
            "a longer first line",
            Some(with(MARKER, &format!("{MARKER}s"))),
            Handwritten,
        ),
        (
            "a byte order mark",
            Some(format!("\u{feff}{OUTBOX}")),
            Handwritten,
        ),
        (
            "a handwritten test",
            Some("#[test]\nfn a() {}\n".into()),
            Handwritten,
        ),
        ("an empty file", Some(String::new()), Handwritten),
    ];
    for (name, existing, expected) in cases {
        let found = status(existing.as_deref(), OUTBOX);
        assert_eq!(found, expected, "{name}");
        assert_eq!(
            found.may_write(),
            matches!(found, Missing | Current | Stale),
            "{name}"
        );
    }
}

/// Every header byte is part of the marker, the format line of a known version or the digest line.
#[test]
fn status_notices_an_edit_to_any_header_byte() {
    let header = OUTBOX.match_indices('\n').nth(2).unwrap().0;
    for index in 0..=header {
        for replacement in ["", "~", "\n"] {
            let mut edited = OUTBOX.to_string();
            edited.replace_range(index..=index, replacement);
            if edited == OUTBOX {
                continue;
            }
            let expected = if index <= MARKER.len() {
                Status::Handwritten
            } else {
                Status::Edited
            };
            assert_eq!(
                status(Some(&edited), OUTBOX),
                expected,
                "byte {index} as {replacement:?}"
            );
        }
    }

    let with = |line: &str| OUTBOX.replacen("// Format: 1\n", &format!("{line}\n"), 1);
    for line in [
        "#![allow(non_snake_case)]",
        "fn by_hand() {}",
        "",
        "// Format:",
        "// Format: ",
        "// Format: one",
        "// Format: 1 // kept by hand",
        "// Format: 1 ",
        " // Format: 1",
        "// Format:  1",
        "// Format: 01",
        "// Format: +1",
        "// Format: -1",
        "// Format: 1.0",
        "// Format: \u{661}",
        "// Format: 1\r",
        "// Format: 0",
        "// Format: 2",
        "// Format: 10",
        "// Format: 999",
        "// Format: 123456789012345678901234567890",
        "// Format: 1\nfn by_hand() {}",
    ] {
        assert_eq!(
            status(Some(&with(line)), OUTBOX),
            Status::Edited,
            "{line:?}"
        );
    }
}

/// The published FNV-1a test vectors for the empty string and `foobar`.
#[test]
fn the_digest_is_fnv1a() {
    for (digest, body) in [("cbf29ce484222325", ""), ("85944171f73967e8", "foobar")] {
        let file = format!("{MARKER}\n// Format: 1\n// Digest: fnv1a64:{digest}\n{body}");
        assert_eq!(status(Some(&file), OUTBOX), Status::Stale, "{body:?}");
    }
}

#[test]
fn diagnostics_are_written_on_one_line() {
    let declaration = "D \"1\"";
    for (diagnostic, expected) in [
        (
            InvalidImport { import: "use a\n" },
            r#"invalid import "use a\n""#,
        ),
        (
            InvalidExpression {
                expression: Expression::Model,
            },
            "invalid Rust expression for the model",
        ),
        (
            InvalidExpression {
                expression: Expression::Predicate("a\tb"),
            },
            r#"invalid Rust expression for predicate "a\tb""#,
        ),
        (
            InvalidExpression {
                expression: Expression::Action("take"),
            },
            r#"invalid Rust expression for action "take""#,
        ),
        (
            UnsupportedFormula { declaration },
            r#"unsupported formula (declaration "D \"1\"")"#,
        ),
        (
            InvalidTestName {
                declaration,
                test: "fn",
            },
            r#"invalid test name "fn" (declaration "D \"1\"")"#,
        ),
        (
            DuplicateTestName {
                declaration,
                test: "a",
            },
            r#"duplicate test name "a" (declaration "D \"1\"")"#,
        ),
        (
            MissingTrigger { declaration },
            r#"missing expected trigger (declaration "D \"1\"")"#,
        ),
        (
            DuplicateTrigger { declaration },
            r#"duplicate expected trigger (declaration "D \"1\"")"#,
        ),
        (
            UnknownTrigger { declaration },
            r#"unknown expected trigger (declaration "D \"1\"")"#,
        ),
    ] {
        assert_eq!(diagnostic.to_string(), expected);
    }
    let found = rejected(|_, m, _| m.facts.clear());
    let [Mapping(inner)] = found[..] else {
        panic!("{found:?}")
    };
    assert_eq!(found[0].to_string(), inner.to_string());
}
