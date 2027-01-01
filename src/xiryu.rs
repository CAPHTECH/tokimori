//! Export traces and validate reviewed test bindings for xiryu's `state_machine` domain.
//!
//! Enable the `xiryu` feature to use this module. Both operations use caller-provided data.
//!
//! This example binds a declaration to a reviewed Rust check and exports an observation
//! loop from a terminal state. The source explicitly declares the matching self-loop.
//!
//! ```
//! use tokimori::xiryu::{export_trace, validate_bindings, Binding, Source};
//! use tokimori::{Lasso, Model, Path, Step};
//!
//! struct Done;
//!
//! impl Model for Done {
//!     type State = ();
//!     type Action = ();
//!     type Atom = ();
//!
//!     fn initial(&self) -> Vec<()> { vec![()] }
//!     fn successors(&self, _: &()) -> Vec<((), ())> { vec![] }
//!     fn holds(&self, _: &(), _: &()) -> bool { true }
//! }
//!
//! let source = Source {
//!     file: "delivery.dsl",
//!     version: "v1",
//!     text: "mode ltl_complete\nsteps 4\nstates Waiting, Done\ninitial Done\n\
//!            transition done_loop: Done -> Done\n\
//!            #: id: REQ_DONE\ninevitable state == Done\n",
//! };
//! let binding = Binding {
//!     requirement_id: "REQ_DONE",
//!     declaration_id: "REQ_DONE",
//!     line: 7,
//!     declaration: "inevitable state == Done",
//!     test_name: "done_is_inevitable",
//!     rust_formula: "atom(()).eventually()",
//!     observations: "The model is initialized at Done",
//! };
//! validate_bindings(&source, &[binding]).unwrap();
//!
//! let lasso = Lasso {
//!     path: Path { states: vec![(), ()], steps: vec![Step::Stutter] },
//!     loop_start: 0,
//! };
//! let json = export_trace(&Done, &lasso, |_| vec!["Done".to_owned()], |_, step, _| {
//!     match step {
//!         Step::Stutter => vec!["done_loop".to_owned()],
//!         Step::Action(()) => vec![],
//!     }
//! }).unwrap();
//! assert!(json.contains("done_loop"));
//! ```

use crate::{Lasso, Model, ReplayError, Step};

mod adapter;

/// The item in the lasso whose xiryu name could not be determined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingLocation {
    /// A zero-based index into the lasso's states.
    State(usize),
    /// A zero-based index into the lasso's steps.
    Step(usize),
}

/// A lasso could not be exported as a xiryu trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    /// The lasso failed replay against the supplied model.
    Replay(ReplayError),
    /// The mapping returned zero names for this state or step.
    MissingMapping(MappingLocation),
    /// The mapping returned multiple names for this state or step.
    AmbiguousMapping(MappingLocation),
    /// The mapping returned one empty or whitespace-only name for this state or step.
    BlankMapping(MappingLocation),
}

/// Replays a lasso against the model, then exports a xiryu `state_machine` JSON trace.
///
/// Replay includes the closing step and must succeed before either mapping is called.
/// Provide deterministic, side-effect-free mappings. Each call returns one nonblank name
/// to use verbatim, zero for missing, or multiple for ambiguous. The transition mapping
/// receives the source state, step, and destination state. For a synthetic stutter, it
/// supplies a name only when there is an explicitly agreed xiryu transition.
///
/// The JSON contains the initial state followed by every incoming action and destination,
/// including the closing edge. Each state is nested in the `state` field of a state object.
/// The trace's `loop_start` equals the lasso's zero-based cycle entry.
pub fn export_trace<M: Model>(
    model: &M,
    lasso: &Lasso<M::State, M::Action>,
    state_fn: impl Fn(&M::State) -> Vec<String>,
    transition_fn: impl Fn(&M::State, &Step<M::Action>, &M::State) -> Vec<String>,
) -> Result<String, ExportError>
where
    M::Action: PartialEq,
{
    adapter::export_trace(model, lasso, state_fn, transition_fn)
}

/// The exact text and caller-supplied provenance of one xiryu source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source<'a> {
    /// The nonblank file label or path.
    pub file: &'a str,
    /// The nonblank version of this source, for example a revision identifier.
    pub version: &'a str,
    /// The source text, with LF or CRLF line endings.
    pub text: &'a str,
}

/// A reviewed mapping from one xiryu declaration to a Rust test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding<'a> {
    /// The logical requirement ID. Multiple declarations may share it.
    pub requirement_id: &'a str,
    /// The unique ID from this declaration's adjacent `#: id:` annotation.
    pub declaration_id: &'a str,
    /// The one-based source line containing the declaration.
    pub line: usize,
    /// The verbatim declaration line without its line ending.
    pub declaration: &'a str,
    /// The name of the Rust test that checks this declaration.
    pub test_name: &'a str,
    /// The formula tested in Rust.
    pub rust_formula: &'a str,
    /// The implementation state and transition observations used by the test.
    pub observations: &'a str,
}

/// An inventory or its source failed validation.
///
/// Source line numbers are one-based. Binding indexes are zero-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingError {
    /// A source provenance field is empty or whitespace-only.
    EmptySourceField { field: &'static str },
    /// One of the supported profile's required header directives is absent.
    MissingDirective { directive: &'static str },
    /// The line is outside the supported profile or repeats a header directive.
    UnsupportedLine { line: usize },
    /// The source has no property declarations.
    NoDeclarations,
    /// A declaration lacks an immediately preceding ID annotation.
    MissingDeclarationId { line: usize },
    /// A declaration uses an ID already assigned to another declaration.
    DuplicateDeclarationId { line: usize, first_line: usize },
    /// A binding string field is empty or whitespace-only.
    EmptyBindingField { index: usize, field: &'static str },
    /// The binding refers to an ID absent from the source declarations.
    UnknownDeclaration { index: usize },
    /// The binding's line number or verbatim text differs from the source declaration.
    StaleDeclaration { index: usize, expected_line: usize },
    /// The declaration already has a binding earlier in the inventory.
    DuplicateBinding { index: usize },
    /// The source declaration has no binding in the inventory.
    UnboundDeclaration { line: usize },
}

/// Checks that every supported declaration in one source has exactly one current binding.
///
/// The delivery profile allows `mode ltl_complete`, `steps`, `states`, `initial`,
/// unconditional named transitions, and the single-line property forms
/// `leads_to state == X -> state == Y` and `inevitable state == X`. Each property
/// needs an adjacent, unique `#: id:` annotation. Source provenance and all binding
/// strings must be nonblank. Each binding's line number and text must match the source.
///
/// This is an inventory check. The caller reviews the meaning of the Rust formulas,
/// test names, and observations, and uses xiryu separately to verify the specification.
pub fn validate_bindings(
    source: &Source<'_>,
    bindings: &[Binding<'_>],
) -> Result<(), BindingError> {
    adapter::validate_bindings(source, bindings)
}
