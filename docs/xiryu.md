# Optional xiryu adapter

Enable Tokimori's `xiryu` Cargo feature to export Rust counterexamples to xiryu's
`state_machine` trace format, to check the inventory of reviewed test bindings, and to
extract an inventory with fairness assumptions for the [shared mapping API](mapping.md).
The feature is off by default. The adapter functions work in memory and add no dependencies. Keeping the adapter in the same crate lets it use the public
witness types while avoiding a second package and release.

See the [Rust module examples](../src/xiryu.rs) for complete calls.

## Export a lasso

Call `tokimori::xiryu::export_trace` with the original model, the lasso, and two
deterministic, side-effect-free mapping functions. The state mapping returns the
possible xiryu names for a model state. The transition mapping returns the
possible xiryu names for a `(source, step, destination)` triple. Each mapping
must return exactly one nonblank name, which is used verbatim. Zero names mean
the mapping is missing. Two or more names are ambiguous, including repeated
names. An empty or whitespace-only single name is invalid.

The adapter replays the lasso against the Rust model through the closing step
before calling either mapping. A replay error is returned unchanged as the
cause of `ExportError::Replay`. A successful export maps the initial state and
every subsequent state, including the final destination, and every step. A
synthetic `Step::Stutter` needs an explicit agreed transition name from the
caller. For example, the [delivery mapping](delivery.md#mapping-reviewed-by-a-human)
associates a stutter at `Done` with `done_loop`.

The trace preserves state and step order, including the closing transition.
Each state is under the named `state` field. The first entry has only the
state. Every later entry has the action that reached that state. `loop_start`
is the lasso's zero-based cycle entry. JSON string escaping preserves the
supplied names. The conformance tests snapshot compact output with `steps`
followed by `loop_start` and incoming `action` followed by `state`. Snapshots
use short JSON escapes where available, lowercase `\u00xx` escapes for other
control characters, and retain Unicode text. Clients should parse the JSON.
The JSON for a one-step cycle at `Done` has this structure.

```json
{
  "steps": [
    {"state": {"state": "Done"}},
    {"action": "done_loop", "state": {"state": "Done"}}
  ],
  "loop_start": 0
}
```

Mapping errors identify the zero-based index into `lasso.path.states` or
`lasso.path.steps`. Export establishes Rust replay validity. Use xiryu's
`trace check --domain state_machine` to evaluate the exported trace against
the specification.

You can pass the result of `Lasso::compact` to `export_trace`. To preserve the
same infinite sequence of formal names, the state and transition mappings must
return the same names for inputs that compare equal in Rust. The adapter
replays and maps each recorded step of the compacted lasso, including its
closing transition.

## Validate a binding inventory

Call `tokimori::xiryu::validate_bindings(&source, &bindings)` with one
`Source` and its complete inventory of reviewed `Binding` rows. Supply the
source file label, version, and exact text. Each row includes a logical
requirement ID, a declaration ID from the source, the declaration's one-based
line number, the verbatim declaration line without its line ending, the Rust
test name, its formula, and the implementation observations it uses. File
and version labels and every string in a binding must be nonblank. The file
and version are caller-supplied provenance.

The supported profile is the `state_machine` subset used by the
[delivery specification](delivery.md#formal-specification), with the following
line forms. `Name` and `ID` are ASCII identifiers beginning with a letter or
underscore and continuing with letters, digits, or underscores. Header
directives occur once each. The `states` directive lists at least two names.
The single-line property declarations can occur any number of times, and at
least one is required.

```text
mode ltl_complete
steps <decimal digits>
states Name, Name, ...
initial Name
transition Name: Name -> Name

#: id: ID
leads_to state == Name -> state == Name

#: id: ID
inevitable state == Name
```

The property and transition forms use the spacing shown between tokens, with
one or more spaces or tabs accepted in those positions. Comma-separated states
may have whitespace around each name. Leading and trailing whitespace is
ignored when recognizing syntax and retained when comparing the binding's
declaration text. Blank lines and full-line `#` comments are allowed. A `#:`
line must be a single `#: id: ID` annotation immediately above its property
declaration. LF and CRLF line endings are supported.

Each declaration ID must be unique in the source. Supply exactly one binding
for each declaration ID. Multiple declarations may share a logical requirement
ID by using different declaration IDs. Missing IDs or rows, unknown IDs,
duplicate IDs or rows, and stale declaration line numbers or text are errors.
The [conversion rules](spec-to-test.md) guide review of the recorded test,
formula, observations, and assumptions.

Other syntax is rejected, including assumptions, rules, fairness, other modes,
other property forms, and multi-line declarations. Use
[extraction](#extract-a-fairness-aware-inventory) for a source with fairness. The adapter checks the
inventory against the source text. xiryu validates the machine and its
properties. Human review establishes that the recorded Rust tests, formulas,
and observations reflect the declarations.

## Extract a fairness-aware inventory

Call `tokimori::xiryu::extract_inventory(&source)` to opt in to fairness. It returns a
`mapping::Inventory`. Write a `mapping::Mapping` by hand from the reviewed specification and pass
both to `mapping::validate`, which reports missing, duplicate, stale, ambiguous and unsupported
items. See the [validation rules](mapping.md#rules). `validate_bindings` keeps the strict delivery
profile and still rejects every fairness line.

The profile is the one [above](#validate-a-binding-inventory), including its spacing, comment and
annotation rules, with three more declarations. Header directives can appear anywhere, and a name can be used
before the line that declares it.

```text
#: id: ID
fair state == Name

#: id: ID
weak_fair Name

#: id: ID
strong_fair Name
```

### What each line becomes

| Source line | Declaration ID | Meaning |
|---|---|---|
| `initial X` | `initial` | `Fact` with the role `initial` |
| `transition T: X -> Y` | `T` | `Fact` with the role `transition` |
| `inevitable state == X` | Annotation | `Property::Eventually(X)` |
| `leads_to state == X -> state == Y` | Annotation | `Property::Response` with the trigger `X` and the response `Y` |
| `fair state == X` | Annotation | `Assumption::Justice(X)` |
| `weak_fair T` | Annotation | `Assumption::Weak(T)` |
| `strong_fair T` | Annotation | `Assumption::Strong(T)` |

Declarations follow the source order. Each has the line of its directive and the verbatim text of
that line without the line ending. The source's `version` becomes the `revision`. The predicate
name `X` stands for the observation `state == X`.

- **Facts.** The initial state and every transition need a reviewed `FactBinding`. They decide
  where a fair action is enabled, and the text of `strong_fair T` does not change when the edge of
  `T` does. xiryu allows no ID annotation on these lines, so the adapter uses the fixed ID
  `initial` and the unique transition name.
- **Not listed.** `mode`, `steps` and `states` must be present but are not declarations. The
  profile fixes the mode. `steps` bounds xiryu's search and not the executions. `states` only
  declares names, which the adapter checks. An edit that changes only these lines leaves the
  declarations as they were, so validation reports it only if `version` changes too. The adapter does
  not compute the version. Supply a digest of the source text, or update the version with every edit.
- **Coverage.** xiryu applies each fairness line to every property in the file, wherever it is
  written. Each assumption therefore lists all property IDs in `applies_to`. Put a property that
  needs other assumptions in another source. The inventory therefore grows with the number of
  assumptions times the number of properties.
- **Scope.** Every property has `TerminalSemantics::InfinitePathsOnly` and `Idling::AsModeled`.
  xiryu's LTL excludes runs that end in deadlock and adds no waiting steps.
- **Requirement IDs.** The profile has no annotation for them, so `requirement_ids` is empty. Record
  them in the test binding.

### Fairness correspondence

| xiryu 0.15.0 | Rust | Condition on an infinite run |
|---|---|---|
| `fair state == X` | `Fairness::Justice(X)` | The state is `X` infinitely often. |
| `weak_fair T` | `Fairness::Weak(T)` | If `T` is enabled from some point on, it is taken infinitely often. |
| `strong_fair T` | `Fairness::Strong(T)` | If `T` is enabled infinitely often, it is taken infinitely often. |

xiryu calls a transition enabled when its guard holds. In this profile the guard of
`transition T: X -> Y` is `state == X`, and nothing else can block the step. `T` is therefore
enabled exactly at `X`, as in Tokimori, where an action is enabled if it labels a real outgoing
edge. Guards, `assume`, `rule` and extra variables could separate the two notions, so the profile
excludes them. A transition is taken when the run uses it. Another transition between the same
states does not count, which is also how xiryu's trace check reads a recorded run.

Map each named transition to a Rust action that labels exactly that edge. A Rust action on several
edges is enabled at more states and is taken by more steps than one xiryu transition. In the
[delivery example](delivery.md#mapping-reviewed-by-a-human), `Finish` labels both `finish` and
`finish_retry`, so `Fairness::Weak(Finish)` is not the counterpart of `weak_fair finish`. Give the
model an action type that distinguishes the edges before you use fairness there. Validation
compares only the Rust expressions in the mapping and cannot see this difference.

### Forms that are refused

Nothing outside the profile is dropped. An annotated declaration that starts with `inevitable`,
`leads_to`, `eventually`, `always_eventually`, `never`, `invariant`, `forbid`, `fair`, `weak_fair`
or `strong_fair` and has another form becomes `Meaning::Unsupported`. It keeps its ID, line and
text, and it always fails `mapping::validate`. An unsupported property stays in `applies_to`.

| Form | Why it has no mapping |
|---|---|
| `fair T` | Requires the transition itself to recur. Tokimori has justice for predicates only. |
| `weak_fair E -> K`, `strong_fair E -> K` | `E` and `K` are formulas, not the enablement and occurrence of an action. |
| `fair`, `inevitable` or `leads_to` over another expression | A predicate is a single state name. |
| `eventually`, `always_eventually` | Raw forms of `inevitable` and `leads_to`. Use the domain forms. |
| `never`, `invariant`, `forbid` | xiryu rejects safety properties in `ltl_complete`. Check them in a separate source with another mode. |

A trailing comment or a missing space around `==` also makes a declaration unsupported.

Any other line stops extraction, with or without an annotation, because it can change the model
that the other declarations describe. This covers other modes, `assume`, `rule`, `init`,
variables, `include`, guards, `*` as a source state, and unknown directives. A line with a carriage
return outside its line ending, another control character except a tab, or a Unicode line or
paragraph separator is refused too, because it can hide text from a reviewer.

| `ExtractError` | Cause |
|---|---|
| `EmptySourceField` | The file or version is blank. |
| `MissingDirective` | `mode`, `steps`, `states` or `initial` is absent. |
| `UnsupportedLine` | The line is outside the profile, repeats a header, lists a state twice, or is an annotation that is malformed or not directly above a property or fairness line. |
| `NoProperties` | There is no property line of any form. |
| `MissingDeclarationId` | A property or fairness line has no annotation. |
| `DuplicateDeclarationId` | Two declarations have the same ID. Annotations, transition names and `initial` share one set. |
| `UndeclaredState`, `UndeclaredTransition` | A supported line uses a name that the source does not declare. |

Each error except the first two and `NoProperties` carries the one-based line. Extraction does not replace xiryu. For
example, xiryu also rejects an annotation ID such as `E1`, `F1` or the name of a state.

## Align termination with xiryu

xiryu's LTL checks exclude finite runs that end in deadlock. When the Rust
model has corresponding terminal states, use `CheckOptions { terminal:
TerminalSemantics::InfinitePathsOnly, ..CheckOptions::default() }` with
`check_with_options`, `check_minimized_with_options`,
`check_fair_with_options`, or `check_response_fair_with_options` to use the
same terminal policy. These
checks still consider explicit self-loops and waits. `NoFairExecutions`
means there are no eligible infinite executions in the Rust model, which
can occur with empty assumptions when every run ends. Report xiryu's mode,
bound, and scope separately.

The default Rust policy is `TerminalSemantics::Stutter`. Use it when
persistence of the final observations is part of the agreed semantics. The
existing delivery mapping represents that stutter with the formal
`done_loop` transition. Continue to check intended termination separately
with `find_terminal`. Selecting an LTL policy leaves raw reachability intact.
[Delivery mapping](delivery.md#mapping-reviewed-by-a-human) · [Fair response example](../examples/fair_response.rs)

## Compare a scheduler with explicit fairness

The [`xiryu_fairness` example](../examples/xiryu_fairness.rs) extracts each specification below,
turns the extracted assumptions into `Fairness` values through a reviewed name mapping, and checks
a handwritten Rust model with `check_fair_with_options`. It needs Cargo only.

```sh
cargo run --example xiryu_fairness --features xiryu
```

The [cross-check](../tools/check_xiryu_fairness.py) runs the example, gives the same specifications
to xiryu 0.15.0 and compares the results. Pass another executable with `--xiryu` or `XIRYU`.

```sh
python3 tools/check_xiryu_fairness.py
```

The `strong_take` case is this specification. The `none`, `weak_take`, `justice_done` and
`justice_never` cases differ only in the fairness declaration.

```text
mode ltl_complete
steps 20
states ready, busy, done, never
initial ready
transition wait: ready -> busy
transition back: busy -> ready
transition take: ready -> done
transition hold: done -> done
#: id: A_TAKE
strong_fair take
#: id: R_DONE
inevitable state == done
```

Every row uses `mode ltl_complete` and `TerminalSemantics::InfinitePathsOnly`.

| Case | Assumptions | `steps` | xiryu status (exit code) | Tokimori verdict |
|---|---|---:|---|---|
| `none` | None | 20 | `VIOLATION` (1) | `Violated` |
| `weak_take` | `weak_fair take` | 20 | `VIOLATION` (1) | `Violated` |
| `strong_take` | `strong_fair take` | 20 | `VERIFIED` (0) | `Holds` |
| `justice_done` | `fair state == done` | 20 | `VERIFIED` (0) | `Holds` |
| `justice_never` | `fair state == never` | 20 | `VACUOUS` (3) | `NoFairExecutions` |
| `response`: `leads_to state == ready -> state == done` | `strong_fair take` | 20 | `VERIFIED` (0) | `Holds` |
| `patient_none`: `wait` stays at `ready` | None | 20 | `VIOLATION` (1) | `Violated` |
| `patient_weak`: `wait` stays at `ready` | `weak_fair take` | 20 | `VERIFIED` (0) | `Holds` |
| `parallel`: `wait` and `rush` share an edge | `strong_fair wait`, `strong_fair rush` | 20 | `VIOLATION` (1) | `Violated` |
| `terminal`: `done` has no transition | `strong_fair take` | 20 | `VACUOUS` (3) | `NoFairExecutions` |
| `relapse_inevitable`: `busy`, `done`, then `ready` forever | None | 20 | `VERIFIED` (0) | `Holds` |
| `relapse_response`: the same run with the property of `response` | None | 20 | `VIOLATION` (1) | `Violated` |

The `wait`–`back` cycle enables `take` only at `ready` and never takes it. Strong fairness excludes
this cycle and weak fairness does not. If `wait` stays at `ready`, `take` is always enabled and weak
fairness is enough. In `justice_never`, the state `never` is unreachable. In `terminal`, strong
fairness removes the only cycle, and the run that takes `take` ends. Both leave no eligible run,
which is not a successful property. In the two `relapse` cases the only run visits `done` once. That
satisfies `inevitable` and leaves the later `ready` unanswered, so the two property forms differ.

For every case, the script checks the property's ID, declaration and extracted meaning. For each violation, the script also passes the Rust counterexample to `xiryu trace check`. xiryu
must accept it as a fair run that violates the declared property. As a control, xiryu must reject
the `weak_take` counterexample as an unfair lasso under `strong_fair take`.

### Limits of the comparison

`VERIFIED` and `Holds`, `VIOLATION` and `Violated`, and `VACUOUS` and `NoFairExecutions` correspond
only if both searches are complete. Three more cases show results that the script records as not
comparable. They repeat `strong_take` with other bounds.

| Case | Bound | xiryu status (exit code) | Tokimori result |
|---|---|---|---|
| `one_step` | `steps 1` | `VACUOUS` (3) | `Holds` |
| `three_steps` | `steps 3` | `INCONCLUSIVE` (3) | `Holds` |
| `rust_limit` | `steps 20`, one model state in Rust | `VERIFIED` (0) | `Err(CheckError::LimitExceeded)` |

`VACUOUS` means that xiryu found no fair lasso with exactly `steps` transitions. It can miss a longer
one, while `NoFairExecutions` covers every length. A larger bound can reveal a fair run, but another
`VACUOUS` result does not establish that there is none. To conclude that, give an argument about the
model, as above, or justify that the bound is complete for it.

Read xiryu's `scope` and `unmodeled` fields with each status. The script prints both. `VERIFIED`
reports an unbounded result over the fair runs and excludes runs that end in deadlock. A `VIOLATION`
covers one lasso. In both tools fairness is assumed and not checked, and neither result says that
the implementation follows the model. The agreement covers these small machines and is not a proof
that the two checkers are equivalent. [Fairness-aware checks](checker.md#fairness-aware-checks)
