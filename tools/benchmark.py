"""Benchmark the public model checker against any compatible Tokimori checkout."""

import argparse
from dataclasses import asdict, dataclass
import json
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
import tempfile
from time import perf_counter_ns


ROOT = Path(__file__).resolve().parents[1]
COUNT_FIELDS = (
    "model_states", "model_transitions", "automaton_states", "product_states", "product_edges",
)


@dataclass(frozen=True)
class Case:
    name: str
    size: int
    branches: int
    obligations: int = 1
    verdict: str = "holds"
    ending: str = "terminal"

    def arguments(self):
        return [str(self.size), str(self.branches), str(self.obligations), self.verdict, self.ending]


# The initial state requests every response. Each real transition strictly advances
# until the last state, which supplies every response except the final one in the
# violating cases. There is always a path to the last state via the +1 edges.
CASES = (
    Case("linear-small", 15_000, 1),
    Case("linear-large", 100_000, 1),
    Case("branching", 100_000, 8),
    Case("obligations", 30_000, 4, 4),
    Case("terminal-violation", 30_000, 4, 4, "violated"),
    Case("cycle-violation", 30_000, 4, 4, "violated", "loop"),
)


def run(command):
    return subprocess.check_output(command, cwd=ROOT, text=True).strip()


def build(work, source, host, program=Path(__file__).with_suffix(".rs")):
    src = work / "src"
    src.mkdir()
    (work / "Cargo.toml").write_text(
        '[package]\nname = "tokimori-benchmark"\nversion = "0.0.0"\nedition = "2021"\n'
        '[workspace]\n[dependencies]\n'
        f'tokimori.path = {json.dumps(str(source), ensure_ascii=False)}\n',
        encoding="utf-8",
    )
    (src / "main.rs").write_bytes(program.read_bytes())
    run([
        "cargo", "build", "--release", "--offline", "--quiet",
        "--manifest-path", work / "Cargo.toml",
        "--target-dir", work / "target", "--target", host,
    ])
    return work / "target" / host / "release" / "tokimori-benchmark"


def cpu_model():
    if sys.platform == "linux":
        fields = Path("/proc/cpuinfo").read_text(encoding="utf-8").splitlines()
        for line in fields:
            key, _, value = line.partition(":")
            if key.strip() in {"model name", "Hardware"}:
                return value.strip()
    return platform.processor() or None


def decode(output):
    verdict, elapsed, peak_rss, *counts = output.split()
    return verdict, int(elapsed), int(peak_rss), dict(zip(COUNT_FIELDS, map(int, counts), strict=True))


def measure(command, decoder=decode):
    started = perf_counter_ns()
    with subprocess.Popen(command, text=True, stdout=subprocess.PIPE) as process:
        output = process.stdout.read()
        _, status, usage = os.wait4(process.pid, 0)
        process.returncode = os.waitstatus_to_exitcode(status)
    wall_ns = perf_counter_ns() - started
    if process.returncode:
        raise subprocess.CalledProcessError(process.returncode, command)
    verdict, check_ns, peak_rss_kib, counts = decoder(output)
    # On macOS wait4 returns peak RSS in bytes. On Linux use the child's VmHWM.
    if sys.platform == "darwin":
        peak_rss_kib = usage.ru_maxrss / 1024
    return verdict, counts, {
        "wall_ms": wall_ns / 1_000_000,
        "check_ms": check_ns / 1_000_000,
        "peak_rss_kib": peak_rss_kib,
    }


def benchmark(binary, case, warmups, samples):
    args = case.arguments()
    verified, _, _, verified_counts = decode(run([binary, "verify", *args]))
    results = {}
    for mode in ("full", "automaton"):
        expected_verdict = verified if mode == "full" else "product_limit"
        command = [binary, mode, *args]
        observations = []
        expected_counts = verified_counts if mode == "full" else None
        for index in range(warmups + samples):
            verdict, counts, observation = measure(command)
            if (
                verdict != expected_verdict
                or counts["automaton_states"] != verified_counts["automaton_states"]
                or (expected_counts is not None and counts != expected_counts)
            ):
                raise ValueError(f"{case.name}/{mode}: inconsistent verdict or counts: {verdict}, {counts}")
            expected_counts = counts
            if index >= warmups:
                observations.append(observation)
        results[mode] = {
            "verdict": expected_verdict,
            "counts": expected_counts,
            "medians": {key: median(row[key] for row in observations) for key in observations[0]},
            "samples": observations,
        }
    return {"workload": asdict(case), "measurements": results}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=ROOT, help="Tokimori crate root")
    parser.add_argument("--label", help="revision label for the report, such as an archive commit")
    parser.add_argument("--warmups", type=int, default=2, help="warmup processes per measurement")
    parser.add_argument("--samples", type=int, default=7, help="measured processes per measurement")
    parser.add_argument("--case", choices=[case.name for case in CASES], action="append")
    args = parser.parse_args()
    if args.warmups < 0 or args.samples < 1:
        parser.error("expected nonnegative warmups and at least one sample")
    if sys.platform not in {"linux", "darwin"}:
        parser.error("per-process peak RSS measurement requires Linux or macOS")
    source = args.source.resolve()
    if not (source / "Cargo.toml").is_file():
        parser.error(f"no Cargo.toml in {source}")

    try:
        rustc = run(["rustc", "--version", "--verbose"])
        host = next(line.removeprefix("host: ") for line in rustc.splitlines() if line.startswith("host: "))
        report = {
            "source": str(source),
            "label": args.label,
            "rustc": rustc,
            "cargo": run(["cargo", "--version"]),
            "platform": platform.platform(),
            "cpu": cpu_model(),
            "peak_rss_source": "procfs VmHWM" if sys.platform == "linux" else "wait4 ru_maxrss",
            "warmups": args.warmups,
            "samples": args.samples,
        }
        with tempfile.TemporaryDirectory(prefix="tokimori-benchmark-") as work:
            binary = build(Path(work), source, host)
            report["cases"] = [
                benchmark(binary, case, args.warmups, args.samples)
                for case in CASES
                if args.case is None or case.name in args.case
            ]
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        parser.exit(1, f"benchmark failed: {error}\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
