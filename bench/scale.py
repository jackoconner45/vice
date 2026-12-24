#!/usr/bin/env python3
"""Measure large-map scaling for the active compiler against the C baseline."""
import argparse
import os
import platform
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SIZES = [250, 500, 1000, 2000]
RUNS = 5


def configuration():
    cpu = next(
        (line.split(":", 1)[1].strip()
         for line in Path("/proc/cpuinfo").read_text().splitlines()
         if line.startswith("model name")),
        "unknown",
    )
    cc = subprocess.run(["cc", "--version"], capture_output=True, text=True).stdout.splitlines()[0]
    return cpu, cc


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
            sys.exit(f"scale: VICE not executable: {vice}")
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


def run_checked(cmd):
    return subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=True)


def median_wall(cmd, args, runs):
    samples = []
    for _ in range(runs):
        start = time.perf_counter()
        result = subprocess.run([*cmd, *args], cwd=ROOT, capture_output=True, text=True, check=True)
        samples.append(time.perf_counter() - start)
    return statistics.median(samples), result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--record", action="store_true",
                        help="update bench/results/SCALING.md")
    args = parser.parse_args()
    vice = ensure_compiler()
    out_dir = ROOT / "build" / "scaling-bin"
    out_dir.mkdir(parents=True, exist_ok=True)
    vice_bin = out_dir / "large_map.vice"
    c_bin = out_dir / "large_map.c"
    run_checked([str(vice), "build", "bench/large_map.vc", "-o", str(vice_bin)])
    run_checked(["cc", "-O2", "-o", str(c_bin), "bench/c/large_map.c"])
    cpu, cc = configuration()
    rows = []
    for size in SIZES:
        vt, vout = median_wall([str(vice_bin)], [str(size)], RUNS)
        ct, cout = median_wall([str(c_bin)], [str(size)], RUNS)
        if vout != cout:
            sys.exit(f"scale: output mismatch at size {size}: {vout!r} != {cout!r}")
        rows.append((size, vt, ct, vt / ct if ct else 0.0))
        print(f"size {size:5d}  vice {vt:.4f}s  c {ct:.4f}s  ratio {rows[-1][3]:.2f}x  ok")
    lines = [
        "# Large-map scaling results",
        "",
        f"- Environment: {cpu}, {os.cpu_count()} cores, {platform.platform()}",
        f"- Compiler: `{cc}`; vice compiler: `{compiler_display(vice)}`",
        "- Input: insert then look up N distinct string keys in the builtin Map; output validated against C",
        f"- Method: perf_counter wall median ({RUNS} runs); warm binaries",
        "",
        "| Map size | Vice (s) | C (s) | Vice/C |",
        "|---:|---:|---:|---:|",
    ]
    for size, vt, ct, ratio in rows:
        lines.append(f"| {size} | {vt:.4f} | {ct:.4f} | {ratio:.2f}x |")
    lines += [
        "",
        "The builtin Map scans entries linearly, matching the C baseline's",
        "comparison algorithm. Ratios show scaling overhead rather than an",
        "absolute performance target.",
    ]
    target = (ROOT / "bench" / "results" if args.record else ROOT / "build" / "reports" / "bench") / "SCALING.md"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text("\n".join(lines) + "\n")
    print(f"Report: {target.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
