#![doc = include_str!("../README.md")]

use std::hash::Hash;

mod engine;
pub mod mapping;

#[cfg(feature = "alloy")]
pub mod alloy;

#[cfg(feature = "generate")]
pub mod generate;

#[cfg(feature = "quint")]
pub mod quint;

#[cfg(feature = "tla")]
pub mod tla;

#[cfg(feature = "xiryu")]
pub mod xiryu;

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

/// A model wrapper that reuses successor lists across searches and replays.
///
/// The wrapped model must remain stable while cached lists are in use. The wrapper calls
/// [`Model::successors`] lazily once per distinct requested state until the cache is cleared.
/// It caches empty lists and returns every entry in the model's original order. Initial states
/// and proposition observations are read directly from the model on each call.
///
/// The cache retains one list per cached state and clones that list on each hit. A search
/// error leaves cached lists available for reuse. Each search has its own limits and counts
/// every list it receives in its statistics, including cache hits. The wrapper uses interior
/// mutability and does not implement [`Sync`].
pub struct CachedModel<'m, M: Model> {
    model: &'m M,
    successors: engine::SuccessorCache<M>,
}

impl<'m, M: Model> CachedModel<'m, M> {
    /// Wraps a model with an empty successor cache.
    pub fn new(model: &'m M) -> Self {
        Self {
            model,
            successors: engine::SuccessorCache::new(),
        }
    }

    /// Discards all cached successor lists.
    pub fn clear(&mut self) {
        self.successors.clear();
    }

    /// Returns the number of cached states, including states with empty successor lists.
    pub fn cached_states(&self) -> usize {
        self.successors.cached_states()
    }
}

impl<M: Model> Model for CachedModel<'_, M> {
    type State = M::State;
    type Action = M::Action;
    type Atom = M::Atom;

    fn initial(&self) -> Vec<Self::State> {
        self.model.initial()
    }

    fn successors(&self, state: &Self::State) -> Vec<(Self::Action, Self::State)> {
        self.successors.get(self.model, state)
    }

    fn holds(&self, state: &Self::State, atom: &Self::Atom) -> bool {
        self.model.holds(state, atom)
    }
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

/// An assumption that restricts the infinite executions considered by a fair check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fairness<P, A> {
    /// An action that is eventually always enabled must be taken infinitely often.
    Weak(A),
    /// An action that is enabled infinitely often must be taken infinitely often.
    Strong(A),
    /// The proposition must hold infinitely often.
    Justice(P),
}

/// The result of checking a property over executions that satisfy the fairness assumptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FairVerdict<S, A> {
    /// There is a fair execution, and the property holds on every fair execution.
    Holds,
    /// A replayable fair execution that violates the property.
    Violated(Lasso<S, A>),
    /// There are no fair executions from any initial state.
    NoFairExecutions,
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

/// How terminal model states contribute to an infinite execution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TerminalSemantics {
    /// Repeat the terminal state's labels with a synthetic [`Step::Stutter`].
    #[default]
    Stutter,
    /// Consider only infinite executions made of real model transitions.
    InfinitePathsOnly,
}

/// Options for a temporal check. Defaults to terminal stuttering and unlimited search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckOptions {
    /// The terminal policy for every temporal search in this check.
    pub terminal: TerminalSemantics,
    /// A fresh set of limits for each search. Model-only searches use only the model state limit.
    pub limits: Limits,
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

/// Checks all infinite executions under the selected terminal policy, with no fairness assumptions.
///
/// Reads the initial state at time zero. Returns [`FairVerdict::NoFairExecutions`] when there are
/// no infinite executions under this policy, including when every path ends under
/// [`TerminalSemantics::InfinitePathsOnly`]. A search error leaves the check inconclusive.
pub fn check_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError> {
    engine::check_with_options(model, property, options)
}

/// Runs an unlimited check with terminal stuttering and a shortest accepting product lasso.
///
/// Minimizes the total prefix and nonempty cycle length in product edges, including the closing
/// edge. The product pairs model states with Büchi automaton states. Equal-length witnesses are
/// interchangeable, and a shortest witness in the product may have a shorter representation
/// after projection onto the model. For a reachable product of `V` vertices and `E` edges,
/// the search after graph construction takes `O(V(V + E))` time and `O(V + E)` space.
/// This check assumes no fairness. Use [`Lasso::compact`] to shorten an existing fair witness.
pub fn check_minimized<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    engine::check_minimized(model, property)
}

/// Runs [`check_minimized`] with the selected terminal policy and search limits.
///
/// Uses the same eligibility, existence check, and error semantics as [`check_with_options`].
pub fn check_minimized_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError> {
    engine::check_minimized_with_options(model, property, options)
}

/// Checks a property over infinite executions that satisfy every supplied fairness assumption.
///
/// The search is unlimited. A real outgoing action enables an equal action, regardless of
/// destination. Terminal stutters neither enable nor take actions. Justice tests state labels.
/// The finite prefix can affect the property, but fairness depends only on the infinite suffix.
///
/// An empty assumption list gives the same result as [`check`], including its witness and errors.
pub fn check_fair<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    check_fair_with_limits(model, property, fairness, Limits::default())
}

/// Runs [`check_fair`] with limits. If no fair violation exists and justice is required, a separate
/// search checks for a fair execution using the same limits with a fresh budget.
/// An error in either search makes the result inconclusive.
pub fn check_fair_with_limits<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
    limits: Limits,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    engine::check_fair(model, property, fairness, limits)
}

/// Checks a property on infinite executions that satisfy every supplied fairness assumption
/// under the selected terminal policy.
///
/// An empty assumption list gives the result of [`check_with_options`], including its witness
/// and errors. The search looks for a violation first. If none is found and the terminal policy
/// excludes finite dead ends or justice is required, a second search decides if any eligible
/// execution exists using the same limits with a fresh budget. An error from either search is
/// returned unchanged.
pub fn check_fair_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    engine::check_fair_with_options(model, property, fairness, options)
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

/// A response-property verdict and the result of an independent trigger search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseReport<S, A> {
    /// The verdict for `G(trigger -> F response)`.
    pub verdict: Verdict<S, A>,
    /// A shortest path to the trigger, or `None` after a complete search.
    pub trigger_path: Option<Path<S, A>>,
}

/// Checks a response property and separately searches for a trigger state.
///
/// The response may hold at the same position as the trigger, including time zero.
/// An absent trigger explains one form of vacuity. A reachable trigger does not rule out all vacuity.
pub fn check_response<M: Model>(
    model: &M,
    trigger: M::Atom,
    response: M::Atom,
) -> Result<ResponseReport<M::State, M::Action>, CheckError> {
    check_response_with_limits(model, trigger, response, Limits::default())
}

/// Runs the all-path response check first, then independently searches the model for the trigger.
///
/// Each search starts with the same configured limits. Trigger reachability applies only the
/// model state limit. An error from either search makes the whole operation return that error.
pub fn check_response_with_limits<M: Model>(
    model: &M,
    trigger: M::Atom,
    response: M::Atom,
    limits: Limits,
) -> Result<ResponseReport<M::State, M::Action>, CheckError> {
    engine::check_response(model, trigger, response, limits)
}

/// A response-property verdict and trigger evidence under the selected assumptions and options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FairResponseReport<S, A> {
    /// The verdict for `G(trigger -> F response)` over the eligible infinite executions.
    pub verdict: FairVerdict<S, A>,
    /// Whether a trigger is reachable in the model and occurs on an eligible execution.
    pub trigger: FairTrigger<S, A>,
}

/// Trigger reachability in the model and on fair infinite executions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FairTrigger<S, A> {
    /// No state reachable from any initial state has the trigger label.
    Unreachable,
    /// A shortest model path to a trigger. No fair infinite execution visits any trigger.
    ReachableWithoutFairContinuation(Path<S, A>),
    /// A fair infinite execution that visits a trigger in its prefix or its cycle.
    ReachableOnFairExecution(Lasso<S, A>),
}

/// Checks `G(trigger -> F response)` under the supplied assumptions and reports trigger evidence.
///
/// A response can hold at the same position as the trigger, including time zero. The search is
/// unlimited and uses terminal stuttering.
pub fn check_response_fair<M: Model>(
    model: &M,
    trigger: M::Atom,
    response: M::Atom,
    fairness: &[Fairness<M::Atom, M::Action>],
) -> Result<FairResponseReport<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    check_response_fair_with_options(model, trigger, response, fairness, CheckOptions::default())
}

/// Runs [`check_response_fair`] with terminal stuttering and the supplied limits.
pub fn check_response_fair_with_limits<M: Model>(
    model: &M,
    trigger: M::Atom,
    response: M::Atom,
    fairness: &[Fairness<M::Atom, M::Action>],
    limits: Limits,
) -> Result<FairResponseReport<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    check_response_fair_with_options(
        model,
        trigger,
        response,
        fairness,
        CheckOptions {
            terminal: TerminalSemantics::Stutter,
            limits,
        },
    )
}

/// Runs a fair response check under the selected terminal policy and search limits.
///
/// The temporal verdict is decided first. A violation also witnesses a trigger on a fair
/// execution. Otherwise, a model-only search for a shortest trigger path includes every initial
/// state and terminal state. When a trigger and a fair execution both exist, a separate temporal
/// search decides whether a fair execution visits a trigger.
///
/// Each search begins with the same limits and a fresh budget. The model-only search applies only
/// the model state limit. An error from any search prevents the report from being returned.
pub fn check_response_fair_with_options<M: Model>(
    model: &M,
    trigger: M::Atom,
    response: M::Atom,
    fairness: &[Fairness<M::Atom, M::Action>],
    options: CheckOptions,
) -> Result<FairResponseReport<M::State, M::Action>, CheckError>
where
    M::Action: Eq,
{
    engine::check_response_fair_with_options(model, trigger, response, fairness, options)
}

/// Finds a shortest path to an unexpected terminal state by breadth-first search of the model.
///
/// A terminal state has no real successors. The predicate is called only for such states, including
/// terminal initial states. A completed search with no matching terminal returns `Ok(None)`.
pub fn find_terminal<M: Model>(
    model: &M,
    unexpected: impl Fn(&M::State) -> bool,
) -> SearchResult<M> {
    find_terminal_with_limits(model, unexpected, Limits::default())
}

/// Runs [`find_terminal`] with the model state limit. Other limits do not apply.
pub fn find_terminal_with_limits<M: Model>(
    model: &M,
    unexpected: impl Fn(&M::State) -> bool,
    limits: Limits,
) -> SearchResult<M> {
    engine::find_terminal(model, unexpected, limits)
}

/// A path or lasso failed to replay against the supplied model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayError {
    /// The path does not have exactly one more state than steps.
    InvalidLength,
    /// The first state is not one of the model's initial states.
    InvalidInitial,
    /// No enabled successor matches both the recorded action and its destination.
    InvalidStep {
        /// The zero-based index into the path's steps.
        index: usize,
    },
    /// A synthetic stutter changes state or starts at a state with real successors.
    InvalidStutter {
        /// The zero-based index into the path's steps.
        index: usize,
    },
    /// The loop entry index is outside the path's steps and leaves no nonempty cycle.
    InvalidLoopStart {
        /// The supplied zero-based loop entry index.
        index: usize,
    },
    /// The last step does not return to the loop entry state.
    LoopNotClosed,
}

impl<S, A> Path<S, A> {
    /// Checks the path's length, initial state, and every step in that order.
    ///
    /// A valid initial state may have a zero-step path. Each action must match an enabled
    /// successor and its destination. A stutter is valid only as a self-loop at a terminal state.
    pub fn replay<M>(&self, model: &M) -> Result<(), ReplayError>
    where
        M: Model<State = S, Action = A>,
        A: PartialEq,
    {
        engine::replay_path(self, model)
    }
}

impl<S, A> Lasso<S, A> {
    /// Replays the path through its closing step, then checks the loop index and closure.
    ///
    /// A valid loop repeats at least one step. Replay establishes path validity.
    /// Evaluating a temporal property on the repeated word is a separate operation.
    pub fn replay<M>(&self, model: &M) -> Result<(), ReplayError>
    where
        M: Model<State = S, Action = A>,
        A: PartialEq,
    {
        engine::replay_lasso(self, model)
    }

    /// Replays the original lasso, then returns a shortest representation of the same infinite
    /// sequence of source states and steps.
    ///
    /// The result can shorten the prefix and reduce or rotate the cycle. It compares states
    /// and actions using their Rust equality implementations and distinguishes real actions
    /// from synthetic stutters. It preserves any fairness satisfied by the original execution.
    /// Invalid input returns the same error as [`Lasso::replay`].
    pub fn compact<M>(&self, model: &M) -> Result<Self, ReplayError>
    where
        M: Model<State = S, Action = A>,
        A: Eq,
    {
        engine::compact_lasso(self, model)
    }
}

/// A search result and the work observed before it completed or failed.
#[must_use = "inspect the search result as well as the statistics"]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchReport<T> {
    /// The ordinary result of the corresponding search.
    pub result: Result<T, CheckError>,
    /// Statistics collected in that search, including partial counts on error.
    pub stats: SearchStats,
}

/// Counts from a single search. Counts on error include work completed before the error.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchStats {
    /// Distinct model states successfully registered during this search.
    pub model_states: usize,
    /// Total lengths of all successor lists returned by the model.
    ///
    /// Includes duplicates, re-expansions, and whole lists even if a limit interrupts processing.
    /// Synthetic stutters are excluded.
    pub model_transitions: usize,
    /// Automaton states successfully registered, including any acceptance-set index.
    pub automaton_states: usize,
    /// Distinct model and automaton state pairs successfully registered.
    pub product_states: usize,
    /// Product edges successfully inserted, including parallel edges and synthetic stutters.
    pub product_edges: usize,
}

/// Runs [`check_with_limits`] and reports the work done by the same search.
///
/// Product guards can leave model branches unexplored, so these counts can be smaller than a
/// full model traversal. The report retains partial counts if a limit or another error stops it.
pub fn check_with_stats<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> SearchReport<Verdict<M::State, M::Action>> {
    engine::check_with_stats(model, property, limits)
}

/// Runs [`find_state_with_limits`] with statistics until a match, exhaustion, or an error.
///
/// Automaton and product counts are zero for this model-only search.
pub fn find_state_with_stats<M: Model>(
    model: &M,
    target: M::Atom,
    limits: Limits,
) -> SearchReport<Option<Path<M::State, M::Action>>> {
    engine::find_state_with_stats(model, target, limits)
}
