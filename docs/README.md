# Tokimori design

**Tokimori provides reachability and LTL checking for finite-state models.** Developers and AI agents can translate properties from xiryu specifications into Rust tests that call Tokimori. For setup and runnable examples, see the [Tokimori README](../README.md).

Consider the property “Every accepted delivery eventually completes.” Running a single successful path can miss an implementation that never completes once it starts retrying. Tokimori checks every path arising from the permitted inputs. When a property fails, it returns the actions and states as shown below.

```text
REQ_DELIVERY_01 / delivery.dsl   G(Pending → F Done)
Idle ──Submit──▶ Pending ──DeferOnce──▶ (Retrying ──Finish──▶ ↺)ω
```

This is the expected result for the faulty version in the [delivery design example](delivery.md). It shows a finite prefix and an infinitely repeating cycle with enough information to replay the implementation's actions.

## Where to start

| Goal | Read |
|---|---|
| Start developing or run quantitative checks on the Rust code | [Agent instructions](../AGENTS.md) · [Development harness](development.md) |
| Give an AI agent a formal specification and existing Rust code so it can write tests | [Rules for translating specifications into tests](spec-to-test.md) |
| Set up an agent to write Tokimori tests in your Rust project | [Tokimori skill](../skills/tokimori/SKILL.md) |
| Check that every declaration in a specification inventory has a current binding to Rust | [Specification-to-test mappings](mapping.md) · [Runnable example](../examples/mapping.rs) |
| Follow a specification through the implementation, tests, and counterexample | [Delivery design example](delivery.md) |
| Inspect a response result, replay a witness, find an unexpected stop, or inspect search counts | [Runnable diagnostics example](../examples/diagnostics.rs) |
| Extract declarations and fairness assumptions from a xiryu specification | [Fairness-aware inventory](xiryu.md#extract-a-fairness-aware-inventory) · [Runnable example](../examples/xiryu_fairness.rs) |
| Generate Rust tests from a reviewed mapping | [Generated tests](generate.md) · [Runnable command](../examples/generate.rs) |
| Read a TLA+ module and its TLC configuration, and check a model with stuttering | [TLA+ adapter](tla.md) · [Runnable example](../examples/tla.rs) |
| Read a Quint module with its step branches, properties and fairness premises | [Quint adapter](quint.md) · [Runnable example](../examples/quint.rs) |
| Read an Alloy 6 module and its commands, and replay an Analyzer trace on a model | [Alloy adapter](alloy.md) · [Runnable example](../examples/alloy.rs) |
| Add an adapter for another specification language | [Adapter guide](mapping.md#adding-an-adapter) |
| Export a Rust counterexample for xiryu or interpret the per-declaration report | [xiryu integration](xiryu.md) · [Specification-to-test rules](spec-to-test.md) |
| Review the Rust public API and the design of the Büchi automaton checker | [Model checker design](checker.md#public-api) |
| Check fairness assumptions or terminal execution scope | [Fairness-aware checks](checker.md#fairness-aware-checks) · [Fair response example](../examples/fair_response.rs) · [Scheduler comparison with xiryu](xiryu.md#compare-a-scheduler-with-explicit-fairness) |
| Shorten a counterexample or run several checks on one stable model | [Shortest product counterexamples](checker.md#shortest-product-counterexamples) · [Successor caching](checker.md#reusing-model-successors) · [Runnable example](../examples/shortest.rs) |
| Review the regression-test models and formulas | [Verification plan](checker.md#verification-plan) |
| Measure the checker on the documented workloads | [Checker benchmarks](benchmarks.md) |

## Use the Tokimori skill

Copy the entire [`skills/tokimori/` directory from v0.7.0](https://github.com/CAPHTECH/tokimori/tree/v0.7.0/skills/tokimori) into your Rust project. For Codex, copy it to `.agents/skills/tokimori/` and invoke `$tokimori`. For Claude Code, copy it to `.claude/skills/tokimori/` and invoke `/tokimori`. Adding Tokimori as a Cargo dependency does not install the skill.

Provide the original requirement declaration and the code under test. You can use the skill without xiryu by providing the requirement in plain language. The resulting Rust tests run independently of the xiryu CLI.

> Write Tokimori tests for `REQ_DELIVERY_01` in `delivery.dsl`, using the transitions in `src/delivery.rs`. Check that accepted deliveries eventually complete and that the `Pending` state is reachable.

## Guarantees

```text
xiryu DSL ── Requirement IDs, properties, assumptions ──▶ Rust test functions ─────┐
                                                                                   ├─▶ tokimori ─▶ Verdicts and counterexamples
Implementation ── Permitted inputs and state observations ──▶ Model implementation ┘
```

Take the property from the specification and the transitions from the code under test. Even if the specification says “completes,” the test must call the implementation's `apply` function with `Finish` and observe its return value. Setting the next state directly to `Done` would check a model that merely duplicates the specification.

| What is checked | What the result covers |
|---|---|
| A finite model using the implementation's pure transition function | Every execution within the declared initial states, inputs, and observations |
| A specification model or a hand-written abstract model | Every execution of that model. Check its correspondence with the implementation separately. |
| A collected finite log | Only the observed interval. Use a completed lasso to check an infinite trace that repeats its cycle. |

Tokimori is a single-library Cargo workspace and runs from an ordinary `cargo test` invocation. The checker's conformance tests compare its verdicts with an independent evaluator and replay the returned counterexamples. Tokimori runs without AI, a specification compiler, or an external solver. Automatic conversion of asynchronous services and OS schedulers into state spaces is outside the scope. To model concurrency, enumerate the available actions and execution orders in the model. [Checker conformance tests](development.md#checker-conformance-tests)

## Roles of xiryu and Tokimori

xiryu verifies properties against a declared state machine. Tokimori checks the same properties against the implementation's transition function. Before comparing verdicts, check that the initial states, the effects of each input, the observations, and the treatment of termination and waiting correspond. xiryu's LTL checker excludes finite runs that end in deadlock. Tokimori repeats terminal observations by default and offers `InfinitePathsOnly` when the requirement covers only executions with infinitely many real steps. Identify intended stopping points in the specification and detect unintended stops separately with `find_terminal`. State and terminal reachability still report paths in the underlying model. Review each declared fairness condition before supplying it to a fairness-aware check. The optional `xiryu` Cargo feature exports Rust witnesses through a reviewed mapping, including an explicit formal transition for any terminal stutter. The feature adds no crate dependencies. Use `python3 tools/harness.py example` to compare the delivery specification and implementation and inspect the evidence for each original declaration. [Trace export contract](xiryu.md)

## Design choices

- **Use Markdown as the source of truth.** Review formulas, code, counterexamples, and design rationale together. Keep formal specifications in their original language and use its tooling. This workflow requires no manual duplication of the same semantics in YAML.
- **Use the typed Rust API as the common output format.** People, AI agents, and the test generator use the same `Model` and `Formula`. The checker works regardless of who wrote the test. The first input format is a `.dsl` file in xiryu's `state_machine` domain. Optional adapters also read documented subsets of [TLA+](tla.md), [Quint](quint.md) and [Alloy 6](alloy.md). Use xiryu to verify and translate specifications. The Rust checker runs independently. [xiryu](https://caphtech.github.io/xiryu/)
- **Check the property and the test's effectiveness separately.** `check_response` reports the temporal verdict and raw trigger reachability. For a restricted execution scope, `check_response_fair` and its options variant distinguish an unreachable trigger, a trigger reachable only outside that scope, and a trigger that occurs on an eligible infinite execution.
- **Make fairness explicit.** Use `check_fair` for a property under agreed weak or strong action fairness or justice. `Holds` requires an eligible infinite execution. `NoFairExecutions` means the selected terminal policy and assumptions admit none. [Fairness-aware checks](checker.md#fairness-aware-checks)
- **Return evidence when a check fails.** Report counterexamples, unreachable states, exhausted search budgets, and unsupported parts of the specification distinctly. Keep assumptions and expected results fixed when investigating a failure.

## Implementation order and completion criteria

BA stands for Büchi automaton and SCC stands for strongly connected component.

| Stage | Scope | Completion criteria |
|---|---|---|
| 1 | Finite models, reachability, the product with a hand-written BA, SCCs, and counterexamples | Handle branching, terminal states, and multiple initial states. Replay the counterexample through the action that closes the cycle. |
| 2 | Formula composition, normalization, tableau construction, and conversion from a generalized Büchi automaton to a BA | Match all 2,280 verdicts in the [independent evaluation and regression tests](checker.md#verification-plan). Pass tests for nested formulas and multiple acceptance sets. |
| 3 | Use ordinary Rust tests written by AI | The correct version of the [delivery example](delivery.md) passes. The faulty version and the missing trigger are detected for different reasons. |
| 4 | Optionally export Rust counterexamples to xiryu and compare declaration-level evidence | Replay and export the retry witness, reject unmapped terminal stutter, and track formal, implementation, and single-trace results for each source declaration. |
| 5 | Optionally generate test functions from a reviewed mapping | Regenerate the same tests from an approved mapping and detect unsupported cases, omissions, and changes. [Generated tests](generate.md) |

v0.1.0 introduced reachability and LTL checking, including conformance tests for the delivery example and comparisons with the independent evaluator. v0.1.1 added runnable examples and checks of the documented delivery example against the Rust library and the xiryu specifications. v0.2.0 added a combined response report with a separate trigger path, public witness replay, terminal-state search, and search statistics. v0.3.0 adds optional xiryu trace export and per-declaration evidence for the delivery example. v0.4.0 added opt-in fairness-aware LTL checks and a distinct outcome when the assumptions admit no executions. v0.5.0 added explicit terminal policies for LTL and response reports with fair trigger evidence. v0.6.0 adds shortest product counterexamples, lasso compaction, and successor caching. v0.7.0 adds language-independent mapping validation, fairness-aware xiryu extraction, optional adapters for subsets of TLA+, Quint and Alloy 6, and generated Rust tests. See the [verification record](delivery.md#verification-record) for current checks and the results from the design stage.
