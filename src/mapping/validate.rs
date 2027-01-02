use std::fmt;

use super::{Diagnostic, Inventory, Mapping};

pub(super) fn display(_: &Diagnostic<'_>, _: &mut fmt::Formatter<'_>) -> fmt::Result {
    todo!("Phase B")
}

pub(super) fn validate<'a>(_: &Inventory<'a>, _: &Mapping<'a>) -> Result<(), Vec<Diagnostic<'a>>> {
    todo!("Phase B")
}
