use crate::mapping::{Idling, Inventory};
use crate::Model;

use super::{Command, ExtractError, Finding, ImportError, Instance, Module, Valuation};

pub(super) fn extract<'a>(
    _module: &Module<'a>,
    _command: Command<'_>,
    _idling: Idling,
) -> Result<Inventory<'a>, ExtractError<'a>> {
    todo!("Phase B")
}

pub(super) fn import<M: Model>(
    _model: &M,
    _expected: Command<'_>,
    _instance: &Instance<'_>,
    _state_fn: impl Fn(&Valuation<'_>) -> Vec<M::State>,
    _evidence: impl Fn(usize) -> Option<M::Action>,
) -> Result<Finding<M::State, M::Action>, ImportError>
where
    M::Action: PartialEq,
{
    todo!("Phase B")
}
