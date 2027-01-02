//! Reviewed inputs for `tokimori::generate`.
//!
//! The models are in `tests/generated/`, and the checked-in output is next to them. The
//! `generate` example and `tests/generate.rs` read these inputs.
#![allow(dead_code)]

use tokimori::generate::{Config, ExpectedTrigger, Trigger};
use tokimori::mapping::*;
use tokimori::{Limits, TerminalSemantics};

#[path = "mapping.rs"]
pub mod mapping;

/// Everything that one generated file depends on.
pub type Input = (Inventory<'static>, Mapping<'static>, Config<'static>);

/// The inventory shared by every adapter. `Eventually` under strong fairness, and `Never`.
pub fn worker() -> Input {
    let (inventory, mapping) = mapping::standalone();
    let config = Config {
        imports: vec!["use crate::worker::{Action, Scheduler, State};"],
        ..Config::default()
    };
    (inventory, mapping, config)
}

/// The scheduler in xiryu's language. The worker model implements it.
#[cfg(feature = "xiryu")]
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

/// The inventory comes from the xiryu adapter. The mapping is written by hand.
#[cfg(feature = "xiryu")]
pub fn xiryu() -> Input {
    use tokimori::xiryu::{extract_inventory, Source as Xiryu};

    let (file, version) = ("scheduler.dsl", "v1");
    let inventory = extract_inventory(&Xiryu {
        file,
        version,
        text: SCHEDULER,
    })
    .expect("the scheduler is in the supported profile");
    let reviewed = |id, line, text| Reviewed {
        id,
        location: Location { file, line },
        text,
    };
    let fact = |id, line, text, correspondence| FactBinding {
        declaration: reviewed(id, line, text),
        correspondence,
    };
    let mapping = Mapping {
        model: "Scheduler",
        sources: vec![Source {
            file,
            revision: version,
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
            test: "scheduler_finishes",
            property: Property::Eventually("done"),
            formula: "F Done",
            scope: Scope {
                terminal: TerminalSemantics::InfinitePathsOnly,
                idling: Idling::AsModeled,
            },
            assumptions: vec!["A_TAKE"],
        }],
        assumptions: vec![AssumptionBinding {
            declaration: reviewed("A_TAKE", 13, "strong_fair take"),
            assumption: Assumption::Strong("take"),
        }],
        facts: vec![
            fact("initial", 4, "initial ready", "initial returns Ready"),
            fact("wait", 6, "transition wait: ready -> busy", "Wait at Ready"),
            fact("back", 7, "transition back: busy -> ready", "Retry at Busy"),
            fact("take", 8, "transition take: ready -> done", "Take at Ready"),
            fact("hold", 9, "transition hold: done -> done", "Hold at Done"),
        ],
    };
    (inventory, mapping, worker().2)
}

const POLICY: &str = "policy.txt";
const OUTBOX: &str = "outbox.txt";

/// The other property forms and fairness kinds, all trigger classifications and explicit idling.
pub fn outbox() -> Input {
    let declaration = |id, file, line, text, meaning| Declaration {
        id,
        requirement_ids: match id {
            "P-CAPACITY" => vec!["REQ-MEMORY", "REQ-SAFETY"],
            "O-START" => vec!["REQ-OPERATION"],
            _ => vec![],
        },
        location: Location { file, line },
        text,
        meaning,
    };
    let property = |property| Meaning::Property {
        property,
        scope: Scope {
            terminal: TerminalSemantics::Stutter,
            idling: Idling::AtEveryState,
        },
    };
    let assume = |assumption, applies_to| Meaning::Assumption {
        assumption,
        applies_to,
    };
    let inventory = Inventory {
        sources: vec![
            Source {
                file: POLICY,
                revision: "2026-11",
            },
            Source {
                file: OUTBOX,
                revision: "r12",
            },
        ],
        declarations: vec![
            declaration(
                "P-CAPACITY",
                POLICY,
                4,
                "The outbox holds at most one message.",
                property(Property::Always("within capacity")),
            ),
            declaration(
                "P-ONCE",
                POLICY,
                5,
                "No message is delivered twice.",
                property(Property::Never("duplicated")),
            ),
            declaration(
                "P-RETRACT",
                POLICY,
                6,
                "A message that is delivered twice is eventually retracted.",
                property(Property::Response {
                    trigger: "duplicated",
                    response: "retracted",
                }),
            ),
            declaration(
                "O-START",
                OUTBOX,
                2,
                "The outbox starts empty.",
                Meaning::Fact { role: "initial" },
            ),
            declaration(
                "O-OPERATED",
                OUTBOX,
                4,
                "The outbox runs again and again.",
                assume(
                    Assumption::Justice("running"),
                    vec!["O-SETTLES", "O-RESTART"],
                ),
            ),
            declaration(
                "O-SEND",
                OUTBOX,
                5,
                "A message that stays queued is sent.",
                assume(Assumption::Weak("send"), vec!["O-DELIVERY", "O-SETTLES"]),
            ),
            declaration(
                "O-ACK",
                OUTBOX,
                6,
                "A message that is sent again and again is acknowledged.",
                assume(Assumption::Strong("ack"), vec!["O-SETTLES", "O-DELIVERY"]),
            ),
            declaration(
                "O-DELIVERY",
                OUTBOX,
                8,
                "Every queued message is eventually delivered,\neven after a \"failed\" attempt.",
                property(Property::Response {
                    trigger: "queued",
                    response: "delivered",
                }),
            ),
            declaration(
                "O-SETTLES",
                OUTBOX,
                10,
                "The outbox settles again and again.",
                property(Property::InfinitelyOften("settled")),
            ),
            declaration(
                "O-RESTART",
                OUTBOX,
                11,
                "An outbox that halts runs again later.",
                property(Property::Response {
                    trigger: "halted",
                    response: "running",
                }),
            ),
            declaration(
                "O-HALT",
                OUTBOX,
                12,
                "An operator can halt the outbox.",
                property(Property::Reachable("halted")),
            ),
        ],
    };

    let find = |id| {
        let found = inventory.declarations.iter().find(|d| d.id == id);
        found.expect("a declared ID")
    };
    let reviewed = |id| {
        let Declaration {
            id, location, text, ..
        } = *find(id);
        Reviewed { id, location, text }
    };
    let test = |id, requirement_ids, test, formula, assumptions| {
        let Meaning::Property { property, scope } = find(id).meaning.clone() else {
            panic!("{id} is not a property")
        };
        TestBinding {
            declaration: reviewed(id),
            requirement_ids,
            test,
            property,
            formula,
            scope,
            assumptions,
        }
    };
    let assumption = |id, assumption| AssumptionBinding {
        declaration: reviewed(id),
        assumption,
    };
    let predicate = |predicate, atom, observation| PredicateMapping {
        predicate,
        atom,
        observation,
    };
    let mapping = Mapping {
        model: "Outbox { capacity: 1 }",
        sources: inventory.sources.clone(),
        predicates: vec![
            predicate(
                "within capacity",
                "Seen::WithinCapacity",
                "held against capacity",
            ),
            predicate("duplicated", "Seen::Duplicated", "the delivered copies"),
            predicate("retracted", "Seen::Retracted", "the delivered copies"),
            predicate("queued", "Seen::In(Phase::Queued)", "the current phase"),
            predicate(
                "delivered",
                "Seen::In(Phase::Delivered)",
                "the current phase",
            ),
            predicate("settled", "Seen::Settled", "the current phase"),
            predicate("halted", "Seen::In(Phase::Halted)", "the current phase"),
            predicate("running", "Seen::Running", "the current phase"),
        ],
        actions: vec![
            ActionMapping {
                action: "send",
                rust: "Action::Send",
                enabled: "a Send successor at Queued",
                taken: "the Send step to Sending",
            },
            ActionMapping {
                action: "ack",
                rust: "Action::Ack",
                enabled: "an Ack successor at Sending",
                taken: "the Ack step to Delivered",
            },
        ],
        tests: vec![
            test(
                "P-CAPACITY",
                vec!["REQ-SAFETY", "REQ-MEMORY"],
                "outbox_stays_within_capacity",
                "G WithinCapacity",
                vec![],
            ),
            test(
                "P-ONCE",
                vec!["REQ-ONCE"],
                "messages_are_never_duplicated",
                "G !Duplicated",
                vec![],
            ),
            test(
                "P-RETRACT",
                vec!["REQ-ONCE"],
                "duplicates_are_retracted",
                "G(Duplicated -> F Retracted)",
                vec![],
            ),
            test(
                "O-DELIVERY",
                vec!["REQ-DELIVERY"],
                "queued_messages_are_delivered",
                "G(Queued -> F Delivered)",
                vec!["O-ACK", "O-SEND"],
            ),
            test(
                "O-SETTLES",
                vec!["REQ-DELIVERY"],
                "outbox_settles_repeatedly",
                "G F Settled",
                vec!["O-OPERATED", "O-SEND", "O-ACK"],
            ),
            test(
                "O-RESTART",
                vec!["REQ-OPERATION"],
                "halted_outbox_runs_again",
                "G(Halted -> F Running)",
                vec!["O-OPERATED"],
            ),
            test(
                "O-HALT",
                vec!["REQ-OPERATION"],
                "outbox_can_halt",
                "find_state(Halted)",
                vec![],
            ),
        ],
        assumptions: vec![
            assumption("O-OPERATED", Assumption::Justice("running")),
            assumption("O-SEND", Assumption::Weak("send")),
            assumption("O-ACK", Assumption::Strong("ack")),
        ],
        facts: vec![FactBinding {
            declaration: reviewed("O-START"),
            correspondence: "Outbox::initial returns Empty",
        }],
    };

    let expect = |declaration, trigger| ExpectedTrigger {
        declaration,
        trigger,
    };
    let config = Config {
        imports: vec!["use crate::outbox::{Action, Outbox, Phase, Seen};"],
        triggers: vec![
            expect("O-DELIVERY", Trigger::ReachableOnFairExecution),
            // Duplicates are forbidden, so nothing needs to be retracted.
            expect("P-RETRACT", Trigger::Unreachable),
            // A halted outbox never runs again. The assumption excludes every such execution.
            expect("O-RESTART", Trigger::ReachableWithoutFairContinuation),
        ],
        limits: Limits {
            model_states: Some(100),
            ..Limits::default()
        },
    };
    (inventory, mapping, config)
}

/// Text that would leave a comment or a string literal if it were copied unescaped.
pub const HOSTILE: &str =
    "a\"; */ \\\r\n}\nfn b() {}\t\u{0}\u{7f}\u{85}\u{ad}\u{61c}\u{200b}\u{200f}\u{2028}\u{202e}\
     \u{2060}\u{2069}\u{206f}\u{feff}\u{e0001}\u{e007f} {x} 配達 é 🦀";

/// The outbox inputs with [`HOSTILE`] in every free text and in some names of each kind.
pub fn hostile() -> Input {
    let (mut inventory, mut mapping, config) = outbox();
    for source in inventory.sources.iter_mut().chain(&mut mapping.sources) {
        source.revision = HOSTILE;
        if source.file == POLICY {
            source.file = HOSTILE;
        }
    }
    for declaration in &mut inventory.declarations {
        declaration.text = HOSTILE;
        if declaration.location.file == POLICY {
            declaration.location.file = HOSTILE;
        }
        if declaration.id == "P-ONCE" {
            declaration.id = HOSTILE;
        }
        match &mut declaration.meaning {
            Meaning::Fact { role } => *role = HOSTILE,
            Meaning::Assumption {
                assumption: Assumption::Weak(action),
                ..
            } => *action = HOSTILE,
            Meaning::Property {
                property: Property::Always(predicate),
                ..
            } => *predicate = HOSTILE,
            _ => {}
        }
    }
    let review = |reviewed: &mut Reviewed<'static>| {
        reviewed.text = HOSTILE;
        if reviewed.location.file == POLICY {
            reviewed.location.file = HOSTILE;
        }
        if reviewed.id == "P-ONCE" {
            reviewed.id = HOSTILE;
        }
    };
    for test in &mut mapping.tests {
        review(&mut test.declaration);
        test.formula = HOSTILE;
        if let Property::Always(predicate) = &mut test.property {
            *predicate = HOSTILE;
        }
        if test.test == "messages_are_never_duplicated" {
            test.requirement_ids = vec![HOSTILE];
        }
    }
    for binding in &mut mapping.assumptions {
        review(&mut binding.declaration);
        if let Assumption::Weak(action) = &mut binding.assumption {
            *action = HOSTILE;
        }
    }
    for fact in &mut mapping.facts {
        review(&mut fact.declaration);
        fact.correspondence = HOSTILE;
    }
    for row in &mut mapping.predicates {
        row.observation = HOSTILE;
        if row.predicate == "within capacity" {
            row.predicate = HOSTILE;
        }
    }
    for row in &mut mapping.actions {
        (row.enabled, row.taken) = (HOSTILE, HOSTILE);
        if row.action == "send" {
            row.action = HOSTILE;
        }
    }
    (inventory, mapping, config)
}
