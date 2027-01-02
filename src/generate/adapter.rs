use std::fmt;

use crate::mapping::{Inventory, Mapping};

use super::{Config, Diagnostic, Status};

pub(super) fn display(_: &Diagnostic<'_>, _: &mut fmt::Formatter<'_>) -> fmt::Result {
    todo!("Phase B")
}

pub(super) fn generate<'a>(
    _: &Inventory<'a>,
    _: &Mapping<'a>,
    _: &Config<'a>,
) -> Result<String, Vec<Diagnostic<'a>>> {
    todo!("Phase B")
}

pub(super) fn status(_: Option<&str>, _: &str) -> Status {
    todo!("Phase B")
}
