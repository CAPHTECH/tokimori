//! Read Alloy 6 modules into mapping inventories and import Alloy traces.
//!
//! Enable the `alloy` feature to use this module. It adds no dependencies and never runs the
//! Alloy Analyzer.
//!
//! [`extract`] reads a documented subset of one module and one command into an
//! [`Inventory`]. [`import`] turns a lasso trace found by the Analyzer into a replayed
//! [`Lasso`] of a Rust [`Model`]. See the
//! [adapter guide](https://github.com/CAPHTECH/tokimori/blob/main/docs/alloy.md) for the grammar
//! and the limits of bounded results.
//!
//! ```
//! use tokimori::alloy::{extract, Command, CommandKind, Module};
//! use tokimori::mapping::{Idling, Meaning, Property, Scope};
//! use tokimori::TerminalSemantics;
//!
//! let module = Module {
//!     file: "lamp.als",
//!     revision: "r1",
//!     text: "var lone sig Lit {}\n\
//!            pred On { some Lit }\n\
//!            assert Blinks { always eventually On }\n\
//!            check Blinks for 1 but 5 steps\n",
//! };
//! let command = Command { kind: CommandKind::Check, label: "Blinks" };
//! let inventory = extract(&module, command, Idling::AtEveryState).unwrap();
//!
//! let assertion = inventory.declarations.iter().find(|d| d.id == "Blinks").unwrap();
//! assert_eq!(assertion.location.line, 3);
//! assert_eq!(
//!     assertion.meaning,
//!     Meaning::Property {
//!         property: Property::InfinitelyOften("On"),
//!         scope: Scope {
//!             terminal: TerminalSemantics::InfinitePathsOnly,
//!             idling: Idling::AtEveryState,
//!         },
//!     },
//! );
//! let steps = inventory.declarations.iter().find(|d| d.id == "$steps").unwrap();
//! assert_eq!(steps.text, "5 steps");
//! ```

use crate::mapping::{Idling, Inventory};
use crate::{Lasso, Model, ReplayError};

mod adapter;

/// The exact text and caller-supplied provenance of one Alloy module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Module<'a> {
    /// The nonblank file label or path.
    pub file: &'a str,
    /// The nonblank revision of this text, for example a commit or a content digest.
    pub revision: &'a str,
    /// The module text, with LF or CRLF line endings.
    pub text: &'a str,
}

/// What an Alloy command searches for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandKind {
    /// `check` searches for a counterexample to an assertion.
    Check,
    /// `run` searches for an example of a predicate.
    Run,
}

/// The identity of a command in its module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Command<'a> {
    /// Whether the command checks an assertion or runs a predicate.
    pub kind: CommandKind,
    /// The label before the colon, or the name of the target if the command has no label.
    pub label: &'a str,
}

/// A module could not be read, or the command could not be selected.
///
/// Line numbers are one-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractError<'a> {
    /// The module's `file` or `revision` is empty or whitespace-only.
    EmptyField {
        /// The name of the field.
        field: &'static str,
    },
    /// The text is outside the supported grammar.
    Unsupported {
        /// The line of the token.
        line: usize,
        /// The first token that the grammar does not accept. For an unclosed bracket or comment
        /// this is the opening token. For a text that ends too early it is the last token.
        token: &'a str,
    },
    /// Two declarations that need a unique identity have the same name.
    DuplicateName {
        /// The line of the later name.
        line: usize,
        /// The repeated name.
        name: &'a str,
        /// The line of the earlier name.
        first_line: usize,
    },
    /// A command refers to an assertion, predicate or signature that the module does not declare.
    UnknownName {
        /// The line of the reference.
        line: usize,
        /// The name as written.
        name: &'a str,
    },
    /// No command has the selected kind and label.
    CommandNotFound,
    /// Several commands have the selected kind and label.
    AmbiguousCommand {
        /// The line on which the first one begins.
        first_line: usize,
        /// The line on which the second one begins.
        line: usize,
    },
}

/// Reads a module and one of its commands into an inventory.
///
/// The inventory lists every signature and fact, the predicates and functions they or the command
/// can depend on, the property the command examines, and the command with its bounds. Bounds that
/// Alloy supplies implicitly are listed too. Their IDs are `$command`, `$scope`, `$steps` and
/// `$int`. Declarations other than the property and justice facts are opaque
/// [facts](crate::mapping::Meaning::Fact), which a reviewer binds to the Rust model.
///
/// An Alloy trace is infinite, so the property's scope uses
/// [`TerminalSemantics::InfinitePathsOnly`](crate::TerminalSemantics::InfinitePathsOnly). The
/// adapter does not decide whether the facts let every state repeat. Supply that reviewed answer
/// as `idling`.
///
/// A property, fact or signature whose temporal meaning has no exact counterpart is listed as
/// [`Meaning::Unsupported`](crate::mapping::Meaning::Unsupported). So are `$scope` and `$steps` if
/// their text does not show the bound that Alloy uses. See the
/// [rules](https://github.com/CAPHTECH/tokimori/blob/main/docs/alloy.md#meanings).
///
/// # Errors
///
/// Returns the first problem in this order: a blank field, text outside the grammar, a repeated
/// name, an unknown name, and then the selection of the command. Within each kind, the earliest
/// position in the text comes first. Every item and command must follow the grammar, including the
/// ones that are not selected.
pub fn extract<'a>(
    module: &Module<'a>,
    command: Command<'_>,
    idling: Idling,
) -> Result<Inventory<'a>, ExtractError<'a>> {
    adapter::extract(module, command, idling)
}

/// One lasso trace reported by the Analyzer.
///
/// The trace has the recorded states, and the last one is followed by the state at `loop_start`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance<'a> {
    /// The command that found the trace.
    pub command: Command<'a>,
    /// Every atom that occurs in some state, without repetition.
    pub atoms: Vec<&'a str>,
    /// The valuation of each state in order.
    pub states: Vec<Valuation<'a>>,
    /// The zero-based index of the state that follows the last one.
    pub loop_start: usize,
}

/// The signatures and fields in one state of a trace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Valuation<'a> {
    /// One entry for each signature and field, in any order. Include the empty ones.
    pub relations: Vec<Relation<'a>>,
}

impl<'a> Valuation<'a> {
    /// Returns the relation with this name.
    pub fn get(&self, name: &str) -> Option<&Relation<'a>> {
        self.relations.iter().find(|relation| relation.name == name)
    }
}

/// The tuples of one signature or field in one state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation<'a> {
    /// The signature's name, or `Signature.field` for a field.
    pub name: &'a str,
    /// Whether the declaration has the `var` keyword.
    pub mutable: bool,
    /// The set of tuples, in any order. A signature has tuples of one atom.
    pub tuples: Vec<Vec<&'a str>>,
}

/// A replayed trace, labeled with what the command was looking for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding<S, A> {
    /// A `check` command found a trace that violates its assertion.
    Counterexample(Lasso<S, A>),
    /// A `run` command found a trace that satisfies its predicate.
    Example(Lasso<S, A>),
}

/// A trace could not be imported.
///
/// State and step indexes are zero-based. Step `i` leaves state `i`, so the last step is the one
/// that closes the cycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// The instance was found by another command than the expected one.
    CommandMismatch,
    /// The instance has no states.
    EmptyTrace,
    /// The loop entry is not one of the recorded states.
    InvalidLoopStart {
        /// The supplied index.
        index: usize,
    },
    /// The instance lists an atom twice.
    DuplicateAtom {
        /// The repeated atom.
        atom: String,
    },
    /// A state lists a relation twice.
    DuplicateRelation {
        /// The state index.
        state: usize,
        /// The relation's name.
        relation: String,
    },
    /// A relation is absent from this state or from the first one, or its `mutable` flag differs.
    RelationMismatch {
        /// The state index.
        state: usize,
        /// The relation's name.
        relation: String,
    },
    /// A tuple is empty, or its length differs from an earlier tuple of the relation.
    InvalidTuple {
        /// The state index.
        state: usize,
        /// The relation's name.
        relation: String,
    },
    /// A tuple contains an atom that the instance does not list.
    UnknownAtom {
        /// The state index.
        state: usize,
        /// The relation's name.
        relation: String,
        /// The atom as written in the tuple.
        atom: String,
    },
    /// A relation that is not mutable has other tuples than in the first state.
    ChangedConstant {
        /// The state index.
        state: usize,
        /// The relation's name.
        relation: String,
    },
    /// The state mapping returned no Rust state.
    MissingState {
        /// The state index.
        state: usize,
    },
    /// The state mapping returned several Rust states.
    AmbiguousState {
        /// The state index.
        state: usize,
    },
    /// The model has no transition between the two mapped states.
    MissingTransition {
        /// The step index.
        step: usize,
    },
    /// The model has transitions between the two mapped states, and none has the supplied action.
    ActionMismatch {
        /// The step index.
        step: usize,
    },
    /// Distinct actions connect the two mapped states, and no action was supplied.
    AmbiguousStep {
        /// The step index.
        step: usize,
    },
    /// The resulting lasso failed replay, for example because its first state is not initial.
    Replay(ReplayError),
}

/// Maps a trace to a lasso of a Rust model and replays it.
///
/// `expected` is the command the caller asked the Analyzer to execute. `state_fn` is the reviewed
/// mapping from a valuation to Rust states. It must be deterministic and free of side effects, and
/// return exactly one state. None and several are errors, including repeated equal states.
///
/// An Alloy trace records states and no actions. If the model has one action between two mapped
/// states, that action is used. Repeated equal successors count once. If distinct actions are
/// possible, `evidence` must supply the action for that step. It is called at most once for each step
/// and can return `None` where it knows nothing. A supplied action must always match the model.
///
/// The lasso keeps the trace's length and loop entry. Its last step closes the cycle, and its last
/// state repeats the state at `loop_start`. Every step is a real
/// [`Step::Action`](crate::Step::Action). A trace that idles needs an idling action in the model,
/// even at a terminal state.
///
/// Import establishes that the trace exists in the Rust model. Evaluating the property on it is a
/// separate step.
///
/// # Errors
///
/// Checks run in this order: the command, the trace's shape, the atoms, the relations of each
/// state in turn, the mapping of every state, every step, and replay. The first error is
/// returned. Within a state, duplicate relations come first. Mismatched ones follow in the
/// state's order, and then the ones it lacks in the first state's order. Each relation's tuples
/// and its constancy come last, in the state's order. A tuple's length is checked before its atoms.
pub fn import<M: Model>(
    model: &M,
    expected: Command<'_>,
    instance: &Instance<'_>,
    state_fn: impl Fn(&Valuation<'_>) -> Vec<M::State>,
    evidence: impl Fn(usize) -> Option<M::Action>,
) -> Result<Finding<M::State, M::Action>, ImportError>
where
    M::Action: PartialEq,
{
    adapter::import(model, expected, instance, state_fn, evidence)
}
