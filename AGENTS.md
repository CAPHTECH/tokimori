# Developing Tokimori

Start with `git status --short` and the [design overview](docs/README.md). Identify the changes relevant to the request and preserve work already in progress. See the [development harness](docs/development.md) for setup, commands, and metrics.

Write repository documentation, comments, example output, and diagnostics in English by default.

## Workflow

Tokimori uses Boundary-Driven Development (BoDD). Settle the specification and conformance tests first, keeping them separate from the implementation. Follow the [BoDD workflow](docs/development.md#bodd-workflow).

1. **Define the contract.** Briefly record preserved behavior, intentional changes, assumptions, and observations. For specification changes, link xiryu requirement IDs and declarations to the corresponding Rust code. Let requirements determine assumptions and expected results.
2. **Check the impact.** Start with codegraphen overview, search, context, and impact or diff-impact. Inspect unresolved calls, code in unindexed Markdown, and external command boundaries directly.
3. **Reproduce the failure.** For a bug, confirm the smallest violating case fails before the fix. For a new property, prepare examples that satisfy and violate it. Use an independent basis for expected results.
4. **Verify the change.** During iteration, run the relevant tests and `python3 tools/harness.py --quick`. Before finishing, run the checks below that match the changes. Report the cause and scope of failed or skipped checks.
5. **Review the diff.** Run `git diff --check`, `git diff --cached --check`, and `git status --short`. Keep generated measurement reports and temporary files out of commits.

| Change | Checks before completion |
|---|---|
| Rust library | Run `python3 tools/harness.py rust`. If the changes also affect the specification or delivery example, run `python3 tools/harness.py all`. |
| Delivery example or xiryu mapping | Run `python3 tools/harness.py example`. Check declarations, permitted actions, termination, observation points, and counterexample mappings against the [conversion rules](docs/spec-to-test.md). |
| Harness | Run `python3 -B tools/test_harness.py -v`, `python3 -B tools/test_stop_hook.py -v`, and `python3 tools/harness.py all`. |
| Documentation only | Check links, commands, and the consistency of changed examples. |

## Checker changes

- Follow the [checker contract](docs/checker.md). Read the initial state's labels. Include the Büchi automaton state and its acceptance set index in the product's visited key. Distinguish model termination, formula contradiction, and exhausted search budgets.
- Derive properties from the specification and model transitions from the code under test. Report reachability, validity on all paths, and conformance of a single trace separately.
- Replay counterexamples from the initial state through the final action that closes the cycle. For changes to formula translation, verify agreement with the independent evaluator on [228 models × 10 formulas](docs/checker.md#verification-plan). Run the evaluator and the checker conformance tests as described in the [test instructions](docs/development.md#checker-conformance-tests). The delivery example alone cannot cover those checks.
- Preserve assumptions, fairness, branches, checks, and thresholds when diagnosing unexpected failures. Do not split functions solely to improve a metric.

## Handoff

Briefly report the changes and rationale, commands, scope, results, and remaining checks. For Rust measurements, include `metrics_target`, passed and ignored test counts, coverage numerators and denominators, and the location and value of the highest complexity. When comparing runs, verify that the targets, tools, features, and denominators match. For xiryu, report the mode, assumptions, and exclusions.
