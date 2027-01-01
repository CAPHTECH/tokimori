use crate::{Lasso, Model, Step};

use super::{Binding, BindingError, ExportError, Source};

pub(super) fn export_trace<M: Model>(
    _model: &M,
    _lasso: &Lasso<M::State, M::Action>,
    _state_fn: impl Fn(&M::State) -> Vec<String>,
    _transition_fn: impl Fn(&M::State, &Step<M::Action>, &M::State) -> Vec<String>,
) -> Result<String, ExportError>
where
    M::Action: PartialEq,
{
    todo!("export a replayed lasso with the caller's state and transition names")
}

pub(super) fn validate_bindings(
    _source: &Source<'_>,
    _bindings: &[Binding<'_>],
) -> Result<(), BindingError> {
    todo!("validate the inventory against the supported state_machine profile")
}
