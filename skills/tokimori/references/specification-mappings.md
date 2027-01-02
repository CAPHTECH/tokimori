# Check a mapping from specification declarations to tests

Use this reference when a specification has several declarations or assumptions and the tests must account for all of them. `tokimori::mapping` is part of the default features and works for any source, including a plain requirement list. [Mapping contract](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/mapping.md)

## Build the two sides separately

1. **Inventory.** List every declaration in scope with its file, revision, ID, line, text and meaning. Use an adapter if the language has one: the optional features `xiryu`, `tla`, `quint` and `alloy` each read a [documented subset](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/README.md#where-to-start). Otherwise write the list from the source. Check the source with its own tool first. Do not derive it from the existing tests, because that hides omissions.
2. **Mapping.** Record the Rust model, the observation for each predicate, the action for each fairness assumption, and the test, scope and assumptions for each property. Repeat the reviewed revision, line and text, so that a later edit is reported as stale.
3. **Validation.** Run `tokimori::mapping::validate` in a test. Resolve each diagnostic from the specification or the review. Do not edit the inventory to silence one.

Keep a declaration without an exact Rust meaning as `Meaning::Unsupported` and report it. Validation then fails on purpose. Do not weaken strong fairness, drop an assumption, or change the scope to make a mapping complete.

## Review what validation cannot see

- The inventory lists everything, and each meaning is right.
- Each Rust expression observes the intended state. An action has the same enablement and occurrence as the source action.
- The test uses the formula, scope and assumptions that its binding records.

## Generate the tests

With Tokimori 0.7.0 or later and its optional `generate` feature, `tokimori::generate::generate` returns the text of one Rust test file from the validated mapping. It reads and writes no files. Write the returned text to a file yourself, for example with a small command like the [example](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/examples/generate.rs). Use the generator if the properties are `Always`, `Never`, `Eventually`, `InfinitelyOften`, `Response` or `Reachable`. State the expected trigger of each response from the specification. Have the mapping reviewed before you generate, and read the diff. Before you write, pass the current contents of the file to `status`, and write only if `may_write()` returns true. It is false for a handwritten or edited file. Break the implementation once and confirm that the intended test fails. [Generated tests](https://github.com/CAPHTECH/tokimori/blob/v0.7.0/docs/generate.md)

## Report three separate results

| Result | What it says |
|---|---|
| Mapping validation | The records are complete and consistent. |
| Model-checking verdict | The property holds or fails on the Rust model, in the recorded scope and under the recorded assumptions. |
| Replay | One recorded execution exists in the Rust model. |

A complete mapping does not show that the implementation satisfies a property. Include unsupported declarations and open review points in the report.
