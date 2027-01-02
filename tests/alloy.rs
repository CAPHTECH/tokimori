//! Conformance tests for the Alloy adapter.
//!
//! Expected meanings come from the rules in `docs/alloy.md`, which follow the Alloy 6 semantics.
//! The traces marked as recorded come from Alloy 6.2.0, `alloy exec -t xml -c '*'` with SAT4J.
#![cfg(feature = "alloy")]

use tokimori::alloy::*;
use tokimori::mapping::{
    Assumption, Category, Declaration, Idling, Inventory, Location, Meaning, Property, Scope,
    Source, Subject,
};
use tokimori::{
    atom, check_fair_with_options, check_with_options, CheckOptions, FairVerdict, Fairness, Lasso,
    Model, Path, ReplayError, Step, TerminalSemantics,
};

#[path = "../examples/alloy/dispatch.rs"]
mod dispatch;
#[path = "support/mapping.rs"]
mod support;

use dispatch::{reviewed_mapping, trace, Action, Atom, Dispatch, State, FAIR_TEXT, FILE, TEXT};

fn check(label: &str) -> Command<'_> {
    Command {
        kind: CommandKind::Check,
        label,
    }
}

fn run(label: &str) -> Command<'_> {
    Command {
        kind: CommandKind::Run,
        label,
    }
}

fn module(text: &str) -> Module<'_> {
    Module {
        file: FILE,
        revision: "r1",
        text,
    }
}

fn read<'a>(text: &'a str, command: Command<'_>, idling: Idling) -> Inventory<'a> {
    extract(&module(text), command, idling)
        .unwrap_or_else(|error| panic!("{error:?} for {command:?} in\n{text}"))
}

fn find<'a, 'i>(inventory: &'i Inventory<'a>, id: &str) -> &'i Declaration<'a> {
    let mut found = inventory.declarations.iter().filter(|d| d.id == id);
    let declaration = found.next().unwrap_or_else(|| panic!("no {id}"));
    assert!(found.next().is_none(), "{id} is repeated");
    declaration
}

fn is_unsupported(meaning: &Meaning<'_>) -> bool {
    matches!(meaning, Meaning::Unsupported { reason } if !reason.trim().is_empty())
}

fn role<'a>(declaration: &Declaration<'a>) -> &'a str {
    match declaration.meaning {
        Meaning::Fact { role } => role,
        ref other => panic!("{} is {other:?}", declaration.id),
    }
}

fn scope(idling: Idling) -> Scope {
    Scope {
        terminal: TerminalSemantics::InfinitePathsOnly,
        idling,
    }
}

// --- Reading a module ---

#[test]
fn inventory_lists_everything_the_command_depends_on() {
    let inventory = read(FAIR_TEXT, check("TakenIsDelivered"), Idling::AtEveryState);
    assert_eq!(
        inventory.sources,
        [Source {
            file: FILE,
            revision: "r1"
        }]
    );
    let property = Meaning::Property {
        property: Property::Response {
            trigger: "Taken",
            response: "Delivered",
        },
        scope: scope(Idling::AtEveryState),
    };
    let justice = Meaning::Assumption {
        assumption: Assumption::Justice("Idle"),
        applies_to: vec!["TakenIsDelivered"],
    };
    let fact = |role| Meaning::Fact { role };
    // `Exclusive` occurs only in an assertion and commands that are not selected.
    let expected = [
        ("Job", 5, fact("signature")),
        ("Worker", 6, fact("signature")),
        ("Done", 7, fact("signature")),
        ("Taken", 10, fact("predicate")),
        ("Delivered", 11, fact("predicate")),
        ("Idle", 12, fact("predicate")),
        ("take", 14, fact("predicate")),
        ("finish", 21, fact("predicate")),
        ("recall", 26, fact("predicate")),
        ("wait", 32, fact("predicate")),
        ("Start", 37, fact("initial constraint")),
        ("Steps", 38, fact("step constraint")),
        ("TakenIsDelivered", 43, property),
        ("ReturnToIdle", 61, justice),
        ("$command", 52, fact("check command")),
        ("$scope", 52, fact("signature scope")),
        ("$steps", 52, fact("time horizon")),
        ("$int", 52, fact("default integer bitwidth")),
    ];
    let rows = inventory
        .declarations
        .iter()
        .map(|d| (d.id, d.location.line, d.meaning.clone()))
        .collect::<Vec<_>>();
    assert_eq!(rows, expected);
    for declaration in &inventory.declarations {
        assert_eq!(declaration.location.file, FILE);
        assert!(declaration.requirement_ids.is_empty());
        if declaration.text.starts_with("default: ") {
            continue;
        }
        let rest = FAIR_TEXT
            .lines()
            .skip(declaration.location.line - 1)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(rest.contains(declaration.text), "{}", declaration.id);
    }
    // Comments before an item and blank lines are not part of it.
    assert_eq!(
        find(&inventory, "finish").text,
        "pred finish[w: Worker] {\n  some w.job\n  job' = job - (Worker -> w.job)\n  Done' = Done + w.job\n}"
    );
}

#[test]
fn reviewed_mapping_passes_the_shared_controls() {
    let inventory = read(FAIR_TEXT, check("TakenIsDelivered"), Idling::AtEveryState);
    support::assert_shared_controls(&inventory, &reviewed_mapping());
}

/// A review of one command does not cover the same assertion with other bounds.
#[test]
fn changed_bounds_make_the_review_stale() {
    let reviewed = reviewed_mapping();
    let original = "check TakenIsDelivered for exactly 1 Job, exactly 1 Worker, 5 steps";
    for (command, stale) in [
        (
            "check TakenIsDelivered for exactly 1 Job, exactly 2 Worker, 5 steps",
            vec!["$command", "$scope"],
        ),
        (
            "check TakenIsDelivered for exactly 1 Job, exactly 1 Worker, 6 steps",
            vec!["$command", "$scope", "$steps"],
        ),
        (
            "check TakenIsDelivered for exactly 1 Job, exactly 1 Worker",
            vec!["$command", "$scope", "$steps"],
        ),
        (
            "check TakenIsDelivered for exactly 1 Job, exactly 1 Worker, 5 steps, 5 int",
            vec!["$command", "$scope", "$int"],
        ),
    ] {
        let text = FAIR_TEXT.replace(original, command);
        assert_ne!(text, FAIR_TEXT);
        let inventory = read(&text, check("TakenIsDelivered"), Idling::AtEveryState);
        let rows = support::rows(&inventory, &reviewed);
        let expected = stale
            .iter()
            .map(|id| (Category::Stale, Subject::Declaration, Some(*id), None))
            .collect::<Vec<_>>();
        assert_eq!(rows, expected, "{command}");
    }
}

#[test]
fn bounds_are_recorded_with_visible_defaults() {
    const SCOPE: &str = "default: 3 for each top-level signature without its own bound";
    const STEPS: &str = "default: 1..10 steps";
    const INT: &str = "default: 4 int";
    for (bounds, scope, steps, int) in [
        ("", SCOPE, STEPS, INT),
        (" for 2", "2", STEPS, INT),
        // Without a number or a signature entry, Alloy still uses 3.
        (" for 5 steps", SCOPE, "5 steps", INT),
        (" for 5 int", SCOPE, STEPS, "5 int"),
        (" for 5 int, 2 steps", SCOPE, "2 steps", "5 int"),
        (" for 3 but 5 Int", "3 but 5 Int", STEPS, "5 Int"),
        (
            " for 3 but exactly 2 B, 2..4 steps",
            "3 but exactly 2 B, 2..4 steps",
            "2..4 steps",
            INT,
        ),
        (
            " for exactly 4 steps, 1 A, 2 B",
            "exactly 4 steps, 1 A, 2 B",
            "exactly 4 steps",
            INT,
        ),
        (" for 2 A, 1 B expect 0", "2 A, 1 B", STEPS, INT),
        (" expect 1", SCOPE, STEPS, INT),
    ] {
        let text = format!(
            "var sig A {{}} sig B {{}}\npred P {{ some A }}\nassert S {{ always P }}\n\nx: check S{bounds}\n"
        );
        let inventory = read(&text, check("x"), Idling::AsModeled);
        let tail = &inventory.declarations[inventory.declarations.len() - 4..];
        assert_eq!(
            tail.iter().map(|d| (d.id, d.text)).collect::<Vec<_>>(),
            [
                ("$command", format!("x: check S{bounds}").as_str()),
                ("$scope", scope),
                ("$steps", steps),
                ("$int", int),
            ],
            "{bounds}"
        );
        assert!(tail.iter().all(|d| d.location.line == 5));
        let default = |text: &str| text.starts_with("default: ");
        for (declaration, explicit, implicit) in [
            (&tail[1], "signature scope", "default signature scope"),
            (&tail[2], "time horizon", "default time horizon"),
            (&tail[3], "integer bitwidth", "default integer bitwidth"),
        ] {
            let expected = if default(declaration.text) {
                implicit
            } else {
                explicit
            };
            assert_eq!(role(declaration), expected, "{bounds}");
        }
    }
}

/// The expected sizes come from Alloy 6.2.0. `tools/check_alloy.py` repeats the main cases.
#[test]
fn a_scope_is_recorded_only_if_it_is_effective() {
    let unsupported = [
        // Mandatory extensions raise the scope of their parent, at every level.
        ("sig A {} one sig B, C extends A {}", " for exactly 1 A"),
        ("sig A {} one sig B, C, D, E extends A {}", ""),
        ("sig A {} one sig B, C extends A {}", " for 1"),
        ("sig A {} one sig B, C extends A {}", " for 1 but 5 steps"),
        ("sig A {} sig B extends A {}", " for 2 A, exactly 3 B"),
        (
            "sig A {} sig B, C extends A {}",
            " for 1 but exactly 2 B, exactly 2 C",
        ),
        ("sig A {} sig M extends A {} one sig B, C extends M {}", " for 1"),
        (
            "sig A {} abstract sig M extends A {} one sig X, Y, Z extends M {}",
            " for 2",
        ),
        ("abstract sig A {} sig B extends A {}", " for 1 A, exactly 2 B"),
        // An abstract signature leaves a difference to its remaining extension.
        (
            "abstract sig A {} lone sig L extends A {} sig B extends A {}",
            " for 3",
        ),
        ("abstract sig A {} sig B, C extends A {}", " for 3 but 1 B"),
        ("abstract sig A {} one sig L extends A {} sig B extends A {}", ""),
        (
            "abstract sig A {} abstract sig M extends A {} lone sig X, Y extends M {} sig B extends A {}",
            " for 3",
        ),
        // The difference can depend on the order of the declarations. Alloy 6.2.0 admits an atom in
        // both `X` and `Y` only in the second order.
        (
            "abstract sig A {} lone sig L extends A {} abstract sig M extends A {} lone sig X, Y extends M {}",
            " for 2 A",
        ),
        (
            "abstract sig M extends A {} lone sig X, Y extends M {} abstract sig A {} lone sig L extends A {}",
            " for 2 A",
        ),
        // The number arrives through a parent with one extension. Alloy 6.2.0 excludes an atom in
        // both `X` and `Y` in the first order and admits it in the second.
        (
            "abstract sig A {} abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {} lone sig X, Y extends N {}",
            " for 2 A",
        ),
        (
            "abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {} lone sig X, Y extends N {} abstract sig A {}",
            " for 2 A",
        ),
        (
            "abstract sig A {} abstract sig B extends A {} abstract sig M extends B {} lone sig L extends M {} abstract sig N extends M {} lone sig X, Y extends N {}",
            " for 3 but exactly 2 A",
        ),
        (
            "abstract lone sig A {} abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {} lone sig X, Y extends N {}",
            " for 3",
        ),
        (
            "abstract sig A {} abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {} lone sig X, Y extends N {}",
            " for 3 but 2 M",
        ),
        // The Analyzer rejects these.
        ("sig A {} sig B {}", " for 2 A"),
        ("sig A {} sig B in A {}", " for 3 but 1 B"),
        ("sig A {} sig B in A {} sig C extends B {}", " for 3"),
        ("sig A extends B {} sig B extends A {}", " for 3"),
        ("sig A {} sig B extends Missing {}", " for 3"),
    ];
    let supported = [
        ("sig A {} sig B {}", " for 3 but 2 A"),
        ("sig A {} sig B in A {}", " for 2"),
        ("sig A {} one sig B {} lone sig C {}", " for 2 A"),
        ("sig A {} one sig B, C extends A {}", " for 2"),
        ("sig A {} one sig B, C, D extends A {}", ""),
        ("sig A {} lone sig L extends A {} sig B extends A {}", " for 1"),
        ("sig A {} sig B, C extends A {}", " for 2 but exactly 1 B"),
        ("sig A {} sig B extends A {}", " for 2 A, 3 B"),
        ("abstract sig A {} sig B, C extends A {}", " for 2"),
        // The extensions alone determine the size of an enumeration.
        ("abstract sig A {} one sig B, C, D, E extends A {}", ""),
        ("abstract sig A {} one sig B, C, D, E extends A {}", " for 2"),
        ("abstract sig A {} sig B, C extends A {}", " for 2 B, 2 C"),
        (
            "abstract sig A {} abstract sig M extends A {} one sig X, Y extends M {} one sig Z extends A {}",
            " for 1",
        ),
        // Without an entry for `A`, or with one extension, no difference arises.
        (
            "abstract sig A {} lone sig L extends A {} abstract sig M extends A {} lone sig X, Y extends M {}",
            " for 2",
        ),
        (
            "abstract sig A {} abstract sig M extends A {} lone sig X, Y extends M {}",
            " for 2 A",
        ),
        (
            "abstract sig A {} lone sig L extends A {} abstract sig M extends A {} lone sig X, Y extends M {}",
            " for 2 A, 2 M",
        ),
        // No number comes from above, or the numbers below leave no extension without one.
        (
            "abstract sig A {} abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {} lone sig X, Y extends N {}",
            " for 2",
        ),
        (
            "abstract sig A {} abstract sig M extends A {} lone sig L extends M {} abstract sig N extends M {} lone sig X, Y extends N {}",
            " for 2 A, 2 N",
        ),
        (
            "abstract sig A {} abstract sig M extends A {} sig L, N extends M {} sig X, Y extends N {}",
            " for 2 A",
        ),
        // Alloy itself rejects an entry that contradicts a multiplicity.
        ("sig A {} one sig B {}", " for 3 but 3 B"),
        ("sig A {} lone sig B {}", " for 3 but 2 B"),
        ("sig A {} some sig B {}", " for 3 but 0 B"),
    ];
    let scope_of = |signatures: &str, bounds: &str| {
        let text = format!(
            "{signatures}\npred P {{ some A }}\nassert S {{ always P }}\ncheck S{bounds}\n"
        );
        let inventory = read(&text, check("S"), Idling::AsModeled);
        let scope = find(&inventory, "$scope");
        match scope.meaning {
            Meaning::Fact { .. } => true,
            ref other => {
                assert!(is_unsupported(other));
                false
            }
        }
    };
    for (signatures, bounds) in unsupported {
        assert!(!scope_of(signatures, bounds), "{signatures}{bounds}");
    }
    for (signatures, bounds) in supported {
        assert!(scope_of(signatures, bounds), "{signatures}{bounds}");
    }
}

/// Alloy 6.2.0 rejects a horizon for a static command and reports none for the default.
#[test]
fn a_static_command_has_no_recorded_horizon() {
    let steps = |text: &str| {
        let inventory = read(text, run("x"), Idling::AsModeled);
        let steps = find(&inventory, "$steps");
        (steps.text.to_owned(), is_unsupported(&steps.meaning))
    };
    for (text, expected) in [
        ("sig A {} x: run { some A }", "default: undetermined"),
        ("sig A {} x: run { some A } for 3 but 5 steps", "5 steps"),
        // Alloy does not follow the call when it decides whether the command is static.
        (
            "sig A {} pred T { always some A } fact F { T } x: run { some A } for 2 steps",
            "2 steps",
        ),
        (
            "sig A {} assert T { always some A } x: run { some A }",
            "default: undetermined",
        ),
    ] {
        assert_eq!(steps(text), (expected.to_owned(), true), "{text}");
    }
    for (text, expected) in [
        (
            "sig A {} x: run { eventually some A }",
            "default: 1..10 steps",
        ),
        (
            "sig A { var f: lone A } x: run { some A } for 2 steps",
            "2 steps",
        ),
        (
            "sig A {} fact F { always some A } x: run { some A }",
            "default: 1..10 steps",
        ),
        (
            "sig A {} pred T { eventually some A } x: run T",
            "default: 1..10 steps",
        ),
    ] {
        assert_eq!(steps(text), (expected.to_owned(), false), "{text}");
    }
}

/// Predicates over one state, one over two states, and one whose temporal part is indirect.
const PREDICATES: &str = "\
var sig A {}
pred P { some A }
pred Q[] { no A }
pred With[a: A] { a in A }
pred Moves { A' != A }
pred Indirect { Moves }
pred Later { eventually P }
pred Next { after P }
";

fn property_of(body: &str) -> Meaning<'static> {
    let text = format!("{PREDICATES}assert S {{ {body} }}\ncheck S\n").leak();
    let inventory = read(text, check("S"), Idling::AsModeled);
    let declaration = find(&inventory, "S");
    assert_eq!(declaration.location.line, 9);
    assert_eq!(declaration.text, format!("assert S {{ {body} }}"));
    declaration.meaning.clone()
}

#[test]
fn supported_assertions_become_properties() {
    for (body, property) in [
        ("always P", Property::Always("P")),
        ("always Q[]", Property::Always("Q")),
        ("eventually P[ ]", Property::Eventually("P")),
        ("always eventually P", Property::InfinitelyOften("P")),
        (
            "always (P implies eventually Q)",
            Property::Response {
                trigger: "P",
                response: "Q",
            },
        ),
        (
            "always\n(P[] => // one of two spellings\n eventually Q[])",
            Property::Response {
                trigger: "P",
                response: "Q",
            },
        ),
    ] {
        let expected = Meaning::Property {
            property,
            scope: scope(Idling::AsModeled),
        };
        assert_eq!(property_of(body), expected, "{body}");
    }
}

#[test]
fn other_assertions_are_unsupported() {
    for body in [
        "",
        "P",
        "some A",
        "not P",
        "always not P",
        "always some A",
        "always (P)",
        "always P and eventually Q",
        "always P always Q",
        "eventually always P",
        "always always P",
        "P until Q",
        "after P",
        "P ; Q",
        "always (P implies after Q)",
        "always (P implies Q)",
        // `always` binds more tightly than `implies`.
        "always P implies eventually Q",
        "always (P implies eventually Q) or Q",
        // Fairness in an antecedent.
        "(always eventually P) implies (always eventually Q)",
        // Not a predicate without parameters, or not declared here.
        "always With",
        "always With[A]",
        "always A",
        "always Missing",
        // The predicate observes more than one state.
        "always Moves",
        "always Indirect",
        "always (P implies eventually Indirect)",
        "eventually Later",
    ] {
        assert!(is_unsupported(&property_of(body)), "{body}");
    }
}

#[test]
fn facts_are_classified_by_their_temporal_form() {
    let fact_of = |body: &str, label| {
        let text = format!(
            "{PREDICATES}fact F {{ {body} }}\nassert S {{ always P }}\nassert T {{ P }}\ncheck S\ncheck T\n"
        )
        .leak();
        let inventory = read(text, check(label), Idling::AsModeled);
        find(&inventory, "F").meaning.clone()
    };
    for (body, role) in [
        ("", "initial constraint"),
        ("P", "initial constraint"),
        ("some A and not With[A]", "initial constraint"),
        ("always P", "step constraint"),
        ("always Indirect[]", "step constraint"),
        ("always (A' = A or Next)", "step constraint"),
        ("always { P\n Moves }", "step constraint"),
    ] {
        assert_eq!(fact_of(body, "S"), Meaning::Fact { role }, "{body}");
    }
    // The assumption restricts the command's target even if the target itself is unsupported.
    for target in ["S", "T"] {
        for body in ["always eventually Q", "always eventually Q[]"] {
            assert_eq!(
                fact_of(body, target),
                Meaning::Assumption {
                    assumption: Assumption::Justice("Q"),
                    applies_to: vec![target],
                }
            );
        }
    }
    for body in [
        "eventually P",
        "always eventually Moves",
        "always eventually some A",
        "always eventually P and Q",
        "always (eventually P)",
        "(eventually always P) implies (always eventually Moves)",
        // This constrains only the first step.
        "Moves",
        "A' = A",
        "P always Q",
        "always Later",
        "Later",
        "always P implies Q",
        "always (P) or Q",
        "always some A",
        "always (once P)",
        "always (P until Q)",
        "always (P; Q)",
    ] {
        assert!(is_unsupported(&fact_of(body, "S")), "{body}");
    }
}

/// `A''` relates a state to the one after the next. Alloy 6.2.0 confirms that arguments and `let`
/// are substituted, and that the prime binds more tightly than `.`, `+`, `~`, `#` and `->`.
#[test]
fn a_step_constraint_observes_one_step() {
    const CALLABLES: &str = "\
sig T { var n: lone T }
var sig A in T {}
pred P { some A }
pred Changes[x: set T] { x' != x }
pred NextSome[x: set T] { after some x }
pred Some[x: set T] { some x }
fun next_of[x: set T]: set T { x' }
fun next_a: set T { A' }
fun plain: set T { A }
pred Both[x, y: set T] { some x' and some y' }
fun both_of[x, y: set T]: set T { x' + y' }
fun pairs[x: set T]: T -> T { x' -> T }
fun meet[x, y: set T]: set T { x & y }
pred Within[x: { a, b: T | a = b }] { some x' }
pred Counted[i: Int, x: set T] { some i and some x' }
pred Nested { A'' = A }
pred Calls { Nested }
";
    let meaning = |body: &str| {
        let text =
            format!("{CALLABLES}fact F {{ always {body} }}\nassert S {{ always P }}\ncheck S\n")
                .leak();
        find(&read(text, check("S"), Idling::AsModeled), "F")
            .meaning
            .clone()
    };
    for body in [
        "(A' = A and n' = n)",
        "(all t: T | t.n' = t.n or t.n'.n' = t)",
        "(some A' + T.n' and no ~n')",
        "(plain' = A)",
        "(Changes[A] or Changes[T.n])",
        "(Changes[plain] or next_a = A or A' = next_of[T])",
        "(Some[A'] or some next_of[A])",
        "(all x: A' | x in A)",
        "(after P)",
        "(P or after (some A))",
        "(NextSome[A] or A' = A)",
        "(let x = A | some x)",
        "(Both[A, T.n] or this/Both[this/A, T - (A & T)] and both_of[A, A] = A)",
        "(Counted[#A, T.^n] or Counted[1, A + meet[A, this/plain]])",
        "(all a: T, b: A | Both[a, b.~n])",
        "(one t: T | t.n' != t and { x: A' | x in A } = A => no A')",
        "(A'.(pairs[A]) = T)",
        "(next_a[] = A and meet[A', T] = A)",
    ] {
        assert_eq!(
            meaning(body),
            Meaning::Fact {
                role: "step constraint"
            },
            "{body}"
        );
    }
    for body in [
        "(A'' = A)",
        "(A' ' = A)",
        "((A')' = A)",
        "((A + T.n')' = A)",
        "((A + T)' = A)",
        "((T.n[A'])' = A)",
        "(next_a' = A)",
        "((next_of[A])' = A)",
        "(after after P)",
        "(after (A' = A))",
        "(after not (after P))",
        "(after P or after some A)",
        "(after Changes[A])",
        "(A' = A or after P)",
        "(let x = A' | x' = A)",
        "(let x = A' | Changes[x])",
        // The argument is substituted into the predicate.
        "(Changes[A'])",
        "(NextSome[A'])",
        "(Changes[next_a])",
        "(some next_of[next_of[A]])",
        "(A'.Changes)",
        "((Changes)[A'])",
        // A partial call can take its next argument from elsewhere.
        "((Both[A])[A'])",
        "(A'.(Both[A]))",
        "(Both[A][A'])",
        "((both_of[A])[A'] = A)",
        "((Both[A])[A])",
        "(Both[A][A])",
        "(pairs[A][A'] = T)",
        // The quantifier is one argument with a comma. Alloy 6.2.0 reads the first two as `some A''`.
        "((Counted[sum a, b: T | 1])[A'])",
        "((Counted[sum a, b: T { 1 }])[A'])",
        "((Counted[#{ a, b: T | a = b }])[A'])",
        "((Counted[(sum a, b: T { 1 })])[A'])",
        "((Counted[meet[A, T]])[A'])",
        // Arguments outside the list of accepted parts. Alloy itself rejects some of these.
        "(Changes[{ t: T | t in A }])",
        "(Changes[let x = A | x])",
        "(Changes[n[A]])",
        "(Changes[meet[A]])",
        "(Changes[meet[A][T]])",
        "(Changes[(A, T)])",
        "(Changes[A => T else A])",
        "(Changes[])",
        "(Both[A, ])",
        "(Both[A, T, T])",
        "(Counted[A = T, A])",
        // The comma belongs to the type of the only parameter.
        "(Within[n])",
        "(next_a[A] = A)",
        "(meet'[A, T] = A)",
        "(other/Changes[A])",
        // Symbols outside the list, and `let` without a next-state binding.
        "(@A' = A)",
        "(let x = A | x' = x)",
        "(other/A' = A)",
        "(A'.this/next_of[A] = A)",
        // Harmless here, but the guide excludes every dot before the name.
        "(some n.next_of[A])",
        // Alloy rejects these, and the adapter must not read past an end.
        "(Both[A, A, A, A, A])",
        "(Both[A, (), A])",
        "'",
        "/",
        "Nested",
        "Calls",
        "(Calls or A' = A)",
    ] {
        assert!(is_unsupported(&meaning(body)), "{body}");
    }
    // A signature's constraints follow the same rules.
    for (constraint, supported) in [
        ("link' = link", true),
        ("link'' = link", false),
        ("after after some link", false),
        ("Twice", false),
    ] {
        let text = format!(
            "sig B {{ var link: lone B }} {{ {constraint} }}\npred Twice {{ link'' = link }}\n\
             pred P {{ some B }}\nassert S {{ always P }}\ncheck S\n"
        );
        let inventory = read(&text, check("S"), Idling::AsModeled);
        let meaning = &find(&inventory, "B").meaning;
        assert_eq!(is_unsupported(meaning), !supported, "{constraint}");
    }
}

/// Alloy 6.2.0 finds no example for the first fact, although the facts are consistent and `P` is
/// reachable without it.
#[test]
fn unsupported_constraints_prevent_reachability() {
    for (declaration, reachable) in [
        ("fact J { always eventually (Q) }", false),
        ("fact J { always eventually Q }", false),
        ("fact J { eventually Q }", false),
        ("fact J { always (A'' = A) }", false),
        // Alloy 6.2.0 reads the first fact as `A'' = A`.
        (
            "pred c[i: Int, x: set A] { x' = A }\nfact J { always ((c[sum a, b: A { 1 }])[A']) }",
            false,
        ),
        (
            "pred c[x: set A] { x' = A }\nfact J { always (c[A]) }",
            true,
        ),
        ("sig B { var f: lone B } { always eventually no f }", false),
        ("fact J { always (A' = A or no A) }", true),
        // A predicate that nothing uses does not matter.
        ("pred J { always eventually Q }", true),
    ] {
        let text = format!(
            "var sig A {{}}\npred P {{ some A }}\npred Q {{ no A }}\n{declaration}\nx: run {{ eventually P }}\n"
        );
        let inventory = read(&text, run("x"), Idling::AtEveryState);
        let meaning = &find(&inventory, "x").meaning;
        let expected = Meaning::Property {
            property: Property::Reachable("P"),
            scope: scope(Idling::AtEveryState),
        };
        assert_eq!(*meaning == expected, reachable, "{declaration}");
        assert_eq!(is_unsupported(meaning), !reachable, "{declaration}");
    }
}

#[test]
fn signatures_keep_their_constraints_and_reject_liveness() {
    let text = "\
abstract var sig Base {}
one sig Left, Right extends Base { var link: lone Base } { some link => link' = link }
sig Both in Left + Right {}
sig Hungry {} { eventually some Both }
pred P { some Base }
assert S { always P }
check S for 3
";
    let inventory = read(text, check("S"), Idling::AsModeled);
    for id in ["Base", "Left", "Right", "Both"] {
        assert_eq!(role(find(&inventory, id)), "signature");
    }
    let (left, right) = (find(&inventory, "Left"), find(&inventory, "Right"));
    assert_eq!((left.text, left.location), (right.text, right.location));
    assert_eq!(left.text, text.lines().nth(1).unwrap());
    assert!(is_unsupported(&find(&inventory, "Hungry").meaning));
}

#[test]
fn dependencies_are_followed_and_the_rest_is_left_out() {
    let text = "\
module path/to/names
var sig A {}
fun next: set A { A' }
fun first[s: set A]: lone A { { a: s | a in next } }
pred Uses { some first[A] }
pred Unused { eventually some A }
pred P { some A }
fact Start { no A }
fact Steps { always Uses }
assert S { always P }
assert Other { eventually Unused }
check S for 3
check Other for 3
run {} for 3
";
    let inventory = read(text, check("S"), Idling::AsModeled);
    let ids = inventory
        .declarations
        .iter()
        .map(|d| d.id)
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "A", "next", "first", "Uses", "P", "Start", "Steps", "S", "$command", "$scope",
            "$steps", "$int"
        ]
    );
    assert_eq!(role(find(&inventory, "next")), "function");
    assert_eq!(role(find(&inventory, "Steps")), "step constraint");
}

#[test]
fn runs_are_reachability_only_when_every_prefix_can_continue() {
    let goal = |text: &'static str, label: &'static str, id: &str, idling| {
        let inventory = read(text, run(label), idling);
        assert_eq!(role(find(&inventory, "$command")), "run command");
        find(&inventory, id).clone()
    };
    const RUNS: &str = "\
var sig A {}
pred P { some A }
pred reach { eventually P }
run reach for 2
named: run reach for 3
block: run { eventually P }
  for 4
empty: run {}
now: run P
again: run { always eventually P }
always1: run { always P }
pred some_a[a: A] { eventually P }
witness: run some_a
";
    let reachable = Meaning::Property {
        property: Property::Reachable("P"),
        scope: scope(Idling::AtEveryState),
    };
    for (label, id, line, text) in [
        ("reach", "reach", 3, "pred reach { eventually P }"),
        ("named", "reach", 3, "pred reach { eventually P }"),
        ("block", "block", 6, "{ eventually P }"),
    ] {
        let declaration = goal(RUNS, label, id, Idling::AtEveryState);
        assert_eq!(declaration.meaning, reachable, "{label}");
        assert_eq!((declaration.location.line, declaration.text), (line, text));
        // The example lies on an infinite trace, which a finite path might not have.
        let declaration = goal(RUNS, label, id, Idling::AsModeled);
        assert!(is_unsupported(&declaration.meaning), "{label}");
    }
    for (label, id) in [
        ("empty", "empty"),
        ("now", "P"),
        ("again", "again"),
        ("always1", "always1"),
        // A target with parameters asks for a witness.
        ("witness", "some_a"),
    ] {
        let declaration = goal(RUNS, label, id, Idling::AtEveryState);
        assert!(is_unsupported(&declaration.meaning), "{label}");
    }
    // A justice fact selects fair traces, and reachability has no fairness.
    assert_eq!(
        goal(TEXT, "delivery", "delivery", Idling::AtEveryState).meaning,
        Meaning::Property {
            property: Property::Reachable("Delivered"),
            scope: scope(Idling::AtEveryState),
        }
    );
    let fair = read(FAIR_TEXT, run("delivery"), Idling::AtEveryState);
    assert!(is_unsupported(&find(&fair, "delivery").meaning));
    assert_eq!(
        find(&fair, "ReturnToIdle").meaning,
        Meaning::Assumption {
            assumption: Assumption::Justice("Idle"),
            applies_to: vec!["delivery"],
        }
    );
    // A block comes right before its command.
    let position = |id| fair.declarations.iter().position(|d| d.id == id).unwrap();
    assert_eq!(position("delivery") + 1, position("$command"));
}

#[test]
fn a_check_can_use_a_block() {
    let text = "sig A {}\npred P { some A }\nlabel: check { always P } for 2\n";
    let inventory = read(text, check("label"), Idling::AsModeled);
    let declaration = find(&inventory, "label");
    assert_eq!(declaration.text, "{ always P }");
    assert_eq!(
        declaration.meaning,
        Meaning::Property {
            property: Property::Always("P"),
            scope: scope(Idling::AsModeled),
        }
    );
}

#[test]
fn commands_are_selected_by_kind_and_label() {
    let text = "\
sig A {}
pred P { some A }
assert S { always P }
check S for 2
check S for 3
wide: check S for 4
wide: run P for 5
run {}
";
    assert_eq!(
        extract(&module(text), check("S"), Idling::AsModeled),
        Err(ExtractError::AmbiguousCommand {
            first_line: 4,
            line: 5
        })
    );
    for (command, expected) in [
        (check("wide"), "wide: check S for 4"),
        (run("wide"), "wide: run P for 5"),
    ] {
        let inventory = read(text, command, Idling::AsModeled);
        assert_eq!(find(&inventory, "$command").text, expected);
    }
    for command in [run("S"), run("P"), check("P"), run(""), run("run$1")] {
        assert_eq!(
            extract(&module(text), command, Idling::AsModeled),
            Err(ExtractError::CommandNotFound),
            "{command:?}"
        );
    }
    assert_eq!(
        extract(&module(" \n"), check("S"), Idling::AsModeled),
        Err(ExtractError::CommandNotFound)
    );
}

#[test]
fn comments_and_line_endings_keep_positions() {
    let text = "\
/* sig Hidden {
   } */ module m -- a header
sig A {} // sig B {}
pred P { some A -- }
}
// trailing
assert S { always P } check S for 2 -- expect 1
";
    for (text, newline) in [
        (text.to_owned(), "\n"),
        (text.replace('\n', "\r\n"), "\r\n"),
    ] {
        let inventory = read(&text, check("S"), Idling::AsModeled);
        let rows = inventory
            .declarations
            .iter()
            .map(|d| (d.id, d.location.line, d.text.to_owned()))
            .collect::<Vec<_>>();
        assert_eq!(
            rows[..4],
            [
                ("A", 3, "sig A {}".to_owned()),
                ("P", 4, format!("pred P {{ some A -- }}{newline}}}")),
                ("S", 7, "assert S { always P }".to_owned()),
                ("$command", 7, "check S for 2".to_owned()),
            ]
        );
    }
}

#[test]
fn text_outside_the_grammar_is_an_error_at_its_first_token() {
    let valid = "sig A {}\npred P { some A }\nassert S { always P }\n";
    for (extra, token) in [
        // Declarations that bring in text or names the inventory would not show.
        ("open util/ordering[A]", "open"),
        ("enum Color { Red }", "enum"),
        ("private pred X {}", "private"),
        ("let x = A", "let"),
        ("fact { no A }", "{"),
        ("fact \"name\" { no A }", "\""),
        // Forms outside the subset.
        ("pred X() { some A }", "("),
        ("pred A.foo[] { some A }", "."),
        ("var var sig B {}", "var"),
        ("one lone sig B {}", "lone"),
        ("sig B = A {}", "="),
        ("sig B", "B"),
        ("module late", "module"),
        ("pred bad$name {}", "$"),
        ("pred X { some x: seq A | P }", "seq"),
        ("sig B { name: String }", "String"),
        ("pred X { some é }", "é"),
        // Brackets and comments that do not close.
        ("pred X { some (A }", "}"),
        ("pred X { some A", "{"),
        ("/* open", "/*"),
        ("}", "}"),
        // Commands.
        ("check S for 3 but", "but"),
        ("check S for A", "A"),
        ("check S for 3 but 1..2 A", "A"),
        ("check S for 3 but 1.. steps", "steps"),
        ("check S for 3 but 2 A, exactly 1 A", "exactly"),
        ("check S for 3 but 4 steps, 5 steps", "5"),
        ("check S for 3 but 4 int, 5 Int", "5"),
        ("check S for 3 but exactly 4 int", "int"),
        ("check S for 3 but 0 steps", "0"),
        ("check S for 3 but 0..5 steps", "0"),
        ("fun f: {}", "{"),
        ("pred X {} // note\r more", "\r"),
        ("check S for 3 but 4..2 steps", "4"),
        ("check S for 3 expect 2", "2"),
        ("check S for 3 => run P", "=>"),
        ("x: assert T {}", "assert"),
    ] {
        let text = format!("{valid}\n{extra}\n");
        assert_eq!(
            extract(&module(&text), check("S"), Idling::AsModeled),
            Err(ExtractError::Unsupported { line: 5, token }),
            "{extra}"
        );
    }
    assert_eq!(
        extract(
            &module("module m[X]\nsig A {}"),
            check("S"),
            Idling::AsModeled
        ),
        Err(ExtractError::Unsupported {
            line: 1,
            token: "["
        })
    );
}

#[test]
fn names_and_provenance_are_checked() {
    let valid = "sig A {}\npred P { some A }\nassert S { always P }\n";
    for (extra, name, first_line) in [
        ("pred A {}", "A", 1),
        ("fact P { no A }", "P", 2),
        ("sig B, B {}", "B", 5),
        ("S: run {}", "S", 3),
    ] {
        let text = format!("{valid}\n{extra}\n");
        assert_eq!(
            extract(&module(&text), check("S"), Idling::AsModeled),
            Err(ExtractError::DuplicateName {
                line: 5,
                name,
                first_line
            }),
            "{extra}"
        );
    }
    for (extra, name) in [
        ("check P", "P"),
        ("check Missing", "Missing"),
        ("run S", "S"),
        ("check S for 2 Missing", "Missing"),
        ("check S for 2 P", "P"),
    ] {
        let text = format!("{valid}\n{extra}\n");
        assert_eq!(
            extract(&module(&text), check("S"), Idling::AsModeled),
            Err(ExtractError::UnknownName { line: 5, name }),
            "{extra}"
        );
    }
    // Grammar errors come before names, and repeated names before unknown ones.
    let errors = "run Nowhere\nsig A {}\nsig A {}\n";
    assert_eq!(
        extract(&module(errors), run("Nowhere"), Idling::AsModeled),
        Err(ExtractError::DuplicateName {
            line: 3,
            name: "A",
            first_line: 2
        })
    );
    let errors = format!("{errors}enum B {{}}\n");
    assert_eq!(
        extract(&module(&errors), run("Nowhere"), Idling::AsModeled),
        Err(ExtractError::Unsupported {
            line: 4,
            token: "enum"
        })
    );
    for (field, file, revision) in [("file", " ", "r1"), ("revision", FILE, "")] {
        let module = Module {
            file,
            revision,
            text: "enum",
        };
        assert_eq!(
            extract(&module, check("S"), Idling::AsModeled),
            Err(ExtractError::EmptyField { field })
        );
    }
}

// --- Importing a trace ---

const ONE: Dispatch = Dispatch {
    workers: 1,
    jobs: 1,
};
const TWO: Dispatch = Dispatch {
    workers: 2,
    jobs: 1,
};

/// Recorded for `check TakenIsDelivered`. The worker keeps the job forever.
fn kept() -> Instance<'static> {
    trace(
        CommandKind::Check,
        "TakenIsDelivered",
        1,
        &[(&[], false), (&[0], false)],
        1,
    )
}

/// Recorded for `pair: check OneHolder`. Both workers hold the job.
fn pair() -> Instance<'static> {
    let states: [(&[usize], bool); 3] = [(&[], false), (&[1], false), (&[0, 1], false)];
    trace(CommandKind::Check, "pair", 2, &states, 2)
}

/// Recorded for `recurring: run …`. Its cycle has two states and closes with a recall.
fn recurring() -> Instance<'static> {
    let states: [(&[usize], bool); 3] = [(&[], false), (&[0], false), (&[], true)];
    trace(CommandKind::Run, "recurring", 1, &states, 1)
}

/// Recorded for `handover: run …`. Either worker can have delivered the job.
fn handover() -> Instance<'static> {
    let states: [(&[usize], bool); 4] =
        [(&[], false), (&[1], false), (&[0, 1], false), (&[], true)];
    trace(CommandKind::Run, "handover", 2, &states, 3)
}

type Imported = Result<Finding<State, Action>, ImportError>;

fn import_with(
    model: &Dispatch,
    instance: &Instance<'_>,
    evidence: impl Fn(usize) -> Option<Action>,
) -> Imported {
    import(
        model,
        instance.command,
        instance,
        |valuation| model.states(valuation),
        evidence,
    )
}

fn actions(steps: &[Action]) -> Vec<Step<Action>> {
    steps.iter().copied().map(Step::Action).collect()
}

/// Evaluates a property on the infinite word of a lasso, without the checker.
fn holds_on(model: &Dispatch, lasso: &Lasso<State, Action>, property: &Property<'_>) -> bool {
    let word = &lasso.path.states[..lasso.path.steps.len()];
    let cycle = &word[lasso.loop_start..];
    let at = |state: &State, predicate: &str| {
        let atom = match predicate {
            "Exclusive" => Atom::Exclusive,
            "Taken" => Atom::Taken,
            "Delivered" => Atom::Delivered,
            "Idle" => Atom::Idle,
            _ => panic!("{predicate}"),
        };
        model.holds(state, &atom)
    };
    match *property {
        Property::Always(p) => word.iter().all(|s| at(s, p)),
        Property::Eventually(p) | Property::Reachable(p) => word.iter().any(|s| at(s, p)),
        Property::InfinitelyOften(p) => cycle.iter().any(|s| at(s, p)),
        Property::Response { trigger, response } => (0..word.len()).all(|i| {
            !at(&word[i], trigger) || word[i..].iter().chain(cycle).any(|s| at(s, response))
        }),
        _ => panic!("{property:?}"),
    }
}

fn property(text: &'static str, command: Command<'_>, id: &str) -> Property<'static> {
    match &find(&read(text, command, Idling::AtEveryState), id).meaning {
        Meaning::Property { property, .. } => property.clone(),
        other => panic!("{id} is {other:?}"),
    }
}

#[test]
fn counterexamples_replay_and_violate_the_extracted_property() {
    for (model, instance, id, steps, loop_start) in [
        (
            ONE,
            kept(),
            "TakenIsDelivered",
            vec![Action::Take(0, 0), Action::Wait],
            1,
        ),
        (
            TWO,
            pair(),
            "OneHolder",
            vec![Action::Take(1, 0), Action::Take(0, 0), Action::Wait],
            2,
        ),
    ] {
        let Ok(Finding::Counterexample(lasso)) = import_with(&model, &instance, |_| None) else {
            panic!("expected a counterexample for {id}");
        };
        assert_eq!(lasso.path.steps, actions(&steps));
        assert_eq!(lasso.loop_start, loop_start);
        assert_eq!(lasso.replay(&model), Ok(()));
        assert!(!holds_on(
            &model,
            &lasso,
            &property(TEXT, instance.command, id)
        ));
    }
}

#[test]
fn examples_keep_the_loop_entry_and_the_closing_transition() {
    let Ok(Finding::Example(lasso)) = import_with(&ONE, &recurring(), |_| None) else {
        panic!("expected an example");
    };
    let state = |held, done| State {
        held: vec![held],
        done: vec![done],
    };
    let expected = Lasso {
        path: Path {
            states: vec![
                state(None, false),
                state(Some(0), false),
                state(None, true),
                state(Some(0), false),
            ],
            steps: actions(&[Action::Take(0, 0), Action::Finish(0), Action::Recall(0, 0)]),
        },
        loop_start: 1,
    };
    assert_eq!(lasso, expected);
    assert_eq!(lasso.replay(&ONE), Ok(()));
    for (property, expected) in [
        (Property::InfinitelyOften("Taken"), true),
        (Property::InfinitelyOften("Delivered"), true),
        (Property::Always("Idle"), false),
        (property(TEXT, run("delivery"), "delivery"), true),
    ] {
        assert_eq!(holds_on(&ONE, &lasso, &property), expected, "{property:?}");
    }
}

#[test]
fn several_possible_actions_need_evidence() {
    let imported = import_with(&TWO, &handover(), |_| None);
    assert_eq!(imported, Err(ImportError::AmbiguousStep { step: 2 }));

    let taken = [Action::Take(1, 0), Action::Take(0, 0)];
    for finish in [Action::Finish(0), Action::Finish(1)] {
        let imported = import_with(&TWO, &handover(), |step| (step == 2).then_some(finish));
        let Ok(Finding::Example(lasso)) = imported else {
            panic!("{finish:?} should resolve the step: {imported:?}");
        };
        assert_eq!(
            lasso.path.steps,
            actions(&[taken[0], taken[1], finish, Action::Wait])
        );
        assert_eq!(lasso.replay(&TWO), Ok(()));
    }
    // Evidence must be possible, also where it is not needed.
    for (wrong, action) in [(2, Action::Wait), (0, Action::Take(0, 0)), (3, taken[0])] {
        let imported = import_with(&TWO, &handover(), |step| match step {
            _ if step == wrong => Some(action),
            2 => Some(Action::Finish(0)),
            _ => None,
        });
        assert_eq!(imported, Err(ImportError::ActionMismatch { step: wrong }));
    }
}

/// Runs the adapter on a model written as a list of edges between numbered states.
struct Graph(&'static [(usize, char, usize)]);

impl Model for Graph {
    type State = usize;
    type Action = char;
    type Atom = ();

    fn initial(&self) -> Vec<usize> {
        vec![0]
    }

    fn successors(&self, state: &usize) -> Vec<(char, usize)> {
        let edges = self.0.iter().filter(|(source, ..)| source == state);
        edges
            .map(|(_, action, target)| (*action, *target))
            .collect()
    }

    fn holds(&self, _: &usize, _: &()) -> bool {
        false
    }
}

fn walk(graph: &Graph, states: &[usize], loop_start: usize) -> Result<Vec<char>, ImportError> {
    let atoms = ["S$0", "S$1", "S$2"];
    let instance = Instance {
        command: run("walk"),
        atoms: atoms.to_vec(),
        states: states
            .iter()
            .map(|state| Valuation {
                relations: vec![Relation {
                    name: "At",
                    mutable: true,
                    tuples: vec![vec![atoms[*state]]],
                }],
            })
            .collect(),
        loop_start,
    };
    let state = |valuation: &Valuation<'_>| {
        let atom = valuation.get("At").unwrap().tuples[0][0];
        vec![atoms.iter().position(|name| *name == atom).unwrap()]
    };
    import(graph, run("walk"), &instance, state, |_| None).map(|finding| {
        let Finding::Example(lasso) = finding else {
            panic!("a run gives an example");
        };
        assert_eq!(lasso.path.states.len(), states.len() + 1);
        assert_eq!(lasso.path.states.last(), Some(&states[loop_start]));
        assert_eq!(lasso.replay(graph), Ok(()));
        lasso
            .path
            .steps
            .into_iter()
            .map(|step| match step {
                Step::Action(action) => action,
                Step::Stutter => panic!("the adapter adds no stutter"),
            })
            .collect()
    })
}

#[test]
fn steps_come_only_from_model_transitions() {
    let graph = Graph(&[(0, 'a', 1), (0, 'a', 1), (1, 'b', 0), (1, 'c', 1)]);
    // Equal successors are one transition.
    assert_eq!(walk(&graph, &[0, 1], 1), Ok(vec!['a', 'c']));
    assert_eq!(walk(&graph, &[0, 1], 0), Ok(vec!['a', 'b']));
    // The closing step is checked like any other.
    assert_eq!(
        walk(&Graph(&[(0, 'a', 1)]), &[0, 1], 0),
        Err(ImportError::MissingTransition { step: 1 })
    );
    assert_eq!(
        walk(&Graph(&[(0, 'a', 1), (1, 'b', 0), (1, 'c', 0)]), &[0, 1], 0),
        Err(ImportError::AmbiguousStep { step: 1 })
    );
    // A terminal state does not idle by itself.
    assert_eq!(
        walk(&Graph(&[(0, 'a', 1)]), &[0, 1], 1),
        Err(ImportError::MissingTransition { step: 1 })
    );
    assert_eq!(
        walk(&graph, &[0, 2], 1),
        Err(ImportError::MissingTransition { step: 0 })
    );
    assert_eq!(
        walk(&graph, &[1], 0),
        Err(ImportError::Replay(ReplayError::InvalidInitial))
    );
}

#[test]
fn malformed_instances_are_rejected() {
    type Edit = fn(&mut Instance<'static>);
    let named = |relation: &str| relation.to_owned();
    let cases: [(Edit, ImportError); 12] = [
        (
            |i| {
                i.states.clear();
                i.loop_start = 0;
            },
            ImportError::EmptyTrace,
        ),
        (
            |i| i.loop_start = 3,
            ImportError::InvalidLoopStart { index: 3 },
        ),
        (
            |i| i.atoms.push("Job$0"),
            ImportError::DuplicateAtom {
                atom: "Job$0".to_owned(),
            },
        ),
        (
            |i| {
                let copy = i.states[1].relations[3].clone();
                i.states[1].relations.push(copy);
            },
            ImportError::DuplicateRelation {
                state: 1,
                relation: named("Done"),
            },
        ),
        (
            |i| {
                i.states[2].relations.pop();
            },
            ImportError::RelationMismatch {
                state: 2,
                relation: named("Done"),
            },
        ),
        (
            |i| i.states[1].relations[3].name = "Gone",
            ImportError::RelationMismatch {
                state: 1,
                relation: named("Gone"),
            },
        ),
        (
            |i| i.states[1].relations[3].mutable = false,
            ImportError::RelationMismatch {
                state: 1,
                relation: named("Done"),
            },
        ),
        (
            |i| i.states[0].relations[3].tuples.push(vec![]),
            ImportError::InvalidTuple {
                state: 0,
                relation: named("Done"),
            },
        ),
        (
            |i| i.states[1].relations[0].tuples[0].push("Job$0"),
            ImportError::InvalidTuple {
                state: 1,
                relation: named("Job"),
            },
        ),
        // An atom that appears only after the trace has started.
        (
            |i| i.states[2].relations[3].tuples = vec![vec!["Job$1"]],
            ImportError::UnknownAtom {
                state: 2,
                relation: named("Done"),
                atom: "Job$1".to_owned(),
            },
        ),
        // A listed atom that leaves an immutable signature.
        (
            |i| i.states[1].relations[1].tuples[0][0] = "Job$0",
            ImportError::ChangedConstant {
                state: 1,
                relation: named("Worker"),
            },
        ),
        (
            |i| i.states[2].relations[1].tuples.clear(),
            ImportError::ChangedConstant {
                state: 2,
                relation: named("Worker"),
            },
        ),
    ];
    for (index, (edit, expected)) in cases.into_iter().enumerate() {
        let mut instance = recurring();
        edit(&mut instance);
        // Structural checks come before the mapping functions.
        let imported = import(
            &ONE,
            instance.command,
            &instance,
            |_| panic!("case {index} reached the state mapping"),
            |_| None,
        );
        assert_eq!(imported, Err(expected), "case {index}");
    }
}

#[test]
fn relation_and_tuple_order_do_not_matter() {
    let mut instance = pair();
    instance.atoms.reverse();
    instance.states[1].relations.reverse();
    for relation in &mut instance.states[2].relations {
        relation.tuples.reverse();
        let copy = relation.tuples.first().cloned();
        relation.tuples.extend(copy.filter(|_| !relation.mutable));
    }
    // A set has no repeated tuples, so the copy in an immutable signature changes nothing.
    let imported = import(
        &TWO,
        instance.command,
        &instance,
        |valuation| {
            let mut valuation = valuation.clone();
            for relation in &mut valuation.relations {
                relation.tuples.sort_unstable();
                relation.tuples.dedup();
            }
            TWO.states(&valuation)
        },
        |_| None,
    );
    assert_eq!(imported, import_with(&TWO, &pair(), |_| None));
}

#[test]
fn the_state_mapping_must_be_unique() {
    let instance = recurring();
    for (copies, expected) in [
        (0, ImportError::MissingState { state: 1 }),
        (2, ImportError::AmbiguousState { state: 1 }),
    ] {
        let imported = import(
            &ONE,
            instance.command,
            &instance,
            |valuation| {
                let states = ONE.states(valuation);
                let copies = if states[0].held[0].is_some() {
                    copies
                } else {
                    1
                };
                vec![states[0].clone(); copies]
            },
            |_| None,
        );
        assert_eq!(imported, Err(expected));
    }
    // The model for one worker does not represent a trace with two.
    assert_eq!(
        import_with(&ONE, &pair(), |_| None),
        Err(ImportError::MissingState { state: 0 })
    );
}

/// The adapter does not know declared arities, so the reviewed mapping must match whole tuples.
#[test]
fn the_dispatch_mapping_accepts_exact_tuples_only() {
    type Edit = fn(&mut Instance<'static>);
    let cases: [Edit; 7] = [
        // `Worker.job` loses or gains a column in every state.
        |i| i.states[1].relations[2].tuples = vec![vec!["Worker$0"]],
        |i| i.states[1].relations[2].tuples = vec![vec!["Worker$0", "Job$0", "Job$0"]],
        |i| i.states[2].relations[3].tuples = vec![vec!["Job$0", "Job$0"]],
        |i| {
            for state in &mut i.states {
                state.relations[0].tuples = vec![vec!["Job$0", "Worker$0"]];
            }
        },
        |i| {
            for state in &mut i.states {
                state.relations[1].tuples = vec![vec!["Worker$0", "Job$0"]];
            }
        },
        // A listed atom that the signature does not contain.
        |i| {
            i.atoms.push("Worker$1");
            i.states[1].relations[2].tuples = vec![vec!["Worker$1", "Job$0"]];
        },
        |i| i.states[1].relations[2].tuples = vec![vec!["Job$0", "Worker$0"]],
    ];
    for (index, edit) in cases.into_iter().enumerate() {
        let mut instance = recurring();
        edit(&mut instance);
        let imported = import_with(&ONE, &instance, |_| None);
        assert!(
            matches!(imported, Err(ImportError::MissingState { .. })),
            "case {index}: {imported:?}"
        );
    }
}

#[test]
fn an_instance_belongs_to_one_command() {
    let instance = kept();
    for expected in [check("OneHolder"), run("TakenIsDelivered")] {
        let imported = import(
            &ONE,
            expected,
            &instance,
            |valuation| ONE.states(valuation),
            |_| None,
        );
        assert_eq!(imported, Err(ImportError::CommandMismatch));
    }
}

// --- The Rust side of the comparison in docs/alloy.md ---

fn options() -> CheckOptions {
    CheckOptions {
        terminal: TerminalSemantics::InfinitePathsOnly,
        ..CheckOptions::default()
    }
}

#[test]
fn the_number_of_workers_decides_exclusive_holding() {
    let formula = atom(Atom::Exclusive).globally();
    assert_eq!(
        check_with_options(&ONE, &formula, options()),
        Ok(FairVerdict::Holds)
    );
    // The Analyzer finds nothing with two workers and a horizon of 2 steps. The shortest
    // counterexample has three states.
    let Ok(FairVerdict::Violated(lasso)) = check_with_options(&TWO, &formula, options()) else {
        panic!("two workers can take the same job");
    };
    assert!(!holds_on(&TWO, &lasso, &Property::Always("Exclusive")));
}

#[test]
fn taken_jobs_are_delivered() {
    let formula = atom(Atom::Taken)
        .implies(atom(Atom::Delivered).eventually())
        .globally();
    let verdict = |fairness: &[Fairness<Atom, Action>]| {
        check_fair_with_options(&ONE, &formula, fairness, options()).unwrap()
    };
    assert_eq!(
        verdict(&[Fairness::Justice(Atom::Idle)]),
        FairVerdict::Holds
    );
    let FairVerdict::Violated(lasso) = verdict(&[]) else {
        panic!("a worker can keep the job");
    };
    let property = property(TEXT, check("TakenIsDelivered"), "TakenIsDelivered");
    assert!(!holds_on(&ONE, &lasso, &property));
}

#[test]
fn locations_name_the_module() {
    let inventory = read(TEXT, run("handover"), Idling::AtEveryState);
    let declaration = find(&inventory, "handover");
    assert_eq!(
        declaration.location,
        Location {
            file: FILE,
            line: 58
        }
    );
    assert!(is_unsupported(&declaration.meaning));
}
