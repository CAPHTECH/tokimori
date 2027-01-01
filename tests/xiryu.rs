#![cfg(feature = "xiryu")]

use tokimori::xiryu::{
    export_trace, validate_bindings, Binding, BindingError, ExportError, MappingLocation, Source,
};
use tokimori::{Lasso, Model, Path, ReplayError, Step};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    Submit,
    DeferOnce,
    Finish,
}

use Command::{DeferOnce, Finish, Submit};

struct Graph {
    initial: usize,
    edges: &'static [(usize, Command, usize)],
}

impl Model for Graph {
    type State = usize;
    type Action = Command;
    type Atom = ();

    fn initial(&self) -> Vec<usize> {
        vec![self.initial]
    }

    fn successors(&self, state: &usize) -> Vec<(Command, usize)> {
        self.edges
            .iter()
            .filter(|(source, _, _)| source == state)
            .map(|(_, action, target)| (*action, *target))
            .collect()
    }

    fn holds(&self, _: &usize, _: &()) -> bool {
        false
    }
}

const DELIVERY: Graph = Graph {
    initial: 0,
    edges: &[
        (0, Submit, 1),
        (1, DeferOnce, 2),
        (1, Finish, 3),
        (2, Finish, 2),
    ],
};
const TERMINAL: Graph = Graph {
    initial: 3,
    edges: &[],
};

fn retry_lasso() -> Lasso<usize, Command> {
    Lasso {
        path: Path {
            states: vec![0, 1, 2, 2],
            steps: vec![
                Step::Action(Submit),
                Step::Action(DeferOnce),
                Step::Action(Finish),
            ],
        },
        loop_start: 2,
    }
}

fn terminal_lasso() -> Lasso<usize, Command> {
    Lasso {
        path: Path {
            states: vec![3, 3],
            steps: vec![Step::Stutter],
        },
        loop_start: 0,
    }
}

fn state_name(state: &usize) -> Vec<String> {
    vec![["Idle", "Pending", "Retrying", "Done"][*state].to_owned()]
}

fn transition_name(source: &usize, step: &Step<Command>, destination: &usize) -> Vec<String> {
    let name = match (source, step, destination) {
        (0, Step::Action(Submit), 1) => "submit",
        (1, Step::Action(DeferOnce), 2) => "defer_once",
        (1, Step::Action(Finish), 3) => "finish",
        (2, Step::Action(Finish), 2) => "finish_retry",
        (3, Step::Stutter, 3) => "done_loop",
        _ => return Vec::new(),
    };
    vec![name.to_owned()]
}

#[test]
fn exports_every_incoming_action_through_the_closing_edge() {
    // The retry counterexample and its expected JSON are given in docs/delivery.md.
    let actual = export_trace(&DELIVERY, &retry_lasso(), state_name, transition_name).unwrap();
    assert_eq!(
        actual,
        concat!(
            r#"{"steps":[{"state":{"state":"Idle"}},"#,
            r#"{"action":"submit","state":{"state":"Pending"}},"#,
            r#"{"action":"defer_once","state":{"state":"Retrying"}},"#,
            r#"{"action":"finish_retry","state":{"state":"Retrying"}}],"loop_start":2}"#,
        ),
    );
}

#[test]
fn replay_checks_the_final_step_and_loop_before_mappings() {
    // In the fixture only Finish is enabled at Retrying. The loop must also be nonempty and closed.
    let mut wrong_final_action = retry_lasso();
    wrong_final_action.path.steps[2] = Step::Action(DeferOnce);
    let mut open_loop = retry_lasso();
    open_loop.loop_start = 1;
    let mut empty_loop = retry_lasso();
    empty_loop.loop_start = 3;
    for (lasso, expected) in [
        (wrong_final_action, ReplayError::InvalidStep { index: 2 }),
        (open_loop, ReplayError::LoopNotClosed),
        (empty_loop, ReplayError::InvalidLoopStart { index: 3 }),
    ] {
        assert_eq!(
            export_trace(
                &DELIVERY,
                &lasso,
                |_| panic!("invalid lasso reached state mapping"),
                |_, _, _| panic!("invalid lasso reached transition mapping"),
            ),
            Err(ExportError::Replay(expected)),
        );
    }
}

#[test]
fn an_explicit_stutter_mapping_can_close_a_loop_at_index_zero() {
    // The one-state trace in docs/xiryu.md preserves both observations and the agreed action.
    let actual = export_trace(&TERMINAL, &terminal_lasso(), state_name, transition_name).unwrap();
    assert_eq!(
        actual,
        concat!(
            r#"{"steps":[{"state":{"state":"Done"}},"#,
            r#"{"action":"done_loop","state":{"state":"Done"}}],"loop_start":0}"#,
        ),
    );
}

#[test]
fn an_unmapped_stutter_has_no_implicit_transition_name() {
    assert_eq!(
        export_trace(
            &TERMINAL,
            &terminal_lasso(),
            state_name,
            |_, _, _| Vec::new()
        ),
        Err(ExportError::MissingMapping(MappingLocation::Step(0))),
    );
}

#[test]
fn mapping_errors_distinguish_missing_ambiguous_and_blank_names() {
    // State 1 is Pending only at index 1; the DeferOnce step is also at index 1.
    let state = MappingLocation::State(1);
    let step = MappingLocation::Step(1);
    for (names, state_error, step_error) in [
        (
            vec![],
            ExportError::MissingMapping(state),
            ExportError::MissingMapping(step),
        ),
        (
            vec!["same", "same"],
            ExportError::AmbiguousMapping(state),
            ExportError::AmbiguousMapping(step),
        ),
        (
            vec!["a", "b"],
            ExportError::AmbiguousMapping(state),
            ExportError::AmbiguousMapping(step),
        ),
        (
            vec![""],
            ExportError::BlankMapping(state),
            ExportError::BlankMapping(step),
        ),
        (
            vec![" \t"],
            ExportError::BlankMapping(state),
            ExportError::BlankMapping(step),
        ),
    ] {
        let invalid_names = || names.iter().map(|name| (*name).to_owned()).collect();
        let lasso = retry_lasso();
        assert_eq!(
            export_trace(
                &DELIVERY,
                &lasso,
                |state| {
                    if *state == 1 {
                        invalid_names()
                    } else {
                        state_name(state)
                    }
                },
                transition_name
            ),
            Err(state_error),
        );
        assert_eq!(
            export_trace(
                &DELIVERY,
                &lasso,
                state_name,
                |source, step, destination| {
                    if *step == Step::Action(DeferOnce) {
                        invalid_names()
                    } else {
                        transition_name(source, step, destination)
                    }
                }
            ),
            Err(step_error),
        );
    }
}

#[test]
fn names_round_trip_as_json_strings() {
    // Snapshot the compact encoding of quotes, backslashes, Unicode and control characters.
    let name = " é\"\\\n\r\t\u{8}\u{c}\0\u{1f} ";
    let actual = export_trace(
        &TERMINAL,
        &terminal_lasso(),
        |_| vec![name.to_owned()],
        |_, _, _| vec![name.to_owned()],
    )
    .unwrap();
    let expected_name = r#"" é\"\\\n\r\t\b\f\u0000\u001f ""#;
    assert_eq!(
        actual,
        format!(
            concat!(
                r#"{{"steps":[{{"state":{{"state":{0}}}}},"#,
                r#"{{"action":{0},"state":{{"state":{0}}}}}],"loop_start":0}}"#,
            ),
            expected_name,
        ),
    );
}

// Match the baseline DSL in docs/delivery.md, with a second supported property
// and a distinct declaration ID in the same logical requirement group.
const SPEC: &str = "mode ltl_complete\n\
steps 8\n\
states Idle, Pending, Retrying, Done\n\
initial Idle\n\n\
transition submit: Idle -> Pending\n\
transition defer_once: Pending -> Retrying\n\
transition finish: Pending -> Done\n\
transition finish_retry: Retrying -> Done\n\
transition done_loop: Done -> Done\n\n\
#: id: REQ_DELIVERY_01\n\
leads_to state == Pending -> state == Done\n\n\
#: id: REQ_DELIVERY_EVENTUAL\n\
inevitable state == Done\n";

const SOURCE: Source<'_> = Source {
    file: "delivery.dsl",
    version: "v1",
    text: SPEC,
};

const RESPONSE: Binding<'_> = Binding {
    requirement_id: "REQ_DELIVERY_01",
    declaration_id: "REQ_DELIVERY_01",
    line: 13,
    declaration: "leads_to state == Pending -> state == Done",
    test_name: "req_delivery_01_complete",
    rust_formula: "G(Pending -> F Done)",
    observations: "The delivery phase after each accepted input",
};

const EVENTUAL: Binding<'_> = Binding {
    requirement_id: "REQ_DELIVERY_01",
    declaration_id: "REQ_DELIVERY_EVENTUAL",
    line: 16,
    declaration: "inevitable state == Done",
    test_name: "req_delivery_01_eventual",
    rust_formula: "F Done",
    observations: "Whether the job phase equals Done",
};

#[test]
fn accepts_a_complete_inventory_including_shared_logical_requirements() {
    assert_eq!(validate_bindings(&SOURCE, &[EVENTUAL, RESPONSE]), Ok(()));
    let crlf = SPEC.replace('\n', "\r\n");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &crlf,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Ok(())
    );
}

#[test]
fn accepts_profile_spacing_and_retains_verbatim_declaration() {
    let declaration = "  inevitable\tstate\t==\tDone  ";
    let text = SPEC
        .replace("steps 8", "  steps\t8  ")
        .replace(
            "states Idle, Pending, Retrying, Done",
            "states\tIdle,Pending,\tRetrying ,  Done ",
        )
        .replace(
            "transition submit: Idle -> Pending",
            "transition\tsubmit:\tIdle\t->\tPending ",
        )
        .replace(EVENTUAL.declaration, declaration);
    assert_eq!(
        validate_bindings(
            &Source {
                text: &text,
                ..SOURCE
            },
            &[
                RESPONSE,
                Binding {
                    declaration,
                    ..EVENTUAL
                }
            ],
        ),
        Ok(()),
    );
}

#[test]
fn rejects_stale_declaration_text_and_line_including_line_zero() {
    let changed = SPEC.replace("inevitable state == Done", "inevitable state == Retrying");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &changed,
                version: "v2",
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::StaleDeclaration {
            index: 1,
            expected_line: 16
        }),
    );
    let relocated = format!("# A new line\n{SPEC}");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &relocated,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::StaleDeclaration {
            index: 0,
            expected_line: 14
        }),
    );
    assert_eq!(
        validate_bindings(
            &SOURCE,
            &[
                Binding {
                    line: 0,
                    ..RESPONSE
                },
                EVENTUAL
            ]
        ),
        Err(BindingError::StaleDeclaration {
            index: 0,
            expected_line: 13
        }),
    );
    let indented = SPEC.replace(
        RESPONSE.declaration,
        &format!("  {}  ", RESPONSE.declaration),
    );
    assert_eq!(
        validate_bindings(
            &Source {
                text: &indented,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::StaleDeclaration {
            index: 0,
            expected_line: 13
        }),
    );
}

#[test]
fn rejects_missing_extra_and_duplicate_bindings() {
    assert_eq!(
        validate_bindings(&SOURCE, &[RESPONSE]),
        Err(BindingError::UnboundDeclaration { line: 16 })
    );
    let extra = Binding {
        declaration_id: "UNDECLARED",
        ..RESPONSE
    };
    assert_eq!(
        validate_bindings(&SOURCE, &[RESPONSE, EVENTUAL, extra]),
        Err(BindingError::UnknownDeclaration { index: 2 })
    );
    for duplicate in [
        RESPONSE,
        Binding {
            test_name: "another_test",
            ..RESPONSE
        },
    ] {
        assert_eq!(
            validate_bindings(&SOURCE, &[RESPONSE, EVENTUAL, duplicate]),
            Err(BindingError::DuplicateBinding { index: 2 })
        );
    }
}

#[test]
fn requires_adjacent_unique_source_ids() {
    let unannotated = SPEC.replace("#: id: REQ_DELIVERY_EVENTUAL\n", "\n");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &unannotated,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::MissingDeclarationId { line: 16 }),
    );
    let duplicate = SPEC.replace("#: id: REQ_DELIVERY_EVENTUAL", "#: id: REQ_DELIVERY_01");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &duplicate,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::DuplicateDeclarationId {
            line: 16,
            first_line: 13
        }),
    );
    let separated = SPEC.replace(
        "#: id: REQ_DELIVERY_EVENTUAL\n",
        "#: id: REQ_DELIVERY_EVENTUAL\n\n",
    );
    assert!(validate_bindings(
        &Source {
            text: &separated,
            ..SOURCE
        },
        &[RESPONSE, EVENTUAL]
    )
    .is_err());
}

#[test]
fn rejects_malformed_and_dangling_id_annotations() {
    let malformed = SPEC.replace(
        "#: id: REQ_DELIVERY_EVENTUAL",
        "#: id: REQ DELIVERY EVENTUAL",
    );
    assert_eq!(
        validate_bindings(
            &Source {
                text: &malformed,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::UnsupportedLine { line: 15 }),
    );
    let dangling = format!("{SPEC}#: id: REQ_UNUSED\n");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &dangling,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::UnsupportedLine { line: 17 }),
    );
}

#[test]
fn requires_nonblank_source_and_binding_provenance() {
    for (source, field) in [
        (
            Source {
                file: " ",
                ..SOURCE
            },
            "file",
        ),
        (
            Source {
                version: "\n",
                ..SOURCE
            },
            "version",
        ),
    ] {
        assert_eq!(
            validate_bindings(&source, &[RESPONSE, EVENTUAL]),
            Err(BindingError::EmptySourceField { field })
        );
    }
    for (binding, field) in [
        (
            Binding {
                requirement_id: "",
                ..RESPONSE
            },
            "requirement_id",
        ),
        (
            Binding {
                declaration_id: "",
                ..RESPONSE
            },
            "declaration_id",
        ),
        (
            Binding {
                declaration: "",
                ..RESPONSE
            },
            "declaration",
        ),
        (
            Binding {
                test_name: "",
                ..RESPONSE
            },
            "test_name",
        ),
        (
            Binding {
                rust_formula: "",
                ..RESPONSE
            },
            "rust_formula",
        ),
        (
            Binding {
                observations: "",
                ..RESPONSE
            },
            "observations",
        ),
    ] {
        assert_eq!(
            validate_bindings(&SOURCE, &[binding, EVENTUAL]),
            Err(BindingError::EmptyBindingField { index: 0, field })
        );
    }
}

#[test]
fn requires_ltl_complete_and_at_least_one_declaration() {
    let no_mode = SPEC.replace("mode ltl_complete", "# no mode specified");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &no_mode,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::MissingDirective { directive: "mode" })
    );
    let bounded = SPEC.replace("mode ltl_complete", "mode ltl");
    assert_eq!(
        validate_bindings(
            &Source {
                text: &bounded,
                ..SOURCE
            },
            &[RESPONSE, EVENTUAL]
        ),
        Err(BindingError::UnsupportedLine { line: 1 })
    );
    let no_properties = SPEC.split_once("#: id:").unwrap().0;
    assert_eq!(
        validate_bindings(
            &Source {
                text: no_properties,
                ..SOURCE
            },
            &[]
        ),
        Err(BindingError::NoDeclarations)
    );
}

#[test]
fn rejects_missing_invalid_and_repeated_header_directives() {
    for (directive, header, malformed, line) in [
        ("steps", "steps 8", "steps eight", 2),
        (
            "states",
            "states Idle, Pending, Retrying, Done",
            "states Idle",
            3,
        ),
        ("initial", "initial Idle", "initial Idle, Pending", 4),
    ] {
        let missing = SPEC.replace(header, "");
        assert_eq!(
            validate_bindings(
                &Source {
                    text: &missing,
                    ..SOURCE
                },
                &[RESPONSE, EVENTUAL]
            ),
            Err(BindingError::MissingDirective { directive }),
        );
        let invalid = SPEC.replace(header, malformed);
        assert_eq!(
            validate_bindings(
                &Source {
                    text: &invalid,
                    ..SOURCE
                },
                &[RESPONSE, EVENTUAL]
            ),
            Err(BindingError::UnsupportedLine { line }),
        );
    }
    for header in [
        "mode ltl_complete",
        "steps 8",
        "states Idle",
        "initial Idle",
    ] {
        let repeated = format!("{SPEC}{header}\n");
        assert_eq!(
            validate_bindings(
                &Source {
                    text: &repeated,
                    ..SOURCE
                },
                &[RESPONSE, EVENTUAL]
            ),
            Err(BindingError::UnsupportedLine { line: 17 }),
        );
    }
}

#[test]
fn rejects_unsupported_declarations_and_semantics() {
    // An otherwise complete inventory cannot silently ignore an extra active line.
    for line in [
        "assume state == Pending",
        "rule state == Pending",
        "fair submit",
        "weak_fair submit",
        "strong_fair submit",
        "invariant state == Pending",
        "leads_to state == Pending ->",
        "inevitable state != Done",
        "transition submit: Idle -> Pending when allowed",
    ] {
        let text = format!("{SPEC}{line}\n");
        assert_eq!(
            validate_bindings(
                &Source {
                    text: &text,
                    ..SOURCE
                },
                &[RESPONSE, EVENTUAL]
            ),
            Err(BindingError::UnsupportedLine { line: 17 }),
            "{line}"
        );
    }
}
