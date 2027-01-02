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
same file first. The results below apply only to source text that Quint accepts. Where type
checking is not enough, the adapter asks for a [Boolean annotation](#boolean-types).

The inventory grows linearly with the source text, except for `applies_to`. It lists each pair of an
assumption and a property, so its size can reach the number of assumptions times the number of
properties. The running time is usually close to linear. To find those pairs through shared
definitions, it can grow with the source text times the smaller of the two numbers. There is no
limit, so consider this before you read a large generated source.

## Supported source

The input is the text of one file. It contains modules, comments and nothing else. The adapter
reads the selected module. In other modules it only matches the brackets. A module that uses
another one has an `import`, which is reported as unsupported. Module names are compared by their
tokens, so `module A /* x */ :: B` has the name `A::B`.

### Declarations

Every declaration of the module appears in the inventory in source order, except the excluded
ones. Each one has its name as the ID. An `import`, `export` or `assume` has its text as the ID.
The name of an `assume` still counts as a definition when the adapter looks for repeated names.

| Declaration | Meaning in the inventory |
|---|---|
| `var` | `Fact`, `variable` |
| `pure val` | `Fact`, `parameter` |
| `type` | `Fact`, `type` |
| `def`, `pure def`, and `val` that is not selected | `Fact`, `definition` |
| `action` selected as `init` | `Fact`, `initial`, or `Unsupported` |
| `action` selected as `step` | `Fact`, `step`, or `Unsupported` |
| `action` listed in the step | `Fact`, `branch` |
| Other `action` | `Fact`, `action` |
| `val` or `invariant` selected as a property | `Property::Always` of its own name, or `Unsupported` |
| `observation` selected as a property | `Property::Reachable` of its own name, or `Unsupported` |
| `temporal` selected as a property | `Property`, or `Unsupported` |
| `temporal` used by a selected `temporal` definition | `Assumption`, or `Unsupported` |
| `const`, `assume`, `import`, `export` | `Unsupported` |

Two facts record the selection. `$init` has the role `selected initial action` and `$step` has the
role `selected step action`. Each one follows the selected definition, and has its line and its
name as the text. They are needed because validation does not compare roles. If another action is
selected, the text differs and the binding is `Stale`. The selected module needs no such
fact. Its declarations are in the inventory with their lines and texts, and it cannot depend on
another module.

The role of an initial action, a branch or another action begins with `nondeterministic ` if its
body contains `nondet`, `oneOf` or `any`, for example `nondeterministic branch`. The adapter does
not read the choice. The role asks the reviewer to compare it.

A `temporal` definition is used if its name occurs in the body of a selected `temporal`
definition or of another used one. The assumption applies to every selected definition that uses
it, directly or through others.

Each `temporal`, `invariant`, `observation` and `run` definition needs a decision. Select it or
list it in `excluded`. A `temporal` definition that a selected one uses as a premise needs no
entry. Otherwise the adapter returns `Unselected`. Other declarations cannot be excluded. A `run`
can only be excluded, because it is a test of the Quint model. A plain `val` that is meant as an
invariant cannot be recognized. It appears as a `definition`, so the reviewer sees it.

### Boolean types

Two definitions can pass `quint typecheck` with a type that the tools reject later. Quint then
reports `Expected a Boolean value`.

- **A selected `val`**, such as `val p = x` for an integer `x`. It needs the annotation `: bool`.
- **The initial action**, such as `action init = i => x' = i`, or `action init = make` for an
  action `make` with parameters. It needs the annotation `: bool`, or a body that is an assignment
  `x' = e`, `all { ... }` or `any { ... }`. Parentheses and braces around the whole body are
  accepted. A body with a local definition, a call or another name needs the annotation.

With the annotation, `quint typecheck` rejects any other type. The annotation must be exactly
`: bool`, because the adapter does not resolve type names. In all other places type checking is
enough. It rejects a predicate, an `invariant`, an `observation` or a branch of the step that is not
Boolean.

### Step action

The body of the step action must be `any { A, B, ... }` without parentheses. Each entry is the
plain name of a distinct action of the module without parameters, other than the initial and the
step action. Every branch then has its own fact. A branch without a reviewed binding is a
`Missing` diagnostic, and a branch added to the step also makes the step's binding `Stale`. For any
other body the step is `Unsupported`, and no action has the role `branch`. Give an inline branch
its own name.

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

The first reason that applies is reported. An empty parameter list, as in `p()`, counts as no list.

| Declaration | Reason |
|---|---|
| A selected or used definition, the initial and the step action | `the definition has parameters` |
| Selected `val` | ``the selected val has no `: bool` annotation`` |
| Initial action | ``the initial action needs a `: bool` annotation or a body that is an assignment, `all` or `any` `` |
| Selected property with `next`, `orKeep`, `mustChange` or `enabled` in its body or in a definition it depends on | `the property observes steps or enabledness` |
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

A property depends on every definition of the module whose name occurs in its body, directly or
through others, whatever its qualifier. This matters for `enabled`. Quint also accepts it in a
`val`, a `def` or an `action`, for example `action en = enabled(a)` followed by `val p = en`. The only
names that are not followed are those of `temporal` definitions in the body of a `temporal`
definition. They are premises with their own row in this table, or the formula is outside the
grammar. The comparison uses tokens, so a record field named `enabled` or `next` has the same effect.

Replace a `const` by a `pure val` to fix a parameter. One inventory covers one choice of values.

### Source structure

The adapter separates the source into the tokens of Quint's grammar and matches the brackets.
Comments and whitespace separate tokens and have no other effect. A `#!` line is accepted only if
the file begins with it. LF and CRLF line endings are supported.

A declaration begins at its first keyword, outside all brackets of the module body. It ends at the
last token before the next declaration, a semicolon or the end of the module. The semicolon is no
part of its text. `invariant` and `observation` begin a declaration only if a name follows and the
previous token can end an expression, because Quint also accepts them as names. They also begin a
declaration after the star of `import m.*`.

These cases are `UnsupportedSyntax` at the line of the offending token.

- A character that begins no token, a string or comment without an end, or unmatched brackets. As in
  Quint, a `//` comment needs a line break, also on the last line of the file.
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
`find_terminal` on a model that returns every enabled branch and leaves out only these added
steps. Keep a branch such as `action keep = x' = x`. It changes nothing, but it is enabled, so Quint
has no deadlock there.

### How each element is preserved

| Element | Treatment |
|---|---|
| Choice between branches | One fact for each branch. The Rust model returns each enabled branch as a successor. |
| `nondet` and `oneOf` | The text stays in the fact, and its role is marked. The Rust model returns one successor for each possible value. |
| Next-state values, `x' = e` | The text stays in the fact of the action. |
| Unchanged variables, `x' = x` | The text stays in the fact. Quint 0.35.1 accepts an action that leaves a variable unassigned at type checking. TLC then stops with an error. |
| `next`, `orKeep`, `mustChange`, `enabled` in a property or behind its predicates | `Unsupported`. A Tokimori atom observes one state. |
| Termination | A state without a step repeats. `eventually` can be satisfied or violated there. |
| Fairness | A named premise, bound to the properties that use it. |
| Invariants and observations | `Always` over all reachable states, and `Reachable` by a finite path. |

### Fairness

`weakFair(A, v)` and `strongFair(A, v)` concern steps that satisfy `A` and change `v`. Tokimori
compares the actions of steps. Review these points for each fair action.

- **Give a step that changes no variable another Rust action than `A`.** Quint does not count it as
  an occurrence of `A`, and it does not enable `A`. `Idle` can represent it in the temporal checks.
  The deadlock check still needs it.
- **Return every action that permits a step.** If `A` and `B` can both lead from one state to the
  same next state, Quint counts that step for both. The Rust model needs both successors.
- **Use one Rust action for `A`.** If `A` contains a `nondet` choice, its steps must be equal as
  Rust actions. A payload that depends on the choice changes both when the action is enabled and
  when it occurs. That can weaken or strengthen the assumption. For example, `A(0)` and `A(1)` can
  alternate in being enabled while `A` is always enabled.

The subscript must cover all variables. In an experiment, `weakFair(complete, n)` with an action
that changes only `phase` put no constraint on `complete`, and TLC reported a violation that
`weakFair(complete, (phase, n))` excludes.

Tokimori reports `NoFairExecutions` if no execution satisfies the assumptions. Quint reports that
the implication holds.

## Comparison with Quint

The [example](../examples/quint.rs) has an order that is completed or retried. `complete` ends the
delivery. `retry` and `resume` can alternate forever. Strong fairness for `complete` together with
weak fairness for `resume` guarantees the delivery. Neither part can be weakened.

- With weak fairness for both, the retries can go on forever, because `complete` is disabled during
  each retry (`deliveredWhenWeak`).
- Without fairness for `resume`, the order can stay at `Retrying` forever, where `complete` is
  disabled (`deliveredWithoutResume`).

The example replays each violating execution on the model and on the `Delivery`
implementation. It then reads the states and steps without the checker, and confirms that the
execution violates the property and satisfies the assumptions.

```sh
python3 tools/check_quint.py --quint path/to/quint
```

The script runs the Rust example and Quint on the same source, and compares the results case by
case. It fails on a mismatch, a missing case, another Quint version or output without a verdict.

It also compares the two state graphs. The example prints the step branches of the inventory, and
the states and transitions of the Rust model without `Idle`. The branches must have the names of
the Rust actions. The script writes the rest as assertions in a Quint module that imports the
source, and checks them with TLC. Every state is one of the printed states. Each action is enabled
in exactly the printed source states and can change the state there. Each of its steps that changes
the state leads to the printed target. TLC also finds the printed number of states and transitions.

`quint verify` needs Java and downloads Apalache 0.62.4, which contains TLC, on first use. Set
`QUINT_HOME` to choose the download directory. The default is `~/.quint`.

These results were recorded with Quint 0.35.1, its default Apalache 0.62.4 and the TLC in that
archive, and Java 21.

| Case | TLC (exit code) | Tokimori |
|---|---|---|
| State graph | `[ok]` (0), 5 states, 5 transitions | The same states and transitions, without `Idle` |
| `loggedInRange` | `[ok]` (0) | `Holds` |
| `neverRetried` | `[violation]` (1) | `Violated`, after a `Retry` |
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
| One simulated run | `quint run --max-samples 1 --max-steps 8 --seed 1` | The 8 states of that run. The limit is an upper bound, and the run had 7 transitions. Other runs stay open. |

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
