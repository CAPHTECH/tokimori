use crate::mapping::Inventory;
use crate::Model;

use super::{Action, Error, Source};

pub(super) fn inventory<'a>(_: &Source<'a>, _: &Source<'a>) -> Result<Inventory<'a>, Error<'a>> {
    todo!("Phase B")
}

pub(super) fn successors<M: Model>(_: &M, _: &M::State) -> Vec<(Action<M::Action>, M::State)> {
    todo!("Phase B")
}
