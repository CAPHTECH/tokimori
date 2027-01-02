# Development harness

[Repository instructions](../AGENTS.md) · [Design](README.md) · [Harness script](../tools/harness.py)

Run the commands from the repository root. The harness uses the Python standard library to invoke Cargo, Clippy, LLVM, a Rust syntax analyzer, and xiryu. These development tools are separate from the Rust library's runtime dependencies.

## BoDD workflow

Phase A fixes the [checker contract and formula builders](../src/lib.rs), the [mapping contract](../src/mapping.rs), the [generator contract](../src/generate.rs), the [xiryu](../src/xiryu.rs), [TLA+](../src/tla.rs), [Quint](../src/quint.rs) and [Alloy](../src/alloy.rs) adapter contracts, and their conformance tests in a single-package Cargo workspace. The [BoDD manifest](../bodd.toml) records the fixed specification, contracts, tests, and Cargo configuration. Phase B implements these contracts in the replaceable paths [`src/engine/`](../src/engine/), [`src/mapping/`](../src/mapping/), [`src/generate/`](../src/generate/), [`src/xiryu/`](../src/xiryu/), [`src/tla/`](../src/tla/), [`src/quint/`](../src/quint/) and [`src/alloy/`](../src/alloy/).

1. **Phase A — Define the boundary and conformance tests.** Mark open questions as `[Q1]`, `[Q2]`, and so on. Define types, errors, traits, and any side-effect boundaries. Specify where to observe state, effects, and action order. Ground expected results in requirements or invariants and keep the conformance tests independent of the implementation. Provide a test runner and leave implementation stubs empty. Resolve all open questions and complete the conformance tests before recording the fixed paths, implementation paths, and baseline commit.
2. **Phase B — Implement against the fixed boundary.** Use a separate working context and change only the implementation paths. Check the diff against the baseline and inspect untracked files to verify scope. Run the Phase A test runner and verify that the target suite contains at least one test and that every target test ran and passed. Also verify that `python3 tools/harness.py rust` passes.
3. **Phase C — Verify integration as needed.** Connect the verified implementation to its callers and check cross-boundary behavior with integration tests.

Send specification gaps or contradictions (`SPEC_GAP`) and conformance test defects (`TEST_GAP`) back to Phase A. Report environment problems, such as missing tools, as `ENV_ERROR`. The Stop hook runs the regular `all` checks. In Phase B, verify the fixed boundary and target test counts separately.

For the checker, conformance tests read the initial state labels according to the [semantics](checker.md#semantics) and [replay counterexamples](checker.md#replaying-counterexamples) through the final action that closes the cycle. Search algorithms belong in the implementation. Link xiryu requirement IDs and declarations to Rust test functions and observation points using the [conversion rules](spec-to-test.md).

## Checker conformance tests

`cargo test --test conformance` checks agreement with the independent evaluator, counterexample replay, search limits, and the delivery example. A regular `cargo test` runs the checker unit tests, conformance tests, and the [README examples](../README.md) as doctests. The Stop hook runs these tests and checks the delivery specification through `python3 tools/harness.py all`.

Run `cargo test --test fairness` for the [fairness conformance tests](../tests/fairness.rs), including independently checked fair witnesses and exhaustive enumeration of two-state graphs with two action labels and fixed propositions. Run `cargo test --test response_fair` for the [fair response and terminal semantics tests](../tests/response_fair.rs). Run `cargo test --test diagnostics` for the [public diagnostics tests](../tests/diagnostics.rs). Run `cargo test --all-features --test xiryu` for the [xiryu adapter conformance tests](../tests/xiryu.rs) and `cargo test --all-features --test xiryu_inventory` for the [fairness-aware extraction tests](../tests/xiryu_inventory.rs). Run `cargo test --all-features --test tla` for the [TLA+ adapter tests](../tests/tla.rs), `cargo test --all-features --test quint` for the [Quint adapter tests](../tests/quint.rs) and `cargo test --all-features --test alloy` for the [Alloy adapter tests](../tests/alloy.rs).

Run `cargo test --test mapping` for the [mapping validation tests](../tests/mapping.rs), with one test for each [documented rule](mapping.md#rules). Run `cargo test --all-features --test generate` for the [generator conformance tests](../tests/generate.rs) and `cargo test --test generated` for the [checked-in generated tests](../tests/generated/main.rs).

Run `cargo test --test minimization` for the [shortest product counterexample and lasso compaction tests](../tests/minimization.rs) and `cargo test --test reuse` for the [successor cache tests](../tests/reuse.rs).

In Phase A, the following commands ran the evaluator independently of the search and checked that the conformance tests compiled.

```sh
cargo test --test conformance oracle::
cargo test --workspace --no-run
```

## Commands

| Goal | Command |
|---|---|
| Run a quick check while editing | `python3 tools/harness.py --quick` |
| Check the delivery example and Rust library | `python3 tools/harness.py` |
| Check only the Rust library | `python3 tools/harness.py rust` |
| Check only the delivery example and see its declaration-level evidence | `python3 tools/harness.py example` |
| Print the exported delivery retry witness | `cargo run --example delivery --features xiryu` |
| Compare counterexamples, compact a fair witness, and reuse a successor cache | `cargo run --example shortest` |
| Validate a handwritten specification mapping and replay its evidence | `cargo run --example mapping` |
| Compare fairness-aware extraction and verdicts with xiryu 0.15.0 | `python3 tools/check_xiryu_fairness.py` |
| Check that a generated file is current | `cargo run --example generate --features generate -- worker --check tests/generated/worker_spec.rs` |
| Inject faults into the models of the generated tests | `python3 tools/check_generate.py` |
| Compare the TLA+ example with TLC 2.19 | `python3 tools/check_tla.py --jar path/to/tla2tools.jar` |
| Compare the Quint example with Quint 0.35.1, TLC and Apalache. CI does not run this, because it downloads Apalache. | `python3 tools/check_quint.py --quint path/to/quint` |
| Compare the Alloy example with Alloy 6.2.0 | `python3 tools/check_alloy.py --jar path/to/org.alloytools.alloy.dist.jar` |
| Cross-check total three-state graphs and terminal controls | `python3 tools/check_state_machine.py` |
| Run harness regression tests | `python3 -B tools/test_harness.py -v` |
| Run Stop hook regression tests | `python3 -B tools/test_stop_hook.py -v` |

The default scope is `all`. With any scope, `--quick` skips complexity and coverage measurement. After it validates the command-line arguments, the harness emits JSON on stdout and writes failure details to stderr. Invalid arguments produce a usage diagnostic on stderr. Save reports in an ignored directory such as `target/`.

**Read `scope` and `metrics_target` first.** With the library present, `all` runs the regular delivery checks and detailed library checks. It reports metrics for `crate` separately from the delivery results. In the design-only layout, with neither a root Cargo.toml nor src/, `all` reports `crate.status` as `not_implemented` and measures `example`. A root src/ without Cargo.toml is an error. Use `rust` when automation needs the library result specifically.

## CI and detailed local checks

The [GitHub Actions workflow](../.github/workflows/ci.yml) uses stable Rust to check formatting, run Clippy, and run the examples, including the fair response and shortest counterexample examples and the optional delivery export. It runs tests and doctests, builds rustdoc, and checks the Cargo package with default features and with all features. It also runs the harness and Stop hook regression tests, then runs `python3 tools/harness.py all` with xiryu 0.15.0, coverage, and complexity measurement. The same job runs the [three-state graph cross-check](#three-state-graph-cross-check) and benchmark smoke checks with one `linear-small` sample and one 64-state sample per successor reuse variant and workload. Both smoke checks run without warmups. See the [benchmark runner and workloads](benchmarks.md) to reproduce the full measurements.

To reproduce CI locally, run the workflow commands from the repository root with the tools listed below. To verify a package with local changes, use `cargo package --locked --offline --allow-dirty`.

## Codex Stop hook

Trust the project in Codex before using the [project Stop hook](../.codex/hooks.json). Review and trust the command in `/hooks` on first use and after configuration changes. See the [Codex hook documentation](https://learn.chatgpt.com/docs/hooks).

The project-level `Stop` event runs `python3 tools/harness.py all` at the end of each parent Codex turn, including turns with no changes. Subagent exits and Git operations do not trigger it.

The hook saves stdout from the latest hook run to `target/harness/last.json`. On failure it blocks the end of the turn once. Review the report, then rerun `python3 tools/harness.py all` from the repository root. Report the failure if it persists. The hook skips the re-entry after a block. Manual runs write directly to stdout and leave the hook report intact.

## Setup

The verified environment uses Python 3.13, Rust 1.99.1, and xiryu 0.15.0. The harness expects Python 3.10 or later. The `example` and `all` harness scopes use [xiryu](https://caphtech.github.io/xiryu/) and its built-in `state_machine` domain to check the delivery specification and traces. The runnable examples use Cargo alone, including the delivery example with the optional `xiryu` Cargo feature.

```sh
rustup component add rustfmt clippy
xiryu --version
python3 tools/harness.py example --quick
```

Detailed checks also require the tools below. Use existing installations if available. The harness looks for the syntax analyzer in `target/harness/tools/bin/` before searching PATH. `cargo clean` removes the local copy, so a copy on PATH remains useful.

```sh
rustup component add llvm-tools-preview
cargo install --locked --version 0.8.6 cargo-llvm-cov
cargo install --locked --version 0.0.25 --root target/harness/tools --debug rust-code-analysis-cli
python3 tools/harness.py example
```

The harness does not install tools. Cargo needs write access for build artifacts and temporary files.

## How the checks run

### Delivery example

The `all` and `example` scopes extract the DSL, example counterexample JSON, Rust transition function, and independent transition test from the [delivery example](delivery.md) and run them in a temporary directory. Missing or duplicate required code blocks fail the check. The harness checks that the DSL has the reviewed `Idle` initial state and exactly the five reviewed transitions. The independent Rust test compares all 4 states × 3 actions with the expected table reviewed against the specification.

With the Tokimori crate present, both scopes also build the four Rust code blocks together against the local crate and require all four documented tests to pass. The harness runs the documented response check on the normal implementation and on temporary copies with the retry fault or submission disabled. It compares their verdicts with `check_response`, verifies trigger reachability, and obtains a counterexample for the retry fault. Disabling submission must leave the response property holding with an unreachable trigger. The public [trace exporter](xiryu.md#export-a-lasso) replays the counterexample and maps its states, actions, and cycle entry to the xiryu trace format. The harness invokes the xiryu CLI to verify both the documented trace and the exported counterexample against the original and retry specifications. These checks also run with `--quick`. A design-only checkout runs the independent transition test and the documented trace checks.

| xiryu input | Expected result | Exit code |
|---|---|---:|
| Normal specification in `ltl_complete` mode | VERIFIED | 0 |
| Copy with indefinite retries | VIOLATION | 1 |
| Copy without the submit action | VACUOUS | 3 |
| Documented or Tokimori-generated retry trace against the normal specification | INVALID_TRACE at step 3 | 5 |
| Same trace against the retry variant | PROPERTY_VIOLATED | 1 |

Each case passes only when both its result and exit code match. VACUOUS means the property was not evaluated and is expected only when the submit action is missing. The specification and action mapping are synchronized manually. When the crate is present, the report includes the four-test result under `delivery_integration.tests`, the translated trace under `delivery_integration.counterexample`, and its two xiryu results under `delivery_integration.trace_checks`.

With the crate present, the top-level `requirements` array accounts for each original source declaration. Its entries identify the source file and its `sha256:` digest, the logical requirement and unique declaration IDs, and the line and original declaration. They record the test, trigger test, formula, and observations along with assumptions, termination, fairness, and exclusions. Read `formal` and `implementation` for the three cases `delivery`, `retry`, and `missing`. The `implementation` entries record the response verdict and trigger reachability separately. Read `trace_checks` for the formal checks of the exported `counterexample`.

### Three-state graph cross-check

Run `python3 tools/check_state_machine.py` with Cargo and xiryu 0.15.0. CI runs it separately from the regular harness. Generated specifications, tool output, and the temporary Cargo consumer stay outside the repository.

Enumerate all 343 directed graphs on `s0`, `s1`, and `s2` in which each state has a nonempty successor set. The initial state is `s0`, and each named action `tXY` moves from `sX` to `sY`. On each graph, compare an independent reachability and cycle calculation, Tokimori, and xiryu's `state_machine` JSON verdicts for both properties.

| Declaration | Rust property | Expected totals |
|---|---|---|
| `inevitable state == s2` | `F s2` | 63 satisfied, 280 violated |
| `leads_to state == s1 -> state == s2` | `G(s1 -> F s2)` | 135 satisfied, of which 91 have an unreachable trigger and 44 have a reachable trigger, and 208 violated |

Use xiryu's `ltl_complete` mode with `steps 6` and no extra assumptions or fairness rules. For inevitability, the independent calculation looks for a path from `s0` to a cycle, with both the prefix and the cycle avoiding `s2`. For a response violation, it looks for a path from a reachable `s1` to a cycle with no later `s2`. The path to `s1` may visit `s2` before the trigger. Compare individual results, including trigger reachability. Compare the `check_response` verdict and trigger reachability with `check` and `find_state`. Replay the returned trigger path and counterexample through the public Rust API. Independently check that each `check_response` counterexample contains an `s1` with no `s2` at that position or later on the infinite path. The totals are a cross-check.

Independently replay the Tokimori counterexamples returned by the two direct `check` calls. Check the initial state, each action and state label, the closing edge, the nonempty cycle, and the violation of the original property over the resulting infinite path. Export all 488 witnesses from the total graphs using the public adapter and compare the JSON with the independently constructed trace. Submit every witness to `xiryu trace check`. Require rejection of the same property with the same cycle entry and closing step. Invalid, missing, duplicate, or skipped inputs or results fail the check. A failure identifies the graph, property, and step when applicable.

Repeat both property checks with `check_with_options` and `TerminalSemantics::InfinitePathsOnly` on the 343 total graphs and the three terminal controls. Match each verdict to the validated xiryu result. An empty set of infinite executions gives `NoFairExecutions` in Tokimori and VACUOUS in xiryu. Independently replay each infinite-path counterexample through real transitions and verify the violation.

| Graph | Tokimori default | Tokimori infinite paths only | xiryu |
|---|---|---|---|
| `s0` branches to terminal `s1` or to `s2` with a self-loop | Violated | Holds | VERIFIED |
| The same branching graph with an explicit self-loop at `s1` | Violated | Violated | VIOLATION |
| Only `s0 -> s1`, with `s1` terminal and `s2` unreachable | Violated | NoFairExecutions | VACUOUS |

Under the default terminal policy, replay terminal witnesses and require the adapter to reject their unmapped synthetic stutter. Submit the two explicit-loop witnesses to xiryu as additional controls, separate from the 488 exhaustive witnesses.

On all 346 graphs, use `check_response_fair_with_options` with `s1` as the trigger, `s2` as the response, an empty fairness list, and `InfinitePathsOnly`. Confirm that its verdict agrees with the direct response property and replay its counterexamples. Classify trigger reachability independently by checking whether `s0` reaches `s1` and whether `s1` can reach a real cycle. Replay the trigger evidence and require that a finite path ends at `s1` or that an infinite witness visits `s1` in its prefix or cycle.

### Rust

The harness runs these commands at the target Cargo root, in order, and stops at the first failure.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features
```

The harness totals the standard libtest summaries. Zero successful tests, an entirely ignored suite, or unavailable counts fail the check. The count includes doctests run by `cargo test`. To verify a specific test ran, also inspect the output of a test selected by name. If features become mutually exclusive, revisit the feature combinations used for testing.

Detailed checks use `cargo metadata --no-deps` to find the target and run rust-code-analysis-cli and `cargo llvm-cov --workspace --all-features --json --summary-only`. The coverage command builds and runs the tests separately with instrumentation.

## Metrics

| Output | What it measures |
|---|---|
| `tests.passed / ignored / filtered` | Test counts summed across runs. These are separate from the number of model states checked. |
| `complexity.files / physical_lines / functions` | Source file count, total physical lines (PLOC), and the number of items the analyzer classifies as functions. |
| `complexity.max.lines` | Line count, source path, start line, and name of the longest function. |
| `complexity.max.cyclomatic` | Highest per-function cyclomatic complexity, which helps locate branching. |
| `complexity.max.cognitive` | Highest per-function cognitive complexity, which helps locate conditions and nesting. |
| `coverage.lines / functions / regions` | LLVM counts of covered and total items and their ratio. Numerators and denominators are summed across files. |
| `coverage.unreported` | Source files absent from the LLVM report. They are outside the denominator and need separate review. |

The scope is `src/**/*.rs` in workspace members, excluding separate tests/, examples/, and build.rs. Syntax analysis includes tests and conditional code inside src/ and runs before macro expansion. LLVM may use a different denominator, and region coverage is not branch coverage. A zero LLVM denominator fails the check. Interpret reported percentages using their denominators and the list of unreported files.

### Example thresholds

```sh
python3 tools/harness.py example --min-lines 100 --max-cyclomatic 6 --max-cognitive 1
```

This command tests threshold boundaries on the delivery example. The project has no shared numeric thresholds. Each specified threshold is evaluated independently, and equality passes. Thresholds cannot be used with `--quick`. When comparing before and after, match the target and measurement conditions, then review how added complexity or uncovered branches affect the requirement.

The harness returns 0 when all selected checks pass, 1 for a failed check or an unexpected subprocess exit, and 2 for errors such as invalid arguments, environment problems, or malformed output. These are separate from xiryu's exit codes. JSON `status` alone does not establish whether the library exists or whether the [2,280 independent evaluations](checker.md#verification-plan) ran.
