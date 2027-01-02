#![cfg(feature = "tla")]
//! Conformance tests for the TLA+ adapter.
//!
//! The expected inventories are written by hand from `docs/tla.md`. The expected verdicts come
//! from TLC 2.19 (release 1.7.4) with `-workers 1 -deadlock`. `tools/check_tla.py` repeats the
//! TLC runs of the two module files. For the other modules, a comment says what TLC or its parser
//! SANY reports for exactly the text in the test.

#[path = "../examples/tla.rs"]
#[allow(dead_code)]
mod scheduler;
#[path = "support/mapping.rs"]
mod support;

use scheduler::{Command, Scheduler, State, CASES, MODULE, STRONG};
use support::{assert_shared_controls, rows};
use tokimori::mapping::{Source as Revision, *};
use tokimori::tla::{inventory, Action, Error, ErrorKind, Source, Stuttering};
use tokimori::{
    atom, check, check_fair, check_fair_with_options, find_terminal, CheckOptions, FairVerdict,
    Fairness, Model, TerminalSemantics, Verdict,
};

const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::Stutter,
    idling: Idling::AtEveryState,
};

fn declaration<'a>(
    file: &'a str,
    line: usize,
    id: &'a str,
    text: &'a str,
    meaning: Meaning<'a>,
) -> Declaration<'a> {
    Declaration {
        id,
        requirement_ids: vec![],
        location: Location { file, line },
        text,
        meaning,
    }
}

fn holds_under<'a>(property: Property<'a>) -> Meaning<'a> {
    Meaning::Property {
        property,
        scope: SCOPE,
    }
}

// --- The documented example ---

fn strong_inventory() -> Inventory<'static> {
    let module = |line, id, text, meaning| declaration("Scheduler.tla", line, id, text, meaning);
    let fact = |role| Meaning::Fact { role };
    let covers = || vec!["WithinBatch", "Completes", "Recovers"];
    Inventory {
        sources: vec![
            Revision {
                file: "Scheduler.tla",
                revision: "r1",
            },
            Revision {
                file: "Strong.cfg",
                revision: "r1",
            },
        ],
        declarations: vec![
            module(9, "vars", "vars == <<pending, busy>>", fact("variables")),
            module(
                11,
                "Init",
                "Init ==\n    /\\ pending = Jobs\n    /\\ busy = FALSE",
                fact("initial"),
            ),
            module(
                15,
                "Occupy",
                "Occupy ==\n    /\\ pending > 0\n    /\\ ~busy\n    /\\ busy' = TRUE\n    /\\ UNCHANGED pending",
                fact("action"),
            ),
            module(
                21,
                "Release",
                "Release ==\n    /\\ busy\n    /\\ busy' = FALSE\n    /\\ UNCHANGED pending",
                fact("action"),
            ),
            module(
                26,
                "Run",
                "Run ==\n    /\\ pending > 0\n    /\\ ~busy\n    /\\ pending' = pending - 1\n    /\\ UNCHANGED busy",
                fact("action"),
            ),
            module(
                32,
                "Next",
                "Next == Occupy \\/ Release \\/ Run",
                fact("next"),
            ),
            module(
                45,
                "StrongSpec",
                "StrongSpec ==\n    /\\ Init\n    /\\ [][Next]_vars\n    /\\ WF_vars(Release)\n    /\\ SF_vars(Run)",
                fact("specification"),
            ),
            module(
                48,
                "WF_vars(Release)",
                "WF_vars(Release)",
                Meaning::Assumption {
                    assumption: Assumption::Weak("Release"),
                    applies_to: covers(),
                },
            ),
            module(
                49,
                "SF_vars(Run)",
                "SF_vars(Run)",
                Meaning::Assumption {
                    assumption: Assumption::Strong("Run"),
                    applies_to: covers(),
                },
            ),
            module(
                52,
                "WithinBatch",
                "WithinBatch == pending \\in 0..Jobs",
                holds_under(Property::Always("WithinBatch")),
            ),
            module(54, "Finished", "Finished == pending = 0", fact("operator")),
            module(55, "Occupied", "Occupied == busy", fact("operator")),
            module(56, "Free", "Free == ~busy", fact("operator")),
            module(
                58,
                "Completes",
                "Completes == <>Finished",
                holds_under(Property::Eventually("Finished")),
            ),
            module(
                59,
                "Recovers",
                "Recovers == Occupied ~> Free",
                holds_under(Property::Response {
                    trigger: "Occupied",
                    response: "Free",
                }),
            ),
            declaration("Strong.cfg", 2, "Jobs", "Jobs = 2", fact("constant")),
        ],
    }
}

#[test]
fn a_configuration_yields_its_complete_inventory() {
    assert_eq!(inventory(&MODULE, &STRONG), Ok(strong_inventory()));
}

#[test]
fn crlf_changes_only_the_text_of_multiline_declarations() {
    let text = MODULE.text.replace('\n', "\r\n");
    let config = STRONG.text.replace('\n', "\r\n");
    let actual = inventory(
        &Source {
            text: &text,
            ..MODULE
        },
        &Source {
            text: &config,
            ..STRONG
        },
    )
    .unwrap();
    let expected = strong_inventory();
    assert_eq!(actual.declarations.len(), expected.declarations.len());
    for (actual, expected) in actual.declarations.iter().zip(&expected.declarations) {
        assert_eq!(actual.text, expected.text.replace('\n', "\r\n"));
        assert_eq!(
            (actual.id, actual.location, &actual.meaning),
            (expected.id, expected.location, &expected.meaning)
        );
    }
}

#[test]
fn a_configuration_leaves_out_what_it_does_not_reach() {
    // Safety.cfg selects Spec and WithinBatch. Neither names the other specifications, the
    // temporal properties or their predicates.
    let (config, _) = CASES[0];
    let inventory = inventory(&MODULE, &config).unwrap();
    let ids: Vec<_> = inventory.declarations.iter().map(|d| d.id).collect();
    assert_eq!(
        ids,
        [
            "vars",
            "Init",
            "Occupy",
            "Release",
            "Run",
            "Next",
            "Spec",
            "WithinBatch",
            "Jobs"
        ]
    );
}

#[test]
fn the_reviewed_mapping_satisfies_the_shared_controls() {
    assert_shared_controls(&inventory(&MODULE, &STRONG).unwrap(), &scheduler::mapping());
}

/// Edits one source and returns the diagnostics for the unchanged mapping.
fn drift(
    module: (&str, &str),
    config: (&str, &str),
) -> Vec<(Category, Option<String>, Option<String>)> {
    let edit = |text: &str, (from, to): (&str, &str)| {
        assert!(text.contains(from), "{from}");
        text.replacen(from, to, 1)
    };
    let module = edit(MODULE.text, module);
    let config = edit(STRONG.text, config);
    let inventory = inventory(
        &Source {
            text: &module,
            ..MODULE
        },
        &Source {
            text: &config,
            ..STRONG
        },
    )
    .unwrap();
    rows(&inventory, &scheduler::mapping())
        .into_iter()
        .map(|(category, _, id, test)| (category, id.map(str::to_owned), test.map(str::to_owned)))
        .collect()
}

#[test]
fn every_kind_of_source_drift_is_reported() {
    use Category::*;
    const TEST: &str = "every_configuration_matches_tlc";
    let row = |category, id: &str, test: Option<&str>| {
        (category, Some(id.to_owned()), test.map(str::to_owned))
    };
    let same = ("Jobs", "Jobs");
    assert_eq!(drift(same, same), []);
    // The body of a predicate, although the property that names it is unchanged.
    assert_eq!(
        drift(("Finished == pending = 0", "Finished == pending < 2"), same),
        [row(Stale, "Finished", None)]
    );
    // The initial predicate, an action and a constant.
    assert_eq!(
        drift(("pending = Jobs", "pending \\in 0..Jobs"), same),
        [row(Stale, "Init", None)]
    );
    assert_eq!(
        drift(("pending - 1", "pending - 2"), same),
        [row(Stale, "Run", None)]
    );
    assert_eq!(
        drift(same, ("Jobs = 2", "Jobs = 3")),
        [row(Stale, "Jobs", None)]
    );
    // A property that is no longer selected.
    assert_eq!(
        drift(same, ("INVARIANT WithinBatch", "")),
        // The second row is the unused predicate mapping.
        [
            row(Unknown, "WithinBatch", Some(TEST)),
            (Unknown, None, None)
        ]
    );
    // Another strength of fairness: the specification text, the lost ID and the new ID.
    let changed = drift(("SF_vars(Run)", "WF_vars(Run)"), same);
    assert!(changed.contains(&row(Stale, "StrongSpec", None)));
    assert!(changed.contains(&row(Unknown, "SF_vars(Run)", None)));
    assert!(changed.contains(&row(Missing, "WF_vars(Run)", None)));
}

#[test]
fn every_configuration_matches_tlc() {
    // TLC exits with 0, 12, 13, 0, 13 and 0 in this order.
    let names = [
        ("Safety.cfg", true),
        ("Unfinished.cfg", false),
        ("NoFairness.cfg", false),
        ("WeakRecovers.cfg", true),
        ("Weak.cfg", false),
        ("Strong.cfg", true),
    ];
    assert_eq!(CASES.map(|(config, holds)| (config.file, holds)), names);
    for (config, holds) in CASES {
        let inventory = inventory(&MODULE, &config).unwrap();
        let verdicts = scheduler::verdicts(&inventory);
        assert!(!verdicts.is_empty());
        for (id, verdict) in verdicts {
            match verdict {
                FairVerdict::Holds => assert!(holds, "{} {id}", config.file),
                FairVerdict::Violated(lasso) => {
                    assert!(!holds, "{} {id}", config.file);
                    assert_eq!(lasso.replay(&Stuttering::new(&Scheduler)), Ok(()));
                }
                FairVerdict::NoFairExecutions => panic!("{} {id}", config.file),
            }
        }
    }
}

#[test]
fn the_bare_model_misses_stuttering_at_a_nonterminal_state() {
    // TLC stops NoFairness.cfg at an occupied resource and reports "Stuttering".
    use scheduler::Atom::{Free, Occupied};
    let recovers = || atom(Occupied).implies(atom(Free).eventually()).globally();
    assert_eq!(check(&Scheduler, &recovers()), Ok(Verdict::Holds));
    let model = Stuttering::new(&Scheduler);
    for terminal in [
        TerminalSemantics::Stutter,
        TerminalSemantics::InfinitePathsOnly,
    ] {
        let options = CheckOptions {
            terminal,
            ..CheckOptions::default()
        };
        let verdict = check_fair_with_options(&model, &recovers(), &[], options.clone());
        assert!(matches!(verdict, Ok(FairVerdict::Violated(_))));
        let release = [Fairness::Weak(Action::Step(Command::Release))];
        let verdict = check_fair_with_options(&model, &recovers(), &release, options);
        assert_eq!(verdict, Ok(FairVerdict::Holds));
    }
}

// --- The model wrapper ---

/// Steps given as `(source, action, target)`.
struct Graph(&'static [(u8, &'static str, u8)]);

impl Model for Graph {
    type State = u8;
    type Action = &'static str;
    type Atom = u8;

    fn initial(&self) -> Vec<u8> {
        vec![0, 3]
    }

    fn successors(&self, state: &u8) -> Vec<(&'static str, u8)> {
        let from_state = self.0.iter().filter(|(source, _, _)| source == state);
        from_state
            .map(|&(_, action, target)| (action, target))
            .collect()
    }

    fn holds(&self, state: &u8, atom: &u8) -> bool {
        state == atom
    }
}

#[test]
fn every_state_gets_one_stuttering_step_after_its_changes() {
    use Action::{Step, Stutter};
    let graph = Graph(&[
        (0, "b", 2),
        (0, "stay", 0),
        (0, "a", 1),
        (0, "b", 1),
        (0, "b", 1),
        (1, "stay", 1),
    ]);
    let model = Stuttering::new(&graph);
    assert_eq!(model.initial(), [0, 3]);
    assert!(model.holds(&1, &1) && !model.holds(&1, &2));
    assert_eq!(
        model.successors(&0),
        [
            (Step("b"), 2),
            (Step("a"), 1),
            (Step("b"), 1),
            (Step("b"), 1),
            (Stutter, 0)
        ]
    );
    assert_eq!(model.successors(&1), [(Stutter, 1)]);
    assert_eq!(model.successors(&2), [(Stutter, 2)]);
    assert_eq!(find_terminal(&model, |_| true), Ok(None));
}

#[test]
fn a_step_that_changes_nothing_is_not_a_fair_occurrence() {
    // `<<A>>_vars` needs a change of vars. Here `a` also loops at 0. Taking the loop forever does
    // not satisfy weak fairness of `a`, so 1 is reached. `stay` is never enabled.
    let graph = Graph(&[(0, "a", 0), (0, "a", 1), (0, "stay", 0), (3, "a", 1)]);
    let reaches = atom(1).eventually();
    let fair = [Fairness::Weak("a")];
    assert!(matches!(
        check_fair(&graph, &reaches, &fair),
        Ok(FairVerdict::Violated(_))
    ));
    let model = Stuttering::new(&graph);
    let fair = [Fairness::Weak(Action::Step("a"))];
    assert_eq!(check_fair(&model, &reaches, &fair), Ok(FairVerdict::Holds));
    let fair = [Fairness::Strong(Action::Step("stay"))];
    assert!(matches!(
        check_fair(&model, &reaches, &fair),
        Ok(FairVerdict::Violated(_))
    ));
}

#[test]
fn a_step_of_two_actions_needs_a_successor_for_each() {
    let inventory = inventory(
        &Source {
            file: "Overlap.tla",
            revision: "r1",
            text: include_str!("tla/Overlap.tla"),
        },
        &Source {
            file: "Overlap.cfg",
            revision: "r1",
            text: include_str!("tla/Overlap.cfg"),
        },
    )
    .unwrap();
    let assumptions: Vec<_> = inventory
        .declarations
        .iter()
        .filter_map(|declaration| match declaration.meaning {
            Meaning::Assumption { assumption, .. } => Some(assumption),
            _ => None,
        })
        .collect();
    assert_eq!(
        assumptions,
        [Assumption::Weak("Back"), Assumption::Strong("Try")]
    );

    struct Overlap(&'static [(&'static str, u8)]);
    impl Model for Overlap {
        type State = u8;
        type Action = &'static str;
        type Atom = u8;
        fn initial(&self) -> Vec<u8> {
            vec![0]
        }
        fn successors(&self, state: &u8) -> Vec<(&'static str, u8)> {
            match state {
                0 => self.0.to_vec(),
                1 => vec![("Back", 0)],
                _ => vec![],
            }
        }
        fn holds(&self, state: &u8, atom: &u8) -> bool {
            state == atom
        }
    }
    let verdict = |steps| {
        check_fair(
            &Stuttering::new(&Overlap(steps)),
            &atom(2).eventually(),
            &[
                Fairness::Weak(Action::Step("Back")),
                Fairness::Strong(Action::Step("Try")),
            ],
        )
        .unwrap()
    };
    // TLC exits with 13 and repeats the Try step from 0 to 1.
    assert!(matches!(
        verdict(&[("Try", 1), ("Try", 2), ("Slip", 1)]),
        FairVerdict::Violated(_)
    ));
    // The Try successor to 1 is missing, and the violation is lost.
    assert_eq!(verdict(&[("Try", 2), ("Slip", 1)]), FairVerdict::Holds);
}

// --- The grammar ---

const BASE: &str = r"---- MODULE Base ----
EXTENDS Naturals
CONSTANT N
VARIABLES x, y
vars == <<x, y>>
Up == x < N /\ x' = x + 1 /\ UNCHANGED y
Reset == x' = 0 /\ UNCHANGED y
Next == Up \/ Reset
Low == x <= N
High == x = N
Init == x = 0 /\ y = 0
Spec == Init /\ [][Next]_vars /\ WF_vars(Up)
Live == <>High
====
";
const BASE_CONFIG: &str = "SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT Low\nPROPERTY Live\n";

fn read<'a>(
    module: &'a str,
    config: &'a str,
) -> Result<Inventory<'a>, (&'a str, usize, ErrorKind)> {
    let source = |file, text| Source {
        file,
        revision: "r1",
        text,
    };
    inventory(&source("Base.tla", module), &source("Base.cfg", config))
        .map_err(|Error { location, kind }| (location.file, location.line, kind))
}

fn replaced(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to)
}

#[track_caller]
fn module_error(from: &str, to: &str, line: usize, kind: ErrorKind) {
    let module = replaced(BASE, from, to);
    assert_eq!(
        read(&module, BASE_CONFIG),
        Err(("Base.tla", line, kind)),
        "{module}"
    );
}

#[track_caller]
fn config_error(config: &str, line: usize, kind: ErrorKind) {
    assert_eq!(
        read(BASE, config),
        Err(("Base.cfg", line, kind)),
        "{config}"
    );
}

fn meaning<'a>(inventory: &Inventory<'a>, id: &str) -> Meaning<'a> {
    let mut found = inventory.declarations.iter().filter(|d| d.id == id);
    let declaration = found
        .next()
        .unwrap_or_else(|| panic!("no declaration {id}"));
    assert!(found.next().is_none(), "two declarations {id}");
    declaration.meaning.clone()
}

#[test]
fn each_supported_property_form_keeps_its_meaning() {
    for (body, expected) in [
        ("[]High", Property::Always("High")),
        ("[] ~High", Property::Never("High")),
        ("<> High", Property::Eventually("High")),
        ("[]<>High", Property::InfinitelyOften("High")),
        (
            "Low\n  ~> High \\* same step allowed",
            Property::Response {
                trigger: "Low",
                response: "High",
            },
        ),
    ] {
        let module = replaced(BASE, "<>High", body);
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(meaning(&inventory, "Live"), holds_under(expected), "{body}");
    }
}

#[test]
fn an_unsupported_property_stays_in_the_inventory() {
    let form = "the property form is not supported";
    let operand = "the property operand is not a state predicate";
    for (body, reason) in [
        ("<>[]High", form),
        ("[](Low => <>High)", form),
        ("<>High /\\ []Low", form),
        ("<>(High)", form),
        ("<>~High", form),
        ("<>(x = N)", form),
        ("x = N", form),
        ("High", form),
        ("[][Up]_vars", form),
        ("<>x", operand),
        ("<>TRUE", operand),
        ("<>Undefined", operand),
        ("<>Up", operand),
        ("Low ~> Reset", operand),
        ("[]Spec", operand),
    ] {
        let module = replaced(BASE, "<>High", body);
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, "Live"),
            Meaning::Unsupported { reason },
            "{body}"
        );
        // The assumption still covers it, and the invariant is unaffected.
        assert_eq!(
            meaning(&inventory, "WF_vars(Up)"),
            Meaning::Assumption {
                assumption: Assumption::Weak("Up"),
                applies_to: vec!["Low", "Live"],
            }
        );
        assert_eq!(
            meaning(&inventory, "Low"),
            holds_under(Property::Always("Low"))
        );
    }
    for body in ["x' <= N", "ENABLED Up", "[]High", "Up"] {
        let module = replaced(BASE, "Low == x <= N", &format!("Low == {body}"));
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, "Low"),
            Meaning::Unsupported { reason: operand },
            "{body}"
        );
    }
}

#[test]
fn fairness_is_supported_only_for_a_named_disjunct_of_next() {
    let subscript = "the fairness subscript differs from the next-state subscript";
    let expression = "the fairness argument is not an operator name";
    let whole = "the fairness argument is the whole next-state relation";
    let other = "the fairness argument is not a named disjunct of the next-state relation";
    for (conjunct, reason) in [
        ("WF_x(Up)", subscript),
        ("SF_x(Up \\/ Reset)", subscript),
        ("WF_vars(Up \\/ Reset)", expression),
        ("SF_vars(\\E n \\in 0..N : Up)", expression),
        ("WF_vars((Up))", expression),
        ("WF_vars(Next)", whole),
        ("SF_vars(Low)", other),
        ("WF_vars(Undefined)", other),
    ] {
        let module = replaced(
            BASE,
            "WF_vars(Up)",
            &format!("{conjunct} /\\ SF_vars(Reset)"),
        );
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, conjunct),
            Meaning::Unsupported { reason },
            "{conjunct}"
        );
        // A second conjunct keeps its own meaning.
        assert_eq!(
            meaning(&inventory, "SF_vars(Reset)"),
            Meaning::Assumption {
                assumption: Assumption::Strong("Reset"),
                applies_to: vec!["Low", "Live"],
            }
        );
    }
    // The disjuncts are not known if Next has any other form.
    for next in [
        "Up \\/ (x' = 0 /\\ UNCHANGED y)",
        "Up /\\ TRUE",
        "(Up \\/ Reset)",
        "\\E n \\in 0..N : Up",
    ] {
        let module = replaced(BASE, "Up \\/ Reset", next);
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, "WF_vars(Up)"),
            Meaning::Unsupported { reason: other },
            "{next}"
        );
        assert_eq!(
            meaning(&inventory, "Up"),
            Meaning::Fact { role: "operator" }
        );
    }
    module_error("Up \\/ Reset", "Up \\/ Other", 8, ErrorKind::Undefined);
    for next in ["Up", "\n  \\/ Up\n  \\/ Reset"] {
        let module = replaced(BASE, "Up \\/ Reset", next);
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert!(matches!(
            meaning(&inventory, "WF_vars(Up)"),
            Meaning::Assumption { .. }
        ));
        assert_eq!(meaning(&inventory, "Up"), Meaning::Fact { role: "action" });
    }
}

/// `BASE` without its fairness, and with the unused operator `Hidden == WF_vars(Up)` on line 11.
/// TLC exits with 13 because `Live` is violated. It exits with 0 if `Init` also implies `Hidden`.
fn with_hidden() -> String {
    let module = replaced(BASE, "]_vars /\\ WF_vars(Up)", "]_vars");
    replaced(&module, "Init ==", "Hidden == WF_vars(Up)\nInit ==")
}

#[test]
fn a_hidden_assumption_is_an_error() {
    let hidden = with_hidden();
    // An unused temporal definition is out of scope.
    let inventory = read(&hidden, BASE_CONFIG).unwrap();
    assert!(inventory.declarations.iter().all(|d| d.id != "Hidden"));

    // TLC exits with 0 for this module.
    let module = replaced(&hidden, "y = 0\nSpec", "y = 0 /\\ Hidden\nSpec");
    assert_eq!(
        read(&module, BASE_CONFIG),
        Err(("Base.tla", 12, ErrorKind::Level))
    );
    let module = replaced(BASE, "Next ==", "Hidden == WF_vars(Up)\nNext ==");
    let module = replaced(&module, "Up \\/ Reset", "Up \\/ Hidden");
    assert_eq!(
        read(&module, BASE_CONFIG),
        Err(("Base.tla", 9, ErrorKind::Level))
    );

    for body in [
        "WF_vars(Up)",
        "SF_x(Up)",
        "[]Low",
        "<>Low",
        "Low ~> High",
        "Low -+-> High",
        "\\EE z : TRUE",
        "\\AA z : TRUE",
        "CASE TRUE -> TRUE [] FALSE -> TRUE",
        "x' = 0",
        "UNCHANGED x",
        "ENABLED Up",
        "Up \\cdot Up",
        "Reset",
    ] {
        module_error("x = 0 /\\ y = 0", body, 11, ErrorKind::Level);
    }
    module_error("Up \\/ Reset", "Up \\/ <>(x = 0)", 8, ErrorKind::Level);
    // These contain no temporal operator.
    for body in [
        "x = 0 /\\ <<>> # <<<<x>>, y>>",
        "x = 0 /\\ \"[]<> WF_vars(Up) '\" # \"\"",
        "x = 0 (* []Low' *) /\\ \\E z \\in {0} : z = 0",
        "x = 0 /\\ y \\in [{1} -> {2}]",
    ] {
        let module = replaced(BASE, "x = 0 /\\ y = 0", body);
        assert!(read(&module, BASE_CONFIG).is_ok(), "{body}");
    }
}

#[test]
fn the_specification_has_one_shape() {
    use ErrorKind::*;
    let spec = "Init /\\ [][Next]_vars /\\ WF_vars(Up)";
    for body in [
        "Init",
        "[][Next]_vars",
        "[][Next]_vars /\\ Init",
        "Init /\\ [][Next]_<<x, y>>",
        "Init /\\ [][Up \\/ Reset]_vars",
        "Init /\\ []Next",
        "Init /\\ [][Next]_vars /\\",
        "Init /\\ [][Next]_vars /\\ Live",
        "Init /\\ [][Next]_vars /\\ []Low",
        "Init /\\ [][Next]_vars /\\ WF_<<x, y>>(Up)",
        "Init /\\ [][Next]_vars /\\ \\A n \\in 0..N : WF_vars(Up)",
        "Init /\\ [][Next]_vars /\\ (WF_vars(Up))",
        "Init /\\ [][Next]_vars \\/ WF_vars(Up)",
        "x = 0 /\\ [][Next]_vars",
        "Init /\\ [][Init]_vars",
    ] {
        module_error(spec, body, 12, Specification);
    }
    for body in [
        "Start /\\ [][Next]_vars",
        "Init /\\ [][Step]_vars",
        "Init /\\ [][Next]_x",
    ] {
        module_error(spec, body, 12, Undefined);
    }
    for conjunct in ["WF_vars(Up)", "WF_vars( Up )"] {
        let body = format!("{spec}\n  /\\ {conjunct}");
        module_error(spec, &body, 13, Duplicate);
    }
    // Weak and strong fairness of one action are two assumptions.
    let module = replaced(BASE, spec, &format!("{spec}\n  /\\ SF_vars(Up)"));
    let inventory = read(&module, BASE_CONFIG).unwrap();
    assert!(matches!(
        meaning(&inventory, "SF_vars(Up)"),
        Meaning::Assumption { .. }
    ));
}

#[test]
fn the_subscript_lists_every_variable_once() {
    for tuple in [
        "<<x>>",
        "<<x, y, x>>",
        "<<x, y, N>>",
        "<<x, <<y>>>>",
        "<<x y>>",
        "x",
        "<<>>",
        "[a |-> x, b |-> y]",
    ] {
        module_error("<<x, y>>", tuple, 5, ErrorKind::Variables);
    }
    let module = replaced(BASE, "<<x, y>>", "<< y,\n  x >>");
    assert!(read(&module, BASE_CONFIG).is_ok());
    // An indented declaration would be hidden inside the unit before it.
    module_error(
        "VARIABLES x, y\n",
        "VARIABLES x, y\n  VARIABLE z\n",
        5,
        ErrorKind::Syntax,
    );
}

#[test]
fn module_syntax_outside_the_subset_is_located() {
    use ErrorKind::*;
    for (from, to, line) in [
        ("EXTENDS Naturals", "EXTENDS Naturals, TLC", 2),
        ("EXTENDS Naturals", "EXTENDS Naturals Integers", 2),
        ("CONSTANT N", "CONSTANT N(_)", 3),
        ("CONSTANT N", "CONSTANT", 3),
        ("VARIABLES x, y", "VARIABLES x, y,", 4),
        ("Low ==", "Low(n) ==", 9),
        ("Low ==", "low[n \\in 0..N] ==", 9),
        ("Low ==", "LOCAL Low ==", 9),
        ("Low == x <= N", "Low ==", 9),
        ("Low == x <= N", "Low == x\n<= N", 10),
        ("Low == x <= N", "Low == x <= N  Extra == 1", 9),
        (
            "Low == x <= N",
            "Low == LET a == 1 IN x <= a  Extra == 1",
            9,
        ),
        ("Low == x <= N", "Low == x <= N\n  THEOREM TRUE", 10),
        ("Low == x <= N", "Low == x <= N\n  ------\n", 10),
        ("Low == x <= N", "ASSUME N > 0\nLow == x <= N", 9),
        ("Low == x <= N", "Low == x <= N\nTHEOREM Spec => []Low", 10),
        ("Low == x <= N", "INSTANCE Other\nLow == x <= N", 9),
        ("Low == x <= N", "RECURSIVE F(_)\nLow == x <= N", 9),
        ("Low == x <= N", "  \nLow == x <= N\n/\\ y = 0", 11),
        ("Low == x <= N", "Low == □x", 9),
        ("Low == x <= N", "Low == x = \"open", 9),
        ("Low == x <= N", "Low == x = \"a\nb\"", 9),
        ("Low == x <= N", "Low == x IN N", 9),
        ("Low == x <= N", "Low == LET a == 1", 9),
        ("Low == x <= N", "(* open (* *)\nLow == x <= N", 9),
        ("====\n", "====\nmore\n", 15),
        ("---- MODULE Base ----", "---- MODULE Base", 1),
    ] {
        module_error(from, to, line, Syntax);
    }
    for (from, to) in [
        ("---- MODULE Base ----\n", ""),
        (
            "---- MODULE Base ----",
            "Before == 1\n---- MODULE Base ----",
        ),
    ] {
        module_error(from, to, 1, Missing("MODULE"));
    }
    module_error("\n====\n", "\n", 1, Missing("===="));
    for (from, to, line) in [
        ("EXTENDS Naturals", "EXTENDS Naturals\nEXTENDS Integers", 3),
        ("CONSTANT N", "CONSTANT N\nCONSTANT N", 4),
        ("VARIABLES x, y", "VARIABLES x, y, x", 4),
        ("VARIABLES x, y", "VARIABLES x, y, N", 4),
        ("High == x = N", "High == x = N\nLow == TRUE", 11),
        ("High == x = N", "High == x = N\nx == TRUE", 11),
    ] {
        module_error(from, to, line, Duplicate);
    }
    module_error("CONSTANT N", "CONSTANTS N,\n  M", 4, Unassigned);
}

#[test]
fn comments_strings_and_local_definitions_keep_the_text_verbatim() {
    // SANY accepts this module, with an unindented comment inside a body.
    let low = "Low ==\n  LET limit == N \\* one\n\\* THEOREM\n      (* two\n==== (* three *)\n*) two == 2\n  \
               IN x <= limit /\\ \"(*\" # \"a \\\" ==\"";
    let module = replaced(
        BASE,
        "Low == x <= N",
        &format!("(* a box *)\n-------\n{low}  \\* after\n\n  (* also after *)"),
    );
    let inventory = read(&module, BASE_CONFIG).unwrap();
    let declaration = inventory
        .declarations
        .iter()
        .find(|d| d.id == "Low")
        .unwrap();
    assert_eq!(declaration.text, low);
    assert_eq!(declaration.location.line, 11);
    assert_eq!(declaration.meaning, holds_under(Property::Always("Low")));
}

#[test]
fn the_configuration_grammar_is_closed() {
    use ErrorKind::*;
    for (config, line) in [
        ("SPECIFICATION Spec\nCONSTANT N <- Low\nINVARIANT Low", 2),
        ("SPECIFICATION Spec\nCONSTANT N = -1\nINVARIANT Low", 2),
        // Words that are forbidden in a module.
        ("SPECIFICATION Spec\nCONSTANT N = THEOREM\nINVARIANT Low", 2),
        ("SPECIFICATION Spec\nCONSTANT LET = 1\nINVARIANT Low", 2),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT HIDE", 3),
        ("SPECIFICATION Spec\nCONSTANT N = {1, 2\nINVARIANT Low", 2),
        ("SPECIFICATION Spec\nCONSTANT N =\nINVARIANT Low", 2),
        ("SPECIFICATION Spec\nCONSTANT N = 1 2\nINVARIANT Low", 2),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT Low, High", 3),
        ("SPECIFICATION Spec Spec\nCONSTANT N = 1\nINVARIANT Low", 1),
        (
            "SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT\nPROPERTY Live",
            3,
        ),
        ("Spec\nCONSTANT N = 1\nINVARIANT Low", 1),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nINIT Init", 3),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nNEXT Next", 3),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nCONSTRAINT Low", 3),
        (
            "SPECIFICATION Spec\nCONSTANT N = 1\nACTION_CONSTRAINT Up",
            3,
        ),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nSYMMETRY Low", 3),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nVIEW vars", 3),
        (
            "SPECIFICATION Spec\nCONSTANT N = 1\nCHECK_DEADLOCK FALSE",
            3,
        ),
        (
            "SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT Low SYMMETRY Low",
            3,
        ),
    ] {
        config_error(config, line, Syntax);
    }
    config_error("CONSTANT N = 1\nINVARIANT Low", 1, Missing("SPECIFICATION"));
    for (config, line) in [
        ("SPECIFICATION Other\nCONSTANT N = 1\nINVARIANT Low", 1),
        (
            "SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT Low\n  Other",
            4,
        ),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nPROPERTY Other", 3),
        // TLC replaces the definition of High by this value. Here it exits with 0.
        ("SPECIFICATION Spec\nCONSTANTS N = 1\n  High = TRUE", 3),
    ] {
        config_error(config, line, Undefined);
    }
    for (config, line) in [
        ("SPECIFICATION Spec\nSPECIFICATION Spec\nCONSTANT N = 1", 2),
        ("SPECIFICATION Spec\nCONSTANT N = 1 N = 1\nINVARIANT Low", 2),
        (
            "SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT Low\nINVARIANT Low",
            4,
        ),
        (
            "SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT Low\nPROPERTY Low",
            4,
        ),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nINVARIANT Init", 3),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nPROPERTY Spec", 3),
        ("SPECIFICATION Spec\nCONSTANT N = 1\nPROPERTY Up", 3),
    ] {
        config_error(config, line, Duplicate);
    }
    assert_eq!(
        read(BASE, "SPECIFICATION Spec\nINVARIANT Low"),
        Err(("Base.tla", 3, Unassigned))
    );
}

#[test]
fn a_carriage_return_without_a_line_feed_is_an_error() {
    // TLC ends the line at the CR and reads the code after it. It exits with 0 for this module, and
    // with 13 if the CR is another character.
    let module = replaced(
        &with_hidden(),
        "y = 0\nSpec",
        "y = 0 \\* note\r  /\\ Hidden\nSpec",
    );
    assert_eq!(
        read(&module, BASE_CONFIG),
        Err(("Base.tla", 12, ErrorKind::Syntax))
    );
    // It exits with 12 for this configuration, because High is false at first.
    let hidden = format!("{BASE_CONFIG}\\* note\rINVARIANT High\n");
    config_error(&hidden, 5, ErrorKind::Syntax);

    for (from, to, line) in [
        ("x = 0 /\\ y = 0", "x = 0\r /\\ y = 0", 11),
        ("Low == x <= N", "(* one\n two\r *)\nLow == x <= N", 10),
        ("\n====\n", "\n====\r", 14),
    ] {
        module_error(from, to, line, ErrorKind::Syntax);
    }
}

#[test]
fn a_comment_before_the_header_cannot_contain_one() {
    use ErrorKind::Syntax;
    let before = |text: &str| format!("{text}{BASE}");
    // SANY takes the first row of four or more dashes, any number of spaces and MODULE in the raw
    // text. It reads the first module from the comment and cannot parse the others.
    for (comment, line) in [
        ("(* ---- MODULE Base ----\nLow == 5\n==== *)\n", 1),
        ("\\* ---- MODULE Base ----\n", 1),
        ("\n(* old\n   ------MODULE Base ---- *)\n", 3),
        ("(* the ----   MODULES *)\n", 1),
    ] {
        let module = before(comment);
        assert_eq!(
            read(&module, BASE_CONFIG),
            Err(("Base.tla", line, Syntax)),
            "{comment}"
        );
    }
    // SANY reads BASE after each of these.
    for comment in [
        "\\* MODULE Base\n",
        "(* ------ *)\n",
        "\n(* a\n b *)\n",
        "(* --- MODULE Old ---- *)\n",
        "(* ----\tMODULE Old ---- *)\n",
        "(* ----\nMODULE Old ---- *)\n",
        "(* ---- the MODULE Old ---- *)\n",
    ] {
        assert!(read(&before(comment), BASE_CONFIG).is_ok(), "{comment:?}");
    }
    // After the header, comments and strings are read first.
    for text in [
        "(* ---- MODULE Old ---- *)\nCONSTANT N",
        "\\* ---- MODULE Old ----\nCONSTANT N",
        "CONSTANT N\nText == \"---- MODULE Old ----\"",
    ] {
        let module = replaced(BASE, "CONSTANT N", text);
        assert!(read(&module, BASE_CONFIG).is_ok(), "{text}");
    }
}

#[test]
fn only_spaces_separate_the_opening_row_from_module() {
    use ErrorKind::Syntax;
    // SANY reads the module inside the comment, with its assumption.
    let module = "---- (* ---- MODULE Base ----\nASSUME FALSE\n\\* *) MODULE Base ----\n\
                  VARIABLE x\nvars == <<x>>\nInit == x = 0\nA == x' = 1\nNext == A\n\
                  Spec == Init /\\ [][Next]_vars\nP == x = 0\n====\n";
    assert_eq!(
        read(module, "SPECIFICATION Spec\nINVARIANT P"),
        Err(("Base.tla", 1, Syntax))
    );
    // SANY finds no module in these. The problem is on the line of the row.
    for header in [
        "----\tMODULE Base ----",
        "---- \t MODULE Base ----",
        "----\n  MODULE Base ----",
        "----\r\n  MODULE Base ----",
        "---- (* note *) MODULE Base ----",
        "---- \\* note\n  MODULE Base ----",
    ] {
        module_error("---- MODULE Base ----", header, 1, Syntax);
    }
    // After MODULE, any blank space and comments are allowed. SANY accepts all of these.
    for header in [
        "----MODULE Base----",
        "--------   MODULE\tBase   ------",
        "---- MODULE (* ---- MODULE Old ---- *) Base \\* note\n  ---- (* note *)",
    ] {
        let module = replaced(BASE, "---- MODULE Base ----", header);
        assert!(read(&module, BASE_CONFIG).is_ok(), "{header:?}");
    }
    // A unit next to the header or the end row would be easy to miss.
    for (from, to, line) in [
        ("MODULE Base ----", "MODULE Base ---- ASSUME FALSE", 1),
        ("MODULE Base ----", "MODULE Base ----\n  ASSUME FALSE", 2),
        ("\n====\n", "\n==== more\n", 14),
        ("\n====\n", "\n(* note *)====\n", 14),
        ("Live == <>High", "Live == <>High ====", 13),
    ] {
        module_error(from, to, line, Syntax);
    }
}

#[test]
fn the_header_is_stricter_than_in_tlc() {
    use ErrorKind::Syntax;
    // SANY accepts an indented header and the first five names.
    let indented = format!("\n  {BASE}");
    assert_eq!(read(&indented, BASE_CONFIG), Err(("Base.tla", 2, Syntax)));
    for name in ["ASSUME", "LOCAL", "MODULE", "LET", "IN", "THEOREM", "12"] {
        module_error("MODULE Base", &format!("MODULE {name}"), 1, Syntax);
    }
    for name in ["TYPE", "CASE", "1a"] {
        let module = replaced(BASE, "MODULE Base", &format!("MODULE {name}"));
        assert!(read(&module, BASE_CONFIG).is_ok(), "{name}");
    }
}

#[test]
fn a_subscripted_action_is_not_a_state_predicate() {
    // SANY gives these bodies and the operator Same the level of an action, as for a prime.
    let operand = "the property operand is not a state predicate";
    for body in [
        "[FALSE]_vars",
        "<<TRUE>>_vars",
        "[x = 0]_x",
        "~ <<x = 0>>_ x",
    ] {
        let module = replaced(BASE, "x <= N", body);
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, "Low"),
            Meaning::Unsupported { reason: operand },
            "{body}"
        );
        module_error("x = 0 /\\ y = 0", body, 11, ErrorKind::Level);

        let same = replaced(BASE, "Low ==", &format!("Same == {body}\nLow =="));
        let module = replaced(&same, "x <= N", "x <= N /\\ Same");
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, "Low"),
            Meaning::Unsupported { reason: operand },
            "{body}"
        );
        // An action can contain it.
        let module = replaced(BASE, "Next ==", &format!("Same == {body}\nNext =="));
        let module = replaced(&module, "Up \\/ Reset", "Up \\/ Same");
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, "Same"),
            Meaning::Fact { role: "action" }
        );
    }
}

#[test]
fn a_name_refers_only_to_an_earlier_definition() {
    use ErrorKind::Undefined;
    // SANY accepts each of these. Later is a bound name or a record field in Low, and the
    // temporal operator of the same name follows it.
    for body in [
        "LET Later == x <= N IN Later",
        "\\E Later \\in {N} : x <= Later",
        "[Later |-> x].Later <= N",
    ] {
        let module = replaced(BASE, "x <= N", body);
        let module = replaced(&module, "\n====\n", "\nLater == WF_vars(Up)\n====\n");
        let inventory = read(&module, BASE_CONFIG).unwrap();
        assert_eq!(
            meaning(&inventory, "Low"),
            holds_under(Property::Always("Low")),
            "{body}"
        );
        assert!(inventory.declarations.iter().all(|d| d.id != "Later"));
    }

    // SANY reports an unknown operator on the same line of each module below.
    let moved = |line: &str, after: &str| {
        let module = replaced(BASE, &format!("{line}\n"), "");
        replaced(&module, after, &format!("{after}\n{line}"))
    };
    let spec = "Spec == Init /\\ [][Next]_vars /\\ WF_vars(Up)";
    for (line, after, error) in [
        ("Init == x = 0 /\\ y = 0", spec, 11),
        ("vars == <<x, y>>", spec, 11),
        ("Next == Up \\/ Reset", spec, 11),
        ("Reset == x' = 0 /\\ UNCHANGED y", "Next == Up \\/ Reset", 7),
    ] {
        assert_eq!(
            read(&moved(line, after), BASE_CONFIG),
            Err(("Base.tla", error, Undefined)),
            "{line}"
        );
    }
    let module = moved("High == x = N", "Live == <>High");
    let inventory = read(&module, BASE_CONFIG).unwrap();
    assert_eq!(
        meaning(&inventory, "Live"),
        Meaning::Unsupported {
            reason: "the property operand is not a state predicate"
        }
    );
}

#[test]
fn a_record_field_counts_as_a_reference_to_an_earlier_definition() {
    // SANY gives Low the level of a state predicate in all of these. The reading here is
    // conservative, and what it adds is always visible.
    let module = replaced(BASE, "Low ==", "Zero == 0\nLow ==");
    let module = replaced(&module, "x <= N", "[Zero |-> x].Zero <= N");
    let inventory = read(&module, BASE_CONFIG).unwrap();
    assert_eq!(
        meaning(&inventory, "Low"),
        holds_under(Property::Always("Low"))
    );
    assert_eq!(
        meaning(&inventory, "Zero"),
        Meaning::Fact { role: "operator" }
    );

    let field = "[Up |-> x].Up <= N";
    let module = replaced(BASE, "x <= N", field);
    let inventory = read(&module, BASE_CONFIG).unwrap();
    assert_eq!(
        meaning(&inventory, "Low"),
        Meaning::Unsupported {
            reason: "the property operand is not a state predicate"
        }
    );
    module_error("x = 0 /\\ y = 0", field, 11, ErrorKind::Level);
}

#[test]
fn reserved_words_of_units_and_proofs_are_errors() {
    use ErrorKind::Syntax;
    // SANY reads these as units of their own, although they look like a part of Low.
    for unit in ["USE TRUE", "USE DEF Up", "HIDE DEF Up"] {
        let text = format!("Low == x <= N\n  {unit}");
        module_error("Low == x <= N", &text, 10, Syntax);
        let text = format!("Low == x <= N\n{unit}");
        module_error("Low == x <= N", &text, 10, Syntax);
    }
    // SANY rejects every other module here, because the word is reserved.
    for word in [
        "ACTION",
        "ASSUME",
        "ASSUMPTION",
        "AXIOM",
        "BY",
        "CONSTANT",
        "CONSTANTS",
        "COROLLARY",
        "DEF",
        "DEFINE",
        "DEFS",
        "EXTENDS",
        "HAVE",
        "HIDE",
        "INSTANCE",
        "LEMMA",
        "LOCAL",
        "MODULE",
        "NEW",
        "OBVIOUS",
        "OMITTED",
        "ONLY",
        "PICK",
        "PROOF",
        "PROPOSITION",
        "PROVE",
        "QED",
        "RECURSIVE",
        "STATE",
        "SUFFICES",
        "TAKE",
        "TEMPORAL",
        "THEOREM",
        "USE",
        "VARIABLE",
        "VARIABLES",
        "WITH",
        "WITNESS",
    ] {
        module_error("x <= N", &format!("x <= N /\\ {word}"), 9, Syntax);
        if word != "EXTENDS" {
            module_error("Live ==", &format!("{word} == 1\nLive =="), 13, Syntax);
        }
        module_error("CONSTANT N", &format!("CONSTANTS N, {word}"), 3, Syntax);
    }
    // These are ordinary names.
    for word in ["PARAMETER", "DF", "FACT", "Use", "USED"] {
        let module = replaced(BASE, "Low ==", &format!("{word} == N\nLow =="));
        let module = replaced(&module, "x <= N", &format!("x <= {word}"));
        assert!(read(&module, BASE_CONFIG).is_ok(), "{word}");
    }
}

#[test]
fn symbols_are_split_as_in_tlc() {
    // TLC exits with 0 for each of these modules, because it reads the hidden fairness.
    let hidden = with_hidden();
    for conjunct in [
        "\\landHidden",
        "/\\Hidden",
        "/\\ x \\in{0}\\landHidden",
        "/\\WF_vars(Up)",
        "/\\ WF_ vars(Up)",
        "/\\ WF_\n  vars(Up)",
    ] {
        let module = replaced(&hidden, "y = 0\nSpec", &format!("y = 0 {conjunct}\nSpec"));
        assert_eq!(
            read(&module, BASE_CONFIG),
            Err(("Base.tla", 12, ErrorKind::Level)),
            "{conjunct}"
        );
    }
    // A longer word is another name. TLC exits with 13, as without the conjunct.
    let module = replaced(&hidden, "Init ==", "NotHidden == TRUE\nInit ==");
    let module = replaced(&module, "y = 0\nSpec", "y = 0 \\landNotHidden\nSpec");
    assert!(read(&module, BASE_CONFIG).is_ok());

    let spec = "Init/\\[][Next]_ vars/\\WF_ vars(Up)";
    let module = replaced(BASE, "Init /\\ [][Next]_vars /\\ WF_vars(Up)", spec);
    let module = replaced(&module, "Up \\/ Reset", "Up\\/Reset");
    let module = replaced(&module, "<>High", "Low~>High");
    let inventory = read(&module, BASE_CONFIG).unwrap();
    assert_eq!(
        meaning(&inventory, "WF_ vars(Up)"),
        Meaning::Assumption {
            assumption: Assumption::Weak("Up"),
            applies_to: vec!["Low", "Live"],
        }
    );
    assert_eq!(
        meaning(&inventory, "Live"),
        holds_under(Property::Response {
            trigger: "Low",
            response: "High",
        })
    );
    module_error(
        "WF_vars(Up)",
        "WF_vars(Up)\n  /\\ WF_ vars(Up)",
        13,
        ErrorKind::Duplicate,
    );
}

#[test]
fn numbers_can_have_another_base() {
    // TLC reads the sum as 293.
    let body = "x <= \\b101 + \\o17 + \\hFF + \\B1 + \\O7 + \\Ha";
    let module = replaced(BASE, "x <= N", body);
    let inventory = read(&module, BASE_CONFIG).unwrap();
    let low = inventory.declarations.iter().find(|d| d.id == "Low");
    assert!(low.unwrap().text.ends_with(body));
}

#[test]
fn definitions_in_let_have_no_parameter_list() {
    // SANY accepts all of these bodies. An infix definition has no parameter list, and its body is
    // read for names and levels like any other.
    for body in [
        "LET F(n) == x <= n IN F(N)",
        "LET f[n \\in 0..N] == x <= n IN f[N]",
    ] {
        module_error("x <= N", body, 9, ErrorKind::Syntax);
    }
    for body in [
        "LET n == N IN x <= n",
        "LET n == LET m == N IN m IN x <= n",
        "LET a ++ b == a + b IN x ++ 0 <= N",
    ] {
        let module = replaced(BASE, "x <= N", body);
        assert!(read(&module, BASE_CONFIG).is_ok(), "{body}");
    }
}

#[test]
fn every_other_statement_word_is_an_error() {
    // TLC accepts the first six with BASE. Each word ends the list before it, so it is not a name.
    for statement in [
        "TYPE Low",
        "TYPE_CONSTRAINT Low",
        "CONSTRAINT Low",
        "CONSTRAINTS Low",
        "ACTION_CONSTRAINT Up",
        "ACTION_CONSTRAINTS Up",
        "ALIAS High",
        "POSTCONDITION Low",
    ] {
        let config = format!("{BASE_CONFIG}{statement}\n");
        config_error(&config, 5, ErrorKind::Syntax);
        // Also for an operator of that name, on the line of the statement.
        let word = statement.split(' ').next().unwrap();
        let module = replaced(BASE, "Live ==", &format!("{word} == TRUE\nLive =="));
        assert_eq!(
            read(&module, &config),
            Err(("Base.cfg", 5, ErrorKind::Syntax)),
            "{statement}"
        );
    }
}

#[test]
fn constants_follow_the_configuration() {
    let module = replaced(BASE, "CONSTANT N", "CONSTANTS N, Workers, Mode, Flag");
    let config = "CONSTANTS\nN = 1 Workers = {{w1}, {w2, w3},\n  {}}\nPROPERTIES Live \\* later\n\
                  CONSTANT Flag = TRUE (* x *) Mode\n = \"a = b\" INVARIANTS Low\nSPECIFICATION Spec";
    let inventory = read(&module, config).unwrap();
    let constants: Vec<_> = inventory.declarations[inventory.declarations.len() - 4..]
        .iter()
        .map(|d| (d.id, d.location.line, d.text, d.meaning.clone()))
        .collect();
    let constant = || Meaning::Fact { role: "constant" };
    assert_eq!(
        constants,
        [
            ("N", 2, "N = 1", constant()),
            (
                "Workers",
                2,
                "Workers = {{w1}, {w2, w3},\n  {}}",
                constant()
            ),
            ("Flag", 5, "Flag = TRUE", constant()),
            ("Mode", 5, "Mode\n = \"a = b\"", constant()),
        ]
    );
    // applies_to follows module order, and the order of statements does not matter.
    assert_eq!(
        meaning(&inventory, "WF_vars(Up)"),
        Meaning::Assumption {
            assumption: Assumption::Weak("Up"),
            applies_to: vec!["Low", "Live"],
        }
    );
}

#[test]
fn a_reached_name_includes_subscripts_and_helpers() {
    let module = replaced(BASE, "High == x = N", "Top == N");
    let module = replaced(&module, "Live == <>High", "High == x = Top\nLive == <>High");
    let inventory = read(&module, BASE_CONFIG).unwrap();
    assert_eq!(
        meaning(&inventory, "Top"),
        Meaning::Fact { role: "operator" }
    );

    let module = replaced(BASE, "Live == <>High", "sub == <<x>>\nLive == [][Up]_sub");
    let inventory = read(&module, BASE_CONFIG).unwrap();
    assert_eq!(
        meaning(&inventory, "sub"),
        Meaning::Fact { role: "operator" }
    );
}

#[test]
fn provenance_is_copied_and_left_to_validation() {
    let source = |text| Source {
        file: "same",
        revision: "",
        text,
    };
    let config = "SPECIFICATION Spec\nCONSTANT N = 1\n";
    let inventory = inventory(&source(BASE), &source(config)).unwrap();
    let same = Revision {
        file: "same",
        revision: "",
    };
    assert_eq!(inventory.sources, [same, same]);
    assert_eq!(
        meaning(&inventory, "WF_vars(Up)"),
        Meaning::Assumption {
            assumption: Assumption::Weak("Up"),
            applies_to: vec![],
        }
    );
}

#[test]
fn the_example_state_has_exactly_the_tuple_fields() {
    // A new field needs a new review of the vars fact.
    let State { pending, busy } = Scheduler.initial()[0];
    assert_eq!((pending, busy), (scheduler::JOBS, false));
}
