//! Conformance tests for `docs/quint.md`.
//!
//! Expected meanings follow the Quint language manual and the grammar of Quint 0.35.1. Verdicts
//! were confirmed with `tools/check_quint.py`.
#![cfg(feature = "quint")]

use tokimori::mapping::{Category::*, *};
use tokimori::quint::{read_inventory, QuintError, Selection};
use tokimori::{
    atom, check_fair_with_options, find_state, CheckOptions, FairVerdict, Fairness, Formula, Lasso,
    Model, Path, Step, TerminalSemantics,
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
        ("$init", fact("selected initial action")),
        ("complete", fact("branch")),
        ("retry", fact("branch")),
        ("resume", fact("branch")),
        ("step", fact("step")),
        ("$step", fact("selected step action")),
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

/// The transitions of `delivery.qnt`, written by hand from its actions. `check_quint.py` confirms
/// with TLC that these five states are the reachable ones.
#[test]
fn the_model_has_exactly_the_transitions_of_the_source() {
    use review::Phase::{self, *};
    use Action::*;
    let transitions = [
        ((Pending, 0), Complete, (Delivered, 0)),
        ((Pending, 0), Retry, (Retrying, 1)),
        ((Retrying, 1), Resume, (Pending, 1)),
        ((Pending, 1), Complete, (Delivered, 1)),
        ((Pending, 1), Retry, (Retrying, 1)),
    ];
    let state = |(phase, logged): (Phase, u8)| Delivery { phase, logged };
    assert_eq!(DeliveryModel.initial(), [state((Pending, 0))]);

    let reachable = review::reachable();
    let expected = [
        (Pending, 0),
        (Delivered, 0),
        (Retrying, 1),
        (Pending, 1),
        (Delivered, 1),
    ];
    assert_eq!(reachable.len(), expected.len());
    for source in expected {
        assert!(reachable.contains(&state(source)), "{source:?}");
        let mut steps: Vec<_> = transitions
            .iter()
            .filter(|(from, _, _)| *from == source)
            .map(|(_, action, to)| (*action, state(*to)))
            .collect();
        steps.push((Idle, state(source)));
        assert_eq!(
            DeliveryModel.successors(&state(source)),
            steps,
            "{source:?}"
        );
    }

    // Completing after a retry keeps the count, as in `logged' = logged`.
    let mut implementation = Delivery::new();
    for action in [Retry, Resume, Complete] {
        assert!(implementation.apply(action), "{action:?}");
    }
    assert_eq!(implementation, state((Delivered, 1)));
}

#[test]
fn every_witness_violates_its_property_and_is_fair() {
    use review::{is_fair, violates, STRONG, WEAK, WITHOUT_RESUME};
    let delivered = Property::Eventually("delivered");
    for (formula, property, fairness) in [
        (
            atom(Atom::NeverRetried).globally(),
            Property::Always("neverRetried"),
            &[][..],
        ),
        (atom(Atom::Delivered).eventually(), delivered.clone(), WEAK),
        (
            atom(Atom::Delivered).eventually(),
            delivered.clone(),
            WITHOUT_RESUME,
        ),
    ] {
        let FairVerdict::Violated(lasso) = check(formula, fairness) else {
            panic!("{property:?} is violated");
        };
        lasso.replay(&DeliveryModel).unwrap();
        assert!(violates(&lasso, &property), "{property:?}");
        assert!(is_fair(&lasso, fairness), "{property:?}");
    }

    // An execution can replay without violating a property or satisfying an assumption.
    let idle = Lasso {
        path: Path {
            states: vec![Delivery::new(), Delivery::new()],
            steps: vec![Step::Action(Action::Idle)],
        },
        loop_start: 0,
    };
    idle.replay(&DeliveryModel).unwrap();
    assert!(!violates(&idle, &Property::Always("neverRetried")));
    assert!(violates(&idle, &delivered));
    assert!(!is_fair(&idle, WEAK));
    assert!(!is_fair(&idle, STRONG));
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
        ("((fa) and ((fb))) implies eventually(p)", &[weak, strong]),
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
        ("always(d implies eventually(p))", PREDICATE),
        ("always(p implies eventually(d))", PREDICATE),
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

#[test]
fn a_property_that_depends_on_enabledness_is_unsupported() {
    // Quint accepts `enabled` in each of these definitions. It rejects `next`, `mustChange`,
    // `fail` and the temporal operators there.
    for (definitions, name) in [
        (
            "def en = enabled(a) val p: bool = en temporal t = always(p)",
            "t",
        ),
        ("val p = (x' = 2).enabled() temporal t = eventually(p)", "t"),
        (
            "def en(i) = i > 0 and enabled(a) def e = en(1) val p = e \
             temporal t = always(q implies eventually(p))",
            "t",
        ),
        (
            "def ap(f) = f(a) val p = ap(enabled) temporal t = p leadsTo q",
            "t",
        ),
        (
            "invariant p = enabled(a) temporal t = fair implies always(not(p))",
            "t",
        ),
        ("invariant p = enabled(a)", "p"),
        ("def en = enabled(a) invariant p = not(en)", "p"),
        ("def en = enabled(a) observation p = en", "p"),
        ("def en = enabled(a) val p: bool = en", "p"),
    ] {
        let text = format!(
            "module m {{ var x: int action init = x' = 0 action a = x' = 1 action step = any {{ a }}
  val q = x > 0
  temporal fair = weakFair(a, x)
  {definitions} }}"
        );
        let mut properties = vec![name];
        if name == "t" && definitions.starts_with("invariant") {
            properties.push("p");
        }
        let excluded: &[&str] = if definitions.contains("fair") {
            &[]
        } else {
            &["fair"]
        };
        let inventory = read(&text, &properties, excluded).unwrap();
        for name in properties {
            is_unsupported(&inventory, name, STEPS);
        }
        assert_eq!(
            *meaning(&inventory, "q"),
            Meaning::Fact { role: "definition" }
        );
    }

    // A definition that the property does not use has no effect on it.
    with_property("always(p)", |inventory| {
        assert!(matches!(meaning(inventory, "t"), Meaning::Property { .. }));
    });
    let text =
        format!("{PRELUDE}  def en = enabled(a)\n  temporal t = fa implies eventually(p)\n}}\n");
    let inventory = read(&text, &["t"], &["fb"]).unwrap();
    assert!(matches!(meaning(&inventory, "t"), Meaning::Property { .. }));
}

#[test]
fn enabledness_is_found_behind_every_kind_of_definition() {
    let module = |definitions: &str| {
        format!(
            "module m {{ var x: int action init = x' = 0 action a = all {{ x == 0, x' = 1 }} action step = any {{ a }}
  {definitions} }}"
        )
    };
    // Quint 0.35.1 typechecks each of these sources.
    for (definitions, properties) in [
        (
            "action en = enabled(a) val p = en temporal t = always(p)",
            &["t"][..],
        ),
        (
            "action en = all { enabled(a), x > 0 } val p = en temporal t = eventually(p)",
            &["t"],
        ),
        (
            "action en(i) = i > 0 and enabled(a) def d = en(1) val p = d temporal t = always(p)",
            &["t"],
        ),
        ("action en = enabled(a) invariant p = en", &["p"]),
        ("action en = enabled(a) observation p = en", &["p"]),
        ("action en = enabled(a) val p: bool = en", &["p"]),
        // `en` is a property here and not a premise, because a `val` uses it.
        (
            "temporal en = enabled(a) val p = en temporal t = always(p)",
            &["t", "en"],
        ),
    ] {
        let text = module(definitions);
        let inventory = read(&text, properties, &[]).unwrap();
        for name in properties {
            is_unsupported(&inventory, name, STEPS);
        }
    }

    // A `run` can only be excluded, and an excluded definition cannot be used.
    for text in [
        module("run en = enabled(a) val p = en temporal t = always(p)"),
        module("temporal en = enabled(a) val p = en temporal t = always(p)"),
    ] {
        assert_eq!(
            read(&text, &["t"], &["en"]),
            Err(QuintError::ConflictingSelection {
                name: "en".to_owned(),
                line: 2
            })
        );
    }

    // An action without `enabled` has no effect. Neither has a fair action with `enabled` in its
    // guard, because the property only observes its predicate.
    let text = module("action g = x > 0 val p = g temporal t = always(p)");
    let inventory = read(&text, &["t"], &[]).unwrap();
    assert!(matches!(meaning(&inventory, "t"), Meaning::Property { .. }));
    let text = "module m { var x: int action init = x' = 0 action a = all { x == 0, x' = 1 }
  action b = all { enabled(a), x' = 2 } action step = any { a, b }
  val p = x > 0 temporal f = weakFair(b, x) temporal t = f implies eventually(p) }";
    let inventory = read(text, &["t"], &[]).unwrap();
    assert!(matches!(meaning(&inventory, "t"), Meaning::Property { .. }));
}

#[test]
fn a_selected_val_needs_a_boolean_annotation() {
    const NO_ANNOTATION: &str = "the selected val has no `: bool` annotation";
    for (definition, reason) in [
        ("val p: bool = x > 0", None),
        ("val p(): bool = x > 0", None),
        // Quint accepts `x` here, and then stops when it evaluates the invariant.
        ("val p = x", Some(NO_ANNOTATION)),
        ("val p = x > 0", Some(NO_ANNOTATION)),
        ("val p: int = x", Some(NO_ANNOTATION)),
        ("type B = bool val p: B = x > 0", Some(NO_ANNOTATION)),
    ] {
        let text = format!(
            "module m {{ var x: int action init = x' = 0 action a = x' = 1 action step = any {{ a }}
  {definition} }}"
        );
        let inventory = read(&text, &["p"], &[]).unwrap();
        match reason {
            Some(reason) => is_unsupported(&inventory, "p", reason),
            None => assert!(matches!(
                meaning(&inventory, "p"),
                Meaning::Property {
                    property: Property::Always("p"),
                    ..
                }
            )),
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
  action init: bool = { nondet i = Set(0, 1).oneOf() x' = i }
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
            ("$init", "selected initial action"),
            ("choose", "nondeterministic branch"),
            ("helper", "action"),
            ("either", "nondeterministic branch"),
            ("keep", "branch"),
            ("step", "step"),
            ("$step", "selected step action"),
            ("small", "-"),
        ]
    );
    // An unchanged variable stays visible in the text under review.
    assert_eq!(inventory.declarations[10].text, "action keep = x' = x");
}

#[test]
fn an_initial_action_without_an_established_boolean_type_is_unsupported() {
    const INIT: &str = "the initial action needs a `: bool` annotation or a body that is an assignment, `all` or `any`";
    // The simulator of Quint 0.35.1 starts from each initial action in the first group.
    for (init, reason) in [
        ("init = x' = 0", None),
        ("init() = x' = 0", None),
        ("init = all { x' = 0 }", None),
        ("init = any { x' = 0, zero, }", None),
        ("init = ({ (all { x' = 0 }) })", None),
        ("init: bool = zero", None),
        ("init: bool = make(0)", None),
        ("init: bool = { nondet i = Set(0).oneOf() x' = i }", None),
        ("init: bool = if (true) zero else x' = 1", None),
        // Quint typechecks these, and the simulator finds no Boolean value.
        ("init = i => x' = i", Some(INIT)),
        ("init = (i => x' = i)", Some(INIT)),
        ("init = { i => all { x' = i } }", Some(INIT)),
        ("init = i => all { x' = i }", Some(INIT)),
        ("init = { i => val u = 1 x' = i }", Some(INIT)),
        ("init = make", Some(INIT)),
        ("init = { (make) }", Some(INIT)),
        ("init = { action q(i) = x' = i  q }", Some(INIT)),
        ("init = { val u = 1 make }", Some(INIT)),
        ("init: int => bool = i => x' = i", Some(INIT)),
        ("init = 5", Some(INIT)),
        // These are closed, but their form does not show it.
        ("init = zero", Some(INIT)),
        ("init = make(0)", Some(INIT)),
        ("init = { nondet i = Set(0).oneOf() x' = i }", Some(INIT)),
        ("init(i) = x' = i", Some(PARAMETERS)),
        ("init(i: int): bool = x' = i", Some(PARAMETERS)),
    ] {
        let text = format!(
            "module m {{ var x: int action make(i) = x' = i action zero = x' = 0
  action {init} action a = x' = 1 action step = any {{ a }} invariant ok = x >= 0 }}"
        );
        let inventory = read(&text, &["ok"], &[]).unwrap();
        match reason {
            Some(reason) => is_unsupported(&inventory, "init", reason),
            None => assert!(
                matches!(meaning(&inventory, "init"), Meaning::Fact { role } if role.ends_with("initial")),
                "{init}"
            ),
        }
    }
}

/// The expected reading is the outermost operator in the output of `quint parse`, version 0.35.1.
#[test]
fn an_initial_assignment_ends_before_a_weaker_operator() {
    for (init, is_assignment) in [
        ("b' = and { b, b }", true),
        ("b' = or { b, b }", true),
        ("b' = b.and(b)", true),
        ("b' = b.or(b)", true),
        ("b' = (b and b)", true),
        ("b' = if (b) b else b and b", true),
        ("b' = r.ok", true),
        ("f' = i => i and b", true),
        ("x' = 0 -> 1", false),
        ("b' = b and b", false),
        ("b' = b or b", false),
        ("b' = b iff b", false),
        ("b' = b implies b", false),
        ("b' = b.not() and b", false),
        ("b' = r.ok and b", false),
    ] {
        let text = format!(
            "module m {{ var x: int var b: bool var f: bool => bool var r: {{ ok: bool }}
  action init = {init} action a = x' = 1 action step = any {{ a }} invariant ok = x >= 0 }}"
        );
        let inventory = read(&text, &["ok"], &[]).unwrap();
        assert_eq!(
            matches!(meaning(&inventory, "init"), Meaning::Fact { .. }),
            is_assignment,
            "{init}"
        );
    }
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
    assert_eq!(inventory.declarations.len(), 10);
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
            (8, "init"),
            (
                9,
                "action a = if (x > 0) all { x' = 0, y' = y }\r\n    else all { x' = 1, /* keep */ y' = y }"
            ),
            (11, "action step = any { a, }"),
            (11, "step"),
            (12, "invariant ok: bool = invariant or r"),
        ]
    );
    assert!(inventory
        .declarations
        .iter()
        .all(|d| d.location.file == FILE.file));
}

/// Quint 0.35.1 finds the same declarations.
#[test]
fn a_match_ends_after_the_braces_with_its_cases() {
    const MODULE: [&str; 14] = [
        "type Phase = Idle | Busy(int)",
        "type Alias = int",
        "const N: int",
        "assume _ = N > 0",
        "assume bound = N > 0",
        "pure def amount(p) = match p { | Idle => 0 | Busy(n) => n }",
        "pure val large = 1_000 + 0xFF + 10",
        "pure val one = 1",
        "pure val twice = match match Busy(1) { | Idle => Idle | Busy(n) => Busy(n) } { | Idle => 0 | Busy(n) => n }",
        "pure val two = 2",
        "pure val inner = match Busy(1) { | Idle => 0 | Busy(n) => match Idle { | Idle => n | Busy(k) => k } }",
        "pure val added = 1 + match Idle { | Idle => 0 | Busy(n) => n } + 1",
        "var x: int",
        "action init = x' = 0",
    ];
    // Nothing but spaces separates the declarations.
    let text = format!(
        "module m {{ {} action a = x' = one action step = any {{ a }} invariant t = x >= 0 }}\n",
        MODULE.join(" ")
    );
    let inventory = read(&text, &["t"], &[]).unwrap();
    let texts: Vec<_> = inventory
        .declarations
        .iter()
        .filter(|d| !d.id.starts_with('$'))
        .map(|d| d.text)
        .collect();
    assert_eq!(texts[..MODULE.len()], MODULE);
    assert_eq!(texts.len(), MODULE.len() + 3);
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
        ("val v = x { x }", 3),
        ("val v = match x { | _ => 0 } { 1 }", 3),
        ("val v = match x { | _ => 0 } 1", 3),
        ("val v::w = 1", 3),
        ("val 1 = 1", 3),
        ("type T: int", 3),
        ("assume b", 3),
        ("var y", 3),
        ("const N", 3),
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
    assert_eq!(
        ids,
        ["x", "init", "$init", "a", "step", "$step", "p", "f", "t"]
    );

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
fn a_changed_selection_needs_another_review() {
    // `zero` holds with `init` and `step`, and fails with either of the other actions.
    let text = "module m {
  var x: int
  action init = x' = 0
  action other = x' = 1
  action keep = x' = x
  action step = any { keep }
  action more = any { keep, grow }
  action grow = x' = 1
  invariant zero = x == 0
}";
    let select = |init, step| Selection {
        module: "m",
        init,
        step,
        properties: &["zero"],
        excluded: &[],
    };
    let reviewed = read_inventory(FILE, text, &select("init", "step")).unwrap();
    let mapping = facts_and_invariant(&reviewed, "zero");
    assert_eq!(rows(&reviewed, &mapping), []);
    for (selection, id) in [
        (select("other", "step"), "$init"),
        (select("init", "more"), "$step"),
    ] {
        let changed = read_inventory(FILE, text, &selection).unwrap();
        assert_eq!(
            rows(&changed, &mapping),
            [(Stale, Subject::Declaration, Some(id), None)]
        );
    }
}

/// Binds every fact of an inventory and its only property, as a reviewer would at that time.
fn facts_and_invariant<'a>(inventory: &Inventory<'a>, invariant: &'a str) -> Mapping<'a> {
    let reviewed = |d: &Declaration<'a>| Reviewed {
        id: d.id,
        location: d.location,
        text: d.text,
    };
    let (properties, facts): (Vec<_>, Vec<_>) = inventory
        .declarations
        .iter()
        .partition(|d| d.id == invariant);
    Mapping {
        model: "M",
        sources: inventory.sources.clone(),
        predicates: vec![PredicateMapping {
            predicate: invariant,
            atom: "Atom::Zero",
            observation: "x",
        }],
        tests: properties
            .into_iter()
            .map(|d| TestBinding {
                declaration: reviewed(d),
                requirement_ids: vec!["REQ"],
                test: "zero",
                property: Property::Always(invariant),
                formula: "G Zero",
                scope: SCOPE,
                assumptions: vec![],
            })
            .collect(),
        facts: facts
            .into_iter()
            .map(|d| FactBinding {
                declaration: reviewed(d),
                correspondence: "M",
            })
            .collect(),
        ..Mapping::default()
    }
}

#[test]
fn module_names_are_compared_without_comments_and_spaces() {
    let body = "{ var x: int action init = x' = 0 action a = x' = 1 action step = any { a }
  invariant t = x >= 0 }\n";
    let select = |module| Selection {
        module,
        init: "init",
        step: "step",
        properties: &["t"],
        excluded: &[],
    };
    for name in ["A::B", "A /* comment */ :: B", "A ::\n B"] {
        let text = format!("module A {body}module {name} {body}module A::C {body}");
        let inventory = read_inventory(FILE, &text, &select("A::B")).unwrap();
        assert_eq!(
            inventory.declarations[0].location.line,
            2 + name.matches('\n').count() + 1
        );
        assert_eq!(
            read_inventory(FILE, &text, &select("B")),
            Err(QuintError::MissingModule)
        );
        // The comparison also finds a repetition that is written in another way.
        let twice = format!("{text}module A::B {body}");
        assert!(matches!(
            read_inventory(FILE, &twice, &select("A::B")),
            Err(QuintError::DuplicateModule { .. })
        ));
    }
}

#[test]
fn documented_corners_of_the_source_structure() {
    let module = |before: &str, step: &str| {
        format!("{before} invariant t = x >= 0 var x: int action init = x' = 0 action a() = x' = 1 action step = {step} }}\n")
    };
    // A star ends an import, so `invariant` begins the next declaration.
    let text = module("module k { val z = 1 } module m { import k.*", "any { a }");
    let inventory = read(&text, &["t"], &[]).unwrap();
    assert!(inventory.declarations.iter().any(|d| d.id == "import k.*"));
    // The name of an `assume` is a definition.
    let text = module("module m { assume t = true", "any { a }");
    assert_eq!(
        read(&text, &["t"], &[]),
        Err(QuintError::DuplicateDefinition {
            line: 1,
            first_line: 1
        })
    );
    // An empty parameter list is no list, and the step has no redundant parentheses.
    for (step, reason) in [
        ("any { a }", None),
        (
            "any { (a) }",
            Some("the step is not `any` of distinct named actions of this module"),
        ),
        (
            "(any { a })",
            Some("the step is not `any` of distinct named actions of this module"),
        ),
    ] {
        let text = module("module m {", step);
        let inventory = read(&text, &["t"], &[]).unwrap();
        match reason {
            Some(reason) => is_unsupported(&inventory, "step", reason),
            None => assert_eq!(*meaning(&inventory, "a"), Meaning::Fact { role: "branch" }),
        }
    }
    // A comment at the end of the file needs a line break, and `#!` is only read at the start.
    for (text, line) in [
        (format!("{}// end", module("module m {", "any { a }")), 2),
        (format!("\n#!/x\n{}", module("module m {", "any { a }")), 2),
        (format!(" #!/x\n{}", module("module m {", "any { a }")), 1),
    ] {
        assert_eq!(
            read(&text, &["t"], &[]),
            Err(QuintError::UnsupportedSyntax { line })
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
