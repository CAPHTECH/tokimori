# Generated Rust tests

[Design overview](README.md) · [Mappings](mapping.md) · [Translation rules](spec-to-test.md) · [Rust API](../src/generate.rs) · [Runnable example](../examples/generate.rs)

`tokimori::generate` writes a Rust test file from a reviewed [mapping](mapping.md). Enable the
`generate` Cargo feature to call it. The feature is off by default and adds no dependencies. The
generated file uses the default features only, so ordinary test runs do not need the generator.

`generate(&inventory, &mapping, &config)` returns the text of one file or a list of diagnostics.
`status(existing, &generated)` says whether an existing file is current and whether it can be
replaced. Neither function reads or writes files.

## Inputs

The inventory can come from any adapter or from a handwritten requirement list. The generator
sees no specification syntax. `Config` holds what a reviewer states in addition to the mapping.

| Field | Contents |
|---|---|
| `imports` | The `use` items that the mapped Rust expressions need |
| `triggers` | For each response property, the expected trigger classification |
| `limits` | The limits for each search in each test. The default is unlimited. |

One file covers one Rust model. The model's `State` needs `Debug`. Its `Action` needs `Debug` and
`Eq`. The file needs Rust edition 2018 or later and the crate name `tokimori`. Compile it as a
test target or as a module. Do not use `include!`, because the file begins with an inner attribute.

The model expression must give an owned value. The test borrows the result. For a model in a
`static`, use `CachedModel::new(&MODEL)`.

## Supported properties

| Property | Check in the generated test |
|---|---|
| `Always(p)` | `atom(p).globally()` with `check_fair_with_options` |
| `Never(p)` | `atom(p).not().globally()` with `check_fair_with_options` |
| `Eventually(p)` | `atom(p).eventually()` with `check_fair_with_options` |
| `InfinitelyOften(p)` | `atom(p).eventually().globally()` with `check_fair_with_options` |
| `Response { trigger, response }` | `check_response_fair_with_options`, for the verdict and the trigger evidence |
| `Reachable(p)` | `find_state_with_limits` |
| `Formula` | Not supported |

Each test supplies exactly the fairness assumptions of its declaration, as `Fairness::Justice`,
`Weak` or `Strong` with the mapped expressions. It names its terminal policy. A `Reachable` test
has no fairness and no terminal policy, because the property is about finite paths.
`mapping::validate` rejects an assumption that applies to it.

For `Idling::AtEveryState`, the test first searches the model for a reachable state that cannot
idle. A state can idle if one of its successors is the state itself and the action equals none of
the weak or strong fairness actions of this test. A step that takes a fair action would satisfy
the assumption, so it is no idle step. This applies to terminal states as well. They need an
explicit self-loop. A `Reachable` test skips this search, because idling does not change which
states are reachable.

## Outcomes of a generated test

A test passes only if every step below succeeds. Each failure begins with its own message.

| Message | Meaning |
|---|---|
| `property violated` | An eligible execution violates the property. |
| `no eligible executions` | No execution satisfies the scope and the assumptions. The property was not tested. |
| `unexpected trigger: A instead of B` | The property holds, but the trigger evidence differs from the reviewed expectation. |
| `target unreachable` | No finite path reaches the predicate. |
| `missing idle step at the last state` | The last state of the printed path cannot idle. |
| `search error: E` | The search did not finish, for example because of a limit or an empty initial set. |
| `evidence does not replay: E` | The model rejects the returned evidence. The model is probably not deterministic. |

The message then gives the declaration ID, its location and revision, the requirement IDs and the
reviewed formula. The evidence follows if the check returned any. `[n]` is a zero-based position.

| Title | Evidence |
|---|---|
| `replayed path:` | A finite path. The model accepted every step. |
| `replayed execution, repeating from [n]:` | An infinite execution. The model accepted every step, and the last state equals state `n`. |
| `returned path:` or `returned execution, repeating from [n]:` | The model rejected this evidence, so it shows nothing about the property. This title occurs only with `evidence does not replay`. |

```text
property violated
  declaration: "R-DONE" at "orders.md:8", revision "r3"
  requirements: ["REQ-PROGRESS"]
  formula: "F Done"
  replayed execution, repeating from [1]:
    [0] Ready --Action(Wait)-->
    [1] Busy --Action(Retry)-->
    [2] Ready --Action(Wait)-->
    [3] Busy
```

To keep a counterexample as a regression test, write the states and steps into a `Lasso` and call
`Lasso::replay` in a handwritten file.

## Diagnostics

| Rule | Requirement | Diagnostic |
|---|---|---|
| G1 | `mapping::validate` accepts the inventory and the mapping. | `Mapping`, one for each of its diagnostics |
| G2 | Each import is `use `, then a nonblank text that satisfies G3, then `;`. | `InvalidImport` |
| G3 | The model, each atom and each action is one expression on one line, as defined below. | `InvalidExpression` |
| G4 | No property is a `Formula`. | `UnsupportedFormula` |
| G5 | Each test name is a plain identifier. No two declarations share a name. | `InvalidTestName`, `DuplicateTestName` |
| G6 | Each response property has one row in `triggers`, and there are no other rows. | `MissingTrigger`, `DuplicateTrigger`, `UnknownTrigger` |

G1 covers omitted declarations, missing and ambiguous bindings, stale reviews and unsupported
meanings. If it fails, its diagnostics are returned unchanged, and the other rules are not
applied. Otherwise every violation of G2 to G6 is returned in this order.

1. Imports, in their order.
2. The model.
3. Properties in inventory order. For each one, G4, then G5, then `MissingTrigger`.
4. Atoms and then actions, in the order of the mapping's rows.
5. Rows of `triggers` in their order. A row is `UnknownTrigger` if it does not name a response
   property. Otherwise a repeated row is `DuplicateTrigger`.

**Expressions (G3).** The check catches text that would leave its place in the file. The compiler
checks everything else. An expression

- contains no hidden character, as defined [below](#text-from-the-specification),
- contains neither `//` nor `/*`, even inside a literal,
- has matching `()`, `[]` and `{}`, and neither `,` nor `;` outside them, and
- ends every string and character literal.

Brackets, commas and semicolons inside a literal do not count. A string literal runs from `"` to
the next `"` without a preceding backslash escape. Raw strings are rejected. They are recognized
by an `r` or `#` directly before the `"`. A `'` starts a character literal if a backslash follows
it, or if another `'` follows after exactly one character. Otherwise it belongs to a lifetime.
For an expression with a comma between generic arguments, import a type alias.

The first statement of each test evaluates all mapped expressions in a closure of their own and
then binds the results. This has three effects.

- No local variable is in scope for an expression. A name such as `model` or `trigger` refers to
  an import or does not compile.
- A `return` leaves only the closure, whose result then has the wrong type. The file does not
  compile, so the test cannot pass without its check. A `?` does not compile either. Let model
  construction panic if it fails.
- No operator is next to an expression. The test borrows the model after evaluating it.

An expression can still end the whole process, for example with `std::process::exit`. Reject such a
mapping in review.

**Names (G5).** A name has only ASCII letters, digits and underscores and does not start with a
digit. It is neither `_` nor a word that is a strict or reserved keyword in any edition through
2024, such as `async`, `gen` or `try`. It is not `TOKIMORI_LIMITS`, the constant that holds the
limits in the file. An invalid name is not also reported as a duplicate. The
later declaration in inventory order is the duplicate.

`Display` writes one line. Strings use the same quoting as the generated file. A `Mapping`
diagnostic is written by `mapping`.

```text
invalid import "use a"
invalid Rust expression for the model
invalid Rust expression for predicate "finished"
invalid Rust expression for action "take"
unsupported formula (declaration "R-DONE")
invalid test name "fn" (declaration "R-DONE")
duplicate test name "done" (declaration "R-DONE")
missing expected trigger (declaration "R-DONE")
duplicate expected trigger (declaration "R-DONE")
unknown expected trigger (declaration "R-DONE")
```

## Generated file

The checked-in files [`worker_spec.rs`](../tests/generated/worker_spec.rs) and
[`outbox_spec.rs`](../tests/generated/outbox_spec.rs) define the format. Together they contain
every property form, fairness kind, scope and trigger classification. A file has these parts.

1. Three header lines, which are the marker, the format version and the digest.
2. Comments that list the sources and every declaration. A property names its test. An assumption
   names its constraint and the properties it applies to. A fact names its role and where the Rust
   model establishes it. Assumptions and facts show their text, and their requirement IDs if the
   inventory has any.
3. The imports as configured, followed by a blank line if there are any, and the limits.
4. One commented test for each property. The comments show a predicate at its first use in the
   test only. They show an action for each assumption that uses it. The first statement of the
   test binds a tuple of all mapped expressions. It contains the model, then the property, the
   trigger and response, or the target, and then the fairness assumptions. A `Reachable` test has
   no fairness assumptions.
5. A private module that reports outcomes. It is the same in every file.

Sources, declarations, tests, and the assumptions within a test follow the inventory's order.
The properties of an assumption do too. Requirement IDs keep the order of the test binding, or of
the declaration for an assumption or a fact. Imports keep their order. The order of rows in the
mapping and in `triggers` has no effect. There are no timestamps, and the only paths are the
source labels you supply. Use labels relative to the repository.

### Names in the generated file

Imports, test names and macros elsewhere in the crate cannot change what the generated text means.

| Name | Why it is fixed |
|---|---|
| `test`, `Some`, `None` and every `tokimori` item outside the private module | Written with an absolute path, such as `::core::prelude::v1::test` |
| `panic!`, `format!` and `drop` in the private module | Written with an absolute path. A `macro_rules!` macro of the crate would otherwise take precedence. |
| `PartialEq`, `Debug`, `Iterator`, `FnOnce`, `Option`, `Some`, `None`, `Result`, `Err`, `String`, `Vec` and the `tokimori` items in the private module | Imported there by an absolute path. Imports of the surrounding file do not reach the module. |
| `TOKIMORI_LIMITS` | Defined in the file. G5 rejects it as a test name. An explicit import of the same name does not compile, and a glob import loses to the definition. |
| `tokimori_generated` | Defined in the file, with the same effect on imports. A test can have this name, because functions and modules are separate. |
| Local variables | Bound after the mapped expressions. An import of a constant with such a name does not compile, unless it is the only value of its type. |
| Methods | Methods of `tokimori` and of the private module. `evidence` is a reference, so a method of an imported trait never comes first. |
| `allow`, `cfg_attr` | Built-in attributes, which an import does not replace. |

`::core`, `::std` and `::tokimori` are the crates with these names.

### Formatting

The attribute in the file makes rustfmt leave it alone, so your rustfmt settings cannot make it
stale. Keep LF line endings. With Git, `*_spec.rs text eol=lf` in `.gitattributes` does that for
files with this suffix.

### Text from the specification

Names, texts and observations appear only inside double quotes, in line comments and string
literals. `"` and `\` get a backslash. Newline, carriage return and tab become `\n`, `\r` and
`\t`. Every other hidden character becomes `\u{…}` with lowercase hexadecimal digits and no
leading zeros. Other characters stay as they are, including non-ASCII letters.

The hidden characters are the control characters of `char::is_control`, U+00AD, U+061C, U+200B to
U+200F, U+2028 to U+202E, U+2060 to U+206F, U+FEFF and U+E0000 to U+E007F. They include the
bidirectional controls that can make source text look different from what the compiler reads.
Mapped Rust expressions and imports are copied as they are, after G2 and G3.

### Existing files

The second line is `// Format: ` and the version, which has only ASCII digits and no leading zero
unless it is `0`. The third line is `// Digest: fnv1a64:` and the digest. The digest is the 64-bit
FNV-1a hash of all UTF-8 bytes after the digest line, as 16 lowercase hexadecimal digits. `status` applies the first matching row.

| Status | Condition | Can be replaced |
|---|---|---|
| `Missing` | There is no file. | Yes |
| `Current` | The bytes are identical. | Yes |
| `Handwritten` | The first line, up to LF, is not exactly the marker. | No |
| `Edited` | The second line is not exactly a format line, or the third line is not the digest line for the rest of the file. | No |
| `Stale` | Otherwise. The file is earlier, unedited output. | Yes |

Together, the three header lines and the digest cover every byte. Only another version number in the
second line goes unnoticed, because an earlier release may have written it. This finds accidental
edits, such as a test added to a generated file. Move such a test to another file, delete the
generated one and generate it again. A file with CRLF line endings is
`Handwritten`, because its first line differs.

## Review the mapping before generation

Generated tests are only as good as the mapping. A person or an AI agent can prepare it. Have
somebody other than its author review it, and change the recorded location, text and revision
only as part of a review. Do not derive the expected results from the implementation's behavior.

1. Compare the inventory with the specification. Every declaration in scope is there, including
   the unsupported ones. Check each property form and the scope of each property.
2. For each predicate, open the `holds` implementation. Confirm that the atom observes the state
   named in `observation`, and that it can be both true and false.
3. For each action, confirm that the Rust action occurs and is enabled exactly when the source
   action is. Check any payload. Confirm that the source assumes this fairness. Never add an
   assumption to make a test pass.
4. Compare the terminal policy and idling with the source language.
5. Compare `formula` with the property. It is a free text for reviewers, and no tool compares it
   with the generated formula.
6. For each response property, decide from the specification whether its trigger can occur. Any
   value other than `ReachableOnFairExecution` means that the test passes vacuously. Record the
   reason next to the row.
7. Confirm that the model takes its transitions from the implementation under test.
8. Generate the file and read its diff. Then break the implementation in one relevant place and
   confirm that the intended test fails.

An agent that finds an unclear meaning records it as `Meaning::Unsupported` with the reason and
asks. The generator then refuses the whole file until somebody decides.

## Use it in a project

Keep the reviewed records in a Rust file and call the generator from a small command. The
[example](../examples/generate.rs) is such a command, and its inputs are in
[`tests/support/generate.rs`](../tests/support/generate.rs).

```sh
cargo run --example generate --features generate -- outbox
cargo run --example generate --features generate -- outbox --check tests/generated/outbox_spec.rs
cargo run --example generate --features generate -- outbox --write tests/generated/outbox_spec.rs
cargo test --test generated
```

`--check` exits with 1 unless the file is current. Run it in CI. `--write` exits with 1 and leaves
the file alone if it is `Edited` or `Handwritten`.

## Verification

| Command | Evidence |
|---|---|
| `cargo test --features generate --test generate` | Diagnostics, escaping, file status, and equality with the checked-in files |
| `cargo test --test generated` | The checked-in files compile with default features and pass on satisfying models |
| `python3 tools/check_generate.py` | Regeneration, file protection, rustfmt stability and detection of 13 faults |

The script builds a temporary crate and changes one place in a model, or a limit in a test, at a
time. It requires exactly the intended tests to fail with the intended message and the complete
evidence. It replays each printed execution without Tokimori. For that it uses complete states and
transitions written out in the script, and checks the initial state, every step, the cycle, the
fairness of the cycle, and the violated property or the occurrence of the trigger. It first requires
this replay to reject forged evidence.

The script also tests the text around the checks.

- A file whose specification texts try to leave their place compiles and passes.
- The generated modules compile without a prelude.
- Local names and `return` in mapped expressions are compile errors. An operator in the model
  expression applies before the borrow.
- Imports, macros, trait methods and test names that reuse the names above change nothing.
- A model that is not deterministic gets the title `returned execution`.

A passing generated test is a model-checking verdict for the Rust model in the stated scope. It
does not show that the mapping is right or that the model matches the implementation.
