use crate::{CheckError, Formula, Limits, Model, SearchResult, Verdict};

pub(crate) fn check<M: Model>(
    _model: &M,
    _property: &Formula<M::Atom>,
    _limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    todo!("無限経路の検査は Phase B で実装する")
}

pub(crate) fn find_state<M: Model>(
    _model: &M,
    _target: M::Atom,
    _limits: Limits,
) -> SearchResult<M> {
    todo!("到達性探索は Phase B で実装する")
}
