//! Conformance tests for `docs/quint.md`.
//!
//! Expected meanings follow the Quint language manual and the grammar of Quint 0.35.1. Verdicts
//! were confirmed with `tools/check_quint.py`.
#![cfg(feature = "quint")]

use tokimori::mapping::{Category::*, *};
use tokimori::quint::{read_inventory, QuintError, Selection};
use tokimori::{
    atom, check_fair_with_options, find_state, CheckOptions, FairVerdict, Fairness, Formula, Step,
    TerminalSemantics,
};

#[path = "../examples/quint/review.rs"]
mod review;
#[path = "support/mapping.rs"]
mod support;

use review::{Action, Atom, Delivery, DeliveryModel, SELECTION, SOURCE, SPECIFICATION};
use support::{assert_shared_controls, rows};

const FILE: Source<'static> = Source {
    file: "m.qnt",
    revision: "r1",
};
/// Docs: "Executions". Every state can repeat, including a state without a step.
const SCOPE: Scope = Scope {
    terminal: TerminalSemantics::Stutter,
    idling: Idling::AtEveryState,
};

fn delivery(text: &str) -> Inventory<'_> {
    read_inventory(SOURCE, text, &SELECTION).unwrap()
}

// The delivery example

#[test]
fn delivery_source_has_the_reviewed_inventory() {
    let property = |property| Meaning::Property {
        property,
        scope: SCOPE,
    };
    let fact = |role| Meaning::Fact { role };
    let strong = vec![
        "deliveredWhenStrong",
        "pendingIsDelivered",
        "staysDelivered",
        "deliveredWithoutResume",
    ];
    let every = vec![
        "deliveredWhenStrong",
        "deliveredWhenWeak",
        "pendingIsDelivered",
        "staysDelivered",
    ];
    let assumption = |assumption, applies_to| Meaning::Assumption {
        assumption,
        applies_to,
    };
    let expected = [
        ("MAX_LOGGED", fact("parameter")),
        ("phase", fact("variable")),
        ("logged", fact("variable")),
        ("pending", fact("definition")),
        ("delivered", fact("definition")),
        ("neverRetried", property(Property::Always("neverRetried"))),
        ("init", fact("initial")),
        ("complete", fact("branch")),
        ("retry", fact("branch")),
        ("resume", fact("branch")),
        ("step", fact("step")),
        ("loggedInRange", property(Property::Always("loggedInRange"))),
        ("retrying", property(Property::Reachable("retrying"))),
        (
            "completeStrong",
            assumption(Assumption::Strong("complete"), strong),
        ),
        (
            "completeWeak",
            assumption(Assumption::Weak("complete"), vec!["deliveredWhenWeak"]),
        ),
        ("resumeWeak", assumption(Assumption::Weak("resume"), every)),
        (
            "deliveredWhenStrong",
            property(Property::Eventually("delivered")),
        ),
        (
            "deliveredWhenWeak",
            property(Property::Eventually("delivered")),
        ),
        (
            "pendingIsDelivered",
            property(Property::Response {
                trigger: "pending",
                response: "delivered",
            }),
        ),
        (
            "staysDelivered",
            property(Property::InfinitelyOften("delivered")),
        ),
        (
            "deliveredWithoutResume",
            property(Property::Eventually("delivered")),
        ),
    ];
    let inventory = delivery(SPECIFICATION);
    assert_eq!(inventory.sources, [SOURCE]);
    let actual: Vec<_> = inventory
        .declarations
        .iter()
        .map(|d| (d.id, d.meaning.clone()))
        .collect();
    assert_eq!(actual, expected);
    assert!(inventory
        .declarations
        .iter()
        .all(|d| d.requirement_ids.is_empty()));

    // Locations and texts were recorded by hand in the mapping.
    let mapping = review::mapping();
    let reviewed: Vec<Reviewed> = mapping
        .tests
        .iter()
        .map(|t| t.declaration)
        .chain(mapping.assumptions.iter().map(|a| a.declaration))
        .chain(mapping.facts.iter().map(|f| f.declaration))
        .collect();
    assert_eq!(reviewed.len(), inventory.declarations.len());
    for declaration in &inventory.declarations {
        let review = reviewed.iter().find(|r| r.id == declaration.id).unwrap();
        assert_eq!(
            (declaration.location, declaration.text),
            (review.location, review.text)
        );
    }
}

#[test]
fn delivery_mapping_satisfies_the_shared_controls() {
    let (inventory, mapping) = (delivery(SPECIFICATION), review::mapping());
    assert_eq!(validate(&inventory, &mapping), Ok(()));
    assert_shared_controls(&inventory, &mapping);
}

#[test]
fn a_branch_that_was_not_reviewed_is_reported() {
    // The new action replaces the blank line above `step`, so no later line moves.
    let edited = SPECIFICATION
        .replace(
            "  }\n\n  action step",
            "  }\n  action cancel = all { phase == \"Pending\", phase' = phase, logged' = logged }\n  action step",
        )
        .replace("    resume,\n", "    resume, cancel,\n");
    assert_eq!(
        rows(&delivery(&edited), &review::mapping()),
        [
            (Stale, Subject::Declaration, Some("step"), None),
            (Missing, Subject::Declaration, Some("cancel"), None),
        ]
    );

    let mut mapping = review::mapping();
    mapping.facts.retain(|fact| fact.declaration.id != "retry");
    assert_eq!(
        rows(&delivery(SPECIFICATION), &mapping),
        [(Missing, Subject::Declaration, Some("retry"), None)]
    );
}

#[test]
fn an_edited_predicate_or_premise_needs_another_review() {
    // The property's own text stays the same in both cases.
    for (id, from, to) in [
        (
            "delivered",
            "val delivered = phase == ",
            "val delivered = phase != ",
        ),
        (
            "resumeWeak",
            "weakFair(resume, (phase, logged))",
            "weakFair(resume, (logged, phase))",
        ),
    ] {
        let edited = SPECIFICATION.replace(from, to);
        assert_eq!(
            rows(&delivery(&edited), &review::mapping()),
            [(Stale, Subject::Declaration, Some(id), None)]
        );
    }
}

fn check(
    formula: Formula<Atom>,
    fairness: &[Fairness<Atom, Action>],
) -> FairVerdict<Delivery, Action> {
    let options = CheckOptions {
        terminal: review::SCOPE.terminal,
        ..CheckOptions::default()
    };
    check_fair_with_options(&DeliveryModel, &formula, fairness, options).unwrap()
}

#[test]
fn delivery_verdicts_agree_with_the_recorded_tlc_results() {
    use review::STRONG;
    let delivered = || atom(Atom::Delivered).eventually();
    for (formula, fairness) in [
        (atom(Atom::LoggedInRange).globally(), &[][..]),
        (delivered(), STRONG),
        (atom(Atom::Pending).implies(delivered()).globally(), STRONG),
        (delivered().globally(), STRONG),
    ] {
        assert_eq!(check(formula, fairness), FairVerdict::Holds);
    }
    let never = check(atom(Atom::NeverRetried).globally(), &[]);
    assert!(matches!(never, FairVerdict::Violated(_)));
    let path = find_state(&DeliveryModel, Atom::Retrying).unwrap().unwrap();
    path.replay(&DeliveryModel).unwrap();
}

#[test]
fn weak_fairness_admits_endless_retries_that_replay_on_the_implementation() {
    let FairVerdict::Violated(lasso) = check(atom(Atom::Delivered).eventually(), review::WEAK)
    else {
        panic!("retries can postpone the delivery forever");
    };
    lasso.replay(&DeliveryModel).unwrap();
    let cycle = &lasso.path.steps[lasso.loop_start..];
    // Weak fairness rules out waiting forever, so the cycle retries. TLC's cycle does the same.
    for action in [Action::Retry, Action::Resume] {
        assert!(cycle.contains(&Step::Action(action)));
    }
    assert!(!cycle.contains(&Step::Action(Action::Complete)));

    let mut implementation = Delivery::new();
    for (step, expected) in lasso.path.steps.iter().zip(&lasso.path.states[1..]) {
        let Step::Action(action) = step else {
            panic!("the model has a real step at every state");
        };
        assert!(implementation.apply(*action));
        assert_eq!(implementation, *expected);
    }
}

#[test]
fn a_state_with_a_step_can_repeat_forever() {
    let verdict = check(atom(Atom::Delivered).eventually(), review::WITHOUT_RESUME);
    let FairVerdict::Violated(lasso) = verdict else {
        panic!("the delivery can stay at Retrying");
    };
    lasso.replay(&DeliveryModel).unwrap();
    // Strong fairness for `complete` rules out every cycle through Pending. TLC reports stuttering.
    assert_eq!(
        lasso.path.states.last().unwrap().phase,
        review::Phase::Retrying
    );
    assert!(lasso.path.steps[lasso.loop_start..]
        .iter()
        .all(|step| *step == Step::Action(Action::Idle)));
}

// Temporal definitions

const PRELUDE: &str = "module m {
  var x: int
  var y: int
  val p = x > 0
  val q = y > 0
  def d = x > 1
  pure val c = true
  action init = all { x' = 0, y' = 0 }
  action a = all { x' = 1, y' = y }
  action b = all { x' = x, y' = 1 }
  action step = any { a, b }
  temporal fa = weakFair(a, (x, y))
  temporal fb = strongFair(b, (y, x))
";

/// Reads a module with the prelude and a selected `temporal t`.
fn with_property(body: &str, check: impl FnOnce(&Inventory<'_>)) {
    let text = format!("{PRELUDE}  temporal t = {body}\n}}\n");
    let excluded: Vec<&str> = ["fa", "fb"]
        .into_iter()
        .filter(|name| !body.contains(name))
        .collect();
    let selection = Selection {
        module: "m",
        init: "init",
        step: "step",
        properties: &["t"],
        excluded: &excluded,
    };
    let inventory = read_inventory(FILE, &text, &selection);
    check(&inventory.unwrap_or_else(|error| panic!("{body}: {error:?}")));
}

fn meaning<'i, 'a>(inventory: &'i Inventory<'a>, id: &str) -> &'i Meaning<'a> {
    let mut named = inventory.declarations.iter().filter(|d| d.id == id);
    let found = named.next().unwrap_or_else(|| panic!("no `{id}`"));
    assert!(named.next().is_none());
    &found.meaning
}

fn is_unsupported(inventory: &Inventory<'_>, id: &str, expected: &str) {
    assert_eq!(
        *meaning(inventory, id),
        Meaning::Unsupported { reason: expected },
        "{id}"
    );
}

#[test]
fn supported_property_forms() {
    let response = Property::Response {
        trigger: "p",
        response: "q",
    };
    for (body, expected) in [
        ("always(p)", Property::Always("p")),
        ("always(not(p))", Property::Never("p")),
        ("eventually(p)", Property::Eventually("p")),
        ("always(eventually(p))", Property::InfinitelyOften("p")),
        ("always(p implies eventually(q))", response.clone()),
        ("p leadsTo q", response.clone()),
        // Redundant parentheses, comments and line breaks have no effect.
        ("(always((p) implies\n  (eventually(q,)))) // why", response),
    ] {
        with_property(body, |inventory| {
            let expected = Meaning::Property {
                property: expected,
                scope: SCOPE,
            };
            assert_eq!(*meaning(inventory, "t"), expected, "{body}");
        });
    }
}

#[test]
fn premises_bind_their_assumptions_to_the_property() {
    let weak = ("fa", Assumption::Weak("a"));
    let strong = ("fb", Assumption::Strong("b"));
    for (body, expected) in [
        ("fa implies eventually(p)", &[weak][..]),
        ("fa and fb implies eventually(p)", &[weak, strong]),
        ("(fb and fa) implies (eventually(p))", &[weak, strong]),
        ("and { fa, fb, } implies eventually(p)", &[weak, strong]),
        // `implies` binds more weakly than `and` and `leadsTo`.
        ("fa and fb implies p leadsTo p", &[weak, strong]),
    ] {
        with_property(body, |inventory| {
            assert!(
                matches!(meaning(inventory, "t"), Meaning::Property { .. }),
                "{body}"
            );
            let assumptions: Vec<_> = inventory
                .declarations
                .iter()
                .filter_map(|d| match &d.meaning {
                    Meaning::Assumption {
                        assumption,
                        applies_to,
                    } => {
                        assert_eq!(*applies_to, ["t"]);
                        Some((d.id, *assumption))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(assumptions, expected, "{body}");
        });
    }
}

const STEPS: &str = "the property observes steps or enabledness";
const FAIR: &str =
    "weakFair and strongFair need a separate definition that the property uses as a premise";
const FORM: &str = "the formula is not one of the supported forms";
const PREMISE: &str = "a premise is not a temporal definition of this module";
const PREDICATE: &str =
    "a predicate is not a val, invariant or observation of this module without parameters";
const PARAMETERS: &str = "the definition has parameters";

#[test]
fn other_temporal_formulas_are_unsupported_with_a_reason() {
    for (body, reason) in [
        ("always((next(x) >= x).orKeep((x, y)))", STEPS),
        ("eventually(a.mustChange((x, y)))", STEPS),
        ("always(enabled(a) implies eventually(p))", STEPS),
        ("weakFair(a, (x, y))", FAIR),
        ("weakFair(a, (x, y)) implies eventually(p)", FAIR),
        ("a.strongFair((x, y)) implies eventually(p)", FAIR),
        ("p", FORM),
        ("not(eventually(p))", FORM),
        ("p implies eventually(q)", PREMISE),
        ("fa or fb implies eventually(p)", FORM),
        ("fa implies always(p) and eventually(q)", FORM),
        ("eventually(always(p))", FORM),
        ("always(p or q)", FORM),
        ("always(x > 0)", FORM),
        ("always(p implies q)", FORM),
        ("always(eventually(p) implies q)", FORM),
        ("p.always()", FORM),
        // `implies` associates to the left, so `fb` is no premise here.
        ("fa implies fb implies eventually(p)", FORM),
        ("fa and fa implies eventually(p)", FORM),
        ("always(d)", PREDICATE),
        ("fa implies eventually(c)", PREDICATE),
    ] {
        with_property(body, |inventory| is_unsupported(inventory, "t", reason));
    }
}

/// Reads a module whose text is given in full.
fn read<'a>(
    text: &'a str,
    properties: &[&str],
    excluded: &[&str],
) -> Result<Inventory<'a>, QuintError> {
    let selection = Selection {
        module: "m",
        init: "init",
        step: "step",
        properties,
        excluded,
    };
    read_inventory(FILE, text, &selection)
}

#[test]
fn a_premise_that_is_no_exact_fairness_assumption_is_unsupported() {
    const NO_FAIRNESS: &str = "the premise is not weakFair(A, v) or strongFair(A, v)";
    const NO_BRANCH: &str = "the fair action is not a branch of the step action";
    const SUBSCRIPT: &str =
        "the fairness subscript does not list every state variable exactly once";
    for (body, reason) in [
        ("always(eventually(p))", NO_FAIRNESS),
        ("fa", NO_FAIRNESS),
        ("weakFair(all { a }, (x, y))", NO_FAIRNESS),
        ("weakFair(step, (x, y))", NO_BRANCH),
        // TLC confirms that an omitted variable can leave the action unconstrained.
        ("weakFair(a, y)", SUBSCRIPT),
        ("weakFair(a, (x, x))", SUBSCRIPT),
        ("weakFair(a, Set(x, y))", SUBSCRIPT),
    ] {
        let text =
            format!("{PRELUDE}  temporal f = {body}\n  temporal t = f implies eventually(p)\n}}\n");
        let fa_used = body == "fa";
        let excluded: &[&str] = if fa_used { &["fb"] } else { &["fa", "fb"] };
        let inventory = read(&text, &["t"], excluded).unwrap();
        is_unsupported(&inventory, "f", reason);
        // A premise reached through another definition stays in the inventory.
        assert_eq!(inventory.declarations.iter().any(|d| d.id == "fa"), fa_used);
        if fa_used {
            let expected = Meaning::Assumption {
                assumption: Assumption::Weak("a"),
                applies_to: vec!["t"],
            };
            assert_eq!(*meaning(&inventory, "fa"), expected);
        }
    }
}

// Actions, facts and source structure

#[test]
fn actions_and_definitions_become_facts_with_their_role() {
    let text = "module m {
  type Phase = Idle | Busy(int)
  var x: int
  pure val LIMIT = 3
  pure def double(i) = i * 2
  def above(i) = x > i
  action init = { nondet i = Set(0, 1).oneOf() x' = i }
  action choose = { nondet i = 1.to(LIMIT).oneOf() x' = i }
  action helper = x' = double(x)
  action either = any { helper, x' = x }
  action keep = x' = x
  action step = any { choose, keep, either }
  invariant small = x <= 6
}";
    let inventory = read(text, &["small"], &[]).unwrap();
    let actual: Vec<_> = inventory
        .declarations
        .iter()
        .map(|d| match d.meaning {
            Meaning::Fact { role } => (d.id, role),
            _ => (d.id, "-"),
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("Phase", "type"),
            ("x", "variable"),
            ("LIMIT", "parameter"),
            ("double", "definition"),
            ("above", "definition"),
            ("init", "nondeterministic initial"),
            ("choose", "nondeterministic branch"),
            ("helper", "action"),
            ("either", "nondeterministic branch"),
            ("keep", "branch"),
            ("step", "step"),
            ("small", "-"),
        ]
    );
    // An unchanged variable stays visible in the text under review.
    assert_eq!(inventory.declarations[9].text, "action keep = x' = x");
}

#[test]
fn a_step_without_named_branches_is_unsupported() {
    const STEP: &str = "the step is not `any` of distinct named actions of this module";
    for body in [
        "a",
        "all { a }",
        "any { a, x' = 2 }",
        "any { a, all { b } }",
        "any { a, a }",
        "any { a, init }",
        "any { a, c(1) }",
        "{ nondet i = Set(1, 2).oneOf() any { a, c(i) } }",
        "if (x > 0) a else b",
    ] {
        let text = format!(
            "module m {{
  var x: int
  action init = x' = 0
  action a = x' = 1
  action b = x' = 2
  action c(i) = x' = i
  action step = {body}
  invariant t = x >= 0
}}"
        );
        let inventory = read(&text, &["t"], &[]).unwrap();
        is_unsupported(&inventory, "step", STEP);
        // No action is called a branch when the branches are unknown.
        assert_eq!(*meaning(&inventory, "a"), Meaning::Fact { role: "action" });
    }
}

#[test]
fn unresolved_parameters_and_other_modules_are_unsupported() {
    let text = "module other { val z = 1 }
module m {
  import other.*
  const N: int
  assume positive = N > 0
  var x: int
  action init = x' = N
  action a = x' = x
  action step = any { a }
  temporal t(i) = always(x > i)
}";
    let inventory = read(text, &["t"], &[]).unwrap();
    for (id, reason) in [
        (
            "import other.*",
            "imports, exports and instances are not supported",
        ),
        ("N", "the constant has no value in this module"),
        (
            "assume positive = N > 0",
            "assumptions about constants are not supported",
        ),
        ("t", PARAMETERS),
    ] {
        is_unsupported(&inventory, id, reason);
    }
    assert_eq!(inventory.declarations.len(), 8);
    assert!(inventory.declarations.iter().all(|d| d.id != "z"));
}

#[test]
fn declarations_end_at_their_last_token() {
    let text = "#!/usr/bin/env quint\r
/// A module. action fake = true\r
module m { // val fake = 1\r
  var x: int /* val fake = { */ var y: str\r
  val s = \"} val fake = // \" == y; val invariant = x == 0\r
  val r = { val u = x  u > 0 }\r
  /// action fake = false\r
  action init = all { x' = 0, y' = \"\" }\r
  action a = if (x > 0) all { x' = 0, y' = y }\r
    else all { x' = 1, /* keep */ y' = y } // done\r
  action step = any { a, }\r
  invariant ok: bool = invariant or r\r
  /// Nothing follows.\r
}\r
";
    let inventory = read(text, &["ok"], &[]).unwrap();
    let actual: Vec<_> = inventory
        .declarations
        .iter()
        .map(|d| (d.location.line, d.text))
        .collect();
    assert_eq!(
        actual,
        [
            (4, "var x: int"),
            (4, "var y: str"),
            (5, "val s = \"} val fake = // \" == y"),
            (5, "val invariant = x == 0"),
            (6, "val r = { val u = x  u > 0 }"),
            (8, "action init = all { x' = 0, y' = \"\" }"),
            (
                9,
                "action a = if (x > 0) all { x' = 0, y' = y }\r\n    else all { x' = 1, /* keep */ y' = y }"
            ),
            (11, "action step = any { a, }"),
            (12, "invariant ok: bool = invariant or r"),
        ]
    );
    assert!(inventory
        .declarations
        .iter()
        .all(|d| d.location.file == FILE.file));
}

#[test]
fn text_outside_the_supported_structure_is_an_error() {
    let source = |line: &str| {
        format!("module m {{\n  var x: int\n  {line}\n  action init = x' = 0\n  action a = x' = 1\n  action step = any {{ a }}\n  invariant t = x >= 0\n}}\n")
    };
    for (line, at) in [
        // Without braces the end of a local definition depends on the expression grammar.
        ("action b = nondet i = Set(1, 2).oneOf() x' = i", 3),
        ("val v = if (x > 0) val u = 1 u > 0 else true", 3),
        ("val v: bool", 3),
        ("val (v, w) = (1, 2)", 3),
        ("nondet v = Set(1, 2).oneOf()", 3),
        ("val v = (x > 0", 3),
        ("val v = x > 0)", 3),
        ("val v = x # 0", 3),
        ("unknown v = 1", 3),
        ("action b = x' = 2 all { a }", 3),
        ("val v = \"x", 3),
        ("/* val v = 1", 3),
    ] {
        let text = source(line);
        match read(&text, &["t"], &[]) {
            Err(QuintError::UnsupportedSyntax { line: actual }) => {
                // An unclosed bracket can also be reported where its partner is missing.
                let unclosed = line.ends_with("(x > 0");
                assert!(actual == at || unclosed && actual > at, "{line}: {actual}");
            }
            other => panic!("{line}: {other:?}"),
        }
    }
    let text = format!("{}val v = 1\n", source(""));
    assert_eq!(
        read(&text, &["t"], &[]),
        Err(QuintError::UnsupportedSyntax { line: 9 })
    );
}

// Selection

const SMALL: &str = "module m {
  var x: int
  action init = x' = 0
  action a = x' = 1
  action step = any { a }
  val p = x > 0
  invariant i = x >= 0
  observation o = x == 1
  temporal f = weakFair(a, x)
  temporal t = f implies eventually(p)
  run r = init.then(a)
}
";

#[test]
fn every_obligation_is_selected_used_or_excluded() {
    let inventory = read(SMALL, &["t"], &["r", "o", "i"]).unwrap();
    let ids: Vec<_> = inventory.declarations.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["x", "init", "a", "step", "p", "f", "t"]);

    for (properties, excluded, name, line) in [
        (&["t"][..], &["o", "r"][..], "i", 7),
        (&["t"], &["i", "r"], "o", 8),
        (&["i", "o"], &["t", "r"], "f", 9),
        (&["i", "o"], &["f", "r"], "t", 10),
        (&["t"], &["i", "o"], "r", 11),
    ] {
        assert_eq!(
            read(SMALL, properties, excluded),
            Err(QuintError::Unselected {
                name: name.to_owned(),
                line
            })
        );
    }
}

#[test]
fn a_missing_name_or_a_wrong_qualifier_is_an_error() {
    let base = Selection {
        module: "m",
        init: "init",
        step: "step",
        properties: &["t"],
        excluded: &["i", "o", "r"],
    };
    let error = |selection: Selection<'_>| read_inventory(FILE, SMALL, &selection).unwrap_err();
    for (selection, field, name) in [
        (
            Selection {
                init: "start",
                ..base
            },
            "init",
            "start",
        ),
        (
            Selection {
                step: "next",
                ..base
            },
            "step",
            "next",
        ),
        (
            Selection {
                properties: &["T"],
                ..base
            },
            "properties",
            "T",
        ),
        (
            Selection {
                excluded: &["i", ""],
                ..base
            },
            "excluded",
            "",
        ),
    ] {
        let name = name.to_owned();
        let line = 1;
        assert_eq!(
            error(selection),
            QuintError::MissingDefinition { field, name, line }
        );
    }
    for (selection, field, name, line) in [
        (Selection { init: "p", ..base }, "init", "p", 6),
        (Selection { step: "t", ..base }, "step", "t", 10),
        (
            Selection {
                properties: &["a"],
                ..base
            },
            "properties",
            "a",
            4,
        ),
        (
            Selection {
                properties: &["x"],
                ..base
            },
            "properties",
            "x",
            2,
        ),
        (
            Selection {
                properties: &["r"],
                ..base
            },
            "properties",
            "r",
            11,
        ),
        // Leaving out a part of the model would hide it from review.
        (
            Selection {
                excluded: &["a"],
                ..base
            },
            "excluded",
            "a",
            4,
        ),
        (
            Selection {
                excluded: &["p"],
                ..base
            },
            "excluded",
            "p",
            6,
        ),
    ] {
        let name = name.to_owned();
        assert_eq!(
            error(selection),
            QuintError::WrongQualifier { field, name, line }
        );
    }
    assert_eq!(
        error(Selection {
            module: "n",
            ..base
        }),
        QuintError::MissingModule
    );
}

#[test]
fn a_conflicting_selection_is_an_error() {
    for (properties, excluded, name, line) in [
        (&["t", "t"][..], &["i", "o", "r"][..], "t", 10),
        (&["t", "i"], &["i", "o", "r"], "i", 7),
        (&["t"], &["i", "o", "r", "r"], "r", 11),
        // `t` uses `f`, so its premise cannot be left out or checked as a property.
        (&["t"], &["f", "i", "o", "r"], "f", 10),
        (&["f", "t"], &["i", "o", "r"], "f", 10),
    ] {
        assert_eq!(
            read(SMALL, properties, excluded),
            Err(QuintError::ConflictingSelection {
                name: name.to_owned(),
                line
            })
        );
    }

    let same = Selection {
        module: "m",
        init: "init",
        step: "init",
        properties: &["t"],
        excluded: &["i", "o", "r"],
    };
    assert_eq!(
        read_inventory(FILE, SMALL, &same),
        Err(QuintError::ConflictingSelection {
            name: "init".to_owned(),
            line: 3
        })
    );

    // A definition that depends on an excluded one would hide the excluded text.
    let text = SMALL.replace("val p = x > 0", "val p = not(i)");
    assert_eq!(
        read(&text, &["t"], &["i", "o", "r"]),
        Err(QuintError::ConflictingSelection {
            name: "i".to_owned(),
            line: 6
        })
    );
}

#[test]
fn repeated_modules_and_definitions_are_ambiguous() {
    let twice = format!("{SMALL}{SMALL}");
    assert_eq!(
        read(&twice, &["t"], &["i", "o", "r"]),
        Err(QuintError::DuplicateModule {
            line: 13,
            first_line: 1
        })
    );
    let repeated = SMALL.replace("run r", "val p = x > 1 run r");
    assert_eq!(
        read(&repeated, &["t"], &["i", "o", "r"]),
        Err(QuintError::DuplicateDefinition {
            line: 11,
            first_line: 6
        })
    );
}
