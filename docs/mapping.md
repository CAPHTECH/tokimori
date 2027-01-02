# Specification-to-test mappings

[Design overview](README.md) · [Translation rules](spec-to-test.md) · [Rust API](../src/mapping.rs) · [Runnable example](../examples/mapping.rs)

`tokimori::mapping` checks a reviewed inventory of specification declarations, assumptions and
Rust test bindings. It is available with the default Cargo features, adds no dependencies and
knows no specification syntax.

## Contract

An `Inventory` holds what the specification declares. A `Mapping` holds what a reviewer bound to
one Rust model. Obtain the two independently. An inventory derived from the mapping cannot
reveal an omission.

| Record | Contents |
|---|---|
| `Source` | File label and revision |
| `Declaration` | Unique ID, first line, original text, meaning, and requirement IDs if the source records them |
| `Meaning::Property` | Property over source predicates, terminal policy and idling policy |
| `Meaning::Assumption` | Justice, weak or strong fairness and the property IDs it applies to |
| `Meaning::Fact` | A fact that fixes the model, such as an initial state or a constant |
| `Meaning::Unsupported` | A declaration that cannot be represented, with the reason |
| `TestBinding` | Reviewed declaration, requirement IDs, Rust test, property, formula, scope and assumptions |
| `AssumptionBinding`, `FactBinding` | Reviewed declaration and its Rust counterpart |
| `PredicateMapping`, `ActionMapping` | Rust expression and observation for each source predicate and action |

A mapping covers one Rust model. Split an inventory that needs several models.

`Scope` describes the executions before fairness is applied. `terminal` uses the checker's
[`TerminalSemantics`](checker.md#fairness-aware-checks). `Idling::AtEveryState` records that the
specification lets any state repeat. The checker adds steps only at terminal states, so the Rust
model needs an explicit self-loop at every state to match it.

`Property::Reachable` means that some finite path reaches the predicate, as `find_state` reports.
The path does not need an infinite continuation, so the scope has no effect and a fairness
assumption cannot apply. A specification that asks for a witness on an eligible infinite execution
has another meaning. Record it as `Unsupported`.

The expected trigger classification of a response is not part of a mapping. A test generator takes
it as a separate reviewed input.

## Rules

`validate` reports every violation of these rules. The columns give the `category`, the `subject`
and the context stored in the diagnostic. An `Invalid` field has the subject `Field(name)` if the
entry has a nonblank declaration ID, and for the mapping's `model`. Otherwise it has the subject
`Row { list, index, field }`, because the context alone cannot identify the entry. "Binding context" means the declaration ID, its current
location if the inventory has the ID, and for a test binding its test name.

### Inventory

| # | Rule | Category and subject | Context |
|---|---|---|---|
| I1 | Strings are nonblank and lines are at least 1. | `Invalid`, `Field(name)` or `Row` | The declaration, for a declaration's fields |
| I2 | There is a source, and there is a property declaration. | `Missing`, `Field("sources")` or `Field("properties")` | None |
| I3 | Source files are unique. Declaration IDs are unique. | `Duplicate`, `Source(file)` or `Declaration` | The later declaration |
| I4 | A declaration's file is one of the sources. | `Unknown`, `Source(file)` | The declaration |
| I5 | A `Formula` lists its predicates without repetition. Requirement IDs are not repeated. | `Missing`, `Field("predicates")`, `Duplicate`, `Predicate(name)`, or `Duplicate`, `Field("requirement_ids")` | The declaration |
| I6 | An assumption applies to at least one declaration. Each ID refers to a property other than `Reachable` and occurs once. | `Missing`, `Field("applies_to")`, or `Unknown`, `Mismatched` or `Duplicate`, `AppliesTo(id)` | The assumption's declaration |
| I7 | Every declaration has a supported meaning. | `Unsupported`, `Declaration` | The declaration |

For I6, `Unknown` means that the inventory has no such ID. `Mismatched` means that the declaration
is a fact, an assumption or a `Reachable` property. The entry then applies to nothing. An
assumption can name an `Unsupported` declaration in `applies_to`. Rule I7 reports that declaration.

### Mapping

| # | Rule | Category and subject | Context |
|---|---|---|---|
| M1 | Strings are nonblank and lines are at least 1. | `Invalid`, `Field(name)` or `Row` | Binding context, for a binding's fields |
| M2 | The reviewed sources match the inventory's files and revisions. | `Missing`, `Unknown`, `Duplicate` or `Stale`, `Source(file)` | None |
| M3 | A binding refers to a declaration of its kind. | `Unknown`, `Declaration`, or `Mismatched`, `Binding` | Binding context |
| M4 | The reviewed file, line and text match the declaration. | `Stale`, `Declaration` | Binding context |
| M5 | A declaration has one binding of its kind. | `Duplicate`, `Declaration` | The later binding's context |
| M6 | Every supported declaration has a binding of its kind. | `Missing`, `Declaration` | The declaration |
| M7 | A test checks the declared property in the declared scope. | `Mismatched`, `Property`, `Terminal` or `Idling` | Binding context |
| M8 | A test names a requirement ID, and repeats none. If the declaration records requirement IDs, the test names the same set. | `Missing`, `Duplicate` or `Mismatched`, `Field("requirement_ids")` | Binding context |
| M9 | A test supplies exactly the assumptions that apply to its declaration. | `Missing`, `Mismatched`, `Unknown` or `Duplicate`, `Assumption(id)` | Binding context |
| M10 | An assumption binding has the declared kind and the declared predicate or action. | `Mismatched`, `Assumption(id)` | Binding context |
| M11 | Each predicate or action in use has one row. | `Missing`, `Ambiguous` or `Duplicate`, `Predicate(name)` or `Action(name)` | Each declaration that uses it, with its bound test |
| M12 | Each row is in use. | `Unknown`, `Predicate(name)` or `Action(name)` | None |
| M13 | Distinct source actions have distinct Rust expressions. | `Ambiguous`, `Action(name)` for the later row | Each declaration that uses the later action |

For M9, `Missing` means an applicable assumption was dropped. `Mismatched` means the ID belongs to
an assumption that applies elsewhere or to a declaration of another kind. `Unknown` means the
inventory has no such ID. For M11, several rows are `Ambiguous` if their Rust expressions differ
and `Duplicate` otherwise.

### Avoiding repeated reports

- M7 compares properties as recorded. For a `Formula` that includes the text and the order of the
  predicates, so a predicate left out of the binding is a mismatch.
- M7 compares predicate lists entry by entry, and M8 compares requirement IDs in any order. In both,
  a blank entry matches any entry, and the other entries and the number of entries still have to
  agree. For M9, a blank assumption ID supplies nothing.
- For M8, a test without any requirement ID yields only `Missing`.
- A blank value or a zero line yields `Invalid` and takes part in no lookup or comparison. A
  binding with an invalid reviewed field is not also reported as stale. A blank declaration ID or
  test name is left out of the context. An inventory declaration still supplies its location.
- A binding whose ID is blank or unknown takes part only in M1 and M3.
- The first source with a file and the first declaration with an ID are used. Each later one
  yields `Duplicate`, in addition to any `Invalid` fields, and takes part in no other rule.
- A binding of the wrong kind yields `Mismatched`, in addition to any `Invalid` fields. It takes
  part in no other rule. In particular, it neither satisfies M6 nor makes another binding a
  duplicate.
- Among the bindings of the right kind for a declaration, the first is used and each later one
  yields `Duplicate` in the same way.
- A binding to an `Unsupported` declaration takes part only in M1. A test can supply an
  `Unsupported` declaration as an assumption without a further report. While an inventory has an
  `Unsupported` declaration, M12 is not applied, because that declaration may use the row.
- M11 reports one diagnostic for each pair of declaration and predicate or action.

Diagnostics follow this order: inventory sources, then declarations in order, each with I1 and
I3–I7, then I2, then the mapping's model and sources, then tests, assumptions and facts in order,
then unbound declarations in inventory order, then predicates and then actions. Within one item
they follow the rule numbers and then the order of fields and list entries. The more specific
orders are as follows.

- For the mapping's sources, the listed ones come first and the missing ones follow in inventory
  order.
- For M9, the listed IDs come first and the missing assumptions follow in inventory order.
- For predicates, M1 comes first in row order, then M11 by declaration and then by predicate, and
  then M12 in row order. Actions follow the same order and add M13 in row order.

### Field names

`Field` holds the name of the public field. It uses `predicate` or `action` for the string in a
property or an assumption, `formula` for the text of a `Formula`, `predicates` for an entry of
its list, and `file` and `line` for a location. The fields of a reviewed declaration are `id`,
`file`, `line` and `text`.

`Row` names one of the lists `inventory.sources`, `inventory.declarations`, `mapping.sources`,
`mapping.tests`, `mapping.assumptions`, `mapping.facts`, `mapping.predicates` and
`mapping.actions`.

### Text form

`Display` writes one line. Parts that are unknown are left out, including the parentheses when
both the declaration and the test are unknown.

```text
orders.md:8: missing assumption `R-TAKE` (declaration `R-DONE`, test `done_eventually`)
```

The location comes first, then the category in lowercase, then the subject. A control character, a
line separator (U+2028) or a paragraph separator (U+2029) in a name is written with its Rust escape
from `char::escape_default`, so the text stays on one line.
Subjects are written as ``field `name` ``, `` `list[index].field` `` for a `Row`, ``source `file` ``, `declaration`, `binding kind`, `property`,
`terminal policy`, `idling policy`, ``assumption `id` ``, ``target property `id` ``,
``predicate `name` `` and ``action `name` ``.

## Adding an adapter

An adapter turns one specification language into an `Inventory`. It can live in another crate,
because it needs only the public types. The [standalone fixture](../tests/support/mapping.rs) and
the [example](../examples/mapping.rs) build an inventory without any adapter.

1. **Document a closed subset.** List the forms the adapter reads and what each one means. State the
   language version and how you established the meaning.
2. **Keep every declaration.** Return a located error for text that can change the model. Record a
   selected declaration without an exact meaning as `Unsupported`. Never drop it or replace it with a
   weaker one, such as weak fairness for strong fairness.
3. **Keep provenance.** Copy IDs, lines and text from the source. Record requirement IDs only if the
   source has them. Record facts that decide enablement, bounds or constants, so that a change makes
   the review stale.
4. **State the scope.** Decide from the language's semantics what happens at terminal states and
   whether any state can repeat. List in `applies_to` every property that an assumption covers.
5. **Run the shared controls.** Call `assert_shared_controls` from the fixture with an inventory you
   extracted and a handwritten mapping. Add controls for the forms your subset refuses.
6. **Compare with the original tool.** Use aligned satisfied, violated and empty cases. Record the
   version, mode and bounds. Keep the tool optional for users.

The [xiryu adapter](xiryu.md#extract-a-fairness-aware-inventory) follows these steps. Its
[tests](../tests/xiryu_inventory.rs) compare its inventory with the standalone fixture.

## What still needs review

Validation compares records. Review these points yourself.

- **The inventory is complete and its meanings are right.** An adapter documents what it reads. For
  a handwritten inventory, compare every entry with the specification.
- **Each Rust expression observes the intended state or transition.** Expressions, formulas and
  facts are free text. Two predicates can share an atom without a report.
- **Enablement and occurrence mean the same in both models.** Action equality in Rust must match
  the source action, including any payload.
- **The test does what its binding says.** Validation does not read test code. Use the same values
  in the binding and the test, or generate the test from the mapping.
- **The Rust model follows the implementation.** See the [translation rules](spec-to-test.md).

Three results stay separate. **Mapping validation** says that the records are complete and
consistent. A **model-checking verdict** says whether a property holds on the Rust model in the
selected scope. **Replay** says that one recorded execution exists in the Rust model.
