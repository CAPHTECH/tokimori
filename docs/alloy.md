# Optional Alloy 6 adapter

[Design overview](README.md) · [Mapping contract](mapping.md) · [Rust API](../src/alloy.rs) · [Runnable example](../examples/alloy.rs)

Enable Tokimori's `alloy` Cargo feature to read Alloy 6 modules into a
[mapping inventory](mapping.md) and to import the Analyzer's lasso traces. The feature is off by
default. It adds no dependencies and never runs the Alloy Analyzer.

| Function | Input | Result |
|---|---|---|
| `extract` | One module and one selected command | `mapping::Inventory` |
| `import` | One trace, a Rust model and a reviewed state mapping | A replayed `Lasso`, labeled as an example or a counterexample |

## Select a command

A command is identified by its kind and label. The label is the name before the colon, or the
target's name if there is no colon. `check Safe for 3` has the label `Safe`, and
`small: check Safe for 2` has the label `small`. A command with a block and no label can occur in
the module but cannot be selected. Several commands with the selected kind and label are an
`AmbiguousCommand` error. Give each one a label.

An inventory covers one command. Its bounds differ from those of other commands, so extract each
command separately.

## Supported grammar

Every item in the module must follow this grammar. Otherwise `extract` returns an error with the
line and the first token that does not fit. `Body` and `Params` are balanced brackets whose
contents stay opaque, except for the checks described below. `[ … ]?` is optional and `*` repeats.

```text
module    [ module Path ]? Item*
Item      SigQual* sig Name [, Name]* [ extends Name | in Name [+ Name]* ]? Body [Body]?
          fact Name Body
          pred Name [Params]? Body
          fun Name [Params]? : Type Body
          assert Name Body
          [ Name : ]? (check | run) ( Name | Body ) [ for Scope ]? [ expect (0 | 1) ]?
SigQual   var | abstract | one | lone | some
Scope     Number [ but Entry [, Entry]* ]? | Entry [, Entry]*
Entry     [exactly]? Number Name
          Number (int | Int)
          [exactly]? Number steps | Number .. Number steps
Body      { … }
Params    [ … ]
Name      an ASCII letter, then letters, digits or underscores
Path      Name [/ Name]*
```

A token is a word, a number, `=>`, `->`, `..` or any other single character. These words are not a
`Name`: `module`, `open`, `enum`, `private`, `let`, `var`, `abstract`, `one`, `lone`, `some`, `sig`,
`extends`, `in`, `fact`, `pred`, `fun`, `assert`, `check`, `run`, `for`, `but`, `exactly`,
`expect`, `steps`, `int` and `Int`.

`Type` is any token sequence before the body's opening brace. Each `SigQual` occurs at most once,
with at most one of `one`, `lone` and `some`. The comment forms `//`, `--` and `/* */` are
accepted. Line endings are LF or CRLF. A name followed by `:` starts a new command, also after a
scope that ends with a number.

Further rules apply.

- Facts need a name, because the name is the declaration's identity.
- Signatures, facts, predicates, functions, assertions and the labels of commands with a block
  share one set of names. Alloy allows some of these clashes. The adapter reports `DuplicateName`.
- A `check` names an assertion, a `run` names a predicate, and a scope names signatures of this
  module. Another name is an `UnknownName` error.
- A scope has at most one entry for each signature, for `int` and for `steps`. A horizon has at
  least one step, and a range does not decrease. The error names the first token of the entry.
- The tokens `seq`, `String`, `$`, `"` and, outside comments, non-ASCII characters are rejected
  everywhere. `seq` and `String` have implicit bounds that the inventory would not show.

In particular, these constructs are errors: `open`, `enum`, `private`, module parameters, macros,
unnamed facts, parameters in parentheses, predicates with a receiver, commands joined by `=>`,
ranges of signature scopes, and the unbounded horizon `1.. steps`. An opened module can add facts
that this text does not show. Alloy itself opens `util/integer`, which has no facts. The adapter does not check the rest of Alloy's syntax and types. Run
the Analyzer on the same file.

## Meanings

### Declarations

Items appear in source order, followed by the selected command's own declarations. Each
declaration has the verbatim text from its first to its last token and the line of its first token.
Comments before and after an item are not part of its text. `requirement_ids` is always empty,
because Alloy has no place for logical requirement IDs.

| Item | ID | Meaning |
|---|---|---|
| Signature | Its name. `sig A, B {}` yields two declarations with the same text. | `Fact` with role `signature` |
| Fact | Its name | See [facts](#facts) |
| Predicate, function | Its name | `Fact` with role `predicate` or `function` |
| Target of the command | The assertion's or predicate's name, or the command's label for a block. The text of a block starts at its brace. | `Property` or `Unsupported` |
| Selected command | `$command` | `Fact` with role `check command` or `run command` |
| Scope | `$scope` | `Fact` with role `signature scope` |
| Time horizon | `$steps` | `Fact` with role `time horizon` |
| Integer bitwidth | `$int` | `Fact` with role `integer bitwidth` |

A command's block appears immediately before `$command`. A binding must repeat the text of every
declaration, so a changed scope, horizon or bitwidth makes the review stale.

The text of `$scope` is everything between `for` and `expect`. The texts of `$steps` and `$int`
are their entries in the scope. Alloy supplies bounds that the command leaves out. The inventory
shows them with these fixed texts at the command's line.

| Omitted | Text | Role |
|---|---|---|
| Every signature scope | `default: 3 for each top-level signature` | `default signature scope` |
| `steps` | `default: 1..10 steps` | `default time horizon` |
| `int` | `default: 4 int` | `default integer bitwidth` |

Alloy applies the default of 3 only if the command has neither an overall number nor a signature
entry. `for 5 steps` therefore has an explicit horizon and a default signature scope. The
Analyzer rejects a command that bounds some top-level signatures and omits others.

### Dependencies

The inventory lists every signature and every fact, because they constrain every command. It lists
a predicate or a function only if a signature, a fact or the command's target mentions its name,
directly or through other listed predicates and functions. Any use of the name as a word counts.
Assertions and commands that are not selected cannot affect the command. They are not listed.

The same dependencies decide the temporal content of a text. The temporal operators are `always`,
`eventually`, `after`, `until`, `releases`, `historically`, `once`, `before`, `since`,
`triggered`, the prime and `;`. A text contains an operator if it or a predicate or function it
depends on does.

### Properties

`P` and `Q` stand for `Name` or `Name[]`. Each must be a predicate of this module, without
parameters and without temporal operators. Its value then depends on one state. The entire body
must have one of these forms. `=>` can replace `implies`.

| Command | Body | Property |
|---|---|---|
| `check` | `always P` | `Always(P)` |
| `check` | `eventually P` | `Eventually(P)` |
| `check` | `always eventually P` | `InfinitelyOften(P)` |
| `check` | `always (P implies eventually Q)` | `Response { trigger: P, response: Q }` |
| `run` | `eventually P`, if idling is `AtEveryState` and there is no justice fact | `Reachable(P)` |

Every other body is `Unsupported`. The parentheses matter. In Alloy, `always P implies eventually Q`
means `(always P) implies (eventually Q)`.

A `run` command asks for an infinite trace that satisfies the facts. `Reachable` asks for a finite
path. They agree if every state can repeat, because any finite path can then continue forever. For
another idling policy, or together with a fairness assumption, `run` has a different meaning and is
`Unsupported`. A `run {}` command asks only whether the facts are consistent. It states no property
over the Rust model and is `Unsupported` too. You can still import the traces of an unsupported
command.

### Facts

| Body | Meaning |
|---|---|
| No temporal operator | `Fact` with role `initial constraint` |
| `always P`, `always ( … )` or `always { … }`, where the operand's only temporal operators are `after` and the prime | `Fact` with role `step constraint` |
| `always eventually P` | `Assumption` `Justice(P)` that applies to the command's target |
| Anything else | `Unsupported` |

`P` follows the rule for properties, except that in the second row it can contain `after` and the
prime. The parenthesized or braced operand must reach to the end of the body. Put an initial
condition and a step condition into separate facts. Alloy applies a fact without `always` to the
first state only, and the role shows this.

A signature with any temporal operator other than `after` and the prime is `Unsupported`. Alloy
applies the constraints of a signature to every state.

Alloy writes weak and strong fairness as implications between ordinary formulas, such as
`(eventually always enabled) implies (always eventually taken)`. Nothing in the text shows that
`enabled` means the enablement of the action `taken`. The adapter therefore reports them as
`Unsupported`. An antecedent inside an assertion is `Unsupported` as well. State justice as a
separate fact.

### Execution scope

Alloy traces are infinite. A finite run without a continuation is not a trace, so the scope of
every property uses `TerminalSemantics::InfinitePathsOnly`. Use the same policy in the Rust check.

Whether any state can repeat depends on the facts, which are opaque to the adapter. The caller
passes this reviewed answer as `idling`, and there is no default. Choose `AtEveryState` only if the
facts accept a step that changes nothing from every state. The Rust model then needs an explicit
self-loop at every state.

## Import a trace

`import` takes a typed `Instance`. It holds the command that found the trace, all atoms, the
valuation of every signature and field in every state, and the loop entry. Atoms are strings such
as `Worker$0`. Pass the command you expect. An instance of another command is an error.

The Analyzer keeps the same atoms throughout a trace. The adapter checks this. Every tuple uses
listed atoms, every state has the same relations, and a relation without `var` has the same tuples
in every state. Atom names identify atoms only within one trace. The Analyzer numbers them anew
for each instance.

The state mapping is a reviewed function from one valuation to Rust states. It must return exactly
one. Return none for a valuation or an atom that the model does not represent. Review which
relation each part of the Rust state comes from and which atom each Rust value stands for.

A trace has no action names. For each pair of consecutive states, including the closing pair, the
adapter looks for the model's transitions to the next state.

| Transitions between the two states | Without evidence | With a supplied action |
|---|---|---|
| None | `MissingTransition` | `MissingTransition` |
| One distinct action | Used | Used if it matches, otherwise `ActionMismatch` |
| Several distinct actions | `AmbiguousStep` | The matching one, otherwise `ActionMismatch` |

Take the evidence from a source that identifies the action, such as an event relation in the
module. The adapter never picks an action by itself.

The result is `Finding::Counterexample` for `check` and `Finding::Example` for `run`. Its lasso
keeps every state, the loop entry and the closing transition, and has passed `Lasso::replay`.
Replay shows that the Rust model has this execution. Evaluate the property on the lasso as a
separate step.

### Analyzer output

The adapter does not parse a file format. Use the XML output of `alloy exec -t xml`. In version
6.2.0 the JSON receipt does not contain the loop entry or the contents of subset signatures. One
`instance` element stands for one state. The loop entry is `tracelength - looplength`. The script
[`check_alloy.py`](../tools/check_alloy.py) shows the conversion. It leaves out Alloy's built-in
signatures and the `skolem` elements, which hold witnesses for quantifiers and are not part of the
state.

## Read bounded results

The Analyzer examines only instances within the signature scopes, the bitwidth and the horizon.
A horizon of `N steps` covers lassos with at most `N` recorded states. Keep these results apart.

| Analyzer result | Meaning |
|---|---|
| `check` finds an instance | The assertion is violated by this trace. |
| `check` finds none, and `run {}` with the same bounds finds one | There is no counterexample within these bounds. Larger bounds can have one. |
| `check` finds none, and `run {}` with the same bounds finds none | The facts have no trace within these bounds. The check says nothing about the assertion. |
| `run` finds none | There is no example within these bounds. |

A Tokimori check explores every execution of one finite Rust model and has no horizon. It covers
only the sizes that the model is built with. Compare the two only for equal sizes, and treat an
Analyzer result without a counterexample as weaker. The options of the Analyzer, such as its
overflow setting, are not part of the module. Record them with the result.

## Example

[`dispatch.als`](../examples/alloy/dispatch.als) describes workers that take, deliver and recall
jobs. Two workers can take the same job. The [Rust model](../examples/alloy/dispatch.rs) has the
same steps.

```sh
cargo run --example alloy --features alloy
```

The results below come from Alloy 6.2.0 with its default solver SAT4J. All commands use exactly one
job. In the last column, Tokimori checks the same property on the Rust model with the same number
of workers.

| Command | Workers | Horizon | Analyzer | Tokimori |
|---|---|---|---|---|
| `alone`, `always Exclusive` | 1 | 5 | No counterexample | `Holds` |
| `pair`, `always Exclusive` | 2 | 5 | Counterexample with 3 states | `Violated` |
| `short`, `always Exclusive` | 2 | 2 | No counterexample | `Violated` |
| `TakenIsDelivered` | 1 | 5 | Counterexample that waits forever | `Violated` |
| `TakenIsDelivered` with the added fact `always eventually Idle` | 1 | 5 | No counterexample | `Holds` under `Justice(Idle)` |
| Every `check` with the added fact `Taken` | 1 or 2 | 2 or 5 | No instances, also for `run {}` | Not compared |

`pair` differs from `alone` only in the signature scope, and `short` differs from `pair` only in
the horizon. In the last row, the added fact contradicts `Start`.

Compare the Analyzer with the adapter and the Rust model. The script needs Python, Java and the
Alloy distribution.

```sh
python3 tools/check_alloy.py --jar path/to/org.alloytools.alloy.dist.jar
```

`ALLOY_JAR` can replace `--jar`, and `--java` selects the Java executable. The script requires
version 6.2.0. It fails on any other verdict, a missing or additional command, a difference between
the extracted bounds and the Analyzer's, a trace that does not import, or a trace that does not show
what its command claims.

[Alloy 6 temporal semantics and scopes](https://alloytools.org/alloy6.html)
