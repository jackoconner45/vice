#!/usr/bin/env python3
"""Measure the four RC workloads against hand-written C (cc -O2).

Fallback for hyperfine: Python perf_counter wall medians and /usr/bin/time peak RSS.
"""
import argparse
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BENCHES = ["list_sum", "string_build", "tree_fold", "mut_loop"]
WALL_RUNS = 15
RSS_RUNS = 5
GATE = 2.0


def run_checked(cmd, cwd=None, stdout=subprocess.DEVNULL):
    return subprocess.run(cmd, cwd=cwd, stdout=stdout, check=True)


def measure_wall(cmd, runs):
    ts = []
    for _ in range(runs):
        t0 = time.perf_counter()
        run_checked(cmd)
        ts.append(time.perf_counter() - t0)
    return {"median": statistics.median(ts), "min": min(ts), "max": max(ts)}


def measure_rss(cmd, runs):
    rs = []
    for _ in range(runs):
        p = subprocess.run(
            ["/usr/bin/time", "-f", "%M", *cmd],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            check=True,
        )
        rs.append(int(p.stderr.strip().splitlines()[-1]))
    return {"median": statistics.median(rs), "min": min(rs), "max": max(rs)}


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument(
        "--record", action="store_true",
        help="update tracked reports in bench/results/ instead of local build/reports/bench/",
    )
    parser.add_argument("--json", action="store_true", help="emit the results object as JSON on stdout")
    args = parser.parse_args()
    reports = ROOT / "bench" / "results" if args.record else ROOT / "build" / "reports" / "bench"
    vice = os.environ.get("VICE", "")
    if vice:
        if "/" not in vice:
            vice = shutil.which(vice) or vice
        if not os.access(vice, os.X_OK):
            sys.exit(f"bench: VICE not executable: {vice}")
    else:
        # Bootstrap stage1 using frozen stage0 (bootstrap only; not measured).
        subprocess.run(["cargo", "build", "--release", "--offline", "--quiet"], cwd=ROOT, check=True)
        (ROOT / "build").mkdir(exist_ok=True)
        vice = str(ROOT / "build" / "vice")
        subprocess.run(
            [str(ROOT / "target/release/vice"), "build", str(ROOT / "compiler/src/main.vc"), "-o", vice],
            cwd=ROOT,
            check=True,
        )

    out_dir = ROOT / "bench" / "bin"
    out_dir.mkdir(parents=True, exist_ok=True)
    results = {
        "schema": 1,
        "environment": {
            "kernel": platform.platform(),
            "cpu": next(
                (l.split(":", 1)[1].strip() for l in Path("/proc/cpuinfo").read_text().splitlines() if l.startswith("model name")),
                "unknown",
            ),
            "nproc": os.cpu_count(),
            "cc": subprocess.run(["cc", "--version"], capture_output=True, text=True).stdout.splitlines()[0],
            "vice": f"{Path(vice).relative_to(ROOT) if Path(vice).is_relative_to(ROOT) else vice} (stage1)",
            "method": f"perf_counter wall median ({WALL_RUNS} runs); /usr/bin/time peak RSS median ({RSS_RUNS} runs); warm binaries",
            "gate": GATE,
        },
        "workloads": {},
    }
    all_pass = True
    for name in BENCHES:
        vbin = out_dir / f"{name}.vice"
        cbin = out_dir / f"{name}.c"
        subprocess.run([vice, "build", str(ROOT / "bench" / f"{name}.vc"), "-o", str(vbin)], cwd=ROOT, check=True)
        subprocess.run(["cc", "-O2", "-o", str(cbin), str(ROOT / "bench" / "c" / f"{name}.c")], cwd=ROOT, check=True)
        vout = subprocess.run([str(vbin)], capture_output=True, check=True).stdout
        cout = subprocess.run([str(cbin)], capture_output=True, check=True).stdout
        if vout != cout:
            print(f"{name}: stdout mismatch", file=sys.stderr)
            sys.exit(1)
        # Warm page cache / allocator state.
        run_checked([str(vbin)])
        run_checked([str(cbin)])
        vw = measure_wall([str(vbin)], WALL_RUNS)
        cw = measure_wall([str(cbin)], WALL_RUNS)
        vr = measure_rss([str(vbin)], RSS_RUNS)
        cr = measure_rss([str(cbin)], RSS_RUNS)
        tr = vw["median"] / cw["median"] if cw["median"] > 0 else 0.0
        rr = vr["median"] / cr["median"] if cr["median"] > 0 else 0.0
        ok = tr <= GATE and rr <= GATE
        all_pass = all_pass and ok
        results["workloads"][name] = {
            "checksum_ok": True,
            "vice_wall_s": vw,
            "c_wall_s": cw,
            "wall_ratio": tr,
            "vice_rss_kb": vr,
            "c_rss_kb": cr,
            "rss_ratio": rr,
            "pass": ok,
        }
        if not args.json:
            print(
                f"{name:14} wall {vw['median']:.3f}s / {cw['median']:.3f}s = {tr:.2f}x  "
                f"rss {vr['median']:.0f}KB / {cr['median']:.0f}KB = {rr:.2f}x  {'ok' if ok else 'FAIL'}"
            )

    reports.mkdir(parents=True, exist_ok=True)
    (reports / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    env = results["environment"]
    lines = [
        "# Vice v0.6 RC gate results",
        "",
        f"- Environment: {env['cpu']}, {env['nproc']} cores, {env['kernel']}",
        f"- Compiler: `{env['cc']}`; vice compiler: `{env['vice']}`",
        f"- Method: {env['method']}",
        f"- Gate: every workload median wall time and peak RSS <= {GATE:.1f}x hand-written C at `cc -O2`",
        "",
        "| Workload | Vice wall (s) | C wall (s) | Wall ratio | Vice RSS (KB) | C RSS (KB) | RSS ratio | Result |",
        "|---|---:|---:|---:|---:|---:|---:|---|",
    ]
    for name in BENCHES:
        r = results["workloads"][name]
        lines.append(
            f"| `{name}` | {r['vice_wall_s']['median']:.3f} | {r['c_wall_s']['median']:.3f} | "
            f"{r['wall_ratio']:.2f}x | {r['vice_rss_kb']['median']:.0f} | {r['c_rss_kb']['median']:.0f} | "
            f"{r['rss_ratio']:.2f}x | {'PASS' if r['pass'] else 'FAIL'} |"
        )
    lines += [
        "",
        "Raw min/max values are in [results.json](results.json). The C baselines free their data",
        "explicitly (libc `malloc`/`free`/`realloc`) so they are lifecycle-equivalent to Vice's",
        "automatic RC cleanup. Peak RSS excludes shell/harness overhead because `/usr/bin/time`",
        "measures only the child executable.",
    ]
    (reports / "RESULTS.md").write_text("\n".join(lines) + "\n")
    if args.json:
        print(json.dumps(results, indent=2))
    else:
        print(f"Reports: {reports.relative_to(ROOT)}/")
    sys.exit(0 if all_pass else 1)


if __name__ == "__main__":
    main()
