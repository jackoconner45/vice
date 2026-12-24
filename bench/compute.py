#!/usr/bin/env python3
"""Measure the compute-heavy loop against the C baseline (informational trend)."""
import argparse
import os
import platform
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUNS = 15


def compiler_display(vice):
    p = Path(vice).resolve()
    try:
        return str(p.relative_to(ROOT))
    except ValueError:
        return str(vice)


def ensure_compiler():
    vice = os.environ.get("VICE", "")
    if vice:
        if not os.access(vice, os.X_OK):
            sys.exit(f"compute: VICE not executable: {vice}")
        return Path(vice)
    path = ROOT / "build" / "vice"
    if path.exists():
        return path
    subprocess.run(["cargo", "build", "--release", "--offline", "--quiet"], cwd=ROOT, check=True)
    path.parent.mkdir(exist_ok=True)
    subprocess.run(
        [str(ROOT / "target/release/vice"), "build", "compiler/src/main.vc", "-o", str(path)],
        cwd=ROOT,
        check=True,
    )
    return path


def median_wall(cmd, runs):
    samples = []
    out = None
    for _ in range(runs):
        start = time.perf_counter()
        result = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=True)
        samples.append(time.perf_counter() - start)
        out = result.stdout
    return statistics.median(samples), out


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--record", action="store_true", help="update bench/results/COMPUTE.md")
    args = parser.parse_args()
    vice = ensure_compiler()
    out_dir = ROOT / "build" / "compute-bin"
    out_dir.mkdir(parents=True, exist_ok=True)
    vice_bin = out_dir / "compute_loop.vice"
    c_bin = out_dir / "compute_loop.c"
    subprocess.run(
        [str(vice), "build", "bench/compute_loop.vc", "-o", str(vice_bin)],
        cwd=ROOT, check=True,
    )
    subprocess.run(["cc", "-O2", "-o", str(c_bin), "bench/c/compute_loop.c"], cwd=ROOT, check=True)
    vt, vout = median_wall([str(vice_bin)], RUNS)
    ct, cout = median_wall([str(c_bin)], RUNS)
    if vout != cout:
        sys.exit(f"compute: output mismatch: {vout!r} != {cout!r}")
    ratio = vt / ct if ct else 0.0
    cpu = next(
        (line.split(":", 1)[1].strip()
         for line in Path("/proc/cpuinfo").read_text().splitlines()
         if line.startswith("model name")),
        "unknown",
    )
    cc = subprocess.run(["cc", "--version"], capture_output=True, text=True).stdout.splitlines()[0]
    print(f"compute_loop vice {vt:.4f}s c {ct:.4f}s ratio {ratio:.2f}x ok")
    lines = [
        "# Compute-heavy loop result",
        "",
        f"- Environment: {cpu}, {os.cpu_count()} cores, {platform.platform()}",
        f"- Compiler: `{cc}`; vice compiler: `{compiler_display(vice)}`",
        "- Input: 5,000,000-iteration wrapping arithmetic recurrence; output validated against C",
        f"- Method: perf_counter wall median ({RUNS} runs); warm binaries",
        "",
        "| Workload | Vice (s) | C (s) | Vice/C |",
        "|---|---:|---:|---:|",
        f"| `compute_loop` | {vt:.4f} | {ct:.4f} | {ratio:.2f}x |",
        "",
        "This benchmark is tracked as a compute-throughput trend rather than in",
        "the RC memory/lifecycle gate; the current ratio exposes the register and",
        "instruction-selection gap to revisit with profiles.",
    ]
    target = (ROOT / "bench" / "results" if args.record else ROOT / "build" / "reports" / "bench") / "COMPUTE.md"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text("\n".join(lines) + "\n")
    print(f"Report: {target.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
