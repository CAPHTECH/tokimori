# Model checker design

[Design overview](README.md) · [Translating specifications into tests](spec-to-test.md) · [Delivery example](delivery.md)

## Public API

The public contract in [`src/lib.rs`](../src/lib.rs) uses only the Rust standard library in calling code. The signatures below omit the search implementation and the types' internal representations.

```rust
use std::hash::Hash;

pub trait Model {
    type State: Clone + Eq + Hash;
    type Action: Clone;
    type Atom: Clone + Eq + Hash;

    fn initial(&self) -> Vec<Self::State>;
    fn successors(&self, s: &Self::State) -> Vec<(Self::Action, Self::State)>;
    fn holds(&self, s: &Self::State, atom: &Self::Atom) -> bool;
}

pub struct CachedModel<'m, M: Model> { /* private fields */ }

impl<'m, M: Model> CachedModel<'m, M> {
    pub fn new(model: &'m M) -> Self;
    pub fn clear(&mut self);
    pub fn cached_states(&self) -> usize;
}

pub enum Step<A> { Action(A), Stutter }
pub struct Path<S, A> {
    pub states: Vec<S>,
    pub steps: Vec<Step<A>>,
}
pub struct Lasso<S, A> {
    pub path: Path<S, A>,
    pub loop_start: usize,
}

pub enum Verdict<S, A> { Holds, Violated(Lasso<S, A>) }
pub enum Fairness<P, A> { Weak(A), Strong(A), Justice(P) }
pub enum FairVerdict<S, A> { Holds, Violated(Lasso<S, A>), NoFairExecutions }
pub enum Resource { ModelStates, AutomatonStates, ProductStates, ProductEdges }
pub enum CheckError {
    EmptyInitial,
    LimitExceeded { resource: Resource, limit: usize },
    InvalidWitness,
}

pub struct Limits {
    pub model_states: Option<usize>,
    pub automaton_states: Option<usize>,
    pub product_states: Option<usize>,
    pub product_edges: Option<usize>,
}
pub enum TerminalSemantics { Stutter, InfinitePathsOnly }
pub struct CheckOptions {
    pub terminal: TerminalSemantics,
    pub limits: Limits,
}
```

```rust
pub fn atom<P>(p: P) -> Formula<P>;
pub fn check<M: Model>(model: &M, property: &Formula<M::Atom>)
    -> Result<Verdict<M::State, M::Action>, CheckError>;
pub fn check_with_limits<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError>;
pub fn check_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>;
pub fn check_minimized<M: Model>(model: &M, property: &Formula<M::Atom>)
    -> Result<Verdict<M::State, M::Action>, CheckError>;
pub fn check_minimized_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>;
pub fn check_fair<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq;
pub fn check_fair_with_limits<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
    limits: Limits,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq;
pub fn check_fair_with_options<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    fairness: &[Fairness<M::Atom, M::Action>],
    options: CheckOptions,
) -> Result<FairVerdict<M::State, M::Action>, CheckError>
where
    M::Action: Eq;
pub fn find_state<M: Model>(model: &M, target: M::Atom)
    -> Result<Option<Path<M::State, M::Action>>, CheckError>;
pub fn find_state_with_limits<M: Model>(
    model: &M,
    target: M::Atom,
    limits: Limits,
) -> Result<Option<Path<M::State, M::Action>>, CheckError>;
```

- `Formula<P>` represents a formula over propositions of type `P`. Build formulas from `atom` and the constants `Formula::truth()` and `Formula::falsity()`. Combine them with `not`, `and`, `or`, `implies`, `next`, `eventually`, `globally`, `until`, `weak_until`, and `release`. Each method consumes the formula and returns a formula of the same type. Use `clone()` to reuse one.
- `find_state` performs a breadth-first search of the model itself, including its initial states. It returns `Some(path)` when it reaches a matching state or `None` when it exhausts the search without a match. A model can express any state predicate as a proposition. The product with a negated formula cannot establish trigger reachability in general.
- `check` tests whether a property holds on all infinite paths. A positive test passes only on `Ok(Holds)`. `Ok(Violated(_))` carries replayable evidence, and `Err` indicates an inconclusive check. Diagnostic types implement `Debug` conditionally. Show the diagnostic together with the requirement ID, property name, and original formula when a test fails.
- By default, the functions perform exhaustive searches of finite models without limits. `check_with_limits` and `find_state_with_limits` take `Limits` by value as their last argument. `Limits::default()` sets all fields to `None`, which places no fixed upper bound on the corresponding resource. The functions return an error before registering a new element that would exceed a limit. An edge to a visited state leaves the state count unchanged. Reachability searches apply only the model state limit.

### Terminal policy

`CheckOptions::default()` uses `TerminalSemantics::Stutter` and unlimited search. The default policy repeats the labels of a state with no real successors indefinitely. This is also the policy of all temporal APIs that take no options. `TerminalSemantics::InfinitePathsOnly` leaves terminal states with zero outgoing edges. Only executions that can take real transitions forever are considered. A real self-loop still counts as a transition, and the first state of an eligible execution is still read at time zero. Both policies use every model initial state. An empty initial set produces `CheckError::EmptyInitial`.

Use `check_with_options` for an ordinary check and `check_fair_with_options` for an explicit fairness list. Both return `FairVerdict`. With no assumptions, the fair function gives the same verdict, witness and errors as the ordinary function with the same inputs. The ordinary function accepts actions that implement `Clone` alone. If every execution ends in a finite dead end, `InfinitePathsOnly` yields `NoFairExecutions` even without fairness assumptions. `Holds` requires at least one eligible execution. Reachability and terminal searches use the underlying model, so they still report raw paths to terminal states.

### Shortest product counterexamples

`check_minimized` checks the same property as `check` with terminal stuttering and unlimited search. `check_minimized_with_options` uses the same verdicts, limits, and terminal policies as `check_with_options`, including its separate existence check with a fresh budget under `InfinitePathsOnly`. An error in either search leaves the result inconclusive. Both functions accept an action type that implements `Clone` alone and search without fairness assumptions.

A returned violation minimizes the number of edges in the prefix plus the nonempty cycle of an accepting lasso in the reachable product of the model and the Büchi automaton for the negated formula. This count includes the closing edge and any terminal stutters. The entry may be any product vertex, provided the repeated walk visits an accepting product vertex. Any shortest lasso may be returned when several have equal length. The closing edge must return to the cycle entry in both product coordinates. The public witness contains the projection to model states and steps, so the shortest product lasso can be longer than a shortest violating model lasso. For example, the automaton for the negation of `Formula::falsity()` starts at a transient true node before entering the accepting empty node. Even a one-state model with a self-loop needs one prefix edge and one cycle edge in that product.

### Reusing model successors

`CachedModel::new(&model)` wraps a stable model and implements `Model` with the same associated types and bounds. Use the same wrapper across searches or replays to reuse successor lists. Each distinct state requested through `successors` computes its list once until `clear`, including empty lists for terminal states. Each call returns its own vector with the original order, actions, destinations, and duplicates. `cached_states` counts these lists. `initial` and `holds` are delegated on every call.

The cache stores successor lists only. Each search constructs its own automaton and product, starts with its configured limits, and collects its own statistics. A search counts the full list returned by the wrapper each time it requests successors, even on a cache hit. Entries computed during a search that returns an error remain available to later searches. The wrapper copies the list on every cache hit and retains every cached list until cleared or dropped. It uses interior mutability and is not `Sync`.

### Fairness-aware checks

`check_fair` and `check_fair_with_limits` check the property on infinite executions from all initial states that satisfy every supplied assumption. An empty list gives the same outcome as the corresponding ordinary check, with the same witness and errors. The fair checks require `Eq` on action values.

At each position, an action is enabled when the model returns any real outgoing edge with an equal action value. Equality includes any payload defined by the action's equality relation and is independent of the edge's destination. Include outgoing edges that would leave the candidate cycle or fail a later formula guard. An action is taken when the execution uses a real edge with that action value. A synthetic terminal stutter enables and takes no action. The terminal state's labels remain available to formulas and justice.

| Assumption | Condition on an infinite execution | Condition on a lasso cycle |
|---|---|---|
| `Weak(action)` | If the action is eventually always enabled (`FG enabled`), it is taken infinitely often (`GF taken`). | The cycle contains a state where the action is disabled or a step taking the action. |
| `Strong(action)` | If the action is enabled infinitely often (`GF enabled`), it is taken infinitely often (`GF taken`). | The action is disabled at every cycle state or the cycle takes the action. |
| `Justice(atom)` | The atom holds infinitely often (`GF atom`). | The atom holds at some cycle state. |

The finite prefix contributes to the property starting at time zero. Only the repeating cycle contributes to a lasso's fairness. Multiple assumptions must hold on the same execution. A fair counterexample may need to repeat vertices to take multiple edges or visit several justice labels in one cycle.

- `Violated(lasso)` provides a fair, replayable execution that falsifies the property.
- `Holds` requires at least one fair execution, and the property must hold on every fair execution.
- `NoFairExecutions` means no infinite execution from any initial state satisfies the assumptions. Justice can cause this result, for example when its only matching states are unreachable or the required labels occur on separate branches that can never meet again. In a finite model with at least one initial state and terminal stuttering, action assumptions alone always admit a fair execution.
- `Err` means the check could not decide.

The checker searches for a fair violation first. If that search completes without a violation and the assumptions include justice or the terminal policy is `InfinitePathsOnly`, it runs a separate search with `Formula::falsity()` to decide whether some fair execution exists. Each search starts with the same configured limits and its own budget. Exhaustion in either search propagates `CheckError::LimitExceeded`.

### Search and replay diagnostics

The diagnostic API is additive. Existing temporal checks and model searches retain their results, limits, and exploration order.

- `check_response(&model, trigger, response)` checks `G(trigger → F response)` and then starts a separate model-only `find_state` search for the trigger. The formula permits a response at the same position as its trigger, including time zero. `ResponseReport` exposes `verdict` and `trigger_path`, which is a shortest path to a trigger or `None` after a complete search without a match. A reachable trigger and a violating cycle can coexist. An absent trigger explains one form of vacuity.
- `check_response_with_limits(&model, trigger, response, limits)` starts each search with the same configured limits. The trigger search applies only `model_states`. An error in the temporal check prevents the trigger search from starting. An error in the trigger search is returned even if the temporal check completed. Limits do not share a budget across the two searches.
- `find_terminal(&model, unexpected)` performs a model-only breadth-first search from all initial states. A state is terminal if its real successor list is empty. The predicate is called only on terminal states, including initial terminals, and selects terminals the application considers unexpected. The result is a shortest path, `None` after complete search without a match, or an error. `find_terminal_with_limits(&model, unexpected, limits)` applies only `model_states`. A real action self-loop is an enabled transition. A dead end in the product can result from a failing automaton guard, while a search budget error leaves the search incomplete.
- `Path::replay(&self, &model)` checks the path length first, then its initial state and every action with its destination. A zero-step path can be valid. A stutter requires unchanged state and no real successors. `Lasso::replay(&self, &model)` checks every path step through the closing action before checking that the zero-based loop index selects a nonempty cycle and the final state equals the loop entry. Replay compares actions by equality. A successful replay establishes that the path is allowed by the model. Evaluating a temporal formula on the replayed infinite word is a separate check.

`ReplayError` distinguishes `InvalidLength`, `InvalidInitial`, `InvalidStep { index }`, `InvalidStutter { index }`, `InvalidLoopStart { index }`, and `LoopNotClosed`. Action and stutter errors use zero-based step indices. An invalid loop index reports the supplied index.

`Lasso::compact(&self, &model)` first replays the supplied lasso through its closing step and returns the same error if replay fails. If valid, it minimizes the total number of recorded steps among representations of the same infinite sequence of `(source state, step)` pairs, starting at time zero. It may reduce the repeated word to a shorter period, move the cycle entry earlier, and rotate the period to match the new entry. Compaction compares source states and actions using their Rust equality implementations and distinguishes real actions from synthetic stutters. The resulting sequence preserves LTL truth and any fairness the original execution satisfies in the supplied model. Use the shortest product check to select a different counterexample.

Use both fields of a response report when the requirement also requires the trigger to be possible.

```rust
let report = tokimori::check_response(&model, pending, completed)?;
assert!(matches!(report.verdict, tokimori::Verdict::Holds));
assert!(report.trigger_path.is_some());
```

### Fair response diagnostics

`check_response_fair(&model, trigger, response, &assumptions)` checks `G(trigger → F response)` on the fair executions and returns a `FairResponseReport`. As in the ordinary response check, a response may occur at the trigger position, including time zero. The bounded `check_response_fair_with_limits` form uses terminal stuttering. `check_response_fair_with_options` accepts a terminal policy and limits through `CheckOptions`. All three take a fairness list and require `Eq` on action values.

Read `report.verdict` as the temporal outcome on the eligible executions. Read `report.trigger` for the evidence that a trigger can occur.

| `FairTrigger` variant | Evidence |
|---|---|
| `Unreachable` | No state reachable in the underlying model, including its initial states, satisfies the trigger. |
| `ReachableWithoutFairContinuation(path)` | A shortest model path to a trigger exists. No eligible infinite execution visits a trigger. The model path may lead to a finite dead end or to a branch excluded by the assumptions. |
| `ReachableOnFairExecution(lasso)` | A replayable eligible execution visits a trigger. The visit can occur in the finite prefix or on the repeating cycle. |

The checker decides the response verdict first. A response counterexample itself serves as the fair trigger lasso. Otherwise, model-only breadth-first search finds a shortest trigger path. If a trigger and a fair execution both exist, the checker searches for a fair violation of `G ¬trigger` to decide whether a trigger occurs on an eligible execution. Each search has a fresh budget based on the supplied limits. The model-only search uses only `model_states`. An error from any search is returned in place of a report.

### Search statistics

`check_with_stats(&model, &property, limits)` and `find_state_with_stats(&model, target, limits)` return a `SearchReport` with `result` and `stats`. `result` is the same `Result` as the corresponding search with limits. Statistics record the work of that search. A product guard can prune reachable model branches. A model-only search can stop at the first match. Neither function performs a separate census to fill its report.

| Field | Counting rule |
|---|---|
| `model_states` | Each distinct model state successfully registered, including initial states. Duplicate discoveries and failed insertions add nothing. If initial registration fails partway, successful earlier insertions still count. |
| `model_transitions` | Add the complete length of each `successors` result. Parallel and duplicate entries count separately. Re-expanding a model state in different product vertices counts each call. A list is counted in full even when a limit stops processing it. Synthetic stutters add nothing. |
| `automaton_states` | Each automaton state successfully registered, including the acceptance set index where applicable. |
| `product_states` | Each distinct pair of model state and automaton state successfully registered. |
| `product_edges` | Each successfully stored product edge. Parallel edges and synthetic stutters count. A failed vertex or edge insertion does not count as an edge. |

Model-only reachability has zero automaton and product counts. A report retains all observed counts when a search returns an error. Use its result to distinguish a completed search from partial statistics.

For example, checking `Formula::falsity()` on a model with one initial terminal state builds two automaton states (the true node and the empty node) and two product vertices. The two synthetic stutters count as product edges, and there are no model transitions. The counts in field order are `1, 0, 2, 2, 2`. When comparing measurements, hold the model, formula, limits, enumeration order, and search kind fixed.

### Contract for model authors

1. Provide at least one initial state. The number of reachable states and the number of successors per state must be finite. The same inputs must produce the same results. Include information about time, randomness, queues, or retry counts in the state or inputs when it affects future behavior.
2. Equal states must have equal proposition values and the same choices and successors. For example, identical displays with different remaining retry budgets normally represent different states. Keep the enumeration order stable for reproducible diagnostics. Verdicts must be independent of that order.
3. `successors` returns all permitted actions and outcomes. Preserve each edge's action for replay, even when distinct actions reach the same state. Include the chosen outcome in the action to replay nondeterministic results. Leave real network sends and database updates outside the search.
4. An empty successor list means termination. Check that termination is allowed as a separate property. Reserve empty sets and `false` for valid observations. The initial trait requires total functions, so check fallible setup during model construction and stop the test if construction fails or an observation is unavailable.
5. Evaluate formulas against state labels. To express a property about actions, include information such as the previous action in the state and define its initial value. Specify how values persist at terminal states. The time unit is 1 model transition. Interpret deadlines in transitions, independent of elapsed seconds.

## Semantics

Let the model be `M = (S, I, →, L)`. Under the default terminal policy, add `s —Stutter→ s` only when model state s has no successors. `InfinitePathsOnly` uses the real transitions of M directly. Waiting is unavailable at nonterminal states unless the model permits it. Time 0 is the initial state. The property holds if φ is true on every eligible infinite path from every initial state and the eligible set is nonempty. There is no implicit fairness.

| Notation | Truth condition at time i |
|---|---|
| X p | p holds at i + 1 |
| F p / G p | p holds at some position from i onward / at every position from i onward |
| p U q | q holds at some j ≥ i, and p holds at every position from i up to, but excluding, j |
| p W q | p U q or G p |
| p R q | q holds forever, or p holds at some j ≥ i and q holds from i through j inclusive |

On `{p} → ∅ → {p}^ω` at time 0, p and X X p are true, and X p is false. A finite log has no implied terminal self-loop, so the same result cannot be assumed for the log.

### Conditions for comparison with xiryu

xiryu's `state_machine` has no implicit waiting. Use `InfinitePathsOnly` when comparing infinite paths with the same real transitions. If using default stuttering, agree on a specification counterpart for each synthetic terminal loop. For example, consider a model with `s0 → s1` reaching a terminal state and `s0 → s2` reaching a self-loop. Under default stuttering, Tokimori violates `F s2` on the branch to `s1`. With `InfinitePathsOnly`, Tokimori reports `Holds`, corresponding to xiryu's `VERIFIED`. A real self-loop at `s1` makes the violating branch infinite for both. If only the terminal branch exists, `NoFairExecutions` corresponds to xiryu's `VACUOUS` for the absence of infinite runs. For termination checks, enumerate reachable states of the model itself. A product graph can drop paths that stop matching the negated formula. [Delivery example](delivery.md)

The comparison concerns corresponding infinite sequences of propositions. If the requirement includes the action history, distinguish the synthetic `Stutter` from actual actions. When the specification adds fairness conditions, includes unobservable intermediate actions, or permits finite termination as written, establish the correspondence before relying on it.

## From the negated formula to a Büchi automaton

The checker uses the tableau construction by Gerth et al. as its basis. At the entry point, negate φ once and build a standard Büchi automaton (BA) with state-based acceptance whose language is `L(A) = { w | w ⊨ ¬φ }`. The public formula and the internal negation normal form are separate representations. [Gerth et al.'s tableau construction](https://orbi.uliege.be/bitstream/2268/116644/1/GPVW95-pstv.pdf)

1. Eliminate implication and expand `F p ≡ true U p`, `G p ≡ false R p`, and `p W q ≡ q R (p ∨ q)`. To push negation inward, dualize the Boolean connectives, pass through X, and swap U and R while negating the operands in their original order. The internal representation contains only constants, positive and negative literals, ∧, ∨, X, U, and R.
2. Begin the expansion with `todo = {NNF(¬φ)}` and `now = next = ∅`. Keep each formula removed from `todo` in `now` to expand it at most once per time step. Reject any branch that contains false or contradictory literals. For ∧, add both operands. For ∨, split into two branches. For X p, add p to `next`.
3. Split `u = p U q` into “q now” and “p now and u next.” Split `r = p R q` into “q and p now” and “q now and r next.” Keep the expanded compound formulas in `now` as well.
4. When `todo` is empty, identify completed nodes by the pair `(now, next)`. The first expansion produces the initial set of completed nodes. The literals in a node's `now` form its guard on outgoing transitions. To expand a successor, seed `todo` with **only `next`** and reset `now` and `next` to empty. An empty set of obligations leads to an empty node that can read any symbol. A contradiction eliminates the branch.
5. For each U subformula u, define `Fᵤ = { n | u ∉ now(n) or rhs(u) ∈ now(n) }` and require infinitely many visits to each set. This excludes indefinite postponement of U. Applying the same condition to R would incorrectly discard runs where the right operand holds forever.
6. With k > 0 acceptance sets, BA states are pairs `(n, i)`. The index i is the next set to wait for and starts at 0. Advance it to `(i+1) mod k` only when the source node n belongs to Fᵢ. The acceptance condition is `i = 0 ∧ n ∈ F₀`. With k = 0, all states are accepting. If any acceptance set is empty, there is no accepting run.

## Product graph and emptiness checking

`L(M × A) = ∅` means that no infinite path violates φ. The options and fairness APIs also account for the existence of eligible infinite paths. Treat every model state as accepting without converting the entire model to a separate BA.

```text
roots = I × initial(A)
queue = register each root once
while queue is not empty:
    (s, q) = queue.pop_front()
    if the guard of q does not match L(s), skip this vertex
    if q has no BA successors, skip this vertex
    for (action, t) in model successors (add terminal self-loops under Stutter):
        for r in the BA successors of q:
            if (t, r) is new, store its parent and action and add it to queue
            store the edge (s, q) ─action→ (t, r)
for C in the strongly connected components of the reachable product graph:
    if C contains an accepting vertex and either has at least 2 vertices or has a self-loop:
        reconstruct a counterexample through the accepting vertex and return Violated
return no violation
```

- Each transition consumes 1 label at its source. A branch ends when the BA has no transition. Only terminal states of the model get synthetic self-loops, and only under `Stutter`. Dead ends in the BA or product graph remain dead ends. A BA with no initial states can represent the empty language.
- Key visited vertices by the model state and BA state, including the acceptance set index. Use `holds` to check the positive and negative propositions in the guard without constructing the power set of all propositions.
- The initial release keeps adjacency lists for the reachable subgraph and finds strongly connected components (SCCs) with an iterative implementation of Kosaraju's algorithm. Storing reverse edges lets the implementation separate search from counterexample reconstruction. After graph construction, time and space are both `O(|V| + |E|)`. Converting a formula takes exponential time in the worst case, and the product has at most `|S| × |Q|` vertices.

### Finding a shortest accepting product lasso

In the reachable product, breadth-first parent links give a shortest prefix from any initial vertex to each possible loop entry. For every entry, search for a shortest nonempty walk returning to it that visits an accepting vertex. Breadth-first search can carry a bit recording whether acceptance has been seen and recognize a return only after taking an edge. The bit also accounts for acceptance at the loop entry. Compare the sum of prefix and cycle lengths across all entries. Exploring both values of the bit allows the shortest accepting walk to visit a vertex before and after acceptance. Use complete product edges for reconstruction to keep their original actions when several edges share a destination. After product construction, this takes `O(V(V + E))` time and `O(V + E)` space for `V` reachable vertices and `E` edges.

### Searching the product under fairness assumptions

Start with the full reachable product and its parent links. For each cyclic SCC with an accepting vertex, look for a state with each required justice label and either a matching internal edge or a disabled state for each weak action assumption. Test enablement against the full outgoing list of each cyclic product vertex. This includes actions on edges that leave the component or enter a vertex whose later guard fails.

If an SCC has no internal edge for a strong action assumption, no fair cycle in that SCC can visit a vertex enabling that action. Remove those vertices from the cycle search and recompute SCCs. Repeat until a suitable component is found or no further removals are possible. The reachable prefix still uses the original parent links and may cross removed vertices. For a witness, start at the accepting vertex and use breadth-first searches within its component to visit the selected states and take the selected edges, then return to the accepting vertex. The resulting closed walk may visit a vertex more than once.

For a product of `V` vertices and `E` edges with `k` fairness assumptions, there are at most `V + 1` SCC passes. Each pass takes `O((k + 1)(V + E))` time including assumption checks. Witness routing takes another `O((k + 1)(V + E))` time. Graph and auxiliary space are `O(V + E + k)`, with up to `O((k + 1)V)` space for the witness. These bounds apply after constructing each product and assume unit-cost model observations and action comparisons.

If the violation search completes without a witness and justice was specified or the policy is `InfinitePathsOnly`, search separately for a fair execution by checking `Formula::falsity()`. With `Stutter` and only action assumptions, take any reachable bottom SCC of the totalized model and repeat a closed walk that takes all its edges. Every action enabled there is taken infinitely often. A terminal bottom SCC repeats its stutter.

## Replaying counterexamples

Reconstruct the prefix to the cycle entry by following its parent links back to an initial vertex. The ordinary search chooses an accepting entry, takes an outgoing edge within its component, and finds a return path. A self-loop suffices in this case. Under fairness assumptions, construct a [closed walk through the required states and edges](#searching-the-product-under-fairness-assumptions). The [shortest product search](#finding-a-shortest-accepting-product-lasso) may choose a nonaccepting entry when the cycle visits an accepting vertex. Verify that the return is to **the same product vertex** before projecting the path onto model states.

- `Path` includes the initial state. It satisfies `states.len() == steps.len() + 1`, and each action takes the preceding state to the following state.
- `Lasso` satisfies `0 ≤ loop_start < steps.len()`. Its final state equals `states[loop_start]`. Repeat the actions in `steps[loop_start..]`. When reading the infinite word, omit the final stored state used to show that the cycle closes, so it is not read twice.
- The checker reconstructs the witness from edges already stored in the product graph and checks that the final edge returns to the same product vertex. If reconstruction fails, it returns `InvalidWitness`. The ordinary and fairness-aware searches may choose any valid counterexample for their inputs. The shortest product search minimizes the total length and may choose any of the shortest counterexamples.
- The conformance tests replay each edge against the model. They check that `Stutter` repeats a state with an empty successor list and evaluate the original formula over the infinite path described by the prefix and cycle. Distinct model states can have the same observations.

## Verification plan

The independent test evaluator solves the original formula directly on a sequence with a repeating cycle. It stores a Boolean value at each position except the duplicate state that closes the cycle. X wraps from the last position to the start of the cycle. For U, start with all values false and iterate `q ∨ (p ∧ X u)` to a fixed point. For R, start with all values true and iterate `q ∧ (p ∨ X r)` to a fixed point. For W, use the same recurrence as U and start with all values true. The evaluator is independent of the checker's normalization, tableau construction, and SCC code.

The regression tests use n = 1, 2, or 3 states. Each model advances in order from initial state 0 to state n−1 and loops from the final state to a chosen state j (0 ≤ j < n). Label each state with one of ∅, {p}, {q}, or {p, q}. Counting distinct models even when they represent the same infinite word yields 4 + 32 + 192 = 228 models.

Evaluate the following 10 formulas at the initial position of each model. The counts in parentheses give the number of the 228 models in which the formula is false and serve as a check on the independent evaluator.

- `X p` (114), `F p` (34), `G p` (194)
- `p U q` (80), `p W q` (74), `¬(p W q)` (154), `p R q` (148)
- `G F p` (70), `F G p` (158), `G (p → F q)` (50)

| Case | What to verify |
|---|---|
| 228 models × 10 formulas | Compare each verdict with the independent evaluation. Treat the total of 1,076 false results as a cross-check. Replay every edge of each returned counterexample and verify that the original formula is false on it. |
| Branching and multiple initial states | A single violating path is enough for a violation. Unreachable accepting cycles leave the verdict unchanged. |
| Time, duality, and nesting | Compare formulas covering initial labels, X p and X X p, ¬(p W q), ¬(p R q), G F p and F G p, responses at the same instant, and empty obligations. |
| BA and SCC | Distinguish a single visit to an accepting vertex, a nonaccepting cycle, an accepting self-loop, alternating visits to multiple acceptance sets, and visits to only one set. |
| Search boundary cases | Check empty initial sets, insertion of terminal self-loops, meeting a budget exactly and exceeding it by 1 element, state revisits, and changes to scheduling order. |
| Fairness | Compare direct expectations and bounded closed-walk enumeration on two-state graphs. Replay each fair counterexample and check its cycle against the fairness assumptions and its infinite word against the original property. |
| What the tests establish | Distinguish changing one action from making the antecedent unreachable in the [delivery example](delivery.md). |

In Phase A, the independent evaluator was run on its own and the conformance tests were compiled. The conformance tests compare the checker implemented in Phase B with the independent evaluator for every verdict across 228 models × 10 formulas and replay counterexamples for violations. Agreement on small models alone cannot prove soundness or completeness for arbitrary models. [Conformance tests](development.md#checker-conformance-tests)
