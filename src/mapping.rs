//! Validate reviewed mappings from specification declarations to Rust tests.
//!
//! An [`Inventory`] lists what a specification declares. A [`Mapping`] records what a reviewer
//! bound to a Rust [`Model`](crate::Model) and its tests. [`validate`] compares the two and
//! reports every missing, unknown, duplicate, stale, ambiguous, unsupported or mismatched item.
//! Build the inventory separately from the mapping so that omissions are visible.
//!
//! The types contain no specification syntax. Adapters read a language, and callers can also
//! build an inventory by hand. Validation compares caller-supplied data and runs no tests. It
//! leaves open whether a Rust expression observes the intended state and whether a property holds.
//!
//! ```
//! use tokimori::mapping::*;
//! use tokimori::TerminalSemantics;
//!
//! let scope = Scope { terminal: TerminalSemantics::Stutter, idling: Idling::AsModeled };
//! let source = Source { file: "requirements/delivery.md", revision: "r7" };
//! let property = Property::Response { trigger: "pending", response: "delivered" };
//!
//! let inventory = Inventory {
//!     sources: vec![source],
//!     declarations: vec![Declaration {
//!         id: "DELIVERY-1",
//!         requirement_ids: vec!["REQ-DELIVERY"],
//!         location: Location { file: source.file, line: 12 },
//!         text: "Every pending order is eventually delivered.",
//!         meaning: Meaning::Property { property: property.clone(), scope },
//!     }],
//! };
//! let mut mapping = Mapping {
//!     model: "Delivery",
//!     sources: vec![source],
//!     predicates: vec![
//!         PredicateMapping {
//!             predicate: "pending",
//!             atom: "Phase::Pending",
//!             observation: "the phase stored by apply",
//!         },
//!         PredicateMapping {
//!             predicate: "delivered",
//!             atom: "Phase::Done",
//!             observation: "the phase stored by apply",
//!         },
//!     ],
//!     actions: vec![],
//!     tests: vec![TestBinding {
//!         declaration: Reviewed {
//!             id: "DELIVERY-1",
//!             location: Location { file: source.file, line: 12 },
//!             text: "Every pending order is eventually delivered.",
//!         },
//!         requirement_ids: vec!["REQ-DELIVERY"],
//!         test: "pending_orders_are_delivered",
//!         property,
//!         formula: "G(Pending -> F Done)",
//!         scope,
//!         assumptions: vec![],
//!     }],
//!     assumptions: vec![],
//!     facts: vec![],
//! };
//! assert_eq!(validate(&inventory, &mapping), Ok(()));
//!
//! mapping.tests.clear();
//! let diagnostics = validate(&inventory, &mapping).unwrap_err();
//! assert_eq!(diagnostics[0].category, Category::Missing);
//! assert_eq!(diagnostics[0].declaration, Some("DELIVERY-1"));
//! ```

use std::fmt;

use crate::TerminalSemantics;

mod validate;

/// One specification source and the revision that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Source<'a> {
    /// The nonblank file label or path, unique within an inventory.
    pub file: &'a str,
    /// The nonblank revision of the source, for example a commit or a content digest.
    pub revision: &'a str,
}

/// The place where a declaration begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Location<'a> {
    /// The [`Source::file`] that contains the declaration.
    pub file: &'a str,
    /// The one-based line on which the declaration begins.
    pub line: usize,
}

/// Everything a specification declares for the selected scope, before any Rust binding.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inventory<'a> {
    /// The sources that were read.
    pub sources: Vec<Source<'a>>,
    /// Every declaration in scope. Include the ones that have no supported meaning.
    pub declarations: Vec<Declaration<'a>>,
}

/// One declaration and its meaning, independent of the specification's syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration<'a> {
    /// The identity of this declaration, unique within the inventory.
    pub id: &'a str,
    /// The logical requirement IDs recorded in the source. Leave this empty if the source has none.
    /// Otherwise the test binding of a property must name the same IDs. Facts and assumptions have
    /// no requirement IDs in the mapping.
    pub requirement_ids: Vec<&'a str>,
    /// Where the declaration begins.
    pub location: Location<'a>,
    /// The original text, which can span lines.
    pub text: &'a str,
    /// What the declaration means.
    pub meaning: Meaning<'a>,
}

/// The role of a declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meaning<'a> {
    /// A property to check, and the executions it covers.
    Property {
        /// The property over source predicates.
        property: Property<'a>,
        /// The executions covered before any fairness assumption is applied.
        scope: Scope,
    },
    /// A fairness assumption and the property declarations that depend on it.
    Assumption {
        /// The assumption over a source predicate or action.
        assumption: Assumption<'a>,
        /// The IDs of all property declarations checked under this assumption. A
        /// [`Property::Reachable`] declaration cannot be among them.
        applies_to: Vec<&'a str>,
    },
    /// A fact that fixes the model, such as an initial state, a constant or a bound.
    Fact {
        /// The nonblank role of this fact in the source, for example `initial`.
        role: &'a str,
    },
    /// A declaration whose meaning cannot be represented. It always fails validation.
    Unsupported {
        /// The nonblank reason.
        reason: &'a str,
    },
}

/// A temporal property over named source predicates.
///
/// Each string is a predicate's identity in the source. It is compared verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Property<'a> {
    /// The predicate holds at every position of every execution, `G p`.
    Always(&'a str),
    /// The predicate holds at no position of any execution, `G !p`.
    Never(&'a str),
    /// The predicate holds at some position of every execution, `F p`.
    Eventually(&'a str),
    /// The predicate holds infinitely often on every execution, `G F p`.
    InfinitelyOften(&'a str),
    /// Each trigger is answered at the same or a later position, `G(trigger -> F response)`.
    Response {
        /// The predicate that creates the obligation.
        trigger: &'a str,
        /// The predicate that discharges the obligation.
        response: &'a str,
    },
    /// Some finite path from an initial state reaches the predicate, as in
    /// [`find_state`](crate::find_state). This is existential, unlike the other forms. The path
    /// does not need an infinite continuation, so no fairness assumption can apply and the scope
    /// has no effect.
    Reachable(&'a str),
    /// A formula in some other form. Two formulas match if their text and predicate lists are
    /// identical, including the order of the predicates.
    Formula {
        /// The nonblank formula.
        text: &'a str,
        /// Every source predicate in the formula, without repetition.
        predicates: Vec<&'a str>,
    },
}

/// A fairness assumption over a source predicate or action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Assumption<'a> {
    /// The predicate holds infinitely often. See [`Fairness::Justice`](crate::Fairness::Justice).
    Justice(&'a str),
    /// The action is weakly fair. See [`Fairness::Weak`](crate::Fairness::Weak).
    Weak(&'a str),
    /// The action is strongly fair. See [`Fairness::Strong`](crate::Fairness::Strong).
    Strong(&'a str),
}

/// The executions over which a property is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scope {
    /// How a state without successors contributes to an infinite execution.
    pub terminal: TerminalSemantics,
    /// Whether an execution can also repeat a state that has successors.
    pub idling: Idling,
}

/// Whether executions include steps that leave a nonterminal state unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Idling {
    /// Only transitions declared by the model occur.
    #[default]
    AsModeled,
    /// Every state can also repeat. A Rust model needs an explicit self-loop at every state,
    /// because [`TerminalSemantics`] adds steps only at terminal states.
    AtEveryState,
}

/// The reviewed correspondence between one inventory and one Rust model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mapping<'a> {
    /// The Rust expression for the model under test.
    pub model: &'a str,
    /// The source revisions that were reviewed.
    pub sources: Vec<Source<'a>>,
    /// One row for each source predicate used by a property or a justice assumption.
    pub predicates: Vec<PredicateMapping<'a>>,
    /// One row for each source action used by a weak or strong fairness assumption.
    pub actions: Vec<ActionMapping<'a>>,
    /// One binding for each property declaration.
    pub tests: Vec<TestBinding<'a>>,
    /// One binding for each fairness assumption.
    pub assumptions: Vec<AssumptionBinding<'a>>,
    /// One binding for each fact.
    pub facts: Vec<FactBinding<'a>>,
}

/// The declaration a reviewer read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reviewed<'a> {
    /// The [`Declaration::id`].
    pub id: &'a str,
    /// The location at review time.
    pub location: Location<'a>,
    /// The verbatim text at review time.
    pub text: &'a str,
}

/// The Rust observation of a source predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PredicateMapping<'a> {
    /// The source predicate.
    pub predicate: &'a str,
    /// The Rust expression for the model's atom.
    pub atom: &'a str,
    /// The implementation state that the atom observes.
    pub observation: &'a str,
}

/// The Rust counterpart of a source action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionMapping<'a> {
    /// The source action.
    pub action: &'a str,
    /// The Rust expression for the model's action.
    pub rust: &'a str,
    /// How the model shows that the action is enabled.
    pub enabled: &'a str,
    /// How the model shows that the action occurred.
    pub taken: &'a str,
}

/// A property declaration bound to the Rust test that checks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestBinding<'a> {
    /// The declaration at review time.
    pub declaration: Reviewed<'a>,
    /// One or more logical requirement IDs. Declarations can share an ID. If the source records
    /// requirement IDs for the declaration, name the same ones in any order.
    pub requirement_ids: Vec<&'a str>,
    /// The name of the Rust test.
    pub test: &'a str,
    /// The property the test checks, over source predicates.
    pub property: Property<'a>,
    /// The Rust formula, recorded for review.
    pub formula: &'a str,
    /// The executions the test covers.
    pub scope: Scope,
    /// The IDs of every assumption declaration the test supplies to its check.
    pub assumptions: Vec<&'a str>,
}

/// An assumption declaration bound to the constraint used in Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AssumptionBinding<'a> {
    /// The declaration at review time.
    pub declaration: Reviewed<'a>,
    /// The constraint used in Rust, over the source predicate or action.
    pub assumption: Assumption<'a>,
}

/// A model fact bound to its counterpart in the Rust model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FactBinding<'a> {
    /// The declaration at review time.
    pub declaration: Reviewed<'a>,
    /// Where the Rust model establishes the same fact.
    pub correspondence: &'a str,
}

/// The kind of inconsistency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// A value is blank, or a line number is zero.
    Invalid,
    /// A required item is absent.
    Missing,
    /// An item refers to nothing in the inventory, or a row is not in use.
    Unknown,
    /// An item that must be unique is repeated.
    Duplicate,
    /// A source or a declaration changed after review.
    Stale,
    /// One source item has several Rust counterparts, or several actions share one.
    Ambiguous,
    /// The declaration has no supported meaning.
    Unsupported,
    /// A binding disagrees with its declaration, or a reference names an item of another kind.
    Mismatched,
}

/// The item that a diagnostic is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Subject<'a> {
    /// A field of the inventory, the mapping or the affected declaration or binding.
    Field(&'static str),
    /// A field of a list entry that has no declaration ID to name it.
    Row {
        /// The list, such as `mapping.actions` or `inventory.sources`.
        list: &'static str,
        /// The zero-based index of the entry.
        index: usize,
        /// The field of the entry.
        field: &'static str,
    },
    /// A source, by its file.
    Source(&'a str),
    /// The declaration as a whole.
    Declaration,
    /// The kind of binding, such as a test bound to an assumption declaration.
    Binding,
    /// The property checked by a test.
    Property,
    /// The terminal policy of a test.
    Terminal,
    /// The idling policy of a test.
    Idling,
    /// An assumption, by its declaration ID.
    Assumption(&'a str),
    /// A property declaration that an assumption applies to, by its ID.
    AppliesTo(&'a str),
    /// A source predicate.
    Predicate(&'a str),
    /// A source action.
    Action(&'a str),
}

/// One inconsistency and the declaration and test it affects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Diagnostic<'a> {
    /// The kind of inconsistency.
    pub category: Category,
    /// The item that is inconsistent.
    pub subject: Subject<'a>,
    /// The ID of the affected declaration, as written in the inventory or the binding.
    pub declaration: Option<&'a str>,
    /// The declaration's current location, if the inventory contains the declaration.
    pub location: Option<Location<'a>>,
    /// The affected test.
    pub test: Option<&'a str>,
}

/// Writes one line with the location, category, subject, declaration and test that are known.
impl fmt::Display for Diagnostic<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        validate::display(self, f)
    }
}

/// Compares an inventory with its reviewed mapping and returns the inconsistencies.
///
/// The mapping must record the current revision of each source. Each supported declaration needs
/// exactly one binding of the matching kind, with the current location and text. A test must
/// check the declared property in the declared scope and supply exactly the assumptions that
/// apply to it. Each predicate and action in use needs exactly one row, and each row must be in
/// use. Distinct actions need distinct Rust expressions. A [`Meaning::Unsupported`] declaration
/// always fails, and while there is one, unused rows are not reported. See the [rules](https://github.com/CAPHTECH/tokimori/blob/main/docs/mapping.md#rules).
///
/// Expressions, formulas, observations and facts are compared as text or only checked for
/// content. Success establishes that the records are complete and consistent. It is not a
/// model-checking verdict.
///
/// # Errors
///
/// Returns a nonempty list in a deterministic order.
pub fn validate<'a>(
    inventory: &Inventory<'a>,
    mapping: &Mapping<'a>,
) -> Result<(), Vec<Diagnostic<'a>>> {
    validate::validate(inventory, mapping)
}
