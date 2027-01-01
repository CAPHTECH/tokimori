# Checker benchmarks

Use `python3 tools/benchmark.py` from a checkout containing the runner. The runner builds a temporary Cargo consumer in release mode and offline. It uses the public `check_with_stats` API with default features. With `--source` you can use the same runner against another compatible crate root. Use `--label` to record the measured revision or patch. The JSON includes the toolchain, platform, parameters, individual measurements, and medians. Select a workload with `--case NAME`, or omit it to run all six.

```bash
bench_dir=$(mktemp -d)
mkdir -p "$bench_dir/base" "$bench_dir/drop-ids"
for variant in base drop-ids; do
    git archive 7b76aca3692a7e3f0287a6f48d70f7679752596b | tar -x -C "$bench_dir/$variant"
done
python3 tools/benchmark.py --source "$bench_dir/base" --label 7b76aca --warmups 2 --samples 9 > "$bench_dir/base.json"
```

In `drop-ids/src/engine/product.rs`, insert `product.ids = HashMap::new();` in `check_with_stats` after `built?;` and before the call to `product.accepting_component`. The map links `(model state, automaton state)` to a product vertex index during construction. SCC traversal and witness reconstruction use the finished vertices and edges, so releasing the map frees its allocation before that later work.

```bash
python3 tools/benchmark.py --source "$bench_dir/drop-ids" --label '7b76aca + drop product IDs before SCC' --warmups 2 --samples 9 > "$bench_dir/drop-ids.json"
```

Each workload starts at state zero, which requests every response. Up to the final state, actions advance by one to the configured branching factor, without going beyond the final state. Every path reaches the final state, which is either terminal or has a real self-loop. A satisfying final state supplies every response. In the violating workloads it supplies all but the final response. The checked property is the conjunction of `G(Request -> F Response_i)` for the configured obligations. Before timing, a separate process requires the expected verdict, independently establishes that each witness misses the final obligation, replays through its closing step, and checks the final state's reachability as a terminal when specified.

| Workload | Model states | Maximum branching | Obligations | Final state | Verdict | Model transitions observed | BA states | Product states | Product edges |
|---|---:|---:|---:|---|---|---:|---:|---:|---:|
| `linear-small` | 15,000 | 1 | 1 | Terminal | Holds | 29,998 | 3 | 44,999 | 44,999 |
| `linear-large` | 100,000 | 1 | 1 | Terminal | Holds | 199,998 | 3 | 299,999 | 299,999 |
| `branching` | 100,000 | 8 | 1 | Terminal | Holds | 1,599,928 | 3 | 299,999 | 2,399,894 |
| `obligations` | 30,000 | 4 | 4 | Terminal | Holds | 2,399,704 | 38 | 719,984 | 2,879,720 |
| `terminal-violation` | 30,000 | 4 | 4 | Terminal | Violated | 2,399,704 | 38 | 719,984 | 2,879,724 |
| `cycle-violation` | 30,000 | 4 | 4 | Explicit loop | Violated | 2,399,712 | 38 | 719,984 | 2,879,724 |

Model transitions are observations recorded by `SearchStats`. They include repeat successor-list evaluation as different product vertices expand the same model state. Product edges also include synthetic stutters.

Process wall time covers startup, one check, reporting, and process exit. The internal `check_ms` timer covers only the call to `check_with_stats`. Compile, warmup, witness replay, and terminal search are excluded from the medians. Linux peak RSS is the child's `VmHWM` from `/proc/self/status`, sampled after the check. On macOS, the runner reports peak RSS from `wait4`. The environment for these measurements was Linux x86-64 6.12.122 on an AMD Ryzen 9 9955HX, with Python 3.13.5, Rust 1.99.1 (`58cf8f9c3`, LLVM 23.1.1), and Cargo 1.99.1 (`5f94df478`). The reported results cover Linux.

In `automaton` mode the model registers its initial state and the checker builds the Büchi automaton. A zero product-state limit stops the check at the first product registration. The baseline spent 0.016–0.043 ms within this call, with zero model transitions or product entries, compared with 12.3–452.7 ms for the full checks in the first run. This isolates the cost of getting to product construction. The full cost includes product expansion, SCC traversal, witness reconstruction where applicable, and allocation and cleanup. These workloads concentrate on strictly advancing paths with a terminal or one-state cycle. Large automata and large strongly connected components are outside this sample.

## Releasing the product ID map

These medians compare the second unmodified baseline run with the isolated ID-release patch and the combined checker at `578ea781f67a1fe6364bc112360e74ea4af8b264`. The combined build includes fair checking and uses the ordinary `check_with_stats` entry point for these workloads. All three runs agreed on all verdicts and all five search counts in both modes.

```bash
mkdir -p "$bench_dir/combined"
git archive 578ea781f67a1fe6364bc112360e74ea4af8b264 | tar -x -C "$bench_dir/combined"
python3 tools/benchmark.py --source "$bench_dir/combined" --label 578ea78 --warmups 2 --samples 9 > "$bench_dir/combined.json"
```

| Workload | Baseline wall (ms) | Drop-only wall (ms) | Combined wall (ms) | Baseline peak RSS (MiB) | Drop-only peak RSS (MiB) | Combined peak RSS (MiB) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `linear-small` | 10.99 | 11.71 | 12.89 | 14.52 | 13.27 | 13.27 |
| `linear-large` | 84.61 | 85.67 | 97.25 | 86.36 | 77.71 | 77.66 |
| `branching` | 251.92 | 249.18 | 257.46 | 132.57 | 124.06 | 124.04 |
| `obligations` | 422.60 | 427.16 | 423.84 | 214.39 | 196.64 | 196.64 |
| `terminal-violation` | 385.09 | 385.17 | 385.53 | 230.89 | 200.38 | 205.86 |
| `cycle-violation` | 386.83 | 388.74 | 375.52 | 230.86 | 200.39 | 205.88 |

Dropping the map alone lowered peak RSS by 6.4% to 13.2%. The combined checker lowered peak RSS by 6.4% to 10.8% relative to baseline. Its violating workloads used about 5.5 MiB more than the isolated drop, while the other peaks stayed within 52 KiB of the isolated result.

The combined checker's median wall time increased on the two linear workloads relative to the second baseline, by 17.3% for `linear-small` and 14.9% for `linear-large`. Those medians both fall between the two unmodified runs, which measured 13.32 and 10.99 ms for `linear-small`, and 114.71 and 84.61 ms for `linear-large`. Wall time varied by workload and between runs.

Two independent patches were also measured. Using `HashMap::entry` to avoid a second lookup during product registration gave mixed timings when run order was reversed and peak RSS remained within 96 KiB of baseline. Reusing the DFS stacks across roots in both SCC passes gave mixed wall times and comparable RSS. The measured benefit supporting ID-map release is lower peak memory.

## Reusing successors across properties

Run the comparison from the Tokimori checkout on Linux or macOS.

```bash
python3 -B tools/bench_reuse.py --label "$(git rev-parse --short HEAD)" \
    --states 40000 --work-rounds 256 --warmups 2 --samples 7
```

Each process checks four ordinary LTL properties in order on the same model with default limits and terminal stuttering. The states are numbered from zero through `End`. Each real action advances by one to four states without passing `End`, which is terminal. Every path reaches `End`, and a path can skip `Midpoint` at state `(states - 1) / 2` using integer division.

| Property | Expected verdict | Reason |
|---|---|---|
| `F End` | Holds | Every real transition advances, and every path reaches `End`. |
| `G(End -> X End)` | Holds | `End` repeats after termination. |
| `G(!End)` | Violated | A path reaches `End`. |
| `F Midpoint` | Violated | A path skips `Midpoint`. |

The `uncached` variant passes the model directly to each check. The `cached` variant starts with one empty `CachedModel` and reuses it for all four checks. Both run on the same graph. The cheap workload enumerates successors directly. The costly workload adds the specified rounds of deterministic CPU work to each underlying `successors` call. The extra work does not affect transitions or labels.

A separate verification process compares the complete reports, including search statistics and witnesses, and replays the witnesses on the original model through their closing steps. It checks that each witness visits `End` or skips `Midpoint` as its property requires. It records successor calls before replay and requires one underlying call per state with the cache. Each sample must reproduce the expected verdict sequence and successor counts.

The JSON records individual samples and medians for check time, process wall time, and peak RSS. `check_ms` spans cache construction when used and the four searches. `wall_ms` covers the whole child process. Compile, verification, and warmups are excluded from the medians. Each variant and sample runs in a fresh release-mode process. Peak RSS uses `VmHWM` on Linux and `wait4` on macOS. `successor_calls` counts actual calls to the model using a `Cell`; `cached_states` counts retained successor lists, including the empty list at `End`. The results characterize this graph, property order, and successor cost.

### Linux results for v0.6.0

The checker at `8819d69` was measured on Linux x86-64 6.12.122 with an AMD Ryzen 9 9955HX, Rust 1.99.1 (`58cf8f9c3`, LLVM 23.1.1), and Cargo 1.99.1 (`5f94df478`). Both runs used 40,000 states, two warmups, and seven measured processes per variant and workload. The 1024-round workload used a separate run with `--work-rounds 1024`. The reports agreed for all four properties, and both counterexamples replayed on the original model in both variants.

| Workload | Variant | Successor calls | Cached states | Check time (ms) | Wall time (ms) | Peak RSS (MiB) |
|---|---|---:|---:|---:|---:|---:|
| Cheap | Uncached | 160,001 | 0 | 113.36 | 115.72 | 31.16 |
| Cheap | Cached | 40,000 | 40,000 | 159.94 | 163.14 | 42.97 |
| 256 work rounds | Uncached | 160,001 | 0 | 167.04 | 169.49 | 31.17 |
| 256 work rounds | Cached | 40,000 | 40,000 | 169.10 | 172.33 | 42.65 |
| 1024 work rounds | Uncached | 160,001 | 0 | 270.01 | 272.28 | 31.14 |
| 1024 work rounds | Cached | 40,000 | 40,000 | 200.77 | 204.10 | 42.81 |

Caching reduced calls to the underlying model by 75% at each cost. The cheap workload took 41.0% longer in median wall time with caching. Its repeat in the second run took 117.64 ms uncached and 153.90 ms cached. With 256 work rounds, the wall time medians were 1.7% apart and the sample ranges overlapped. With 1024 rounds, the cache lowered median wall time by 25.0%. Retaining the successor lists raised median peak RSS by 11.5–11.8 MiB. The savings from fewer successor calls depend on the cost of generating each list relative to the cost of cache lookups and list cloning.
