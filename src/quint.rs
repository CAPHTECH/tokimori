//! Read a strict subset of Quint into a [`mapping::Inventory`](crate::mapping::Inventory).
//!
//! Enable the `quint` feature to use this module. It reads source text in memory, runs no tool
//! and checks no types. Run `quint typecheck` on the same file first. The subset follows Quint
//! 0.35.1. See the [adapter guide](https://github.com/CAPHTECH/tokimori/blob/main/docs/quint.md)
//! for the grammar, the semantics and the comparison with Quint's model checkers.
//!
//! ```
//! use tokimori::mapping::{Assumption, Idling, Meaning, Property, Source};
//! use tokimori::quint::{read_inventory, Selection};
//!
//! let text = "module lamp {
//!   var on: bool
//!   val lit = on
//!   action init = on' = false
//!   action light = all { not(on), on' = true }
//!   action step = any { light }
//!   temporal lightFair = weakFair(light, on)
//!   temporal eventuallyLit = lightFair implies eventually(lit)
//! }";
//! let source = Source { file: "lamp.qnt", revision: "r1" };
//! let selection = Selection {
//!     module: "lamp",
//!     init: "init",
//!     step: "step",
//!     properties: &["eventuallyLit"],
//!     excluded: &[],
//! };
//! let inventory = read_inventory(source, text, &selection).unwrap();
//!
//! let [.., light, step, selected, fair, property] = &inventory.declarations[..] else { panic!() };
//! assert_eq!(light.meaning, Meaning::Fact { role: "branch" });
//! assert_eq!((step.id, step.location.line), ("step", 6));
//! assert_eq!((selected.id, selected.text), ("$step", "step"));
//! assert_eq!(
//!     fair.meaning,
//!     Meaning::Assumption {
//!         assumption: Assumption::Weak("light"),
//!         applies_to: vec!["eventuallyLit"],
//!     },
//! );
//! let Meaning::Property { property, scope } = &property.meaning else { panic!() };
//! assert_eq!(*property, Property::Eventually("lit"));
//! assert_eq!(scope.idling, Idling::AtEveryState);
//! ```

use crate::mapping::{Inventory, Source};

mod adapter;

/// The names that select what to read from a Quint source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection<'a> {
    /// The module, as in `quint verify --main`. Write a qualified name as `A::B` without spaces.
    pub module: &'a str,
    /// The initial action, as in `quint verify --init`.
    pub init: &'a str,
    /// The step action, as in `quint verify --step`.
    pub step: &'a str,
    /// The `temporal`, `invariant`, `observation` and `val` definitions to check.
    ///
    /// A `val` or an `invariant` must hold in every state. An `observation` must hold in some
    /// reachable state. A `val` needs the type annotation `: bool`.
    pub properties: &'a [&'a str],
    /// The `temporal`, `invariant`, `observation` and `run` definitions to leave out.
    ///
    /// Each one that is neither selected nor used as a premise by a selected property must be
    /// listed here.
    pub excluded: &'a [&'a str],
}

/// A source or a selection could not be read. Line numbers are one-based.
///
/// A `field` is the name of the [`Selection`] field that contains the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuintError {
    /// The text on this line is outside the supported source structure.
    UnsupportedSyntax { line: usize },
    /// The source has no module with the selected name.
    MissingModule,
    /// The selected module is declared twice.
    DuplicateModule { line: usize, first_line: usize },
    /// The selected module defines a name twice.
    DuplicateDefinition { line: usize, first_line: usize },
    /// The selected module, which begins on this line, does not define a selected name.
    MissingDefinition {
        field: &'static str,
        name: String,
        line: usize,
    },
    /// A selected name is defined on this line with a qualifier that the field does not accept.
    WrongQualifier {
        field: &'static str,
        name: String,
        line: usize,
    },
    /// The selection names a definition more than once, and the line is that of the definition.
    /// Or an included declaration uses an excluded name or a selected `temporal` definition as a
    /// part of its own text, and the line is that of the first such use.
    ConflictingSelection { name: String, line: usize },
    /// The definition on this line is neither selected, used as a premise nor excluded.
    Unselected { name: String, line: usize },
}

/// Reads every declaration of the selected module.
///
/// The inventory lists the declarations in source order. Each one has its name as the ID, the
/// line of its first token, and the text from its first to its last token. Requirement IDs are
/// empty, because Quint has no syntax for them. Every string borrows from `source` or `text`, or
/// is a fixed role or reason.
///
/// The facts `$init` and `$step` follow the selected actions. Their text is the selected name, so
/// that a changed selection needs another review.
///
/// Properties and premises get the meanings in the
/// [grammar](https://github.com/CAPHTECH/tokimori/blob/main/docs/quint.md#supported-source).
/// Variables, parameters, types, predicates and actions become facts for review. The function
/// does not interpret their bodies. A declaration without a supported meaning becomes
/// [`Meaning::Unsupported`](crate::mapping::Meaning::Unsupported). Only definitions listed in
/// [`Selection::excluded`] are left out.
///
/// An inventory lists each pair of an assumption and a property it applies to. To find the pairs,
/// the running time can grow with the source text times the number of assumptions or properties,
/// whichever is smaller.
///
/// # Errors
///
/// Returns the first problem that these checks find. Each check covers the whole module.
///
/// 1. The structure of the source text, then the selected module, then repeated names.
/// 2. `init`, `step`, `properties` and `excluded` in this order. Each name must be defined, have
///    an accepted qualifier and occur once in the selection.
/// 3. Definitions that are neither selected, used as a premise nor excluded, in source order.
/// 4. Uses of an excluded name, and uses of a selected `temporal` definition in another
///    `temporal` definition, in source order.
pub fn read_inventory<'a>(
    source: Source<'a>,
    text: &'a str,
    selection: &Selection<'_>,
) -> Result<Inventory<'a>, QuintError> {
    adapter::read_inventory(source, text, selection)
}
