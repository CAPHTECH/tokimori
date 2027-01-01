#![doc = include_str!("../README.md")]

use std::hash::Hash;

mod engine;

/// A finite-state model to check.
///
/// Provide at least one initial state. The reachable states and each state's successors must be finite.
/// Equal states must have the same proposition values and the same actions and successors.
/// Enumerate results in a stable order and avoid external side effects during search.
pub trait Model {
    /// A state containing the information that can affect future choices and observations.
    type State: Clone + Eq + Hash;
    /// An action with enough information to replay the transition, including any choice of outcome.
    type Action: Clone;
    /// A proposition that can be evaluated in a state.
    type Atom: Clone + Eq + Hash;

    /// Returns all initial states at time zero.
    fn initial(&self) -> Vec<Self::State>;

    /// Returns every enabled action and its resulting state. An empty result marks a terminal state.
    fn successors(&self, s: &Self::State) -> Vec<(Self::Action, Self::State)>;

    /// Returns whether the proposition holds in this state. Validate this observation when building the model.
    fn holds(&self, s: &Self::State, atom: &Self::Atom) -> bool;
}

/// A single step along a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step<A> {
    /// An action enabled by the model.
    Action(A),
    /// A self-loop added only at a state with no successors.
    Stutter,
}

/// A finite path from an initial state whose steps can be replayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path<S, A> {
    /// The initial state and each subsequent state. The path satisfies `states.len() == steps.len() + 1`.
    pub states: Vec<S>,
    /// The steps connecting consecutive states.
    pub steps: Vec<Step<A>>,
}

/// A finite prefix followed by a nonempty cycle that repeats indefinitely.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lasso<S, A> {
    /// The path, including the final step that closes the cycle and its destination.
    pub path: Path<S, A>,
    /// The cycle entry index. It is less than `path.steps.len()`, and its state equals the final state.
    pub loop_start: usize,
}

/// The result of checking a property over infinite paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict<S, A> {
    /// The property holds on every infinite path from every initial state.
    Holds,
    /// A replayable path that violates the property.
    Violated(Lasso<S, A>),
}

/// A resource that can be limited during search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resource {
    /// Model states.
    ModelStates,
    /// Büchi automaton states.
    AutomatonStates,
    /// Product graph states.
    ProductStates,
    /// Product graph edges.
    ProductEdges,
}

/// An error that prevented the check from completing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    /// The model returned no initial states.
    EmptyInitial,
    /// Registering another item would exceed a search limit.
    LimitExceeded {
        /// The resource that reached its limit.
        resource: Resource,
        /// The configured limit.
        limit: usize,
    },
    /// The counterexample could not be reconstructed.
    InvalidWitness,
}

/// Search limits by resource. Each limit defaults to `None`, which means unlimited.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    /// Maximum number of model states.
    pub model_states: Option<usize>,
    /// Maximum number of Büchi automaton states.
    pub automaton_states: Option<usize>,
    /// Maximum number of product graph states.
    pub product_states: Option<usize>,
    /// Maximum number of product graph edges.
    pub product_edges: Option<usize>,
}

/// A linear temporal logic formula over propositions of type `P`. Composition consumes its operands.
#[derive(Debug, Clone)]
pub struct Formula<P> {
    pub(crate) node: FormulaNode<P>,
}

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

/// Builds a formula from one proposition observed in model states.
pub fn atom<P>(p: P) -> Formula<P> {
    Formula {
        node: FormulaNode::Atom(p),
    }
}

impl<P> Formula<P> {
    /// The constant true formula.
    pub fn truth() -> Self {
        Self {
            node: FormulaNode::Truth,
        }
    }

    /// The constant false formula.
    pub fn falsity() -> Self {
        Self {
            node: FormulaNode::Falsity,
        }
    }

    /// The negation of this formula.
    // Keep this method available without a trait import, like the other formula builders.
    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        Self {
            node: FormulaNode::Not(Box::new(self)),
        }
    }

    /// Both this formula and the right-hand formula hold.
    pub fn and(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::And(Box::new(self), Box::new(rhs)),
        }
    }

    /// At least one of the two formulas holds.
    pub fn or(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Or(Box::new(self), Box::new(rhs)),
        }
    }

    /// If this formula holds, the right-hand formula holds.
    pub fn implies(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Implies(Box::new(self), Box::new(rhs)),
        }
    }

    /// This formula holds at the next position.
    pub fn next(self) -> Self {
        Self {
            node: FormulaNode::Next(Box::new(self)),
        }
    }

    /// This formula holds at the current position or some later position.
    pub fn eventually(self) -> Self {
        Self {
            node: FormulaNode::Eventually(Box::new(self)),
        }
    }

    /// This formula holds at the current position and every later position.
    pub fn globally(self) -> Self {
        Self {
            node: FormulaNode::Globally(Box::new(self)),
        }
    }

    /// The right-hand formula eventually holds, and this formula holds at every earlier position from now.
    pub fn until(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Until(Box::new(self), Box::new(rhs)),
        }
    }

    /// Strong until holds, or this formula holds at every position from now on.
    pub fn weak_until(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::WeakUntil(Box::new(self), Box::new(rhs)),
        }
    }

    /// The right-hand formula holds forever or holds from now through a position where this formula holds.
    pub fn release(self, rhs: Self) -> Self {
        Self {
            node: FormulaNode::Release(Box::new(self), Box::new(rhs)),
        }
    }
}

/// Checks every infinite path, reading the initial state at time zero. Only terminal states get a self-loop.
///
/// The search is unlimited, assumes no implicit fairness, and returns an error if it cannot decide.
pub fn check<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    check_with_limits(model, property, Limits::default())
}

/// Runs [`check`] with limits, stopping before an insertion would exceed any configured limit.
pub fn check_with_limits<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    engine::check(model, property, limits)
}

type SearchResult<M> = Result<Option<Path<<M as Model>::State, <M as Model>::Action>>, CheckError>;

/// Finds a path to a state satisfying the proposition by breadth-first search from all initial states.
///
/// The search is unlimited. Returns `Ok(None)` if the completed search finds no matching state.
pub fn find_state<M: Model>(model: &M, target: M::Atom) -> SearchResult<M> {
    find_state_with_limits(model, target, Limits::default())
}

/// Runs [`find_state`] with a limit on model states. Other limits do not apply.
pub fn find_state_with_limits<M: Model>(
    model: &M,
    target: M::Atom,
    limits: Limits,
) -> SearchResult<M> {
    engine::find_state(model, target, limits)
}
