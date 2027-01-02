//! Read a small TLA+ subset into a [`mapping::Inventory`](Inventory) and check a Rust model with
//! TLA+ stuttering.
//!
//! Enable the `tla` feature to use this module. [`inventory`] reads one module and one TLC
//! configuration, both supplied as text. It evaluates no expression and runs no tool. Predicate
//! and action bodies stay opaque. Run TLC separately to check the module itself.
//!
//! `[Next]_vars` lets every state repeat, including states with enabled actions. Tokimori repeats
//! only terminal states, so wrap the Rust model in [`Stuttering`]. See the
//! [adapter guide](https://github.com/CAPHTECH/tokimori/blob/main/docs/tla.md) for the grammar and
//! the review obligations.
//!
//! In this example a busy lamp can always be released, and the bare model has no other step. TLA+
//! still permits the lamp to stay busy forever, unless release is weakly fair.
//!
//! ```
//! use tokimori::mapping::{Assumption, Meaning};
//! use tokimori::tla::{inventory, Action, Source, Stuttering};
//! use tokimori::{atom, check, check_fair, FairVerdict, Fairness, Model, Verdict};
//!
//! let module = Source {
//!     file: "Lamp.tla",
//!     revision: "r1",
//!     text: r"---- MODULE Lamp ----
//! VARIABLE busy
//! vars == <<busy>>
//! Init == busy = TRUE
//! Release == busy /\ busy' = FALSE
//! Next == Release
//! Spec == Init /\ [][Next]_vars /\ WF_vars(Release)
//! Free == ~busy
//! Recovers == <>Free
//! ====
//! ",
//! };
//! let config = Source {
//!     file: "Lamp.cfg",
//!     revision: "r1",
//!     text: "SPECIFICATION Spec\nPROPERTY Recovers\n",
//! };
//! let inventory = inventory(&module, &config).unwrap();
//! assert!(inventory.declarations.iter().any(|declaration| {
//!     declaration.id == "WF_vars(Release)"
//!         && declaration.meaning
//!             == Meaning::Assumption {
//!                 assumption: Assumption::Weak("Release"),
//!                 applies_to: vec!["Recovers"],
//!             }
//! }));
//!
//! struct Lamp;
//!
//! impl Model for Lamp {
//!     type State = bool;
//!     type Action = &'static str;
//!     type Atom = bool;
//!
//!     fn initial(&self) -> Vec<bool> { vec![true] }
//!     fn successors(&self, busy: &bool) -> Vec<(&'static str, bool)> {
//!         if *busy { vec![("Release", false)] } else { vec![] }
//!     }
//!     fn holds(&self, busy: &bool, atom: &bool) -> bool { busy == atom }
//! }
//!
//! let recovers = atom(false).eventually();
//! assert_eq!(check(&Lamp, &recovers), Ok(Verdict::Holds));
//!
//! let lamp = Stuttering::new(&Lamp);
//! assert!(matches!(check(&lamp, &recovers), Ok(Verdict::Violated(_))));
//! let release = Fairness::Weak(Action::Step("Release"));
//! assert_eq!(check_fair(&lamp, &recovers, &[release]), Ok(FairVerdict::Holds));
//! ```

use crate::mapping::{Inventory, Location};
use crate::Model;

mod adapter;

/// The exact text and caller-supplied provenance of a module or a configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source<'a> {
    /// The file label or path. It becomes [`mapping::Source::file`](crate::mapping::Source::file).
    pub file: &'a str,
    /// The revision, for example a commit or a content digest. It becomes
    /// [`mapping::Source::revision`](crate::mapping::Source::revision).
    pub revision: &'a str,
    /// The source text, with LF or CRLF line endings.
    pub text: &'a str,
}

/// The module or the configuration is outside the supported subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error<'a> {
    /// Where the problem is. Each [`ErrorKind`] says which line this is.
    pub location: Location<'a>,
    /// What the problem is.
    pub kind: ErrorKind,
}

/// The reason that no inventory could be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// A token on this line does not fit the grammar. A unit or a statement that ends too early is
    /// reported on the line of its last token, and an unclosed comment or string on the line where
    /// it opens. If something other than spaces separates the opening row of the header from
    /// `MODULE`, the line is that of the row.
    Syntax,
    /// The module has no `MODULE` header or no `====` end, or the configuration has no
    /// `SPECIFICATION`. The value is the missing word. The line is 1.
    Missing(&'static str),
    /// The name on this line has no definition that the line can use, or is assigned without being
    /// a declared constant. In the module, a name refers only to an earlier definition.
    Undefined,
    /// This line declares, defines, assigns or selects something again, or repeats `EXTENDS` or
    /// `SPECIFICATION`. This also covers a repeated fairness conjunct, and a property whose
    /// operator already has a role in the specification.
    Duplicate,
    /// The configuration does not assign the constant declared on this line.
    Unassigned,
    /// The specification operator defined on this line does not have the supported shape.
    Specification,
    /// The operator defined on this line is the subscript of the next-state relation, and is not
    /// a tuple that lists every declared variable exactly once.
    Variables,
    /// The operator defined on this line is the initial predicate and is not a state predicate,
    /// or it is the next-state relation and contains a temporal operator. Operators that it names
    /// count. A fairness assumption could be hidden there.
    Level,
}

/// Reads everything that one TLC configuration selects from one module.
///
/// The result has the module and the configuration as its sources, in that order. It contains one
/// declaration for each definition that the specification or a selected property reaches by name,
/// one for each fairness conjunct, and one for each constant assignment. Definitions come in
/// module order, each conjunct follows its specification, and the constants come last in
/// configuration order. IDs are operator names, constant names and the text of a conjunct. The
/// text of a declaration runs from its first token through its last.
///
/// A selected property or a fairness conjunct without a faithful meaning stays in the inventory as
/// [`Meaning::Unsupported`](crate::mapping::Meaning::Unsupported). Each supported property has a
/// scope that repeats every state, with terminal stuttering. Every fairness assumption applies to
/// every selected property, because TLC checks each property against the whole specification. The
/// grammar has no logical requirement IDs, so that list is empty.
///
/// Each fairness assumption lists every selected property, so the result grows with the product of
/// the two counts. There is no limit.
///
/// The sources' labels and revisions are copied. [`validate`](crate::mapping::validate) checks
/// that they are nonblank and that at least one property is selected.
///
/// # Errors
///
/// Returns one located error if the sources are outside the subset in the
/// [grammar](https://github.com/CAPHTECH/tokimori/blob/main/docs/tla.md#grammar). If there are
/// several problems, any one of them can be reported.
pub fn inventory<'a>(module: &Source<'a>, config: &Source<'a>) -> Result<Inventory<'a>, Error<'a>> {
    adapter::inventory(module, config)
}

/// An action of a [`Stuttering`] model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action<A> {
    /// A step of the wrapped model that changes the state.
    Step(A),
    /// A step that leaves the state unchanged.
    Stutter,
}

/// A model wrapper that adds the stuttering steps permitted by `[Next]_vars`.
///
/// The successors of a state are the wrapped model's successors with a different state, in their
/// original order and each as an [`Action::Step`], followed by one [`Action::Stutter`] to the same
/// state. A successor of the wrapped model that returns the same state is not an
/// `<<A>>_vars` step. The one stuttering step represents it, so it neither enables nor takes its
/// action for fairness. Every other repeated successor is kept.
///
/// State equality must match equality of the variable tuple. If the Rust state has more
/// information, a step that changes only that information counts as a change. Return one successor
/// for every named action that permits a step, even if two actions lead to the same state.
///
/// No state is terminal, so both terminal policies give the same result. Use the wrapped model
/// with [`find_terminal`](crate::find_terminal). Initial states and propositions are read from the
/// wrapped model.
pub struct Stuttering<'m, M> {
    model: &'m M,
}

impl<'m, M: Model> Stuttering<'m, M> {
    /// Wraps a model.
    pub fn new(model: &'m M) -> Self {
        Self { model }
    }
}

impl<M: Model> Model for Stuttering<'_, M> {
    type State = M::State;
    type Action = Action<M::Action>;
    type Atom = M::Atom;

    fn initial(&self) -> Vec<Self::State> {
        self.model.initial()
    }

    fn successors(&self, state: &Self::State) -> Vec<(Self::Action, Self::State)> {
        adapter::successors(self.model, state)
    }

    fn holds(&self, state: &Self::State, atom: &Self::Atom) -> bool {
        self.model.holds(state, atom)
    }
}
