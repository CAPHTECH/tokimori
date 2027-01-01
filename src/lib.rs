//! 有限状態モデルの到達性と線形時相論理の検査境界。
//!
//! 現段階では型と式の構築を提供する。探索は未実装。

use std::hash::Hash;

mod engine;

/// 検査する有限状態モデル。
///
/// 初期状態は一つ以上とし、到達可能な状態数と各状態の後続数は有限。
/// 同じ状態は同じ命題値と同じ操作・後続を持つ。
/// 戻り値は安定した順序で列挙し、外部への副作用は探索中に実行しない。
pub trait Model {
    /// 将来の選択や観測に影響する情報を含む状態。
    type State: Clone + Eq + Hash;
    /// 結果の選択も含め、遷移の再生に必要な操作。
    type Action: Clone;
    /// 状態で真偽を観測する命題。
    type Atom: Clone + Eq + Hash;

    /// 時刻 0 の初期状態をすべて返す。
    fn initial(&self) -> Vec<Self::State>;

    /// 許された操作とその結果をすべて返す。空なら終端を表す。
    fn successors(&self, s: &Self::State) -> Vec<(Self::Action, Self::State)>;

    /// 状態で命題が真かを返す。観測できることはモデルの構築時に確かめる。
    fn holds(&self, s: &Self::State, atom: &Self::Atom) -> bool;
}

/// 経路を構成する一手。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step<A> {
    /// モデルが許した操作。
    Action(A),
    /// 後続が空の状態でのみ補う自己ループ。
    Stutter,
}

/// 初期状態を含み、各手を再生できる有限経路。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path<S, A> {
    /// 初期状態と各手の直後の状態。`states.len() == steps.len() + 1`。
    pub states: Vec<S>,
    /// 各状態から次の状態へ進める操作。
    pub steps: Vec<Step<A>>,
}

/// 有限の導入部と、無限に繰り返す空でない周期。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lasso<S, A> {
    /// 周期を閉じる最後の一手とその到着状態を含む経路。
    pub path: Path<S, A>,
    /// 周期の入口。`loop_start < path.steps.len()` で、末尾の状態と一致する状態の添字。
    pub loop_start: usize,
}

/// 無限経路に対する判定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict<S, A> {
    /// すべての初期状態からの全無限経路で性質が成立する。
    Holds,
    /// 性質に違反する再生可能な経路。
    Violated(Lasso<S, A>),
}

/// 探索予算の対象となる要素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resource {
    /// モデル状態。
    ModelStates,
    /// Büchi オートマトンの状態。
    AutomatonStates,
    /// 直積グラフの状態。
    ProductStates,
    /// 直積グラフの辺。
    ProductEdges,
}

/// 判定を完了できなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    /// モデルが初期状態を返さなかった。
    EmptyInitial,
    /// 新規要素を登録すると探索の上限を超える。
    LimitExceeded {
        /// 上限に達した要素の種別。
        resource: Resource,
        /// 指定された上限。
        limit: usize,
    },
    /// 反例を復元できなかった。
    InvalidWitness,
}

/// 探索の要素数の上限。`None` は無制限で、既定ではすべて無制限。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    /// モデル状態の上限。
    pub model_states: Option<usize>,
    /// Büchi オートマトンの状態の上限。
    pub automaton_states: Option<usize>,
    /// 直積グラフの状態の上限。
    pub product_states: Option<usize>,
    /// 直積グラフの辺の上限。
    pub product_edges: Option<usize>,
}

/// 命題型 `P` の線形時相論理式。メソッドは式を消費して合成する。
#[derive(Debug, Clone)]
pub struct Formula<P> {
    // 探索の空スタブからはまだ参照されない。
    #[allow(dead_code)]
    pub(crate) node: FormulaNode<P>,
}

// 探索の空スタブからはまだ式木の中身を読み取らない。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) enum FormulaNode<P> {
    Truth,
    Falsity,
    Atom(P),
    Not(Box<Formula<P>>),
    And(Box<Formula<P>>, Box<Formula<P>>),
    Or(Box<Formula<P>>, Box<Formula<P>>),
    Implies(Box<Formula<P>>, Box<Formula<P>>),
    Next(Box<Formula<P>>),
    Eventually(Box<Formula<P>>),
    Globally(Box<Formula<P>>),
    Until(Box<Formula<P>>, Box<Formula<P>>),
    WeakUntil(Box<Formula<P>>, Box<Formula<P>>),
    Release(Box<Formula<P>>, Box<Formula<P>>),
}

/// モデルの状態で観測する一つの命題から式を作る。
pub fn atom<P>(p: P) -> Formula<P> {
    Formula {
        node: FormulaNode::Atom(p),
    }
}

impl<P> Formula<P> {
    /// 常に真の定数式。
    pub fn truth() -> Self {
        Self {
            node: FormulaNode::Truth,
        }
    }

    /// 常に偽の定数式。
    pub fn falsity() -> Self {
        Self {
            node: FormulaNode::Falsity,
        }
    }

    /// この式の否定。
    // 他の式合成メソッドと同様に、トレイトをインポートせずに使えるようにする。
    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        Self {
            node: FormulaNode::Not(Box::new(self)),
        }
    }

    /// この式と右辺がともに成立する。
    pub fn and(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::And(Box::new(self), Box::new(rhs)),
        }
    }

    /// この式か右辺の少なくとも一方が成立する。
    pub fn or(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Or(Box::new(self), Box::new(rhs)),
        }
    }

    /// この式が成立するとき右辺も成立する。
    pub fn implies(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Implies(Box::new(self), Box::new(rhs)),
        }
    }

    /// 次の時刻でこの式が成立する。
    pub fn next(self) -> Self {
        Self {
            node: FormulaNode::Next(Box::new(self)),
        }
    }

    /// 現在以降のどこかでこの式が成立する。
    pub fn eventually(self) -> Self {
        Self {
            node: FormulaNode::Eventually(Box::new(self)),
        }
    }

    /// 現在以降のすべての時刻でこの式が成立する。
    pub fn globally(self) -> Self {
        Self {
            node: FormulaNode::Globally(Box::new(self)),
        }
    }

    /// 右辺が現在以降のどこかで成立し、それより前はこの式が成立し続ける。
    pub fn until(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Until(Box::new(self), Box::new(rhs)),
        }
    }

    /// 強い until が成立するか、この式が現在以降ずっと成立する。
    pub fn weak_until(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::WeakUntil(Box::new(self), Box::new(rhs)),
        }
    }

    /// 右辺がずっと成立するか、現在からこの式が成立する時刻まで右辺が成立する。その時刻も含む。
    pub fn release(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Release(Box::new(self), Box::new(rhs)),
        }
    }
}

/// 初期状態を時刻 0 として全無限経路を検査する。終端だけを自己ループで補う。
///
/// 暗黙の公平性はない。探索予算は無制限。判定不能の場合はエラーを返す。
pub fn check<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    check_with_limits(model, property, Limits::default())
}

/// [`check`] と同じ判定を、指定の上限を超える新規要素の登録前に打ち切れるように行う。
pub fn check_with_limits<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    engine::check(model, property, limits)
}

type SearchResult<M> = Result<Option<Path<<M as Model>::State, <M as Model>::Action>>, CheckError>;

/// 初期状態も含めてモデルを幅優先探索し、命題が真になる状態への経路を返す。
///
/// 探索予算は無制限。探索を完了しても到達しなければ `Ok(None)` を返す。
pub fn find_state<M: Model>(model: &M, target: M::Atom) -> SearchResult<M> {
    find_state_with_limits(model, target, Limits::default())
}

/// モデル状態数の上限を指定する [`find_state`]。ほかの上限は適用しない。
pub fn find_state_with_limits<M: Model>(
    model: &M,
    target: M::Atom,
    limits: Limits,
) -> SearchResult<M> {
    engine::find_state(model, target, limits)
}
