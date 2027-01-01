# Optional xiryu adapter

Enable Tokimori's `xiryu` Cargo feature to export Rust counterexamples to xiryu's
`state_machine` trace format and to check the inventory of reviewed test bindings.
The feature is off by default. The existing checker, witness types, and search
semantics are preserved. Both adapter functions work in memory and add no
dependencies. Keeping the adapter in the same crate lets it use the public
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
