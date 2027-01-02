#![cfg(feature = "xiryu")]
//! Fairness-aware extraction. The profile and the expected meanings are in `docs/xiryu.md`.
//! Statements about what xiryu accepts were checked with xiryu 0.15.0.

use tokimori::mapping::{
    ActionMapping, Assumption, AssumptionBinding, Category, Declaration, FactBinding, Idling,
    Inventory, Location, Mapping, Meaning, PredicateMapping, Property, Reviewed, Scope,
    Source as MappedSource, Subject, TestBinding,
};
use tokimori::xiryu::{
    extract_inventory, validate_bindings, Binding, BindingError, ExtractError, Source,
};
use tokimori::TerminalSemantics;

#[path = "support/mapping.rs"]
mod support;

use support::{assert_shared_controls, rows, standalone};

/// The scheduler of `support::standalone`, with its strongly fair action.
const SCHEDULER: &str = "\
mode ltl_complete
steps 20
states ready, busy, done, lost
initial ready

transition wait: ready -> busy
transition back: busy -> ready
transition take: ready -> done
transition hold: done -> done

# The environment does not starve the worker.
#: id: A_TAKE
strong_fair take

#: id: R_DONE
inevitable state == done
";
const LINES: usize = 16;

const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::InfinitePathsOnly,
    idling: Idling::AsModeled,
};

fn source(text: &str) -> Source<'_> {
    Source {
        file: "scheduler.dsl",
        version: "v1",
        text,
    }
}

fn extract(text: &str) -> Result<Inventory<'_>, ExtractError> {
    extract_inventory(&source(text))
}

fn declaration<'a>(
    id: &'a str,
    line: usize,
    text: &'a str,
    meaning: Meaning<'a>,
) -> Declaration<'a> {
    Declaration {
        id,
        requirement_ids: vec![],
        location: Location {
            file: "scheduler.dsl",
            line,
        },
        text,
        meaning,
    }
}

fn reviewed(id: &'static str, line: usize, text: &'static str) -> Reviewed<'static> {
    Reviewed {
        id,
        location: Location {
            file: "scheduler.dsl",
            line,
        },
        text,
    }
}

/// Written from the specification by hand, without calling the adapter.
fn scheduler_mapping() -> Mapping<'static> {
    let fact = |id, line, text, correspondence| FactBinding {
        declaration: reviewed(id, line, text),
        correspondence,
    };
    Mapping {
        model: "Scheduler",
        sources: vec![MappedSource {
            file: "scheduler.dsl",
            revision: "v1",
        }],
        predicates: vec![PredicateMapping {
            predicate: "done",
            atom: "State::Done",
            observation: "the worker's current state",
        }],
        actions: vec![ActionMapping {
            action: "take",
            rust: "Action::Take",
            enabled: "a Take successor at Ready",
            taken: "the Take step to Done",
        }],
        tests: vec![TestBinding {
            declaration: reviewed("R_DONE", 16, "inevitable state == done"),
            requirement_ids: vec!["REQ-PROGRESS"],
            test: "worker_finishes",
            property: Property::Eventually("done"),
            formula: "F Done",
            scope: SCOPE,
            assumptions: vec!["A_TAKE"],
        }],
        assumptions: vec![AssumptionBinding {
            declaration: reviewed("A_TAKE", 13, "strong_fair take"),
            assumption: Assumption::Strong("take"),
        }],
        facts: vec![
            fact("initial", 4, "initial ready", "initial returns Ready"),
            fact("wait", 6, "transition wait: ready -> busy", "Wait at Ready"),
            fact("back", 7, "transition back: busy -> ready", "Back at Busy"),
            fact("take", 8, "transition take: ready -> done", "Take at Ready"),
            fact("hold", 9, "transition hold: done -> done", "Hold at Done"),
        ],
    }
}

#[test]
fn lists_every_declaration_in_source_order() {
    let transition = || Meaning::Fact { role: "transition" };
    let expected = Inventory {
        sources: vec![MappedSource {
            file: "scheduler.dsl",
            revision: "v1",
        }],
        declarations: vec![
            declaration(
                "initial",
                4,
                "initial ready",
                Meaning::Fact { role: "initial" },
            ),
            declaration("wait", 6, "transition wait: ready -> busy", transition()),
            declaration("back", 7, "transition back: busy -> ready", transition()),
            declaration("take", 8, "transition take: ready -> done", transition()),
            declaration("hold", 9, "transition hold: done -> done", transition()),
            declaration(
                "A_TAKE",
                13,
                "strong_fair take",
                Meaning::Assumption {
                    assumption: Assumption::Strong("take"),
                    applies_to: vec!["R_DONE"],
                },
            ),
            declaration(
                "R_DONE",
                16,
                "inevitable state == done",
                Meaning::Property {
                    property: Property::Eventually("done"),
                    scope: SCOPE,
                },
            ),
        ],
    };
    assert_eq!(extract(SCHEDULER), Ok(expected.clone()));
    assert_eq!(
        extract(&SCHEDULER.replace('\n', "\r\n")),
        Ok(expected),
        "CRLF is not part of the text"
    );
}

#[test]
fn every_fairness_declaration_applies_to_every_property() {
    // xiryu applies a fairness line to all properties of the file, before or after it.
    let text = SCHEDULER.replace(
        "#: id: R_DONE\n",
        "#: id: R_ANSWER\nleads_to state == busy -> state == done\n\
         #: id: A_HOLD\nweak_fair hold\n#: id: R_DONE\n",
    ) + "#: id: A_DONE\nfair state == done\n";
    let inventory = extract(&text).unwrap();
    let meanings: Vec<_> = inventory.declarations[5..]
        .iter()
        .map(|d| (d.id, d.location.line, d.meaning.clone()))
        .collect();
    let assumption = |assumption| Meaning::Assumption {
        assumption,
        applies_to: vec!["R_ANSWER", "R_DONE"],
    };
    let property = |property| Meaning::Property {
        property,
        scope: SCOPE,
    };
    assert_eq!(
        meanings,
        [
            ("A_TAKE", 13, assumption(Assumption::Strong("take"))),
            (
                "R_ANSWER",
                16,
                property(Property::Response {
                    trigger: "busy",
                    response: "done"
                })
            ),
            ("A_HOLD", 18, assumption(Assumption::Weak("hold"))),
            ("R_DONE", 20, property(Property::Eventually("done"))),
            ("A_DONE", 22, assumption(Assumption::Justice("done"))),
        ]
    );
}

#[test]
fn names_ignore_spacing_and_texts_keep_it() {
    let text = SCHEDULER
        .replace(
            "states ready, busy, done, lost",
            "  states\tready,busy ,\tdone,lost ",
        )
        .replace("transition take: ready", "\ttransition  take:\tready")
        .replace("strong_fair take", "  strong_fair\ttake  ")
        .replace("inevitable state == done", "inevitable  state\t==   done\t");
    let inventory = extract(&text).unwrap();
    let rows: Vec<_> = inventory.declarations[3..]
        .iter()
        .map(|d| (d.id, d.text))
        .collect();
    assert_eq!(
        rows,
        [
            ("take", "\ttransition  take:\tready -> done"),
            ("hold", "transition hold: done -> done"),
            ("A_TAKE", "  strong_fair\ttake  "),
            ("R_DONE", "inevitable  state\t==   done\t"),
        ]
    );
    let canonical = extract(SCHEDULER).unwrap();
    for (spaced, plain) in inventory.declarations.iter().zip(canonical.declarations) {
        assert_eq!(spaced.meaning, plain.meaning);
    }
}

#[test]
fn names_may_be_used_before_they_are_declared() {
    // xiryu accepts `strong_fair take` and a property above the transitions and states.
    let text = "#: id: A_TAKE\nstrong_fair take\n#: id: R_DONE\ninevitable state == done\n\
                transition take: ready -> done\ninitial ready\nstates ready, done\nsteps 4\n\
                mode ltl_complete\n";
    let ids: Vec<_> = extract(text)
        .unwrap()
        .declarations
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, ["A_TAKE", "R_DONE", "take", "initial"]);
}

#[test]
fn a_specification_without_fairness_has_no_assumptions() {
    let text = SCHEDULER.replace("#: id: A_TAKE\nstrong_fair take\n", "");
    let inventory = extract(&text).unwrap();
    assert!(!inventory
        .declarations
        .iter()
        .any(|d| matches!(d.meaning, Meaning::Assumption { .. })));
    assert_eq!(inventory.declarations.len(), 6);
}

#[test]
fn unsupported_properties_and_assumptions_stay_visible() {
    for (line, is_property) in [
        // xiryu accepts these. The first is justice for an action, which Tokimori lacks.
        ("fair take", false),
        ("fair state != busy", false),
        ("weak_fair state == ready -> state == done", false),
        ("strong_fair state == ready -> state == done", false),
        ("strong_fair take # a trailing comment", false),
        ("eventually state == done", true),
        ("always_eventually state == ready -> state == done", true),
        ("inevitable state != ready", true),
        ("inevitable state==done", true),
        ("leads_to state == ready -> state != ready", true),
        // xiryu accepts safety properties only in other modes.
        ("never state == lost", true),
        ("invariant state != lost", true),
        ("forbid state == lost", true),
        // xiryu rejects these.
        ("fair", false),
        ("strong_fair", false),
        ("strong_fair take, wait", false),
        ("leads_to state == ready ->", true),
        ("inevitable state == 1done", true),
        ("leads_to state == 1ready -> state == done", true),
        ("leads_to state == ready -> state == 1done", true),
        ("fair state == 1done", false),
    ] {
        let text = format!("{SCHEDULER}#: id: EXTRA\n{line}\n");
        let inventory = extract(&text).unwrap_or_else(|error| panic!("{line}: {error:?}"));
        assert_eq!(inventory.declarations.len(), 8, "{line}");
        let extra = &inventory.declarations[7];
        assert_eq!(
            (extra.id, extra.location.line, extra.text),
            ("EXTRA", LINES + 2, line)
        );
        assert!(
            matches!(extra.meaning, Meaning::Unsupported { reason } if !reason.trim().is_empty()),
            "{line}: {:?}",
            extra.meaning
        );
        // Fairness also covers a property that has no supported meaning.
        let targets = if is_property {
            vec!["R_DONE", "EXTRA"]
        } else {
            vec!["R_DONE"]
        };
        assert_eq!(
            inventory.declarations[5].meaning,
            Meaning::Assumption {
                assumption: Assumption::Strong("take"),
                applies_to: targets
            },
            "{line}"
        );
        assert_eq!(
            rows(&inventory, &scheduler_mapping()),
            [(
                Category::Unsupported,
                Subject::Declaration,
                Some("EXTRA"),
                None
            )],
            "{line}"
        );

        let unannotated = format!("{SCHEDULER}{line}\n");
        assert_eq!(
            extract(&unannotated),
            Err(ExtractError::MissingDeclarationId { line: LINES + 1 }),
            "{line}"
        );
    }
}

#[test]
fn an_unsupported_property_alone_is_not_an_absent_property() {
    let text = SCHEDULER.replace("inevitable state == done", "eventually state == done");
    let inventory = extract(&text).unwrap();
    assert!(matches!(
        inventory.declarations[6].meaning,
        Meaning::Unsupported { .. }
    ));
}

#[test]
fn any_other_line_is_a_located_error() {
    for line in [
        "assume state != busy",
        "rule state != busy",
        "init state == ready",
        "flags ready_flag",
        "var ready_flag",
        "int count 0..3",
        "include other.dsl",
        "transition skip: ready -> done when state == ready",
        "transition skip: * -> done",
        "transition skip: ready, busy -> done",
        "transition skip:ready->done",
        "transition skip: ready -> done set ok",
        "default_fairness weak",
        "Strong_fair take",
        "strong_fair\u{a0}take",
        "fairness take",
        "inevitable: state == done",
        "  take",
        // Each header occurs once.
        "mode ltl_complete",
        "steps 20",
        "states ready, busy",
        "initial ready",
    ] {
        let text = format!("{SCHEDULER}{line}\n");
        assert_eq!(
            extract(&text),
            Err(ExtractError::UnsupportedLine { line: LINES + 1 }),
            "{line}"
        );
        // An annotation does not turn a model change into a declaration.
        let annotated = format!("{SCHEDULER}#: id: EXTRA\n{line}\n");
        assert!(
            matches!(
                extract(&annotated),
                Err(ExtractError::UnsupportedLine { line }) if line > LINES
            ),
            "{line}"
        );
    }
}

#[test]
fn the_initial_state_is_one_name() {
    let text = SCHEDULER.replace("initial ready\n", "initial 1ready\n");
    assert_ne!(text, SCHEDULER);
    let line = 1 + text
        .lines()
        .position(|line| line.starts_with("initial"))
        .unwrap();
    assert_eq!(extract(&text), Err(ExtractError::UnsupportedLine { line }));
}

#[test]
fn a_state_is_listed_once() {
    let text = SCHEDULER.replace("states ready, busy,", "states ready, busy, ready,");
    assert_ne!(text, SCHEDULER);
    let line = 1 + text
        .lines()
        .position(|line| line.starts_with("states"))
        .unwrap();
    assert_eq!(extract(&text), Err(ExtractError::UnsupportedLine { line }));
}

#[test]
fn hidden_line_breaks_are_errors_even_in_comments() {
    // xiryu rejects these characters. A viewer may show a directive that a comment hides.
    for separator in [
        '\r', '\u{b}', '\u{c}', '\0', '\u{1c}', '\u{85}', '\u{2028}', '\u{2029}',
    ] {
        let text = format!("{SCHEDULER}# note{separator}fair state == lost\n");
        assert_eq!(
            extract(&text),
            Err(ExtractError::UnsupportedLine { line: LINES + 1 }),
            "{separator:?}"
        );
    }
}

#[test]
fn headers_follow_the_delivery_profile() {
    for (header, directive, malformed) in [
        ("mode ltl_complete", "mode", "mode ltl"),
        ("steps 20", "steps", "steps many"),
        ("states ready, busy, done, lost", "states", "states ready"),
        ("initial ready", "initial", "initial ready, busy"),
    ] {
        let line = SCHEDULER.lines().position(|l| l == header).unwrap() + 1;
        assert_eq!(
            extract(&SCHEDULER.replace(header, "")),
            Err(ExtractError::MissingDirective { directive })
        );
        assert_eq!(
            extract(&SCHEDULER.replace(header, malformed)),
            Err(ExtractError::UnsupportedLine { line })
        );
    }
    let without_property = SCHEDULER.split_once("#: id: R_DONE").unwrap().0;
    assert_eq!(extract(without_property), Err(ExtractError::NoProperties));
    for (file, version, field) in [(" ", "v1", "file"), ("scheduler.dsl", "\t", "version")] {
        assert_eq!(
            extract_inventory(&Source {
                file,
                version,
                text: SCHEDULER
            }),
            Err(ExtractError::EmptySourceField { field })
        );
    }
}

#[test]
fn annotations_identify_one_adjacent_declaration() {
    let unsupported = |line| Err(ExtractError::UnsupportedLine { line });
    for (from, to, expected) in [
        (
            "#: id: A_TAKE\n",
            "",
            Err(ExtractError::MissingDeclarationId { line: 12 }),
        ),
        (
            "#: id: R_DONE\n",
            "",
            Err(ExtractError::MissingDeclarationId { line: 15 }),
        ),
        ("#: id: A_TAKE\n", "#: id: A_TAKE\n\n", unsupported(12)),
        ("#: id: A_TAKE\n", "#: id: A_TAKE\n# x\n", unsupported(12)),
        (
            "#: id: A_TAKE\n",
            "#: id: OTHER\n#: id: A_TAKE\n",
            unsupported(12),
        ),
        ("#: id: A_TAKE\n", "#: id: A-TAKE\n", unsupported(12)),
        ("#: id: A_TAKE\n", "#: id:\n", unsupported(12)),
        // The source's other annotations have no place in the inventory, so they are refused.
        ("#: id: A_TAKE\n", "#: ref: REQ_TAKE\n", unsupported(12)),
        // xiryu does not allow IDs here. A transition is identified by its name.
        (
            "initial ready",
            "#: id: START\ninitial ready",
            unsupported(4),
        ),
        (
            "transition wait",
            "#: id: WAIT\ntransition wait",
            unsupported(6),
        ),
    ] {
        assert_eq!(extract(&SCHEDULER.replace(from, to)), expected, "{to}");
    }
    assert_eq!(
        extract(&format!("{SCHEDULER}#: id: LAST\n")),
        unsupported(LINES + 1)
    );
}

#[test]
fn declarations_share_one_set_of_ids() {
    for (from, to, line, first_line) in [
        ("#: id: R_DONE", "#: id: A_TAKE", 16, 13),
        ("#: id: A_TAKE", "#: id: take", 13, 8),
        ("#: id: R_DONE", "#: id: initial", 16, 4),
        ("transition hold", "transition take", 9, 8),
        // xiryu accepts this name.
        ("transition hold", "transition initial", 9, 4),
    ] {
        assert_eq!(
            extract(&SCHEDULER.replace(from, to)),
            Err(ExtractError::DuplicateDeclarationId { line, first_line }),
            "{to}"
        );
    }
    // The same assumption may be declared twice. Both declarations need a binding.
    let repeated = format!("{SCHEDULER}#: id: A_AGAIN\nstrong_fair take\n");
    assert_eq!(extract(&repeated).unwrap().declarations.len(), 8);
}

#[test]
fn names_must_be_declared() {
    for (from, to, line) in [
        ("initial ready", "initial redy", 4),
        ("wait: ready", "wait: redy", 6),
        ("-> ready", "-> redy", 7),
        ("inevitable state == done", "inevitable state == take", 16),
        (
            "inevitable state == done",
            "leads_to state == redy -> state == done",
            16,
        ),
        (
            "inevitable state == done",
            "leads_to state == ready -> state == dune",
            16,
        ),
        ("strong_fair take", "fair state == dune", 13),
    ] {
        assert_eq!(
            extract(&SCHEDULER.replace(from, to)),
            Err(ExtractError::UndeclaredState { line }),
            "{to}"
        );
    }
    for fairness in ["strong_fair tale", "weak_fair done"] {
        assert_eq!(
            extract(&SCHEDULER.replace("strong_fair take", fairness)),
            Err(ExtractError::UndeclaredTransition { line: 13 })
        );
    }
}

#[test]
fn the_delivery_profile_still_rejects_fairness() {
    let property = "#: id: R_DONE\ninevitable state == done\n";
    let binding = |line| Binding {
        requirement_id: "REQ-PROGRESS",
        declaration_id: "R_DONE",
        line,
        declaration: "inevitable state == done",
        test_name: "worker_finishes",
        rust_formula: "F Done",
        observations: "the worker's current state",
    };
    let plain = SCHEDULER.replace("#: id: A_TAKE\nstrong_fair take\n", "");
    assert_eq!(validate_bindings(&source(&plain), &[binding(14)]), Ok(()));
    for fairness in ["strong_fair take", "weak_fair take", "fair state == done"] {
        let bare = plain.replace(property, &format!("{fairness}\n{property}"));
        assert_eq!(
            validate_bindings(&source(&bare), &[binding(15)]),
            Err(BindingError::UnsupportedLine { line: 13 }),
            "{fairness}"
        );
        // The annotation that extraction requires does not admit it either.
        let annotated = SCHEDULER.replace("strong_fair take", fairness);
        assert!(extract(&annotated).is_ok(), "{fairness}");
        assert_eq!(
            validate_bindings(&source(&annotated), &[binding(16)]),
            Err(BindingError::UnsupportedLine { line: 13 }),
            "{fairness}"
        );
    }
}

#[test]
fn a_reviewed_mapping_passes_the_shared_controls() {
    assert_shared_controls(&extract(SCHEDULER).unwrap(), &scheduler_mapping());
}

#[test]
fn a_changed_specification_invalidates_its_review() {
    use Category::{Mismatched, Missing, Stale, Unknown};
    let take = Some("A_TAKE");
    let done = (Some("R_DONE"), Some("worker_finishes"));
    for (from, to, expected) in [
        // The text of `strong_fair take` is unchanged, but the action is enabled elsewhere.
        (
            "transition take: ready -> done",
            "transition take: busy -> done",
            vec![(Stale, Subject::Declaration, Some("take"), None)],
        ),
        (
            "initial ready",
            "initial busy",
            vec![(Stale, Subject::Declaration, Some("initial"), None)],
        ),
        (
            "strong_fair take",
            "weak_fair take",
            vec![
                (Stale, Subject::Declaration, take, None),
                (Mismatched, Subject::Assumption("A_TAKE"), take, None),
            ],
        ),
        // The lines keep their numbers, so only the lost assumption is reported.
        (
            "#: id: A_TAKE\nstrong_fair take\n",
            "\n\n",
            vec![
                (Unknown, Subject::Assumption("A_TAKE"), done.0, done.1),
                (Unknown, Subject::Declaration, take, None),
                (Unknown, Subject::Action("take"), None, None),
            ],
        ),
    ] {
        let text = SCHEDULER.replace(from, to);
        let inventory = extract(&text).unwrap();
        assert_eq!(rows(&inventory, &scheduler_mapping()), expected, "{to}");
    }

    // A new assumption needs a binding, and every test must supply it.
    let extended = format!("{SCHEDULER}#: id: A_DONE\nfair state == done\n");
    assert_eq!(
        rows(&extract(&extended).unwrap(), &scheduler_mapping()),
        [
            (Missing, Subject::Assumption("A_DONE"), done.0, done.1),
            (Missing, Subject::Declaration, Some("A_DONE"), None),
        ]
    );
}

/// The names used in the xiryu source for the names in the standalone requirement list.
fn renamed(name: &str) -> &str {
    match name {
        "R-START" => "initial",
        "R-TAKE" => "A_TAKE",
        "R-DONE" => "R_DONE",
        "R-LOST" => "R_LOST",
        "finished" => "done",
        "take" => "take",
        other => panic!("no xiryu name for {other}"),
    }
}

/// The facts that do not depend on the source language, under the names of the xiryu source.
fn common<'a>(declaration: &Declaration<'a>) -> (&'a str, Meaning<'a>) {
    let meaning = match &declaration.meaning {
        Meaning::Property {
            property: Property::Eventually(goal),
            scope,
        } => Meaning::Property {
            property: Property::Eventually(renamed(goal)),
            scope: *scope,
        },
        Meaning::Assumption {
            assumption: Assumption::Strong(action),
            applies_to,
        } => Meaning::Assumption {
            assumption: Assumption::Strong(renamed(action)),
            applies_to: applies_to.iter().map(|id| renamed(id)).collect(),
        },
        fact @ Meaning::Fact { .. } => fact.clone(),
        other => panic!("not expressible in xiryu's ltl_complete mode: {other:?}"),
    };
    (renamed(declaration.id), meaning)
}

#[test]
fn the_xiryu_scheduler_has_the_facts_of_the_standalone_fixture() {
    // `R-LOST` is a safety property. xiryu 0.15.0 rejects `never` in `ltl_complete`, and no other
    // property in the profile states it. The next test covers it.
    let (mut by_hand, mut by_hand_mapping) = standalone();
    by_hand.declarations.retain(|d| d.id != "R-LOST");
    by_hand_mapping
        .tests
        .retain(|t| t.declaration.id != "R-LOST");
    by_hand_mapping.predicates.retain(|p| p.predicate != "lost");

    let extracted = extract(SCHEDULER).unwrap();
    // The requirement list does not state the edges of the machine. xiryu's source does.
    let (edges, shared): (Vec<_>, Vec<_>) = extracted
        .declarations
        .iter()
        .partition(|d| d.meaning == Meaning::Fact { role: "transition" });
    assert_eq!(
        edges.iter().map(|d| d.id).collect::<Vec<_>>(),
        ["wait", "back", "take", "hold"]
    );
    assert_eq!(
        shared
            .iter()
            .map(|d| (d.id, d.meaning.clone()))
            .collect::<Vec<_>>(),
        by_hand.declarations.iter().map(common).collect::<Vec<_>>()
    );

    // Each inventory keeps its own provenance.
    assert_ne!(extracted.sources, by_hand.sources);
    for (ours, theirs) in shared.iter().zip(&by_hand.declarations) {
        assert_ne!(ours.id, theirs.id);
        assert_ne!(ours.text, theirs.text);
        assert_ne!(ours.location.file, theirs.location.file);
        assert_eq!(
            SCHEDULER.lines().nth(ours.location.line - 1),
            Some(ours.text)
        );
    }

    // The same edits lead to the same diagnostics, each with its own IDs.
    assert_shared_controls(&by_hand, &by_hand_mapping);
    assert_shared_controls(&extracted, &scheduler_mapping());
}

#[test]
fn the_safety_property_of_the_standalone_fixture_cannot_disappear() {
    let (by_hand, by_hand_mapping) = standalone();
    assert_eq!(rows(&by_hand, &by_hand_mapping), []);

    let text = format!("{SCHEDULER}#: id: R_LOST\nnever state == lost\n");
    let inventory = extract(&text).unwrap();
    let ids: Vec<_> = inventory
        .declarations
        .iter()
        .filter(|d| d.meaning != Meaning::Fact { role: "transition" })
        .map(|d| d.id)
        .collect();
    assert_eq!(
        ids,
        by_hand
            .declarations
            .iter()
            .map(|d| renamed(d.id))
            .collect::<Vec<_>>()
    );

    // The same binding that satisfies the standalone fixture does not hide the lost meaning.
    let unsupported = [(
        Category::Unsupported,
        Subject::Declaration,
        Some("R_LOST"),
        None,
    )];
    let mut mapping = scheduler_mapping();
    assert_eq!(rows(&inventory, &mapping), unsupported);
    mapping.tests.push(TestBinding {
        declaration: reviewed("R_LOST", LINES + 2, "never state == lost"),
        requirement_ids: vec!["REQ-SAFETY"],
        test: "worker_is_never_lost",
        property: Property::Never("lost"),
        formula: "G !Lost",
        scope: SCOPE,
        assumptions: vec!["A_TAKE"],
    });
    mapping.predicates.push(PredicateMapping {
        predicate: "lost",
        atom: "State::Lost",
        observation: "the worker's current state",
    });
    assert_eq!(rows(&inventory, &mapping), unsupported);
}
