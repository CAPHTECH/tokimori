use crate::mapping::{Inventory, Source};

use super::{QuintError, Selection};

pub(super) fn read_inventory<'a>(
    _: Source<'a>,
    _: &'a str,
    _: &Selection<'_>,
) -> Result<Inventory<'a>, QuintError> {
    todo!("Phase B")
}
