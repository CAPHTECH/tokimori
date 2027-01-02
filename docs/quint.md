# Quint adapter

[Design overview](README.md) · [Mapping contract](mapping.md) · [Rust API](../src/quint.rs) · [Runnable example](../examples/quint.rs) · [Quint source](../examples/quint/delivery.qnt) · [Cross-check](../tools/check_quint.py)

Enable the `quint` Cargo feature to read a strict subset of [Quint](https://quint-lang.org/docs/lang)
into a `mapping::Inventory`. The feature is off by default, adds no dependencies and needs no Quint
installation. The subset follows Quint 0.35.1.

Call `tokimori::quint::read_inventory(source, text, &selection)`. The `Selection` names the module,
the initial and step actions, the properties to check and the definitions to leave out. Then
compare the inventory with the reviewed bindings by calling [`mapping::validate`](mapping.md).

```sh
cargo run --example quint --features quint
```

The adapter does not evaluate expressions and does not check types. Run `quint typecheck` on the
same file first. The results below apply only to source text that Quint accepts.

## Supported source

The input is the text of one file. It contains modules, comments and nothing else. The adapter
reads the selected module and ignores the contents of other modules apart from matching their
structure. A module that uses another one has an `import`, which is reported as unsupported.

### Declarations

Every declaration of the module appears in the inventory in source order, except the excluded
ones. Each one has its name as the ID. An `import`, `export` or `assume` has its text as the ID.

| Declaration | Meaning in the inventory |
|---|---|
| `var` | `Fact`, `variable` |
| `pure val` | `Fact`, `parameter` |
| `type` | `Fact`, `type` |
| `def`, `pure def`, and `val` that is not selected | `Fact`, `definition` |
| `action` selected as `init` | `Fact`, `initial` |
| `action` selected as `step` | `Fact`, `step`, or `Unsupported` |
| `action` listed in the step | `Fact`, `branch` |
| Other `action` | `Fact`, `action` |
| `val` or `invariant` selected as a property | `Property::Always` of its own name |
| `observation` selected as a property | `Property::Reachable` of its own name |
| `temporal` selected as a property | `Property`, or `Unsupported` |
| `temporal` used by a selected `temporal` definition | `Assumption`, or `Unsupported` |
| `const`, `assume`, `import`, `export` | `Unsupported` |

The role of an initial action, a branch or another action begins with `nondeterministic ` if its
body contains `nondet`, `oneOf` or `any`, for example `nondeterministic branch`. The adapter does
not read the choice. The role asks the reviewer to compare it.

A `temporal` definition is used if its name occurs in the body of a selected `temporal`
definition or of another used one. The assumption applies to every selected definition that uses
it, directly or through others.

Each `temporal`, `invariant`, `observation` and `run` definition needs a decision. Select it, use
it in a selected property or list it in `excluded`. Otherwise the adapter returns `Unselected`.
Other declarations cannot be excluded. A `run` can only be excluded, because it is a test of the
Quint model. A plain `val` that is meant as an invariant cannot be recognized. It appears as a
`definition`, so the reviewer sees it.

### Step action

The body of the step action must be `any { A, B, ... }`. Each entry is the name of a distinct
action of the module without parameters, other than the initial and the step action. Every branch
then has its own fact. A branch without a reviewed binding is a `Missing` diagnostic, and a branch
added to the step also makes the step's binding `Stale`. For any other body the step is
`Unsupported`, and no action has the role `branch`. Give an inline branch its own name.

### Temporal definitions

`P` and `Q` are names of `val`, `invariant` or `observation` definitions of the module without
parameters.

| Property | Meaning |
|---|---|
| `always(P)` | `Always(P)` |
| `always(not(P))` | `Never(P)` |
| `eventually(P)` | `Eventually(P)` |
| `always(eventually(P))` | `InfinitelyOften(P)` |
| `always(P implies eventually(Q))`, `P leadsTo Q` | `Response` from `P` to `Q` |

A property can have premises, written as `F implies property`. `F` is the name of a `temporal`
definition, or several distinct names joined by `and` or listed in `and { ... }`. The body of each
named definition must be one of these calls.

| Premise | Meaning |
|---|---|
| `weakFair(A, v)` | `Assumption::Weak(A)` |
| `strongFair(A, v)` | `Assumption::Strong(A)` |

`A` is a branch of the step action. `v` lists every state variable of the module exactly once, in
any order. Write a tuple, or the plain name if there is one variable.

The premise is a separate definition because an assumption needs its own ID, location and review.
`F implies property` holds on all executions exactly when the property holds on all executions
that satisfy `F`. This is how Tokimori applies fairness assumptions.

Operators have Quint's precedence. `and` binds more tightly than `leadsTo`, which binds more
tightly than `implies`. `implies` associates to the left, so `F implies G implies property` is no
list of premises. Redundant parentheses, and trailing commas inside brackets, are accepted. The
method form, such as `P.always()`, is not. Anything else makes the definition `Unsupported`.

### Reasons

The first reason that applies is reported.

| Declaration | Reason |
|---|---|
| Any of the following, and the initial action | `the definition has parameters` |
| Selected `temporal` with `next`, `orKeep`, `mustChange` or `enabled` in its body | `the property observes steps or enabledness` |
| Selected `temporal` with `weakFair` or `strongFair` in its body | `weakFair and strongFair need a separate definition that the property uses as a premise` |
| Selected `temporal` outside the grammar | `the formula is not one of the supported forms` |
| Selected `temporal` | `a premise is not a temporal definition of this module` |
| Selected `temporal` | `a predicate is not a val, invariant or observation of this module without parameters` |
| Used `temporal` | `the premise is not weakFair(A, v) or strongFair(A, v)` |
| Used `temporal`, where `A` is a name | `the fair action is not a branch of the step action` |
| Used `temporal` | `the fairness subscript does not list every state variable exactly once` |
| Step action | ``the step is not `any` of distinct named actions of this module`` |
| `const` | `the constant has no value in this module` |
| `assume` | `assumptions about constants are not supported` |
| `import`, `export` | `imports, exports and instances are not supported` |

Replace a `const` by a `pure val` to fix a parameter. One inventory covers one choice of values.

### Source structure

The adapter separates the source into the tokens of Quint's grammar and matches the brackets.
Comments, whitespace and a `#!` line at the start of the file separate tokens and have no other
effect. LF and CRLF line endings are supported.

A declaration begins at its first keyword, outside all brackets of the module body. It ends at the
last token before the next declaration, a semicolon or the end of the module. The semicolon is no
part of its text. `invariant` and `observation` begin a declaration only if a name follows and the
previous token can end an expression, because Quint also accepts them as names.

These cases are `UnsupportedSyntax` at the line of the offending token.

- A character that begins no token, a string or comment without an end, or unmatched brackets.
- Text outside the modules, or text in a module that begins no declaration. Outside all brackets,
  this includes a name, a literal, `any`, `all`, `if` or `match` directly after a token that can
  end an expression. An `import` or `export` is exempt.
- A local definition outside brackets, such as `action a = nondet i = S.oneOf() x' = i`. Its end
  depends on the grammar of expressions. Write `action a = { nondet i = S.oneOf() x' = i }`.
- A definition without a body, a destructuring definition such as `val (a, b) = e`, a qualified
  name in a definition, or a `nondet` definition at the top level of a module.

A token that can end an expression is a name, a literal, a built-in type or a closing bracket,
except the one that closes the condition of an `if`.

### Selection errors

`MissingModule` and `DuplicateModule` concern the selected module. `DuplicateDefinition` reports a
name that is defined twice in it. `MissingDefinition` and `WrongQualifier` name the field of the
selection. `init` and `step` accept an `action`. `properties` accepts a `temporal`, an `invariant`,
an `observation` or a `val`. `excluded` accepts a `temporal`, an `invariant`, an `observation` or a
`run`.

`ConflictingSelection` prevents a hidden dependency. An excluded name must not occur in the text
of an included declaration. A selected `temporal` definition must not occur in another one,
because it cannot be a property and a premise at the same time. The comparison uses tokens, so a
local name or record field that equals an excluded name is also rejected.

The [Rust documentation](../src/quint.rs) gives the order of these checks.

## Semantics

### Executions

Quint's verifier gives its model checkers the initial and step actions without `[Next]_vars`, and
its deadlock check is off. With TLC, every state can then repeat forever, and a state without a step
repeats forever. The experiments under [Comparison](#comparison-with-quint) confirm both. Each
property therefore has this scope.

```rust,ignore
Scope { terminal: TerminalSemantics::Stutter, idling: Idling::AtEveryState }
```

The Rust model needs a self-loop at every state. The example adds `Action::Idle`, which belongs to
no Quint branch. With this action no state is terminal. Check deadlocks separately by calling
`find_terminal` on a model without `Idle`.

### How each element is preserved

| Element | Treatment |
|---|---|
| Choice between branches | One fact for each branch. The Rust model returns each enabled branch as a successor. |
| `nondet` and `oneOf` | The text stays in the fact, and its role is marked. The Rust model returns one successor for each possible value. |
| Next-state values, `x' = e` | The text stays in the fact of the action. |
| Unchanged variables, `x' = x` | The text stays in the fact. Quint 0.35.1 accepts an action that leaves a variable unassigned at type checking. TLC then stops with an error. |
| `next`, `orKeep`, `mustChange`, `enabled` in a property | `Unsupported`. A Tokimori atom observes one state. |
| Termination | A state without a step repeats. `eventually` can be satisfied or violated there. |
| Fairness | A named premise, bound to the properties that use it. |
| Invariants and observations | `Always` over all reachable states, and `Reachable` by a finite path. |

### Fairness

`weakFair(A, v)` and `strongFair(A, v)` concern steps that satisfy `A` and change `v`. Tokimori
compares the actions of steps. Review these points for each fair action.

- **Return a step that changes no variable only as `Idle`.** Quint does not count it as an
  occurrence of `A`, and it does not enable `A`.
- **Return every action that permits a step.** If `A` and `B` can both lead from one state to the
  same next state, Quint counts that step for both. The Rust model needs both successors.
- **Use one Rust action for `A`.** If `A` contains a `nondet` choice, its steps must be equal as
  Rust actions. A payload that depends on the choice would make the assumption stronger.

The subscript must cover all variables. In an experiment, `weakFair(complete, n)` with an action
that changes only `phase` put no constraint on `complete`, and TLC reported a violation that
`weakFair(complete, (phase, n))` excludes.

Tokimori reports `NoFairExecutions` if no execution satisfies the assumptions. Quint reports that
the implication holds.

## Comparison with Quint

The [example](../examples/quint.rs) has an order that is completed or retried. `complete` ends the
delivery. `retry` and `resume` can alternate forever. Strong fairness for `complete` guarantees
the delivery. Weak fairness admits endless retries, because `complete` is disabled during each
retry. The example replays the violating cycle on the model and on the `Delivery` implementation.

```sh
python3 tools/check_quint.py --quint path/to/quint
```

The script runs the Rust example and Quint on the same source, and compares the results case by
case. It fails on a mismatch, a missing case, another Quint version or output without a verdict.
`quint verify` needs Java and downloads Apalache 0.62.4, which contains TLC, on first use. Set
`QUINT_HOME` to choose the download directory. The default is `~/.quint`.

These results were recorded with Quint 0.35.1, its default Apalache 0.62.4 and the TLC in that
archive, and Java 21.

| Case | TLC (exit code) | Tokimori |
|---|---|---|
| `loggedInRange` | `[ok]` (0) | `Holds` |
| `neverRetried` | `[violation]` (1) | `Violated` |
| `retrying` | `[observed]` (0) | Reachable |
| `deliveredWhenStrong` | `[ok]` (0) | `Holds` |
| `deliveredWhenWeak` | `[violation]` (1), back to `retry` | `Violated`, repeats `Retry` and `Resume` |
| `pendingIsDelivered` | `[ok]` (0) | `Holds` |
| `staysDelivered` | `[ok]` (0) | `Holds` |
| `deliveredWithoutResume` | `[violation]` (1) | `Violated`, repeats `Idle` |

The commands differ in what they establish.

| Evidence | Command | Scope |
|---|---|---|
| Exhaustive | `quint verify --backend tlc` with `--temporal`, `--invariants` or `--observation` | For a result without a counterexample, all 5 reachable states and all their infinite executions |
| Bounded | `quint verify --max-steps 6 --invariants ...` with Apalache | Executions of up to 6 steps. A longer violation stays open. |
| One simulated run | `quint run --max-samples 1 --max-steps 8 --seed 1` | The states of that run. Other runs stay open. |

The script compares temporal properties only with TLC.

- Apalache 0.62.4 stops with `Handling fairness is not supported yet!` for the premises above.
- Quint calls Apalache's support for temporal properties experimental. In an experiment where
  `pending` is false forever in a state without a step, `always(eventually(pending))` was
  `[violation]` in TLC and `[ok]` in Apalache with `--max-steps 5`. Apalache did not report the
  repetition of the last state.
- `quint verify --temporal` with Apalache asks for confirmation. Without input it exits with code
  0 and checks nothing. Look for `[ok]` in the output in addition to the exit code.

One property that is sensitive to stuttering, such as `always(next(n) == n)`, makes TLC reject
the whole module, even if another property is selected.

## What still needs review

The [mapping rules](mapping.md#what-still-needs-review) list what validation leaves open. For Quint,
also compare the bodies of the predicates and actions with the Rust model. The adapter reports a
changed text, but does not compare its meaning. The cross-check covers the delivery example only.
