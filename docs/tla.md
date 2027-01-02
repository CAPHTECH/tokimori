# Optional TLA+ adapter

[Specification-to-test mappings](mapping.md) · [Translation rules](spec-to-test.md) · [Rust API](../src/tla.rs) · [Runnable example](../examples/tla.rs)

Enable Tokimori's `tla` Cargo feature to read a small, finite-state subset of TLA+ into a
[mapping inventory](mapping.md) and to check a Rust model with TLA+ stuttering. The feature is off
by default and adds no dependencies. It works on text in memory. It neither evaluates TLA+
expressions nor runs TLC.

```sh
cargo run --example tla --features tla
```

The adapter has two parts.

| Item | Purpose |
|---|---|
| `tla::inventory(&module, &config)` | Returns the `Inventory` that one TLC configuration selects from one module, or one located error |
| `tla::Stuttering::new(&model)` | Wraps a Rust model so that every state can also repeat |

Pass each `Source` with a file label, a revision and its exact text. Then record a `Mapping` and
call `mapping::validate`. Check the Rust properties separately.

## What the inventory contains

The inventory covers the definitions that the configuration reaches. It starts from the
`SPECIFICATION` operator and the selected invariants and properties, and follows every
[reference](#references) in a body, also as a subscript. The other definitions have no
effect on what TLC checks for this configuration, and they are left out. Every definition that is reached gives one declaration.

| Source | Declaration ID | Meaning |
|---|---|---|
| `INVARIANT P` | `P` | `Always("P")` |
| `PROPERTY L` with `L == []P` | `L` | `Always("P")` |
| `PROPERTY L` with `L == []~P` | `L` | `Never("P")` |
| `PROPERTY L` with `L == <>P` | `L` | `Eventually("P")` |
| `PROPERTY L` with `L == []<>P` | `L` | `InfinitelyOften("P")` |
| `PROPERTY L` with `L == P ~> Q` | `L` | `Response { trigger: "P", response: "Q" }` |
| `WF_vars(A)` in the specification | `WF_vars(A)`, as written | `Weak("A")`, for every selected property |
| `SF_vars(A)` in the specification | `SF_vars(A)`, as written | `Strong("A")`, for every selected property |
| The specification operator | Its name | Fact with the role `specification` |
| The variable tuple | Its name | Fact with the role `variables` |
| The initial predicate | Its name | Fact with the role `initial` |
| The next-state relation | Its name | Fact with the role `next` |
| A named disjunct of the next-state relation | Its name | Fact with the role `action` |
| Another definition that is reached | Its name | Fact with the role `operator` |
| `N = value` in the configuration | `N` | Fact with the role `constant` |

`P`, `Q` and `A` are operator names. Their bodies are opaque, so the name is the identity of the
predicate or action. Each body is pinned as the text of its own fact. A change to a body makes that
fact stale, even if the property that names it is unchanged. A predicate or action therefore needs
a row that says how Rust observes it, and a fact binding that records the reviewed definition.

The order is module order for the definitions. The fairness conjuncts follow their specification,
and the constants come last. The text of a declaration runs from its first token through its last.
It keeps the comments between them and leaves out the comments after them.

TLC checks every property against the whole specification, so a fairness assumption applies to
every selected property, including the invariants. Supply it in each of those Rust checks. For an
invariant it makes no difference to the verdict, because every finite execution can be extended to
a fair one.

Each assumption lists the IDs of all selected properties. The inventory therefore grows with the
number of fairness conjuncts times the number of properties. There is no limit. For generated
sources, consider this before you read them. 1,000 conjuncts and 1,000 properties give a million
entries.

### Unsupported meanings

These items stay in the inventory as `Unsupported`, and validation fails until they are changed.

| Item | Reason in the inventory |
|---|---|
| The body of a `PROPERTY` operator has another form | `the property form is not supported` |
| `P` or `Q` above is not a defined state predicate, or an `INVARIANT` is not one | `the property operand is not a state predicate` |
| `WF_v` or `SF_v` has another subscript than `[Next]_vars` | `the fairness subscript differs from the next-state subscript` |
| The fairness argument is an expression, such as `A \/ B` or `\E w \in W : A(w)` | `the fairness argument is not an operator name` |
| The argument is `Next` | `the fairness argument is the whole next-state relation` |
| The argument is another name that is not a named disjunct of `Next` | `the fairness argument is not a named disjunct of the next-state relation` |

The reasons are tried in the order shown. The named disjuncts are known only if the whole body of
`Next` is a list of operator names joined by `\/`, with an optional leading `\/`.

`WF_vars(Next)` is common. It says that some step happens while any step is possible. That is not
the fairness of one Rust action, and it is weaker than fairness of each action. If this is the
intended assumption, name the whole relation once, as in `Step == A \/ B` and `Next == Step`. Then
`WF_vars(Step)` is supported, and every transition of the Rust model needs one shared action value
for `Step`.

## Grammar

The adapter accepts the forms below and reports an error for everything else. Nothing outside the
grammar is skipped. It does not establish that the module is valid TLA+. Run TLC for that.

A module has one unit at a time. Each unit starts in the first column, and its other lines are
indented.

```text
---- MODULE Name ----
EXTENDS Module, ...
CONSTANT Name, ...          or CONSTANTS
VARIABLE Name, ...          or VARIABLES
Name == body
-----------------
====
```

- The header comes first and starts in the first column, although TLC accepts an indented header.
  TLC finds it in the raw text, before it recognizes comments. It takes the first row of at least
  four `-` that is followed by any number of spaces and then `MODULE`. Only spaces can therefore
  separate the row from `MODULE`. A tab, a line break or a comment there is an error.
- Comments can precede the header, unless one contains such a row with `MODULE`. TLC would read the
  module that starts in the comment.
- Only blank space and comments can follow the `====` line. TLC ignores any text there. Rows of `-`
  and `=` have at least four characters.
- A name is an ASCII word of letters, digits and underscores with at least one letter. `LET`, `IN`
  and the words that are forbidden in a body below cannot be names. This includes the module's
  name, although TLC accepts some of them there.
- `EXTENDS` occurs at most once. It can list `Naturals`, `Integers`, `Sequences` and `FiniteSets`.
- Definitions have no parameters. `LET` with zero or more definitions is allowed in a body. They
  have no parameter list either, so `LET F(n) == ...` and `LET f[n \in S] == ...` are errors. An
  infix definition such as `LET a ++ b == ...` is allowed.
- Symbols need no space around them and are split as in TLC. `\landHidden` is `\land` and the name
  `Hidden`, and `WF_ vars(A)` is a fairness formula.
- Lines end with LF or CRLF, in the module and in the configuration. A CR without LF is an error,
  also in a comment. TLC ends a line there, so the rest of a `\*` comment would be read as code.
- Comments have the form `\* text` or `(* text *)`. The second form can span lines and nest. They
  are ignored, including a PlusCal algorithm. Strings stay on one line.
- A body cannot contain `==` outside `LET ... IN` or a row of four `-` or `=`.
- A body cannot contain a reserved word that TLA+ uses only outside expressions. A unit that is
  indented by mistake is reported for this reason. These words come from the token list of SANY,
  the parser of TLC 2.19.
  - Words that start a unit: `ASSUME`, `ASSUMPTION`, `AXIOM`, `CONSTANT`, `CONSTANTS`, `COROLLARY`,
    `EXTENDS`, `HIDE`, `INSTANCE`, `LEMMA`, `LOCAL`, `MODULE`, `PROPOSITION`, `RECURSIVE`,
    `THEOREM`, `USE`, `VARIABLE` and `VARIABLES`.
  - Words in proofs and in the units above: `ACTION`, `BY`, `DEF`, `DEFINE`, `DEFS`, `HAVE`, `NEW`,
    `OBVIOUS`, `OMITTED`, `ONLY`, `PICK`, `PROOF`, `PROVE`, `QED`, `STATE`, `SUFFICES`, `TAKE`,
    `TEMPORAL`, `WITH` and `WITNESS`.
- Outside comments and strings, only ASCII is allowed. Newer tools accept symbols such as `□`.

The operator that `SPECIFICATION` names has this body, with an optional leading `/\`.

```text
Init /\ [][Next]_vars /\ WF_vars(A) /\ SF_vars(B) ...
```

- `Init`, `Next` and `vars` are three different defined operators. There can be any number of
  fairness conjuncts after them. Two conjuncts that differ at most in blank space and comments are
  an error. The subscript of a fairness conjunct is a name.
- If `Next` is a list of names, as described [above](#unsupported-meanings), each of them is a
  defined operator.
- The body of `vars` is `<<v1, ..., vn>>`. It lists every declared variable exactly once, in any
  order. If a variable were missing, the specification would say nothing about its steps.
- `Init` is a state predicate, and `Next` contains no temporal operator. This includes the
  operators that they name. TLC accepts a fairness formula hidden behind such a name, and the
  assumption would be lost here.

The level of an operator comes from its tokens and from every [reference](#references) in its body.
`WF_`, `SF_`, `[]`, `<>`, `~>`, `-+->`, `\EE` and `\AA` are temporal. A prime, `UNCHANGED`,
`ENABLED`, `\cdot` and the subscripts `]_` and `>>_` of `[A]_v` and `<<A>>_v` make an action.
Anything else is a state predicate or expression. These are the operators to which SANY gives a
level above state, and `ENABLED`. SANY treats `ENABLED A` as a state predicate. This reading is
stricter. It also treats the `[]` between the arms of `CASE` as temporal. Use `IF` or a separate
operator instead.

### References

A name in a body refers to the definition of that name if the definition comes earlier in the
module. TLA+ has no forward references, and SANY reports an unknown operator for one. This has the
following effects.

- If `Init`, `Next`, `vars` or a name in the list of `Next` is defined only later, the error is
  `Undefined` on the line of the use. An operand of a property that is defined only later is not a
  defined state predicate, so the property is `Unsupported`.
- In another body, the name of a later definition has no effect. In a valid module it is a bound
  name, a local definition or a record field there. In an invalid one it is an unknown operator.
  TLC reports that, and the adapter does not.
- SANY does not allow a bound name or a local definition with the name of an earlier definition. A
  record field can have such a name, as in `[Run |-> 0].Run`. The adapter counts it as a reference.
  This can only add a fact for the operator, or raise the level, which yields `Unsupported` or an
  error. It never removes a declaration or an assumption. Rename the field to avoid it.

A TLC configuration contains these statements in any order and with free line breaks.

```text
SPECIFICATION Name
CONSTANT Name = value ...   or CONSTANTS
INVARIANT Name ...          or INVARIANTS
PROPERTY Name ...           or PROPERTIES
```

- `SPECIFICATION` occurs once. The others can be repeated, and each needs at least one entry.
- A value is an unsigned integer, a name, a string or a set of values such as `{w1, w2}`. Every
  declared constant is assigned once, and nothing else is assigned. TLC would let an assignment
  replace a definition.
- A statement word, or a word that is forbidden in a body, cannot be a name or a value.
- An operator is selected once. It cannot be the specification, `Init`, `Next`, `vars` or a named
  disjunct of `Next`.
- The substitution `<-` and the statements `INIT`, `NEXT`, `CONSTRAINT`, `CONSTRAINTS`,
  `ACTION_CONSTRAINT`, `ACTION_CONSTRAINTS`, `TYPE`, `TYPE_CONSTRAINT`, `SYMMETRY`, `VIEW`, `ALIAS`,
  `POSTCONDITION` and `CHECK_DEADLOCK` are errors. Several of them change the executions that TLC
  explores.

An `Error` has the file, the line and an `ErrorKind`. See the [Rust API](../src/tla.rs) for the
line that each kind reports.

## Stuttering

`[Next]_vars` permits a step that leaves `vars` unchanged at every state, whether or not an action
is enabled. Without fairness, a specification lets every execution stop anywhere. Tokimori adds a
self-loop only at terminal states, so a check of the bare Rust model misses these executions.

Each property in the inventory has the scope `Scope { terminal: TerminalSemantics::Stutter,
idling: Idling::AtEveryState }`. Check the property on `Stuttering::new(&model)` to cover it. The
wrapper returns the steps of the model that change the state, as `Action::Step(action)`, and then
one `Action::Stutter` for every state.

- **Terminal states.** The wrapped model has none, so both terminal policies give the same verdict.
  The inventory records `Stutter`, the checker's default, because a TLA+ behavior that can take no
  further step repeats its last state. `NoFairExecutions` cannot occur with action fairness.
- **Deadlock.** TLC's deadlock check is not a property of the specification formula. The inventory
  does not include it. Run `find_terminal` on the bare model if an unexpected end is an error.
- **Steps that change nothing.** TLA+ fairness uses `<<A>>_vars`, an `A` step that changes `vars`.
  If the model returns an action that leads to the same state, the wrapper leaves it out. The
  stuttering step already represents it, and it neither enables nor takes the action.

## Fairness

| TLA+ | Condition on a behavior | Rust on the wrapped model |
|---|---|---|
| `WF_vars(A)` | If `<<A>>_vars` is enabled at every state from some point on, infinitely many steps are `<<A>>_vars` steps. | `Fairness::Weak(Action::Step(a))` |
| `SF_vars(A)` | If `<<A>>_vars` is enabled at infinitely many states, infinitely many steps are `<<A>>_vars` steps. | `Fairness::Strong(Action::Step(a))` |

`A` is enabled in Rust if the wrapped model returns a step that is equal to `a`, and it occurs if
the execution uses such a step. These observations match TLA+ under the
[review obligations](#what-still-needs-review) below. See Lamport's
[lecture on liveness and fairness](https://lamport.azurewebsites.net/tla/tutorial/session9.html)
for the formulas.

TLA+ decides by the pair of states whether a step is an `A` step. Rust decides by the action value.
One step can satisfy two actions, and TLA+ then counts it for both. Return one successor for each
named action that permits the step, even if the target is the same. With all of these successors,
the two conditions select the same sequences of states. A step that recurs forever can take each of
its action values again and again, and no value occurs without its TLA+ action.

If a successor is missing, a check can report `Holds` for a violated property. The module
[Overlap.tla](../tests/tla/Overlap.tla) shows this. `Try` and `Slip` both permit the step from 0 to
1, and `SF_vars(Try)` allows that step to repeat without ever reaching 2. TLC reports a violation.
The Rust model with both successors agrees. A model that returns only `Slip` for this step excludes
the execution as unfair. The [test](../tests/tla.rs) checks both models.

## What still needs review

Mapping validation compares records. Check these points yourself.

- **State identity.** Two Rust states are equal exactly if their variable tuples are equal. A
  history field or a counter outside `vars` turns a stuttering step into a change.
- **Initial states.** `Init` is opaque. The Rust model returns every state that satisfies it.
- **Transitions.** The Rust model returns every step that `Next` permits, with the same constants.
- **Action values.** Each step has a successor for every named action that permits it. All
  instances of an action share one equal Rust value. For `Take == \E w \in W : ...`, a value
  `Take(w)` with the worker in its equality would assume fairness for each worker.
- **Predicates.** Each atom has the value of the operator's body in every state.
- **Finite state space.** The constants in the configuration bound the model. The verdict covers
  these constants only.

The comparison of the two state graphs in the next section checks most of these points for one
example. It is not part of the adapter.

## Comparison with TLC

The [Scheduler module](../examples/tla/Scheduler.tla) has two variables and a terminal final
state. A scheduler runs a batch of jobs on a resource that others also occupy. The
[example](../examples/tla.rs) validates the reviewed mapping for `Strong.cfg` and then checks the
property and the assumptions that it reads from each configuration.

| Configuration | Assumptions | Property | TLC exit code | Tokimori |
|---|---|---|---:|---|
| `Safety.cfg` | None | `INVARIANT WithinBatch` | 0 | Holds |
| `Unfinished.cfg` | None | `INVARIANT Unfinished` | 12 | Violated |
| `NoFairness.cfg` | None | `Occupied ~> Free` | 13 | Violated |
| `WeakRecovers.cfg` | Weak `Release`, weak `Run` | `Occupied ~> Free` | 0 | Holds |
| `Weak.cfg` | Weak `Release`, weak `Run` | `<>Finished` | 13 | Violated |
| `Strong.cfg` | Weak `Release`, strong `Run` | `WithinBatch`, `<>Finished`, `Occupied ~> Free` | 0 | Holds |

- `NoFairness.cfg` is sensitive to stuttering. `Release` is the only step of an occupied resource,
  so `Occupied ~> Free` holds on the bare Rust model. It fails once every state can repeat.
- `Weak.cfg` is sensitive to the strength of fairness. Occupying and releasing the resource in turn
  disables `Run` again and again. Strong fairness excludes that cycle.

The results come from TLC 2.19 of 8 August 2024 (rev 5a47802, release 1.7.4 of the TLA+ tools). It
ran with the command below in its default breadth-first mode, with no symmetry and with deadlock
checking turned off by `-deadlock`, because the final state is intended. Exit code 0 means that no
error was found, 12 a violated invariant and 13 a violated temporal property.

```sh
java -XX:+UseParallelGC -cp tla2tools.jar tlc2.TLC -workers 1 -deadlock -config Strong.cfg Scheduler.tla
```

`tools/check_tla.py` repeats the comparison. Supply the TLA+ tools with `--jar` or `TLA2TOOLS_JAR`,
and Java with `--java` if it is not on `PATH`.

```sh
python3 tools/check_tla.py --jar path/to/tla2tools.jar
```

For each configuration, the script compares the exit code with the Rust verdict, and the set of
initial states with the Rust model's. The example prints the assumptions that it reads for each
property, and the script compares them with its own list, whatever the verdict is. Where TLC explores
all states, it compares the state graph with the transitions of the wrapped Rust model, including
the action names. TLC draws the stuttering steps only for temporal properties, and they are
compared there. Each Rust counterexample is replayed on TLC's graph, and
each TLC counterexample on the Rust graph. The script also evaluates the property and the fairness
assumptions on both. The two tools can return different counterexamples. The script fails on a
missing case, an unexpected exit code or any mismatch.

The comparison has these limits.

- It covers one module of five reachable states, with `Jobs = 2`, and the `Overlap` module for the
  TLC verdict only. It is evidence for the mapping of these forms, not a proof for the subset.
- TLC identifies states by fingerprints and can in principle confuse two of them. It reports a
  probability of 5.4E-19 for these runs.
- A safety violation stops TLC early. The graph of `Unfinished.cfg` is not compared, and its
  trace is replayed on the full graph.
