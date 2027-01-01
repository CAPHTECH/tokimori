"""Development checks for the Tokimori crate and the independent delivery example."""
import argparse
import json
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RCA = "rust-code-analysis-cli"
CARGO_FLAGS = ["--workspace", "--all-features"]


class Failure(Exception):
    """A completed check found a mismatch."""


def run(cwd, *cmd, expected=0):
    result = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if result.returncode != expected:
        raise Failure(
            f"{' '.join(cmd)} (exit {result.returncode}, expected {expected})\n"
            f"{result.stdout}{result.stderr}"
        )
    return result.stdout


def block(document, language, marker):
    blocks = re.findall(rf"^```{language}\n(.*?)^```$", document, re.M | re.S)
    hits = [s for s in blocks if marker in s]
    if len(hits) != 1:
        raise Failure(f"docs/delivery.md: expected one {language} block containing {marker!r}")
    return hits[0]


def replace_once(text, old, new):
    if text.count(old) != 1:
        raise Failure(f"expected one occurrence of {old!r} in delivery example")
    return text.replace(old, new)


def check_spec(directory, doc):
    spec = block(doc, "dsl", "REQ_DELIVERY_01")
    if "leads_to state == Pending -> state == Done" not in spec.splitlines():
        raise Failure("REQ_DELIVERY_01: expected Pending -> Done response property")
    trace = block(doc, "json", '"loop_start"')
    (directory / "retry.json").write_text(trace)
    models = [
        ("delivery", spec, 0, "VERIFIED"),
        ("retry", replace_once(spec, "finish_retry: Retrying -> Done",
                               "finish_retry: Retrying -> Retrying"), 1, "VIOLATION"),
        ("missing", replace_once(spec, "transition submit: Idle -> Pending", ""), 3, "VACUOUS"),
    ]
    flags = ["--domain", "state_machine", "--json"]
    checks = {}
    for name, source, code, status in models:
        path = f"{name}.dsl"
        (directory / path).write_text(source)
        result = json.loads(run(directory, "xiryu", "check", *flags, path, expected=code))
        row, = result["results"]
        if row["status"] != status or row["mode"] != "ltl_complete":
            raise Failure(f"{path}: expected {status} in ltl_complete, got {row}")
        checks[name] = {k: row[k] for k in ("status", "mode", "steps", "detail", "assurance", "scope", "unmodeled")}
    for name, code, status in [("delivery", 5, "INVALID_TRACE"), ("retry", 1, "PROPERTY_VIOLATED")]:
        row = json.loads(run(directory, "xiryu", "trace", "check", *flags,
                             f"{name}.dsl", "retry.json", expected=code))
        if row["status"] != status or (code == 5 and row["invalid_step"] != 3):
            raise Failure(f"{name}: unexpected trace verdict {row}")
        checks[name]["trace"] = {k: row[k] for k in
                                ("status", "scope", "spec_domain", "tv_obligations_checked")}
    return checks


def example_crate(directory, doc):
    # Only executable, independent blocks. Do not stub the future Tokimori API.
    lib = block(doc, "rust", "pub fn apply(")
    test = block(doc, "rust", "fn delivery_transitions_match_spec()")
    (directory / "Cargo.toml").write_text(
        '[package]\nname = "delivery"\nversion = "0.0.0"\nedition = "2021"\n[workspace]\n'
    )
    (directory / "src").mkdir()
    (directory / "tests").mkdir()
    (directory / "src/lib.rs").write_text(lib)
    (directory / "tests/contract.rs").write_text(
        "use delivery::{apply, Command, Phase};\n\n" + test
    )


def test_counts(output):
    totals = {"passed": 0, "ignored": 0, "filtered": 0}
    for line in output.splitlines():
        if line.startswith("test result: ok."):
            for key in totals:
                match = re.search(rf"(\d+) {key}\b", line)
                if not match:
                    raise ValueError(f"unexpected libtest output: {line}")
                totals[key] += int(match[1])
    if not totals["passed"]:
        raise Failure("cargo test: no passing tests recorded (empty or ignored suite)")
    return totals


def source_files(root):
    meta = json.loads(run(root, "cargo", "metadata", "--no-deps", "--format-version", "1"))
    files = set()
    for package in meta["packages"]:
        src = Path(package["manifest_path"]).parent / "src"
        files.update(p.resolve() for p in src.rglob("*.rs"))
    if not files:
        raise Failure("no Rust files under workspace members' src/ directories")
    return sorted(files)


def functions(space, path):
    if space["kind"] == "function":
        metrics = space["metrics"]
        yield {
            "path": path, "line": space["start_line"], "name": space["name"],
            "lines": space["end_line"] - space["start_line"] + 1,
            "cyclomatic": metrics["cyclomatic"]["sum"],
            "cognitive": metrics["cognitive"]["sum"],
        }
    for child in space["spaces"]:
        yield from functions(child, path)


def complexity(root, files):
    local = ROOT / "target/harness/tools/bin" / RCA
    binary = str(local) if local.is_file() else shutil.which(RCA)
    if not binary:
        raise FileNotFoundError(f"{RCA} missing: see docs/development.md")
    paths = [arg for file in files for arg in ("-p", str(file))]
    output = run(root, binary, "-j", "2", "-m", "-O", "json", *paths)
    trees = {Path(t["name"]).resolve(): t for t in map(json.loads, output.splitlines())}
    if set(trees) != set(files):
        raise Failure("Rust analysis did not cover the expected source files")
    rows = [fn for f in files for fn in functions(trees[f], str(f.relative_to(root)))]
    if not rows:
        raise Failure("no Rust functions measured")
    return {
        "tool": run(root, binary, "--version").strip(),
        "files": len(files), "functions": len(rows),
        "physical_lines": sum(t["metrics"]["loc"]["ploc"] for t in trees.values()),
        "max": {key: max(rows, key=lambda row: row[key])
                for key in ("lines", "cyclomatic", "cognitive")},
    }


def coverage(root, files, output):
    run(root, "cargo", "llvm-cov", *CARGO_FLAGS, "--json", "--summary-only",
        "--output-path", str(output))
    data, = json.loads(output.read_text())["data"]
    selected = {Path(row["filename"]).resolve(): row["summary"] for row in data["files"]}
    summaries = [selected[f] for f in files if f in selected]
    report = {"unreported": [str(f.relative_to(root)) for f in files if f not in selected]}
    for key in ("lines", "functions", "regions"):
        count = sum(s[key]["count"] for s in summaries)
        covered = sum(s[key]["covered"] for s in summaries)
        if not count:
            raise Failure(f"empty LLVM coverage denominator: {key}")
        report[key] = {"covered": covered, "count": count, "percent": 100 * covered / count}
    return report


def check_rust(root, report, quick):
    report["rustc"] = run(root, "rustc", "--version").strip()
    run(root, "cargo", "fmt", "--all", "--", "--check")
    run(root, "cargo", "clippy", *CARGO_FLAGS, "--all-targets", "--", "-D", "warnings")
    report["tests"] = test_counts(run(root, "cargo", "test", *CARGO_FLAGS))
    if quick:
        return
    files = source_files(root)
    report["complexity"] = complexity(root, files)
    report["llvm_cov"] = run(root, "cargo", "llvm-cov", "--version").strip()
    with tempfile.TemporaryDirectory() as tmp:
        report["coverage"] = coverage(root, files, Path(tmp) / "coverage.json")


def enforce(report, args):
    failures = []
    lines = report["coverage"]["lines"]
    if args.min_lines is not None and lines["percent"] < args.min_lines:
        failures.append(f"line coverage {lines['covered']}/{lines['count']} < {args.min_lines}%")
    for key, limit in [("cyclomatic", args.max_cyclomatic), ("cognitive", args.max_cognitive)]:
        worst = report["complexity"]["max"][key]
        if limit is not None and worst[key] > limit:
            failures.append(f"{worst['path']}:{worst['line']} {key} {worst[key]} > {limit}")
    if failures:
        raise Failure("\n".join(failures))


def check(args, result):
    has_crate = (ROOT / "Cargo.toml").is_file()
    if args.scope != "example" and not has_crate:
        if args.scope == "rust" or (ROOT / "src").exists():
            raise FileNotFoundError("Cargo.toml missing at repository root")
        result["crate"] = {"status": "not_implemented"}
    target = "crate" if has_crate and args.scope != "example" else "example"
    if not args.quick:
        result["metrics_target"] = target
    if args.scope != "rust":
        doc = (ROOT / "docs/delivery.md").read_text()
        with tempfile.TemporaryDirectory(prefix="tokimori-") as tmp:
            directory = Path(tmp)
            result["xiryu"] = check_spec(directory, doc)
            example_crate(directory, doc)
            result["example"] = {}
            check_rust(directory, result["example"], args.quick or target != "example")
    if args.scope != "example" and has_crate:
        result["crate"] = {}
        check_rust(ROOT, result["crate"], args.quick)
    if not args.quick:
        enforce(result[result["metrics_target"]], args)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scope", nargs="?", choices=["all", "example", "rust"], default="all")
    parser.add_argument("--quick", action="store_true", help="omit complexity and coverage")
    parser.add_argument("--min-lines", type=float, help="minimum LLVM line coverage percentage")
    parser.add_argument("--max-cyclomatic", type=int)
    parser.add_argument("--max-cognitive", type=int)
    args = parser.parse_args()
    if args.min_lines is not None and not 0 <= args.min_lines <= 100:
        parser.error("--min-lines must be between 0 and 100")
    for limit in (args.min_lines, args.max_cyclomatic, args.max_cognitive):
        if limit is not None and (args.quick or limit < 0):
            parser.error("thresholds must be nonnegative and require full checks")
    result = {"scope": args.scope, "quick": args.quick,
              "thresholds": {k: v for k, v in vars(args).items()
                             if k.startswith(("min_", "max_")) and v is not None}}
    try:
        check(args, result)
        result["status"] = "passed"
        code = 0
    except (Failure, OSError, KeyError, TypeError, ValueError) as error:
        code = 1 if isinstance(error, Failure) else 2
        result.update(status="failed" if code == 1 else "error", error=str(error))
        print(error, file=sys.stderr)
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return code


if __name__ == "__main__":
    sys.exit(main())
