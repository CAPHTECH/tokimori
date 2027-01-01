"""Measure shared successor caching across ordinary Tokimori checks."""

import argparse
import json
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
import tempfile

from benchmark import ROOT, build, cpu_model, measure, run


VERDICTS = "holds,holds,violated,violated"


def decode(output):
    verdicts, elapsed, peak_rss, successor_calls, cached_states = output.split()
    return verdicts, int(elapsed), int(peak_rss), {
        "successor_calls": int(successor_calls),
        "cached_states": int(cached_states),
    }


def benchmark(binary, states, work_rounds, warmups, samples):
    workload = [str(states), str(work_rounds)]
    uncached_calls, cached_calls, cached_states = map(
        int, run([binary, "verify", *workload]).split()
    )
    counts = {
        "uncached": {"successor_calls": uncached_calls, "cached_states": 0},
        "cached": {"successor_calls": cached_calls, "cached_states": cached_states},
    }
    observations = {variant: [] for variant in counts}
    for index in range(warmups + samples):
        # Alternate the order to reduce sensitivity to changes during the run.
        variants = ("uncached", "cached") if index % 2 == 0 else ("cached", "uncached")
        for variant in variants:
            verdicts, observed_counts, sample = measure([binary, variant, *workload], decode)
            if verdicts != VERDICTS or observed_counts != counts[variant]:
                raise ValueError(f"{variant}/{work_rounds}: unexpected {verdicts}, {observed_counts}")
            if index >= warmups:
                observations[variant].append(sample)
    return {
        "states": states,
        "work_rounds": work_rounds,
        "verdicts": VERDICTS.split(","),
        "measurements": {
            variant: {
                "counts": counts[variant],
                "medians": {key: median(row[key] for row in rows) for key in rows[0]},
                "samples": rows,
            }
            for variant, rows in observations.items()
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--label", help="revision label for the report")
    parser.add_argument("--states", type=int, default=40_000, help="model states per workload")
    parser.add_argument("--work-rounds", type=int, default=256, help="CPU work per costly successor call")
    parser.add_argument("--warmups", type=int, default=2, help="warmup processes per variant")
    parser.add_argument("--samples", type=int, default=7, help="measured processes per variant")
    args = parser.parse_args()
    if args.states < 4 or args.work_rounds < 1 or args.warmups < 0 or args.samples < 1:
        parser.error("expected at least four states, positive work rounds and samples, and nonnegative warmups")
    if sys.platform not in {"linux", "darwin"}:
        parser.error("per-process peak RSS measurement requires Linux or macOS")

    try:
        rustc = run(["rustc", "--version", "--verbose"])
        host = next(line.removeprefix("host: ") for line in rustc.splitlines() if line.startswith("host: "))
        report = {
            "label": args.label,
            "rustc": rustc,
            "cargo": run(["cargo", "--version"]),
            "platform": platform.platform(),
            "cpu": cpu_model(),
            "peak_rss_source": "procfs VmHWM" if sys.platform == "linux" else "wait4 ru_maxrss",
            "warmups": args.warmups,
            "samples": args.samples,
        }
        with tempfile.TemporaryDirectory(prefix="tokimori-bench-reuse-") as work:
            binary = build(Path(work), ROOT, host, Path(__file__).with_suffix(".rs"))
            report["cases"] = [
                benchmark(binary, args.states, work_rounds, args.warmups, args.samples)
                for work_rounds in (0, args.work_rounds)
            ]
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        parser.exit(1, f"benchmark failed: {error}\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
