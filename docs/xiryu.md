# Optional xiryu adapter

Enable Tokimori's `xiryu` Cargo feature to export Rust counterexamples to xiryu's
`state_machine` trace format and to check the inventory of reviewed test bindings.
The feature is off by default. Both adapter functions work in memory and add no dependencies. Keeping the adapter in the same crate lets it use the public
witness types while avoiding a second package and release.

See the [Rust module example](../src/xiryu.rs) for a complete call to both functions.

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
other property forms, and multi-line declarations. The adapter checks the
inventory against the source text. xiryu validates the machine and its
properties. Human review establishes that the recorded Rust tests, formulas,
and observations reflect the declarations.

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

The [`aligned_scheduler` test](../tests/fairness.rs) compares five checks of
`F P` from `ready`. In Rust, `P` labels `done`, `Q` labels `never`, and
`Action::Acquire(0)` represents `take`. The test supplies its assumptions
to `check_fair` manually. The xiryu adapter's binding validator excludes
this fairness syntax.

Save the following as `scheduler.dsl`.

```text
mode ltl_complete
steps 20
states ready, busy, done, never
initial ready
transition wait: ready -> busy
transition back: busy -> ready
transition take: ready -> done
transition hold: done -> done
inevitable state == done
```

Run the Rust test from the Tokimori checkout.

```sh
cargo test --test fairness aligned_scheduler -- --exact
```

With xiryu 0.15.0, check the baseline with the command below. To reproduce each
other row, insert its directive on the line before `inevitable` in a separate
copy of the file and run the same command with that file.

```sh
xiryu --version
xiryu check --domain state_machine --json scheduler.dsl
```

| xiryu directive | Rust assumptions | xiryu status (exit code) | Tokimori verdict |
|---|---|---|---|
| None | `&[]` | `VIOLATION` (1) | `Violated` |
| `weak_fair take` | `&[Weak(TAKE)]` | `VIOLATION` (1) | `Violated` |
| `strong_fair take` | `&[Strong(TAKE)]` | `VERIFIED` (0) | `Holds` |
| `fair state == done` | `&[Justice(P)]` | `VERIFIED` (0) | `Holds` |
| `fair state == never` | `&[Justice(Q)]` | `VACUOUS` (3) | `NoFairExecutions` |

The `wait`–`back` cycle enables `take` only at `ready` and never takes it.
Strong fairness excludes this cycle. Justice for `done` also excludes it, and
both assumptions admit a run that takes `take` and repeats `hold`. Every
reachable state has a successor, so the default Rust terminal policy and
`InfinitePathsOnly` yield the same modeled infinite executions in this case.

Inspect xiryu's `scope` for each result. The violations report one 20-step
lasso. Both `VERIFIED` rows report unbounded scope over the fair runs of this
specification, using the completeness bound of 20 steps. The `VACUOUS` row
reports no fair lasso at 20 steps, with no property check. In this model
`never` is unreachable by construction because it is neither initial nor
the destination of a transition. That establishes why the two tools agree
in this case. In general a bounded `VACUOUS` result may miss longer fair
executions. Compare only after checking the source assumptions, enabled
actions, termination, and reported scope. [Fairness-aware checks](checker.md#fairness-aware-checks)
