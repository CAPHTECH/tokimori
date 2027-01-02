use crate::mapping::Inventory;

use super::{ExtractError, Source};

pub(super) fn extract<'a>(_: &Source<'a>) -> Result<Inventory<'a>, ExtractError> {
    todo!("Phase B")
}
