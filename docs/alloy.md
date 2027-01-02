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

`Type` is any nonempty token sequence before the body's opening brace. Each `SigQual` occurs at most once,
with at most one of `one`, `lone` and `some`. The comment forms `//`, `--` and `/* */` are
accepted. Line endings are LF or CRLF. A CR without an LF is rejected everywhere, also in a comment,
because Alloy ends a line there. A name followed by `:` starts a new command, also after a
scope that ends with a number.

Further rules apply.

- Facts need a name, because the name is the declaration's identity.
- Signatures, facts, predicates, functions, assertions and the labels of commands with a block
  share one set of names. Alloy allows some of these clashes. The adapter reports `DuplicateName`.
- A `check` names an assertion, a `run` names a predicate, and a scope names signatures of this
  module. Another name is an `UnknownName` error.
- A scope has at most one entry for each signature, for `int` and for `steps`. A horizon has at
  least one step, so `0 steps` and `0..5 steps` are rejected, and a range does not decrease. The error names the first token of the entry.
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
| Every signature scope | `default: 3 for each top-level signature without its own bound` | `default signature scope` |
| `steps` | `default: 1..10 steps` | `default time horizon` |
| `int` | `default: 4 int` | `default integer bitwidth` |

Alloy applies the default of 3 only if the command has neither an overall number nor a signature
entry. `for 5 steps` therefore has an explicit horizon and a default signature scope. For a `var`
signature, a scope limits the atoms that occur in the whole trace.

### Effective signature scopes

Alloy does not always use the numbers as written. The adapter reports `$scope` as `Unsupported`
where the text does not show the effective scope. The rules follow the `ScopeComputer` of Alloy
6.2.0.

A signature has a *number* if the scope has an entry for it, or if it has `one` or `lone` and no `var`.
The number is then 1 unless there is an entry. A signature is *determined* if it is `abstract`, has no
number, has extensions, and every direct extension has a number or is determined itself. Its
extensions then fix its size. A signature has its own bound if it has a number or is determined.

An overall number, or the default of 3, applies to each top-level signature without its own bound.
An extension without its own bound has no limit besides its parent's. The scope is a `Fact` only if
all of these conditions hold.

1. Every signature with a number, and every top-level signature with the overall number or the
   default, has room for the atoms that its extensions must have. An `exactly` entry requires its
   number, and a static `one` requires 1. Otherwise Alloy raises the scope. For example, `sig A {}`
   and `one sig B, C extends A {}` with `exactly 1 A` admit two atoms.
2. Every `abstract` signature with several direct extensions has one of these shapes.
   - Each direct extension has a number.
   - No signature below it has a number.
   - It is determined, and no signature above it has a number.
3. Every top-level signature has its own bound, or there is an overall number or the default.
   Otherwise Alloy rejects the command.
4. No entry or `extends` names a signature declared with `in`, and `extends` is not cyclic and names
   a signature of the module. Otherwise Alloy rejects the module or the command.

The second condition excludes a hidden limit. If an `abstract` signature has a scope and exactly one
direct extension still has none, Alloy gives that extension the difference to the other extensions.
Whether this happens can depend on the order of the declarations. For example, `abstract sig A {}`,
`lone sig L extends A {}`, `abstract sig M extends A {}` and `lone sig X, Y extends M {}` with `2 A`
exclude `some X and some Y`, unless `M` comes before `A`.

The three shapes are safe in every order. In the first, no extension lacks a scope. In the second, all
extensions lack one until they receive the parent's scope in the same phase. In the third, no number
can come from above before the sums of the extensions have passed upwards. An `abstract` signature
with one direct extension passes its own scope on, which excludes nothing. The conditions also reject
some harmless scopes. Add entries for the extensions, or remove the entry above them.

The adapter does not compare an entry with the signature's own multiplicity, and `$scope` stays a
`Fact`. Alloy itself reports an error if the entry for a static `one` signature is not 1, if the entry
for a static `lone` signature is more than 1, or if the entry for a `some` signature or a `var one`
signature is 0. `var one` and `var lone` signatures can have larger entries, which Alloy uses as
written.

An enumeration such as `abstract sig A {}` with
`one sig B, C, D, E extends A {}` is determined. It has four atoms under every scope.

### Time horizon of a static command

A command without anything that changes has no time horizon. Alloy rejects a `steps` entry for it and
ignores the default. Alloy decides this from the `var` keyword and from the temporal operators in the
formulas of the command and the facts. It does not follow calls.

`$steps` is a `Fact` if some signature contains `var`, or if the target's body or a fact's body
itself contains a temporal operator. Otherwise it is `Unsupported`, and a missing entry has the text
`default: undetermined`. Every supported property contains a temporal operator, so this concerns
only commands whose target is `Unsupported`.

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
| `run` | `eventually P`, if idling is `AtEveryState` and every fact and signature is a `Fact` | `Reachable(P)` |

Every other body is `Unsupported`. The parentheses matter. In Alloy, `always P implies eventually Q`
means `(always P) implies (eventually Q)`.

A `run` command asks for an infinite trace that satisfies the facts. `Reachable` asks for a finite
path. They agree if every state can repeat, because any finite path can then continue forever. For
another idling policy, `run` has a different meaning and is `Unsupported`. The same holds if some
fact or signature is an `Assumption` or `Unsupported`, because it can exclude the trace that
continues the path. A target with parameters needs a witness and is `Unsupported`. A `run {}` command asks only whether the facts are consistent. It states no property
over the Rust model and is `Unsupported` too. You can still import the traces of an unsupported
command.

### Facts

| Body | Meaning |
|---|---|
| No temporal operator | `Fact` with role `initial constraint` |
| `always P`, `always ( … )` or `always { … }`, where the operand observes at most [one step](#one-step) | `Fact` with role `step constraint` |
| `always eventually P` | `Assumption` `Justice(P)` that applies to the command's target |
| Anything else | `Unsupported` |

`P` follows the rule for properties, except that in the second row it can observe one step. The parenthesized or braced operand must reach to the end of the body. Put an initial
condition and a step condition into separate facts. Alloy applies a fact without `always` to the
first state only, and the role shows this.

A signature that observes more than one step is `Unsupported`. Alloy applies the constraints of a
signature to every state.

#### One step

A transition relates a state to the next one. A constraint such as `always (A'' = A)` relates a state
to the one after the next. No set of transitions between the same states expresses it, so it is
`Unsupported`. Alloy substitutes the arguments of a call and the values of `let`. With
`pred p[x: set A] { some x' }`, the call `p[A']` therefore means `some A''`. An argument can also come
from outside the brackets after the name. With `pred q[x, y: set A] { some x' and some y' }`, both
`(q[B])[A']` and `A'.(q[B])` contain `some A''`.

The adapter does not resolve expressions. It accepts only the following forms, which cannot nest. A
text is *next-state* if it contains the prime or `after`, or mentions a next-state predicate or
function. It observes one step if all of these conditions hold.

- **Tokens.** It contains only names, numbers, `after`, the words `some`, `lone`, `one`, `in`, `int`
  and `Int`, the words that begin or extend a declaration (`var`, `abstract`, `sig`, `extends`, `pred`
  and `fun`), and the symbols `'`, `+`, `-`, `&`, `.`, `,`, `:`, `|`, `=`, `!`, `<`, `>`, `#`, `~`,
  `^`, `*`, `=>`, `->` and brackets. It contains `/` only in `this/`. This excludes `let` and every
  other temporal operator.
- **Prime.** Each prime directly follows a name. The name is not next-state, and not a predicate or
  function with parameters. Write `A' + B'` for `(A + B)'`.
- **`after`.** If it contains `after`, it contains nothing else that is next-state, and only one
  `after`. Put the `after` into a predicate of its own to combine it.
- **Calls.** Each next-state predicate or function that it mentions observes one step itself. It does
  not follow a dot, also not with `this/` in between. With parameters, it is a complete call as
  described below. Without parameters, no bracket follows except `[]`.

A complete call is `Name[Argument, …]` with exactly one argument for each parameter, and no further
`[` after it. The declared parameters contain only names, `some`, `lone`, `one`, `int`, `Int` and the
symbols `,`, `:`, `.`, `+`, `-`, `&` and `->`. An argument is not empty and contains only these parts.

- Names and numbers, also with `this/` before the name. The name is not next-state, and not a
  predicate or function with parameters.
- The symbols `.`, `+`, `-`, `&`, `->`, `~`, `^`, `*` and `#`, and parentheses without a comma.
- Complete calls of predicates and functions that are not next-state.

An argument therefore contains no quantifier, comprehension, brace or `let`, and every comma in a call
separates two arguments. A next-state call thus has all its arguments, and each observes one state.
Variables of quantifiers and comprehensions keep their value in the next state. So neither a prime nor
`after` applies to an expression that already observes the next state.

The prime applies to the name before it and binds more tightly than every other operator, so
`w.job'` is `w.(job')`.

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
one. Return none for a valuation or an atom that the model does not represent. The adapter checks that
the tuples of a relation have one length, but it does not know the declared arity. Match the whole
tuple, so that a missing or additional column does not pass. Review which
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
`instance` element stands for one state. The loop entry is `tracelength - looplength`. An atom is
listed only under its most specific signature, and `parentID` names the signature that it extends. A
complete valuation adds the atoms of every extension to its parents. The script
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
version 6.2.0. It compares these points and fails on any difference.

- The Analyzer's results are the expected ones, and every command has a result.
- The extracted command, scope, horizon and bitwidth agree with the Analyzer's, including the lower
  bound of the horizon and the overall number.
- Each trace imports with the expected states, loop entry and actions, including the closing one. It
  shows what its command claims, and its cycle satisfies the justice fact if there is one.
- The XML conversion yields the same relations as the Analyzer's text output for a module with
  extensions.
- Small modules confirm the rules above for effective scopes, nested steps, recurrence and static
  commands.

[Alloy 6 temporal semantics and scopes](https://alloytools.org/alloy6.html)
